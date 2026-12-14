//! m3u8 解析接口调用（去广告代理）。
//!
//! ## 接口语义（实测确认，勿凭猜测改）
//!
//! 测试对象：`http://192.168.68.100:1231/m3u8api/index.php`
//!
//! | 输入 | 返回 |
//! |---|---|
//! | 有效 m3u8 直链 | `{"code":200,"msg":"成功解析","url":"http://.../xxx.m3u8"}` |
//! | 非 m3u8 地址 | `{"code":400,"msg":"请输入量子、非凡、暴风、链接地址"}` |
//! | 失效 m3u8 | `{"code":403,"msg":"未知错误！"}` |
//!
//! 关键结论：
//! 1. **只吃 m3u8**，传 mp4 或网页地址一律 400。
//! 2. 成功时取 `url` 字段，那是一个「重写过分片地址的清单」。
//! 3. `msg` 在缓存命中时会变成 "缓存"，所以不能靠 msg 判断，只能看 code。
//!
//! ## 设计原则
//!
//! - 解析失败**不阻断播放**：退回原始直链，用户至少能看（只是带广告）。
//! - 多个解析接口按 weight 顺序尝试，第一个 code=200 的胜出。
//! - 不跨播放会话缓存临时地址；主播放器与预览共享本次读取的清单。

use crate::model::ParseApi;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use url::Url;

const RESOLVE_BUDGET: Duration = Duration::from_secs(10);
const MAX_MANIFEST: usize = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct ParseResp {
    code: serde_json::Value,
    #[serde(default)]
    msg: String,
    #[serde(default)]
    url: String,
    #[serde(default, rename = "type")]
    kind: String,
}

#[derive(Serialize, Debug)]
pub struct Parsed {
    // 必须保留重定向后的地址，供 hls.js 解析相对分片路径。
    pub url: String,
    pub manifest: Option<String>,
}

fn http_url(raw: &str) -> Result<Url, String> {
    Url::parse(raw.trim())
        .ok()
        .filter(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.has_host()
                && u.username().is_empty()
                && u.password().is_none()
        })
        .ok_or_else(|| "播放地址无效".into())
}

pub fn is_candidate(raw: &str) -> bool {
    http_url(raw).is_ok_and(|u| u.path().to_ascii_lowercase().ends_with(".m3u8"))
}

fn decode_response(text: &str) -> Result<(Url, bool), String> {
    let r: ParseResp = serde_json::from_str(text.trim_start_matches('\u{feff}').trim())
        .map_err(|_| "解析接口没有返回有效 JSON".to_owned())?;
    if r.code != 200 && r.code != "200" {
        return Err(format!("code={} {}", r.code, r.msg));
    }
    let url = http_url(&r.url)?;
    let path = url.path().to_ascii_lowercase();
    let direct = [".mp4", ".webm", ".m4v"]
        .iter()
        .any(|ext| path.ends_with(ext))
        || (!path.ends_with(".m3u8") && r.kind.eq_ignore_ascii_case("mp4"));
    Ok((url, direct))
}

async fn get(target: &str) -> Result<reqwest::Response, String> {
    // 跟随系统代理，首选通道失败回退另一条（见 src/net.rs）
    let mut last_err: Option<String> = None;
    for ch in crate::net::channels_for(target) {
        match ch
            .client
            .get(target)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) => {
                crate::net::note_channel(target, ch.proxied);
                return r.error_for_status().map_err(|e| {
                    format!(
                        "HTTP {}",
                        e.status().map(|s| s.as_u16()).unwrap_or_default()
                    )
                });
            }
            Err(e) => {
                last_err = Some(
                    if e.is_timeout() {
                        "请求超时"
                    } else {
                        "请求失败"
                    }
                    .to_owned(),
                );
            }
        }
    }
    Err(last_err.unwrap_or_else(|| "请求失败".to_owned()))
}

