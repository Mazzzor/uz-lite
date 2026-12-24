//! 在线更新：查询 GitHub Releases、下载安装包并自替换重启。
//!
//! 只用公开接口 `api.github.com/repos/Mazzzor/uz-lite/releases/latest`，
//! 请求走 `net::channels_for` 的同一条代理/直连链路（与视频源一致），
//! 不读环境变量、不引入新的网络客户端。
//!
//! 流程：
//! 1. `check()` 读最新 Release 的 tag，与 `env!("CARGO_PKG_VERSION")` 比较；
//! 2. `download()` 流式下载 exe 到 `%LOCALAPPDATA%\UZLite\update\`，
//!    校验大小、MD5（说明里有写就查）与 PE 头 `MZ`；
//! 3. 由 `main.rs` 生成一个重试复制脚本完成自替换并重启（运行中的 exe
//!    不能直接覆盖，所以脚本在进程退出后 `copy /Y` 再 `start`）。

use crate::net;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const LATEST_API: &str = "https://api.github.com/repos/Mazzzor/uz-lite/releases/latest";
const UA: &str = "UZLite-Updater";

#[derive(Serialize, Clone, Debug)]
pub struct UpdateInfo {
    pub current: String,
    pub latest: String,
    pub has_update: bool,
    pub notes: String,
    pub html_url: String,
    pub published_at: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    /// Release 说明里写的 MD5（32 位十六进制）；没写就是 None
    pub asset_md5: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct DlState {
    /// idle / downloading / verifying / ready / error
    pub phase: String,
    pub downloaded: u64,
    pub total: u64,
    pub message: String,
}

impl Default for DlState {
    fn default() -> Self {
        DlState {
            phase: "idle".into(),
            downloaded: 0,
            total: 0,
            message: String::new(),
        }
    }
}

fn state() -> &'static Mutex<DlState> {
    static S: OnceLock<Mutex<DlState>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(DlState::default()))
}

pub fn progress() -> DlState {
    state().lock().map(|g| g.clone()).unwrap_or_default()
}

fn set_state(f: impl FnOnce(&mut DlState)) {
    if let Ok(mut g) = state().lock() {
        f(&mut g);
    }
}

/// 更新文件落盘目录：与 state.json 同根（`%LOCALAPPDATA%\UZLite`）。
pub fn update_dir() -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("UZLite")
        .join("update")
}

/// 当前版 vs 最新版。解析失败时退回字符串不等判断，绝不因为标签写歪就误报。
pub fn parse_ver(s: &str) -> Option<(u64, u64, u64)> {
    let mut it = s.trim().trim_start_matches(['v', 'V']).split('.');
    let a = it.next()?.parse().ok()?;
    let b = it.next()?.parse().ok()?;
    let tail = it.next().unwrap_or("0");
    let c = tail
        .split(['-', '+'])
        .next()
        .unwrap_or("0")
        .parse()
        .ok()?;
    Some((a, b, c))
}

/// 文本里所有 32 位十六进制串（小写），按出现顺序。
/// 必须整段恰好 32 位，40 位 commit sha 或更长的十六进制串不会被误判。
pub fn find_md5s(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let hex = |x: u8| x.is_ascii_hexdigit();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if !hex(b[i]) {
            i += 1;
            continue;
        }
        let run = b[i..].iter().take_while(|x| hex(**x)).count();
        if run == 32 {
            out.push(text[i..i + 32].to_ascii_lowercase());
        }
        i += run;
    }
    out
}

/// 从说明文本里挑出第一个 32 位十六进制串当作 MD5。
pub fn find_md5(text: &str) -> Option<String> {
    find_md5s(text).into_iter().next()
}

