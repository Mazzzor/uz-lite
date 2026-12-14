//! SegFast 2.0：只为当前播放的点播流预加载，退出后丢弃。
//! hls.js 确定媒体分片及轨道，Rust 负责调度、下载、存储原始字节。

pub mod download;
pub mod manifest;
pub mod session;
pub mod store;

use std::path::PathBuf;

/// 缓存根目录：`%LOCALAPPDATA%\UZLite\seg`
///
/// 与 `imgcache` 平级但独立——封面缓存可长期保留，本目录是「播完即弃」，
/// 清理按钮要能把两者分开处理。
pub fn root_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join("UZLite").join("seg")
}

/// 目录总占用（字节）与文件数，供设置页展示
pub fn disk_usage() -> (u64, usize) {
    fn walk(dir: &std::path::Path, bytes: &mut u64, files: &mut usize) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                walk(&e.path(), bytes, files);
            } else if m.is_file() {
                *bytes += m.len();
                *files += 1;
            }
        }
    }
    let mut bytes = 0u64;
    let mut files = 0usize;
    walk(&root_dir(), &mut bytes, &mut files);
    (bytes, files)
}