async fn read_limited(mut response: reqwest::Response, limit: usize) -> Result<String, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "读取响应失败")? {
        if chunk.len() > limit - bytes.len() {
            return Err("接口响应过大".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|_| "响应编码不是 UTF-8".into())
}

fn checked_manifest(text: &str) -> Result<&str, String> {
    let data = text.trim_start_matches('\u{feff}').trim_start();
    if data.lines().next().map(str::trim) != Some("#EXTM3U")
        || !data
            .lines()
            .any(|l| l.starts_with("#EXTINF:") || l.starts_with("#EXT-X-STREAM-INF:"))
    {
        return Err("解析地址未返回有效的 HLS 清单".into());
    }
    Ok(data)
}

// 部分解析服务的清单没有跨域响应头。只由桌面端读取解析结果的首份清单，
// 不将任意网页或二进制响应交给前端，后续媒体仍交给 hls.js 正常加载。
async fn try_one(p: &ParseApi, original: &str) -> Result<Parsed, String> {
    let text = read_limited(get(&p.build(original)).await?, 128 * 1024).await?;
    let (url, direct) = decode_response(&text)?;
    if direct {
        return Ok(Parsed {
            url: url.into(),
            manifest: None,
        });
    }
    let response = get(url.as_str()).await?;
    let url = response.url().to_string();
    let text = read_limited(response, MAX_MANIFEST).await?;
    Ok(Parsed {
        url,
        manifest: Some(checked_manifest(&text)?.to_owned()),
    })
}

/// 多个解析接口共用总时限，避免不可用的接口逐个拖住起播。
pub async fn resolve(parses: &[ParseApi], url: &str) -> Option<Parsed> {
    if !is_candidate(url) {
        return None;
    }
    let mut list: Vec<_> = parses.iter().filter(|p| p.enabled).collect();
    list.sort_by_key(|p| p.weight);
    tokio::time::timeout(RESOLVE_BUDGET, async {
        for p in list {
            if let Ok(parsed) = try_one(p, url).await {
                return Some(parsed);
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

pub async fn probe(p: &ParseApi, url: &str) -> String {
    let t = Instant::now();
    let result = tokio::time::timeout(RESOLVE_BUDGET, try_one(p, url)).await;
    let ms = t.elapsed().as_millis();
    match result {
        Ok(Ok(parsed)) if parsed.manifest.is_some() => {
            format!("已读取 HLS 清单 · {ms}ms · 尚未验证分片播放")
        }
        Ok(Ok(_)) => format!("已返回视频直链 · {ms}ms · 尚未验证播放"),
        Ok(Err(e)) => format!("失败 · {ms}ms · {e}"),
        Err(_) => format!("解析超时 · {ms}ms"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_m3u8_is_candidate() {
        assert!(is_candidate("https://a.com/x/index.m3u8"));
        assert!(is_candidate("https://a.com/X.M3U8?k=1#frag"));
        assert!(!is_candidate("https://a.com/x.mp4?title=y.m3u8"));
        assert!(!is_candidate("file:///x.m3u8"));
    }

    #[test]
    fn dynamic_manifest_and_direct_video() {
        let (url, direct) =
            decode_response(r#"{"code":"200","url":"https://a.test/play.php?k=1&x=2"}"#).unwrap();
        assert!(!direct);
        assert_eq!(url.query(), Some("k=1&x=2"));
        assert!(
            decode_response(r#"{"code":200,"url":"https://a.test/a.MP4?sig=x"}"#)
                .unwrap()
                .1
        );
        assert!(decode_response(r#"{"code":403,"url":"https://a.test/a.m3u8"}"#).is_err());
        assert!(decode_response(r#"{"code":200,"url":"file:///x.m3u8"}"#).is_err());
    }

    #[test]
    fn reject_error_pages_instead_of_starting_the_player() {
        assert!(checked_manifest("<html>error</html>").is_err());
        assert!(checked_manifest("#EXTM3U\n").is_err());
        assert!(checked_manifest("\u{feff}#EXTM3U\r\n#EXTINF:2,\r\n1.ts").is_ok());
        assert!(checked_manifest("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1024\na.m3u8").is_ok());
    }

    #[tokio::test]
    async fn disabled_and_non_hls_skip_resolution() {
        let mut p = ParseApi::default();
        assert!(
            resolve(std::slice::from_ref(&p), "https://a.test/a.m3u8")
                .await
                .is_none()
        );
        p.enabled = true;
        assert!(resolve(&[p], "https://a.test/a.mp4").await.is_none());
    }

    #[test]
    fn template_encodes_target() {
        let p = ParseApi {
            name: "t".into(),
            template: "http://h/jx?url={url}".into(),
            enabled: true,
            weight: 0,
        };
        let u = p.build("https://a.com/x.m3u8?a=1&b=2");
        // 内层 & 必须被编码，否则会被当成外层参数
        assert!(!u[u.find("url=").unwrap()..].contains('&'));
        assert!(u.contains("%3A%2F%2F"));
    }
}