/// 说明里可能同时出现多个 32 位串（例如「验证」段落引用了旧版本的 MD5）。
/// 取值优先级：与附件名同一行的 → 带 `.exe` 的行 → 整篇最后一个。
pub fn pick_asset_md5(notes: &str, asset_name: &str) -> Option<String> {
    let target = asset_name.trim().to_ascii_lowercase();
    let (mut same, mut on_exe) = (None, None);
    for line in notes.lines() {
        let lower = line.to_ascii_lowercase();
        let last = match find_md5s(&lower).pop() {
            Some(v) => v,
            None => continue,
        };
        if !target.is_empty() && lower.contains(&target) {
            same = Some(last);
        } else if lower.contains(".exe") && on_exe.is_none() {
            on_exe = Some(last);
        }
    }
    same.or(on_exe).or_else(|| find_md5s(notes).pop())
}

/// 解析 GitHub Releases API 的返回体。抽成纯函数便于离线单测。
pub fn parse_release(body: &str, current: &str) -> Result<UpdateInfo, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("更新信息解析失败：{e}"))?;
    let tag = v
        .get("tag_name")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .trim();
    if tag.is_empty() {
        return Err("更新信息缺少版本号".into());
    }
    let mut latest = tag.trim_start_matches(['v', 'V']).to_string();
    if latest.is_empty() {
        latest = tag.to_string();
    }
    let notes = v
        .get("body")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let html_url = v
        .get("html_url")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let published_at = v
        .get("published_at")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let assets: Vec<&serde_json::Value> = v
        .get("assets")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    // 优先与版本号同名（避免拿到别的版本附件），其次任一 .exe
    let name_of = |a: &&serde_json::Value| {
        a.get("name")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string()
    };
    let pick = assets
        .iter()
        .find(|a| {
            let n = name_of(a).to_ascii_lowercase();
            n.ends_with(".exe") && n.contains(&latest.to_ascii_lowercase())
        })
        .or_else(|| {
            assets
                .iter()
                .find(|a| name_of(a).to_ascii_lowercase().ends_with(".exe"))
        });
    let (asset_name, asset_url, asset_size) = match pick {
        Some(a) => (
            name_of(a),
            a.get("browser_download_url")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            a.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
        ),
        None => (String::new(), String::new(), 0),
    };
    let has_update = match (parse_ver(&latest), parse_ver(current)) {
        (Some(a), Some(b)) => a > b,
        _ => latest != current,
    };
    let asset_md5 = pick_asset_md5(&notes, &asset_name);
    Ok(UpdateInfo {
        current: current.to_string(),
        latest,
        has_update,
        notes,
        html_url,
        published_at,
        asset_name,
        asset_url,
        asset_size,
        asset_md5,
    })
}

/// 查询 GitHub 上最新 Release。失败信息给前端直接显示，不抛裸英文错误。
pub async fn check() -> Result<UpdateInfo, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let mut last = String::new();
    for ch in net::channels_for(LATEST_API) {
        let res = ch
            .client
            .get(LATEST_API)
            .header("User-Agent", UA)
            .header("Accept", "application/vnd.github+json")
            .timeout(Duration::from_secs(8))
            .send()
            .await;
        match res {
            Ok(r) if r.status().is_success() => {
                net::note_channel(LATEST_API, ch.proxied);
                let body = r
                    .text()
                    .await
                    .map_err(|e| format!("读取更新信息失败：{}", e.without_url()))?;
                return parse_release(&body, &current);
            }
            Ok(r) if r.status().as_u16() == 429 ||
                (r.status().as_u16() == 403 && r.headers().get("x-ratelimit-remaining").is_some_and(|v| v == "0")) =>
            {
                return Err("GitHub 请求次数已达上限，请稍后再试".into());
            }
            Ok(r) => last = format!("HTTP {}", r.status().as_u16()),
            Err(e) if e.is_timeout() => last = "请求超时，请检查网络后重试".into(),
            Err(e) if e.is_connect() => last = "连接失败，请检查网络或代理设置".into(),
            Err(e) => last = e.without_url().to_string(),
        }
    }
    Err(format!("无法连接更新服务：{last}"))
}

