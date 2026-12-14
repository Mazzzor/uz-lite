//! 统一网络层：**跟随 Windows 系统代理设置**，与浏览器行为一致。
//!
//! ## 为什么改成跟随系统代理（1.8.5）
//!
//! 1.8.4 及之前按「域名白名单」分流：只有 5 个写死的图床域名走代理，
//! 其余（含用户添加的所有视频源）一律直连。用户开了 v2rayN 后，
//! 浏览器能打开的源在应用里依然 `10054 连接被重置`。
//!
//! 实测（2026-12-14，本机 v2rayN → 127.0.0.1:10808，注册表 ProxyEnable=1）：
//!
//! | 源 | 直连 | 走系统代理 |
//! |---|---|---|
//! | 桃花 thzy1.me | **10054 连接被重置** | **200** |
//! | 精品短剧 jp98.vip | **10054 连接被重置** | **200** |
//! | 百度云 api.apibdzy.com | 200 | `CERTIFICATE_VERIFY_FAILED` |
//! | 闪电 caiji.shandianzy.vip | 200 | `CERTIFICATE_VERIFY_FAILED` |
//! | 360zy / 最大 / 吉吉 / 鸭鸭 / 牛牛 / 快车 | 200 | 200 |
//!
//! 结论：**必须走系统代理，且失败要回退直连** —— 有源只有代理通，
//! 也有源反过来只有直连通（代理链路的证书吊销检查离线，SChannel 直接拒握手）。
//!
//! ## 三条硬约束
//!
//! 1. **不读 `HTTPS_PROXY` / `ALL_PROXY` 环境变量**。本机该变量被其它进程
//!    污染成 `10014`，那个代理通不了图床，正是旧的「封面加载不出来」根因。
//!    所以每个 Client 都显式 `.no_proxy()` 或显式 `.proxy(...)`，绝不留默认行为。
//! 2. **不调 `reg.exe`**。本机安全策略把 `reg.exe` 列入程序黑名单
//!    （`PROGRAM BLOCKED BY SECURITY POLICY`），改用 `RegGetValueW` 直接读。
//! 3. **不缓存到进程级永不刷新**。用户随时会开关 v2rayN，代理地址与绕过清单
//!    每次调用现读注册表（微秒级），只有 Client 对象按地址缓存复用连接池。

use reqwest::Client;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// 当前用户 Internet 设置键（`ProxyEnable` / `ProxyServer` / `ProxyOverride`）
const REG_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

// ===================== 直连客户端 =====================

/// 直连客户端：**显式 no_proxy**，防止 reqwest 自动读取被污染的环境变量
pub fn direct_client() -> &'static Client {
    static C: OnceLock<Client> = OnceLock::new();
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

// ===================== 系统代理读取 =====================

