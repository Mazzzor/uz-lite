//! Read only the manifest. No downloaded source code enters the WebView.
use serde_json::Value;
use uzlite::{net, store};

fn plugin(name: &str) -> Result<url::Url, String> {
    let src = store::enabled_sources(Some(name))
        .into_iter()
        .next()
        .ok_or("视频源已停用")?;
    let u = url::Url::parse(&src.api).map_err(|_| "插件地址无效")?;
    if u.scheme() != "https"
        || !matches!(
            u.host_str(),
            Some("fastly.jsdelivr.net" | "cdn.jsdelivr.net")
        )
        || u.path() != "/npm/hghg-src@1.0.9/hg.json"
        || u.port().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err("不支持该插件地址".into());
    }
    Ok(u)
}

async fn request(url: &str, payload: Option<&Value>, public: bool) -> Result<Value, String> {
    let mut error = "插件连接失败".to_string();
    for channel in net::channels_for(url) {
        let req = match payload {
            None => channel.client.get(url),
            Some(body) => {
                let post = channel
                    .client
                    .post(url)
                    .json(body)
                    .header("Referer", "https://huangguoai.com/")
                    .header("Accept", "application/json");
                if public {
                    post.header("X-HG-Public-JSON", "1")
                } else {
                    post
                }
            }
        };
        let mut res = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                error = format!("HG 连接失败：{}", e.without_url());
                continue;
            }
        };
        let status = res.status().as_u16();
        let mut bytes = Vec::new();
        let max = if payload.is_some() {
            8 * 1024 * 1024
        } else {
            256 * 1024
        };
        while let Some(chunk) = res.chunk().await.map_err(|_| "读取 HG 响应失败")? {
            if bytes.len() + chunk.len() > max {
                return Err("HG 响应过大".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        let body: Value =
            serde_json::from_slice(&bytes).map_err(|_| format!("HG HTTP {status}：未返回 JSON"))?;
        if payload.is_none() {
            let m = &body["manifest"];
            if status != 200
                || body["schemaVersion"] != 1
                || m["id"] != "com.hghubx.huangguo"
                || m["version"] != "1.0.9"
                || m["runtime"]["kind"] != "quickjs"
                || m["network"]["origins"][0] != "https://huangguoai.com"
            {
                return Err("HG 插件版本或来源不匹配".into());
            }
            return Ok(m.clone());
        }
        return Ok(serde_json::json!({"status":status,"body":body}));
    }
    Err(error)
}

// Cache the public WebP mapping, never evaluate the page's scripts.
async fn image_base() -> Option<url::Url> {
    use std::time::Instant;
    static CACHE: tokio::sync::Mutex<Option<(Instant, Option<url::Url>)>> =
        tokio::sync::Mutex::const_new(None);
    let mut cache = CACHE.lock().await;
    if let Some((at, base)) = &*cache {
        if at.elapsed().as_secs() < if base.is_some() { 900 } else { 60 } {
            return base.clone();
        }
    }
    let origin = "https://huangguoai.com/";
    let mut base = None;
    for ch in net::channels_for(origin) {
        let Ok(mut res) = ch
            .client
            .get(origin)
            .header("Accept", "text/html")
            .header("Referer", origin)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
        else {
            continue;
        };
        if !res.status().is_success() {
            continue;
        }
        let mut data = Vec::new();
        while let Ok(Some(chunk)) = res.chunk().await {
            if data.len() + chunk.len() > 2 * 1024 * 1024 {
                break;
            }
            data.extend_from_slice(&chunk);
        }
        let html = String::from_utf8_lossy(&data);
        let Some((cfg, _)) = html
            .split_once("crypto-image-config")
            .and_then(|(_, s)| s.split_once('>'))
            .and_then(|(_, s)| s.split_once("</script>"))
        else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<Value>(cfg) else {
            continue;
        };
        let cdn = &value["cdn"]["webp"];
        if cdn["enabled"] != true
            || !cdn["hosts"]
                .as_array()
                .is_some_and(|hs| hs.iter().any(|h| h == "pic.hfdqcn.cn"))
        {
            break;
        }
        base = cdn["base"]
            .as_str()
            .and_then(|s| url::Url::parse(s).ok())
            .filter(|u| {
                u.scheme() == "https"
                    && u.host_str().is_some_and(|h| h.ends_with(".hfdqcn.cn"))
                    && u.port().is_none()
                    && u.username().is_empty()
                    && u.password().is_none()
            });
        break;
    }
    *cache = Some((Instant::now(), base.clone()));
    base
}

async fn cover(raw: &str) -> Result<Value, String> {
    let u = url::Url::parse(raw).map_err(|_| "封面地址无效")?;
    if u.scheme() != "https"
        || u.host_str() != Some("pic.hfdqcn.cn")
        || u.port().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err("不支持的 HG 封面来源".into());
    }
    if let Some(mut cdn) = image_base().await {
        cdn.set_path(u.path());
        if let Ok(image) = image_bytes(&cdn).await {
            return Ok(image);
        }
    }
    image_bytes(&u).await
}

async fn image_bytes(u: &url::Url) -> Result<Value, String> {
    use base64::Engine as _;
    for channel in net::channels_for(u.as_str()) {
        let Ok(mut res) = channel
            .client
            .get(u.clone())
            .header("Referer", "https://huangguoai.com/")
            .send()
            .await
        else {
            continue;
        };
        if !res.status().is_success() {
            continue;
        }
        let mut data = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|_| "读取封面失败")? {
            if data.len() + chunk.len() > 5 * 1024 * 1024 {
                return Err("封面过大".into());
            }
            data.extend_from_slice(&chunk);
        }
        if uzlite::vod::is_image(&data) {
            return Ok(Value::String(super::to_data_uri(&data)));
        }
        return Ok(Value::String(
            base64::engine::general_purpose::STANDARD.encode(data),
        ));
    }
    Err("HG 封面请求失败".into())
}

#[tauri::command]
pub async fn hg_request(
    source_name: String,
    scope: String,
    payload: Option<Value>,
) -> Result<Value, String> {
    let u = plugin(&source_name)?;
    if scope == "cover" {
        return cover(
            payload
                .as_ref()
                .and_then(Value::as_str)
                .ok_or("封面地址缺失")?,
        )
        .await;
    }
    if scope == "manifest" {
        return request(u.as_str(), None, false).await;
    }
    if !matches!(scope.as_str(), "public" | "dynamic" | "playback") {
        return Err("未知 HG 操作".into());
    }
    let body = payload.ok_or("缺少 HG 参数")?;
    let public = scope == "public" && body["method"] == "GET";
    if !public && !matches!(body["type"].as_str(), Some("hello" | "call")) {
        return Err("HG 请求格式错误".into());
    }
    request(
        &format!("https://huangguoai.com/api/{scope}/request"),
        Some(&body),
        public,
    )
    .await
}