/// 只允许纯 ASCII 文件名，且必须以 .exe 结尾（防止接口返回的名字带路径穿越）。
pub fn safe_name(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with(".exe") {
        return None;
    }
    let ok = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !ok || name.contains("..") {
        return None;
    }
    Some(name.to_string())
}

/// 流式下载更新包到本地，校验通过返回文件路径。
pub async fn download(
    url: &str,
    name: &str,
    size: u64,
    md5_expected: Option<&str>,
) -> Result<String, String> {
    if !url.starts_with("https://") {
        return Err("下载地址无效".into());
    }
    let file = safe_name(name).ok_or("更新文件名无效")?;
    let dir = update_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建更新目录失败：{e}"))?;
    let path = dir.join(&file);
    let _ = std::fs::remove_file(&path);
    set_state(|p| {
        p.phase = "downloading".into();
        p.downloaded = 0;
        p.total = size;
        p.message = file.clone();
    });

    let mut last = String::new();
    for ch in net::channels_for(url) {
        let res = ch
            .client
            .get(url)
            .header("User-Agent", UA)
            .timeout(Duration::from_secs(60))
            .send()
            .await;
        let mut resp = match res {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                last = format!("HTTP {}", r.status().as_u16());
                continue;
            }
            Err(e) => {
                last = e.without_url().to_string();
                continue;
            }
        };
        let total = resp.content_length().unwrap_or(size);
        set_state(|p| p.total = total);
        let mut f = match tokio::fs::File::create(&path).await {
            Ok(f) => f,
            Err(e) => return Err(format!("写入更新文件失败：{e}")),
        };
        use tokio::io::AsyncWriteExt;
        let mut got: u64 = 0;
        let mut io_err: Option<String> = None;
        loop {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    if let Err(e) = f.write_all(&chunk).await {
                        io_err = Some(format!("写入更新文件失败：{e}"));
                        break;
                    }
                    got += chunk.len() as u64;
                    set_state(|p| p.downloaded = got);
                }
                Ok(None) => break,
                Err(e) => {
                    io_err = Some(format!("下载中断：{}", e.without_url()));
                    break;
                }
            }
        }
        if let Err(e) = f.flush().await {
            io_err.get_or_insert(format!("写入更新文件失败：{e}"));
        }
        drop(f);
        if let Some(e) = io_err {
            last = e;
            let _ = tokio::fs::remove_file(&path).await;
            continue;
        }
        // ---- 校验 ----
        set_state(|p| p.phase = "verifying".into());
        if got == 0 {
            last = "下载内容为空".into();
            let _ = tokio::fs::remove_file(&path).await;
            continue;
        }
        if size > 0 && got != size {
            last = format!("文件大小不符（得到 {got}，应为 {size}）");
            let _ = tokio::fs::remove_file(&path).await;
            continue;
        }
        let bytes = match tokio::fs::read(&path).await {
            Ok(b) => b,
            Err(e) => return Err(format!("读取更新文件失败：{e}")),
        };
        if !(bytes.len() >= 2 && bytes[0] == b'M' && bytes[1] == b'Z') {
            last = "下载的文件不是有效的 Windows 程序".into();
            let _ = tokio::fs::remove_file(&path).await;
            continue;
        }
        if let Some(exp) = md5_expected {
            let exp = exp.trim().to_ascii_lowercase();
            if exp.len() == 32 {
                let got_md5 = to_hex(&md5(&bytes));
                if got_md5 != exp {
                    last = format!("MD5 校验失败（得到 {got_md5}，应为 {exp}）");
                    let _ = tokio::fs::remove_file(&path).await;
                    continue;
                }
            }
        }
        let shown = path.display().to_string();
        set_state(|p| {
            p.phase = "ready".into();
            p.downloaded = got;
            p.total = got;
            p.message = shown.clone();
        });
        return Ok(shown);
    }
    set_state(|p| {
        p.phase = "error".into();
        p.message = last.clone();
    });
    Err(format!("下载失败：{last}"))
}