/// 读 Windows 系统代理地址（已归一化成 `http://host:port`）。
///
/// 返回 `None` 表示：未启用代理 / 未设置服务器 / 只有 socks 条目（reqwest 不支持）。
pub fn system_proxy() -> Option<String> {
    #[cfg(windows)]
    {
        windows_proxy()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// 读 `ProxyOverride`（不走代理的主机清单，`;` 分隔，支持 `*` 通配与 `<local>`）
pub fn proxy_override_list() -> Vec<String> {
    #[cfg(windows)]
    {
        match reg_sz(REG_KEY, "ProxyOverride") {
            Some(s) => s
                .split(';')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect(),
            None => Vec::new(),
        }
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
fn windows_proxy() -> Option<String> {
    // ProxyEnable 缺失或 0 → 用户没开系统代理，全部直连
    if reg_dword(REG_KEY, "ProxyEnable")? == 0 {
        return None;
    }
    normalize_proxy_server(&reg_sz(REG_KEY, "ProxyServer")?)
}

/// 把注册表里的 `ProxyServer` 归一化成 reqwest 能吃的形式。
///
/// 两种格式都要处理：
/// - `127.0.0.1:10808`
/// - `http=127.0.0.1:10808;https=127.0.0.1:10808;socks=127.0.0.1:10808`
fn normalize_proxy_server(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let entry = if raw.contains('=') {
        // 按协议分派：HTTPS 优先，其次 HTTP；socks 条目直接跳过（reqwest 的
        // Proxy::all 只支持 http/https，塞进去会连不上）
        let mut chosen: Option<&str> = None;
        for part in raw.split(';') {
            let part = part.trim();
            let Some((k, v)) = part.split_once('=') else {
                continue;
            };
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim();
            if v.is_empty() {
                continue;
            }
            if k == "https" {
                chosen = Some(v);
                break;
            }
            if k == "http" && chosen.is_none() {
                chosen = Some(v);
            }
        }
        chosen?
    } else {
        raw
    };
    let with_scheme = if entry.contains("://") {
        entry.to_string()
    } else {
        format!("http://{entry}")
    };
    let lower = with_scheme.to_ascii_lowercase();
    if lower.starts_with("socks") || !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    Some(with_scheme)
}

// ===================== 注册表底层（RegGetValueW） =====================

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn reg_dword(subkey: &str, name: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_DWORD, RegGetValueW};
    let sub = wide(subkey);
    let nm = wide(name);
    let mut val: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: 两个 PCWSTR 都是本函数持有的、以 NUL 结尾的宽字符串；
    // pvdata 指向栈上 u32，pcbdata 声明的长度与之一致。
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            nm.as_ptr(),
            RRF_RT_DWORD,
            std::ptr::null_mut(),
            &mut val as *mut u32 as *mut core::ffi::c_void,
            &mut size,
        )
    };
    if rc == 0 { Some(val) } else { None }
}

#[cfg(windows)]
fn reg_sz(subkey: &str, name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let sub = wide(subkey);
    let nm = wide(name);
    let mut buf: Vec<u16> = vec![0; 4096];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: 同 reg_dword；缓冲区 4096 个 u16 足够容纳本机所有
    // ProxyServer/ProxyOverride 实测量级（实测几十字节）。
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            nm.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    let len = ((size as usize) / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..len]);
    let s = s.trim_end_matches('\0').trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

// ===================== 代理客户端 =====================

/// 按代理地址缓存一个 Client（复用连接池）；地址变了立刻重建。
static PROXY_CACHE: Mutex<Option<(String, Client)>> = Mutex::new(None);

/// 代理客户端。系统代理未启用时返回 `None`。
pub fn proxy_client() -> Option<Client> {
    let addr = system_proxy()?;
    {
        let guard = PROXY_CACHE.lock().ok()?;
        if let Some((cached, client)) = guard.as_ref() {
            if *cached == addr {
                return Some(client.clone());
            }
        }
    }
    let px = reqwest::Proxy::all(&addr).ok()?;
    let client = Client::builder()
        .proxy(px)
        .timeout(Duration::from_secs(12))
        .connect_timeout(Duration::from_secs(6))
        .pool_max_idle_per_host(32)
        .tcp_nodelay(true)
        .gzip(true)
        .brotli(true)
        .build()
        .ok()?;
    if let Ok(mut guard) = PROXY_CACHE.lock() {
        *guard = Some((addr, client.clone()));
    }
    Some(client)
}

// ===================== 分流判定 =====================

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

fn is_loopback(host: &str) -> bool {
    host == "localhost"
        || host.ends_with(".localhost")
        || host == "::1"
        || host == "[::1]"
        || host == "0.0.0.0"
        || host.starts_with("127.")
}

/// Windows `ProxyOverride` 的通配规则：`*` 可出现在首尾，`<local>` 表示不含点的主机名。
fn wildcard_match(pattern: &str, host: &str) -> bool {
    let p = pattern.to_ascii_lowercase();
    let h = host.to_ascii_lowercase();
    if p.is_empty() {
        return false;
    }
    if let Some(rest) = p.strip_prefix('*') {
        h.ends_with(rest)
    } else if let Some(rest) = p.strip_suffix('*') {
        h.starts_with(rest)
    } else {
        h == p
    }
}

/// 该主机是否命中「不走代理」清单。
pub fn bypass_proxy(host: &str, overrides: &[String]) -> bool {
    if host.is_empty() || is_loopback(host) {
        return true;
    }
    for ov in overrides {
        let o = ov.trim();
        if o.is_empty() {
            continue;
        }
        if o.eq_ignore_ascii_case("<local>") {
            // 不含点的主机名 = 本地区域网
            if !host.contains('.') {
                return true;
            }
            continue;
        }
        if wildcard_match(o, host) {
            return true;
        }
    }
    false
}

/// 该 URL 的首选通道是否为系统代理。
pub fn need_proxy(url: &str) -> bool {
    if system_proxy().is_none() {
        return false;
    }
    !bypass_proxy(&host_of(url), &proxy_override_list())
}

// ===================== 对外接口 =====================

/// 一条可选通道：客户端 + 它是不是走系统代理
pub struct Channel {
    pub client: Client,
    pub proxied: bool,
}

/// 每个主机的「上次成功通道」记忆：true = 代理，false = 直连。
///
/// 为什么需要：百度云/闪电这类源在系统代理开启时，走代理要 2-3 秒才报
/// 证书错误再回退直连（实测 3241ms / 2443ms）。记住上次成功的通道，
/// 下次直接先走它，省掉每次失败等待。记忆只影响顺序，不影响兜底：
/// 记错了也只是慢一点，另一条通道照样会试。
fn channel_memo() -> &'static Mutex<std::collections::HashMap<String, bool>> {
    static M: OnceLock<Mutex<std::collections::HashMap<String, bool>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

/// 调用方在请求成功后回报实际走通的通道，供后续请求排序
pub fn note_channel(url: &str, via_proxy: bool) {
    if let Ok(mut m) = channel_memo().lock() {
        if m.len() > 256 {
            m.clear();
        }
        m.insert(host_of(url), via_proxy);
    }
}

fn prefer_proxy_first(host: &str) -> bool {
    match channel_memo().lock() {
        Ok(m) => m.get(host).copied().unwrap_or(true),
        Err(_) => true,
    }
}

/// 按优先级返回候选通道，供调用方做「首选失败 → 换一条通道重试」。
///
/// - 系统代理启用且未命中绕过清单：`[代理, 直连]`，若该主机上次是直连
///   成功的则反转为 `[直连, 代理]`
/// - 否则：`[直连]`
///
/// 为什么一定要带另一条通道兜底：百度云/闪电这类源直连 200、走代理
/// 反而 `CERTIFICATE_VERIFY_FAILED`（代理链路证书吊销检查离线）；
/// 桃花/精品短剧则相反，只有代理能通。
pub fn channels_for(url: &str) -> Vec<Channel> {
    let host = host_of(url);
    let proxy = if need_proxy(url) { proxy_client() } else { None };
    match proxy {
        Some(p) => {
            let d = Channel {
                client: direct_client().clone(),
                proxied: false,
            };
            let p = Channel {
                client: p,
                proxied: true,
            };
            if prefer_proxy_first(&host) {
                vec![p, d]
            } else {
                vec![d, p]
            }
        }
        None => vec![Channel {
            client: direct_client().clone(),
            proxied: false,
        }],
    }
}

/// 首选客户端：跟随系统代理；没有代理时直连。
pub fn client_for(url: &str) -> Client {
    channels_for(url)
        .into_iter()
        .next()
        .map(|c| c.client)
        .unwrap_or_else(|| direct_client().clone())
}

/// 只要客户端、不要通道标签的简写
pub fn clients_for(url: &str) -> Vec<Client> {
    channels_for(url).into_iter().map(|c| c.client).collect()
}

/// 分流策略自检：返回 (项, 值) 供设置页诊断展示
pub fn routing_table() -> Vec<(String, String)> {
    let mut v = Vec::new();
    match system_proxy() {
        Some(p) => {
            v.push(("系统代理".to_string(), format!("已启用 {p}")));
            let bypass = proxy_override_list();
            v.push((
                "绕过清单".to_string(),
                if bypass.is_empty() {
                    "无".to_string()
                } else {
                    format!("{} 项（{}）", bypass.len(), bypass.join(";"))
                },
            ));
        }
        None => {
            v.push(("系统代理".to_string(), "未启用，全部直连".to_string()));
        }
    }
    v.push((
        "策略".to_string(),
        "跟随系统代理，失败回退直连；本机回环地址始终直连".to_string(),
    ));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_parsing_handles_port_and_path() {
        assert_eq!(
            host_of("https://ok.zuidapic.com:8443/a/b.jpg"),
            "ok.zuidapic.com"
        );
        assert_eq!(host_of("http://360zyzz.com"), "360zyzz.com");
        assert_eq!(host_of("thzy1.me/api.php"), "thzy1.me");
    }

    #[test]
    fn normalizes_plain_proxy_server() {
        assert_eq!(
            normalize_proxy_server("127.0.0.1:10808").as_deref(),
            Some("http://127.0.0.1:10808")
        );
        assert_eq!(
            normalize_proxy_server("  127.0.0.1:10808 ").as_deref(),
            Some("http://127.0.0.1:10808")
        );
        assert_eq!(
            normalize_proxy_server("http://127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(normalize_proxy_server(""), None);
    }

    #[test]
    fn normalizes_per_scheme_proxy_server() {
        // https 优先
        assert_eq!(
            normalize_proxy_server("http=1.1.1.1:8080;https=2.2.2.2:8443").as_deref(),
            Some("http://2.2.2.2:8443")
        );
        // 只有 http
        assert_eq!(
            normalize_proxy_server("http=127.0.0.1:7890").as_deref(),
            Some("http://127.0.0.1:7890")
        );
    }

    #[test]
    fn ignores_socks_only_and_empty() {
        assert_eq!(normalize_proxy_server("socks=127.0.0.1:10808"), None);
        assert_eq!(
            normalize_proxy_server("socks=127.0.0.1:10808;http=127.0.0.1:10809").as_deref(),
            Some("http://127.0.0.1:10809")
        );
    }

    #[test]
    fn bypass_checks_loopback_and_overrides() {
        let ov = vec![
            "<local>".to_string(),
            "localhost".to_string(),
            "*.internal".to_string(),
            "192.168.*".to_string(),
        ];
        assert!(bypass_proxy("127.0.0.1", &ov));
        assert!(bypass_proxy("localhost", &ov));
        // <local> 只匹配不含点的主机名，不能放行所有域名
        assert!(bypass_proxy("nas", &ov));
        assert!(!bypass_proxy("thzy1.me", &ov));
        assert!(bypass_proxy("db.internal", &ov));
        assert!(bypass_proxy("192.168.1.5", &ov));
        assert!(!bypass_proxy("thzy1.me", &[]));
    }

    #[test]
    fn wildcard_rules() {
        assert!(wildcard_match("*.douban.com", "img9.douban.com"));
        assert!(wildcard_match("192.168.*", "192.168.1.1"));
        assert!(!wildcard_match("*.douban.com", "doubanio.com"));
        assert!(wildcard_match("thzy1.me", "thzy1.me"));
    }
}
