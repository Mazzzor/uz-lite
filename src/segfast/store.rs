//! 单集容器：追加写的数据文件 + 位图索引
//!
//! ## 为什么是单容器而不是分片散文件
//!
//! 一集 45 分钟、4 秒分片 = 675 个分片。若每片一个文件：
//! - 675 次 `open`/`write`/`fsync`/目录项更新
//! - 查「已下区间」要遍历目录
//! - 删一集要删 675 个文件（非原子）
//!
//! 单容器下这些都变成 O(1)：一次 `open` 追加写，位图直接读，删一个文件即可。
//!
//! ## 为什么用追加写而不是预分配
//!
//! 分片的**精确字节长度只有下载完才知道**（`#EXTINF` 只给时长），
//! 预分配需要猜，猜大了浪费、猜小了要扩容。
//! 追加写 + 偏移表天然紧凑，且不依赖稀疏文件 API（少一个平台差异）。
//!
//! ## 并发安全
//!
//! 多个下载任务同时完成时都要追加写，必须串行化。
//! 用 `Mutex` 保护「定位 + 写 + 记录偏移」这一临界区；
//! 实际 `write_all` 在锁内完成——分片通常 1–4 MB，锁竞争可接受，
//! 且换来偏移表与数据文件严格一致（不需要事后修复）。

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 一片在容器里的位置
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub offset: u64,
    pub len: u32,
}

/// 一集的容器
pub struct Container {
    dir: PathBuf,
    data: Mutex<File>,
    /// sn → 位置。只增不减。
    spans: Mutex<HashMap<u64, Span>>,
    /// 位图：bit i = 分片 i 已完整落盘
    bitmap: Mutex<Vec<u8>>,
    total: usize,
}

impl Container {
    /// 打开或新建一集的容器
    ///
    /// `total` 是分片总数，用于分配位图长度。
    pub fn open(dir: &Path, total: usize) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let data_path = dir.join("data.bin");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(&data_path)?;

        let bitmap_len = total.div_ceil(8);
        let mut bitmap = vec![0u8; bitmap_len];
        // 复用已有位图（预加载会话被播放器接管时会走到这里）
        if let Ok(mut f) = File::open(dir.join("bitmap.bin")) {
            let mut buf = Vec::new();
            if f.read_to_end(&mut buf).is_ok() && buf.len() == bitmap_len {
                bitmap = buf;
            }
        }

        let mut spans = HashMap::new();
        if let Ok(text) = std::fs::read_to_string(dir.join("spans.tsv")) {
            for line in text.lines() {
                let mut it = line.split('\t');
                let (Some(sn), Some(off), Some(len)) = (it.next(), it.next(), it.next()) else {
                    continue;
                };
                if let (Ok(sn), Ok(off), Ok(len)) = (sn.parse(), off.parse(), len.parse::<u32>()) {
                    spans.insert(sn, Span { offset: off, len });
                }
            }
        }

        Ok(Self {
            dir: dir.to_path_buf(),
            data: Mutex::new(file),
            spans: Mutex::new(spans),
            bitmap: Mutex::new(bitmap),
            total,
        })
    }

    /// 写入一片。已存在则跳过（幂等）。
    ///
    /// 返回是否真的写入了新数据。
    pub fn put(&self, sn: u64, bytes: &[u8]) -> std::io::Result<bool> {
        if sn as usize >= self.total {
            return Ok(false);
        }
        let mut spans = self.spans.lock().unwrap();
        if spans.contains_key(&sn) {
            return Ok(false);
        }
        // 临界区包含实际写入：保证偏移表与数据文件严格一致。
        // 若先写后记，中途崩溃会留下无人认领的字节（浪费但无害）；
        // 若先记后写，崩溃会让位图指向垃圾数据（有害）。故写在前、记在后。
        let mut data = self.data.lock().unwrap();
        let offset = data.metadata()?.len();
        // 不让预加载耗尽系统盘。空间不足时播放器改走常规网络。
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            let path: Vec<u16> = self.dir.as_os_str().encode_wide().chain(Some(0)).collect();
            let mut free = 0u64;
            // SAFETY: 路径以 NUL 结尾，free 在同步调用期间有效，其余输出均可选。
            let ok = unsafe {
                windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                    path.as_ptr(),
                    &mut free,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || free < (1 << 30) + bytes.len() as u64 {
                return Err(std::io::Error::other("剩余空间不足"));
            }
        }
        data.write_all(bytes)?;
        data.flush()?;
        spans.insert(
            sn,
            Span {
                offset,
                len: bytes.len() as u32,
            },
        );
        drop(data);
        drop(spans);

        self.mark(sn);
        Ok(true)
    }

    /// 标记位图
    fn mark(&self, sn: u64) {
        let mut bm = self.bitmap.lock().unwrap();
        let (byte, bit) = ((sn / 8) as usize, (sn % 8) as u8);
        if let Some(b) = bm.get_mut(byte) {
            *b |= 1 << bit;
        }
    }

    /// 读一片。未落盘返回 None。
    pub fn get(&self, sn: u64) -> Option<Vec<u8>> {
        let span = *self.spans.lock().ok()?.get(&sn)?;
        let mut data = self.data.lock().ok()?;
        // append 模式下 seek 后 read 在 Windows 上可用（句柄以 read+append 打开）
        data.seek(SeekFrom::Start(span.offset)).ok()?;
        let mut buf = vec![0u8; span.len as usize];
        data.read_exact(&mut buf).ok()?;
        Some(buf)
    }

    /// 是否已落盘
    pub fn has(&self, sn: u64) -> bool {
        self.spans
            .lock()
            .map(|s| s.contains_key(&sn))
            .unwrap_or(false)
    }

    /// 已落盘分片数
    pub fn done(&self) -> usize {
        self.spans.lock().map(|s| s.len()).unwrap_or(0)
    }

    pub fn total(&self) -> usize {
        self.total
    }

    /// 落盘索引（位图 + 偏移表），供崩溃后复用
    pub fn flush_index(&self) {
        if let Ok(bm) = self.bitmap.lock() {
            let _ = std::fs::write(self.dir.join("bitmap.bin"), &*bm);
        }
        if let Ok(spans) = self.spans.lock() {
            let mut text = String::with_capacity(spans.len() * 24);
            let mut items: Vec<_> = spans.iter().collect();
            items.sort_by_key(|(sn, _)| **sn);
            for (sn, s) in items {
                text.push_str(&format!("{}\t{}\t{}\n", sn, s.offset, s.len));
            }
            let _ = std::fs::write(self.dir.join("spans.tsv"), text);
        }
    }

    /// 已落盘的连续区间，供进度条使用
    pub fn ranges(&self) -> Vec<(u64, u64)> {
        let Ok(bm) = self.bitmap.lock() else {
            return vec![];
        };
        let mut out = Vec::new();
        let mut start: Option<u64> = None;
        for i in 0..self.total as u64 {
            let set = bm
                .get((i / 8) as usize)
                .map(|b| b & (1 << (i % 8)) != 0)
                .unwrap_or(false);
            match (set, start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    out.push((s, i));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            out.push((s, self.total as u64));
        }
        out
    }
}