/// 自替换批处理：等当前进程退出后把新 exe 复制到当前路径并启动。
/// 运行中的 exe 不能被覆盖，所以由脚本重试 copy（每次间隔 1 秒，最多 15 次）；
/// 当前目录不可写时兜底为直接启动 update 目录里的新版本。
pub fn apply_script(new_exe: &std::path::Path, cur_exe: &std::path::Path) -> String {
    let esc = |p: &std::path::Path| p.display().to_string().replace('%', "%%");
    format!(
        "@echo off\r\nset /a n=0\r\n:retry\r\ncopy /Y \"{new}\" \"{cur}\" >nul 2>nul\r\nif not errorlevel 1 goto done\r\nset /a n+=1\r\nif %n% GEQ 15 goto fallback\r\nping -n 2 127.0.0.1 >nul\r\ngoto retry\r\n:done\r\nstart \"\" \"{cur}\"\r\ngoto cleanup\r\n:fallback\r\nstart \"\" \"{new}\"\r\n:cleanup\r\ndel /F /Q \"%~f0\" >nul 2>nul\r\n",
        new = esc(new_exe),
        cur = esc(cur_exe)
    )
}

// ---------------- MD5（避免为一次校验引入新依赖） ----------------

pub fn md5(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
        14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
        21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0): (u32, u32, u32, u32) =
        (0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476);
    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, w) in m.iter_mut().enumerate() {
            *w = u32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = d;
            d = c;
            c = b;
            let sum = a
                .wrapping_add(f)
                .wrapping_add(K[i])
                .wrapping_add(m[g])
                .rotate_left(S[i]);
            b = b.wrapping_add(sum);
            a = tmp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

fn to_hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push_str(&format!("{x:02x}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_known_vectors() {
        assert_eq!(to_hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(to_hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            to_hex(&md5(b"message digest")),
            "f96b697d7cb7938d525a2f31aaf161d0"
        );
        // 跨 64 字节块边界
        let long = vec![b'a'; 1000];
        assert_eq!(to_hex(&md5(&long)), "cabe45dcc9ae5b66ba86600cca6b8ba8");
    }

    #[test]
    fn version_compare_ignores_v_prefix_and_suffix() {
        assert_eq!(parse_ver("v1.8.15"), Some((1, 8, 15)));
        assert_eq!(parse_ver("1.8.14-rc1"), Some((1, 8, 14)));
        assert_eq!(parse_ver("2.0"), Some((2, 0, 0)));
        assert_eq!(parse_ver("abc"), None);
        assert!(parse_ver("1.8.15") > parse_ver("1.8.14"));
        assert!(parse_ver("1.10.0") > parse_ver("1.9.9"));
    }

    #[test]
    fn md5_taken_from_release_notes() {
        let note = "## 文件\n\n`UZLite-1.8.15.exe`（3,635,200 字节，MD5 `D8586A4A2C0F12EF855F1DC86C27277A`）";
        assert_eq!(
            find_md5(note).as_deref(),
            Some("d8586a4a2c0f12ef855f1dc86c27277a")
        );
        // 40 位 commit sha 不能被误当成 MD5
        assert_eq!(find_md5("commit 4dd2f13a0e3a34981e42ec06c1548e441a83a61f"), None);
        assert_eq!(find_md5("没有校验值"), None);
    }

    #[test]
    fn md5_picks_the_one_on_the_asset_line() {
        // 1.8.15 实际发布说明的形态：「验证」段落引用了上一版的 MD5，
        // 「文件」段落才是本次附件的值。拿错会让下载校验必然失败。
        let notes = "\
## 验证\n\n\
- 实测下载 v1.8.14 附件（3,661,312 字节），MD5 `7c1a1e90355c0a044da7ee4ad3b856fb` 校验通过。\n\n\
## 文件\n\n\
`UZLite-1.8.15.exe`（3,764,224 字节，MD5 `12a5c3f90071ae6ef6b3fe2196f25bfa`）\n";
        assert_eq!(find_md5s(notes).len(), 2);
        assert_eq!(
            pick_asset_md5(notes, "UZLite-1.8.15.exe").as_deref(),
            Some("12a5c3f90071ae6ef6b3fe2196f25bfa")
        );
        // 没有附件名也没 .exe 行时退回整篇最后一个
        assert_eq!(
            pick_asset_md5("旧 `aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa`\n新 `bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb`", "")
                .as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        // parse_release 端到端走同一套挑选逻辑
        let body = format!(
            r#"{{"tag_name":"v1.8.15","body":{},"assets":[{{"name":"UZLite-1.8.15.exe","size":1,"browser_download_url":"https://x/UZLite-1.8.15.exe"}}]}}"#,
            serde_json::to_string(notes).unwrap()
        );
        let info = parse_release(&body, "1.8.14").unwrap();
        assert_eq!(
            info.asset_md5.as_deref(),
            Some("12a5c3f90071ae6ef6b3fe2196f25bfa")
        );
    }

    #[test]
    fn release_json_picks_matching_exe_and_flags_update() {
        let body = r#"{
            "tag_name":"v1.8.15",
            "html_url":"https://github.com/Mazzzor/uz-lite/releases/tag/v1.8.15",
            "published_at":"2026-12-15T03:00:00Z",
            "body":"说明\nMD5 `0123456789abcdef0123456789abcdef`",
            "assets":[
                {"name":"notes.txt","size":10,"browser_download_url":"https://x/notes.txt"},
                {"name":"UZLite-1.8.15.exe","size":3635200,"browser_download_url":"https://x/UZLite-1.8.15.exe"}
            ]
        }"#;
        let info = parse_release(body, "1.8.14").unwrap();
        assert_eq!(info.latest, "1.8.15");
        assert!(info.has_update);
        assert_eq!(info.asset_name, "UZLite-1.8.15.exe");
        assert_eq!(info.asset_url, "https://x/UZLite-1.8.15.exe");
        assert_eq!(info.asset_size, 3635200);
        assert_eq!(
            info.asset_md5.as_deref(),
            Some("0123456789abcdef0123456789abcdef")
        );

        let same = parse_release(body, "1.8.15").unwrap();
        assert!(!same.has_update);
    }

    #[test]
    fn broken_release_json_is_an_error_not_a_false_update() {
        assert!(parse_release("not json", "1.8.14").is_err());
        assert!(parse_release(r#"{"assets":[]}"#, "1.8.14").is_err());
    }

    #[test]
    fn apply_script_copies_after_exit_and_falls_back_to_new_file() {
        let s = apply_script(
            std::path::Path::new(r"C:\tmp\UZLite-1.8.15.exe"),
            std::path::Path::new(r"C:\Apps\UZLite.exe"),
        );
        assert!(s.contains(r#"copy /Y "C:\tmp\UZLite-1.8.15.exe" "C:\Apps\UZLite.exe""#), "{s}");
        assert!(s.contains("if %n% GEQ 15 goto fallback"), "必须有重试上限，不能死等");
        assert!(s.contains(":done\r\nstart \"\" \"C:\\Apps\\UZLite.exe\""), "{s}");
        assert!(s.contains(":fallback\r\nstart \"\" \"C:\\tmp\\UZLite-1.8.15.exe\""), "{s}");
        assert!(s.contains(r#"del /F /Q "%~f0""#));
        // 路径里的 % 在批处理里必须转义成 %%
        let pct = apply_script(
            std::path::Path::new(r"C:\100%\new.exe"),
            std::path::Path::new(r"C:\100%\old.exe"),
        );
        assert!(pct.contains(r"100%%\new.exe"), "{pct}");
    }

    #[test]
    fn asset_name_must_be_a_plain_exe() {
        assert_eq!(safe_name("UZLite-1.8.15.exe").as_deref(), Some("UZLite-1.8.15.exe"));
        assert_eq!(safe_name("../evil.exe"), None);
        assert_eq!(safe_name("readme.txt"), None);
        assert_eq!(safe_name("a b.exe"), None);
    }
}
