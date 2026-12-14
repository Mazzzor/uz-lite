//! 封面图磁盘缓存
//!
//! 痛点：每次进首页/详情都重新下载远程封面，二次打开仍然要等网络。
//! 方案：按 URL 哈希落盘到 %LOCALAPPDATA%\UZLite\imgcache\，命中直接读本地。
//!
//! 安全约束：
//! - 只缓存 http/https，拒绝其他 scheme
//! - 限制单文件大小（5MB），防止被塞大文件
//! - 限制总容量（100MB），超出按修改时间淘汰最旧
//! - 文件名用哈希，杜绝路径穿越

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const MAX_FILE: u64 = 5 * 1024 * 1024; // 5MB
const MAX_TOTAL: u64 = 100 * 1024 * 1024; // 100MB
const TTL: Duration = Duration::from_secs(7 * 24 * 3600); // 7 天

fn cache_dir() -> PathBuf {
    let dir = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    dir.join("UZLite").join("imgcache")
}

/// 简易 FNV-1a 64 位哈希（无需引第三方依赖）
fn hash_url(url: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

fn is_safe_url(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://")) && !url.contains("..")
}

/// 从本地缓存读取封面字节；未命中返回 None
pub fn get(url: &str) -> Option<Vec<u8>> {
    if !is_safe_url(url) {
        return None;
    }
    let p = cache_dir().join(hash_url(url));
    let meta = fs::metadata(&p).ok()?;
    // 过期视为未命中
    if let Ok(modified) = meta.modified() {
        if SystemTime::now().duration_since(modified).unwrap_or_default() > TTL {
            let _ = fs::remove_file(&p);
            return None;
        }
    }
    if meta.len() > MAX_FILE {
        return None;
    }
    fs::read(&p).ok()
}

/// 写入本地缓存（超过单文件限制则跳过）
pub fn put(url: &str, bytes: &[u8]) {
    if !is_safe_url(url) || bytes.is_empty() || bytes.len() as u64 > MAX_FILE {
        return;
    }
    let dir = cache_dir();
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let _ = fs::write(dir.join(hash_url(url)), bytes);
    maybe_evict(&dir);
}

/// 总容量超限时，按修改时间删除最旧文件
fn maybe_evict(dir: &Path) {
    let rd = match fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total = 0u64;
    for e in rd.flatten() {
        if let Ok(m) = e.metadata() {
            if m.is_file() {
                let t = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                total += m.len();
                files.push((e.path(), m.len(), t));
            }
        }
    }
    if total <= MAX_TOTAL {
        return;
    }
    // 最旧的先删
    files.sort_by_key(|(_, _, t)| *t);
    for (p, sz, _) in files {
        if total <= MAX_TOTAL {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(sz);
        }
    }
}

/// 缓存统计（供设置页展示 / 诊断）
pub fn stats() -> (usize, u64) {
    let dir = cache_dir();
    let mut count = 0usize;
    let mut size = 0u64;
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            if let Ok(m) = e.metadata() {
                if m.is_file() {
                    count += 1;
                    size += m.len();
                }
            }
        }
    }
    (count, size)
}

pub fn clear() {
    let dir = cache_dir();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let _ = fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_urls() {
        assert!(!is_safe_url("file:///etc/passwd"));
        assert!(!is_safe_url("javascript:alert(1)"));
        assert!(!is_safe_url("https://x/../../etc"));
        assert!(is_safe_url("https://img.example.com/a.jpg"));
        assert!(is_safe_url("http://127.0.0.1:9920/a.jpg"));
    }

    #[test]
    fn hash_is_stable_and_distinct() {
        let a = hash_url("https://a/1.jpg");
        let b = hash_url("https://a/1.jpg");
        let c = hash_url("https://a/2.jpg");
        assert_eq!(a, b, "同 URL 哈希必须一致");
        assert_ne!(a, c, "不同 URL 哈希应不同");
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn oversized_rejected() {
        // 构造超过 5MB 的假数据，put 应直接跳过
        let big = vec![0u8; (MAX_FILE + 1) as usize];
        put("https://example.com/big.jpg", &big);
        assert!(get("https://example.com/big.jpg").is_none());
    }
}