/// 递归删目录，遇到占用重试
///
/// Windows 上 WebView 可能仍持有文件句柄，`remove_file` 返回
/// `ERROR_SHARING_VIOLATION`（os error 32）。重试 3 次、间隔 100ms；
/// 仍失败则改名加 `.pending` 后缀，留给启动扫描清理。
pub fn remove_dir(dir: &Path) -> bool {
    for attempt in 0..3 {
        if !dir.exists() {
            return true;
        }
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) if attempt < 2 => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(_) => break,
        }
    }
    // 改名兜底：即使删不掉，也不能让后续同名目录复用脏数据
    let pending = dir.with_extension("pending");
    let _ = std::fs::rename(dir, &pending);
    !dir.exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("uzseg_test_{}_{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn put_get_roundtrip() {
        let d = tmp("roundtrip");
        let c = Container::open(&d, 10).unwrap();
        assert!(!c.has(3));
        assert!(c.put(3, b"hello").unwrap());
        assert!(c.has(3));
        assert_eq!(c.get(3).unwrap(), b"hello");
        assert_eq!(c.done(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn put_is_idempotent() {
        let d = tmp("idem");
        let c = Container::open(&d, 10).unwrap();
        assert!(c.put(1, b"aaa").unwrap());
        // 重复写入必须被拒，否则同一片会占两份空间
        assert!(!c.put(1, b"bbb").unwrap());
        assert_eq!(c.get(1).unwrap(), b"aaa");
        assert_eq!(c.done(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn multiple_segments_keep_offsets() {
        let d = tmp("multi");
        let c = Container::open(&d, 100).unwrap();
        for i in 0..20u64 {
            c.put(i, format!("seg-{i}").as_bytes()).unwrap();
        }
        for i in 0..20u64 {
            assert_eq!(c.get(i).unwrap(), format!("seg-{i}").as_bytes());
        }
        assert_eq!(c.done(), 20);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn ranges_merge_contiguous() {
        let d = tmp("ranges");
        let c = Container::open(&d, 20).unwrap();
        for i in [0u64, 1, 2, 5, 6, 9] {
            c.put(i, b"x").unwrap();
        }
        assert_eq!(c.ranges(), vec![(0, 3), (5, 7), (9, 10)]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn out_of_range_rejected() {
        let d = tmp("range");
        let c = Container::open(&d, 5).unwrap();
        assert!(!c.put(99, b"x").unwrap());
        assert!(c.get(99).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn index_survives_reopen() {
        let d = tmp("reopen");
        {
            let c = Container::open(&d, 10).unwrap();
            c.put(2, b"two").unwrap();
            c.put(7, b"seven").unwrap();
            c.flush_index();
        }
        let c = Container::open(&d, 10).unwrap();
        assert_eq!(c.done(), 2, "重开后偏移表应恢复");
        assert_eq!(c.get(2).unwrap(), b"two");
        assert_eq!(c.get(7).unwrap(), b"seven");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn remove_dir_handles_missing() {
        let d = tmp("missing");
        assert!(remove_dir(&d), "不存在的目录应视为删除成功");
    }
}
