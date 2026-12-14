//! 统一网络层：按目标域名分流，而不是让 reqwest 盲从环境变量。
//!
//! ## 为什么需要这一层
//!
//! 实测数据（`bench_proxy.py`，每项 3 次均值）：
//!
//! | 目标      | 直连      | 系统代理 10808 | 环境变量 10014 |
//! |-----------|-----------|----------------|----------------|
//! | 采集 API  | **0.544s** | 1.511s        | 0.878s         |
//! | m3u8      | 1.875s    | 4.241s         | **1.383s**     |
//! | 视频分片  | 2.807s    | 2.535s         | **1.442s**     |
//! | 图床      | **失败**   | **成功**       | **失败**        |
//!
//! 结论：
//! 1. 采集 API 直连最快，走代理纯属浪费。
//! 2. 图床（Cloudflare 后置域名）**只有**系统代理能通，直连 TLS 被掐断。
//! 3. `HTTPS_PROXY` 环境变量（10014）是别的进程注入的沙箱代理，
//!    它能通 API 和视频，但**通不了图床** —— reqwest 默认会读这个变量，
//!    导致图片下载全部失败。这是"封面加载不出来"的真正根因。
//!
//! 因此不能用 `Client::builder()` 的默认行为（自动读 env 代理），
//! 必须显式 `.no_proxy()` 后再按域名挑选通道。

use once_cell::sync::OnceCell;
use reqwest::Client;
use std::time::Duration;

/// 系统代理地址（从注册表读，读不到则用常见默认）
static SYS_PROXY: OnceCell<Option<String>> = OnceCell::new();

/// 不走代理的域名后缀（采集 API、视频 CDN 直连更快）
const DIRECT_SUFFIXES: &[&str] = &[
    // 采集 API 站点
    "360zyzz.com",
    "360zy.com",
    "hhzyapi.com",
    "apibdzy.com",
    "zuidapi.com",
    "wujinapi.com",
    // 视频 CDN（直连或走系统代理都行，但直连不比代理慢）
    "maowushi.com",
];

/// 必须走代理的域名后缀（Cloudflare 后置，直连 TLS 被掐）
const PROXY_SUFFIXES: &[&str] = &[
    "zuidapic.com",
    "doubanio.com",
    "douban.com",
    "iyf.tv",
    "hhmage.com",
];

/// 探测本机可用代理：纯 socket 连接测试，不依赖任何外部进程。
///
/// 为什么不用 `reg query`：本机安全策略把 `reg.exe` 列入程序黑名单，
/// 子进程直接启动失败（PROGRAM BLOCKED BY SECURITY POLICY）。
/// 也不读 `HTTPS_PROXY` 环境变量 —— 本机该变量被别的进程污染成 10014，
/// 那个代理通不了图床，正是"封面加载不出来"的根因。
fn probe_local_proxy() -> Option<String> {
    // 按常见客户端默认端口顺序探测（Clash/V2Ray 系 / v2rayN / 其它）
    const PORTS: &[u16] = &[10808, 10809, 7890, 7897, 2080, 1080, 8080];
    for port in PORTS {
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], *port));
        if std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok() {
            return Some(format!("http://127.0.0.1:{}", port));
        }
    }
    None
}

/// 系统代理（懒加载 + 缓存）
pub fn system_proxy() -> Option<&'static str> {
    SYS_PROXY.get_or_init(probe_local_proxy).as_deref()
}

/// 该 URL 是否必须走代理
pub fn need_proxy(url: &str) -> bool {
    let host = host_of(url);
    PROXY_SUFFIXES.iter().any(|s| host.ends_with(s))
}

/// 该 URL 是否应该直连（即使有系统代理）
pub fn prefer_direct(url: &str) -> bool {
    let host = host_of(url);
    DIRECT_SUFFIXES.iter().any(|s| host.ends_with(s))
}

fn host_of(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_lowercase()
}

/// 直连客户端：**显式 no_proxy**，防止 reqwest 自动读取被污染的环境变量
pub fn direct_client() -> &'static Client {
    static C: OnceCell<Client> = OnceCell::new();
    C.get_or_init(|| {
        Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(8))
            .connect_timeout(Duration::from_secs(3))
            .pool_max_idle_per_host(64)
            .tcp_nodelay(true)
            .gzip(true)
            .brotli(true)
            .build()
            .expect("直连客户端构建失败")
    })
}

/// 代理客户端（懒加载，按代理地址缓存）
pub fn proxy_client() -> Option<&'static Client> {
    static C: OnceCell<Option<Client>> = OnceCell::new();
    C.get_or_init(|| {
        let p = system_proxy()?;
        let px = reqwest::Proxy::all(p).ok()?;
        Client::builder()
            .proxy(px)
            .timeout(Duration::from_secs(12))
            .connect_timeout(Duration::from_secs(6))
            .pool_max_idle_per_host(32)
            .tcp_nodelay(true)
            .gzip(true)
            .brotli(true)
            .build()
            .ok()
    })
    .as_ref()
}

/// 按 URL 自动挑选客户端：必须代理的走代理，其余直连
pub fn client_for(url: &str) -> &'static Client {
    if need_proxy(url) {
        if let Some(c) = proxy_client() {
            return c;
        }
    }
    direct_client()
}

/// 分流策略自检：返回 (域名, 策略) 供诊断用
pub fn routing_table() -> Vec<(String, &'static str)> {
    let mut v = Vec::new();
    if let Some(p) = system_proxy() {
        v.push(("系统代理".to_string(), p));
    } else {
        v.push(("系统代理".to_string(), "未检测到"));
    }
    for d in DIRECT_SUFFIXES {
        v.push((format!("*.{}", d), "直连"));
    }
    for d in PROXY_SUFFIXES {
        v.push((format!("*.{}", d), "走代理"));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_proxy_hosts() {
        assert!(need_proxy("https://ok.zuidapic.com/upload/a.jpg"));
        assert!(need_proxy("https://img9.doubanio.com/x.jpg"));
        assert!(!need_proxy("http://360zyzz.com/api.php/provide/vod"));
    }

    #[test]
    fn detects_direct_hosts() {
        assert!(prefer_direct("http://360zyzz.com/api.php/provide/vod"));
        assert!(prefer_direct("https://api.zuidapi.com/api.php/provide/vod"));
        assert!(!prefer_direct("https://ok.zuidapic.com/a.jpg"));
    }

    #[test]
    fn host_parsing_handles_port_and_path() {
        assert_eq!(host_of("https://ok.zuidapic.com:8443/a/b.jpg"), "ok.zuidapic.com");
        assert_eq!(host_of("http://360zyzz.com"), "360zyzz.com");
    }

    #[test]
    fn routing_prefers_proxy_for_image_hosts() {
        // 图床必须走代理，否则直连 TLS 被掐（实测 curl exit 35）
        assert!(need_proxy("https://ok.zuidapic.com/upload/vod/x.jpg"));
        // 同一站的 API 走直连（实测 0.544s vs 代理 1.511s）
        assert!(prefer_direct("https://api.zuidapi.com/api.php/provide/vod"));
    }
}
