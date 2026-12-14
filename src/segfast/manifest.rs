//! hls.js 已经选定清晰度并解析了重定向、媒体序号及相对路径。
//! Rust 只消费选定的媒体 URL，不再发第二次清单请求，也不接收密钥。
use url::Url;

pub fn validate(urls: &[String], start: usize) -> Result<(), String> {
    if urls.is_empty() || urls.len() > 20_000 || start >= urls.len() {
        return Err("无效的分片范围".into());
    }
    let mut size = 0;
    for raw in urls {
        size += raw.len();
        if size > 8 * 1024 * 1024
            || raw.len() > 16_384
            || !Url::parse(raw).is_ok_and(|u| {
                matches!(u.scheme(), "http" | "https")
                    && u.has_host()
                    && u.username().is_empty()
                    && u.password().is_none()
            })
        {
            return Err("无效的分片地址".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_bounds_and_protocols() {
        let media = ["https://cdn.invalid/1?sig=x&k=y".to_string()];
        assert!(validate(&media, 0).is_ok());
        assert!(validate(&media, 1).is_err());
        assert!(validate(&[], 0).is_err());
        for url in [
            "file:///test",
            "javascript:void(0)",
            "http://a:b@localhost/test",
            "/segment",
        ] {
            assert!(validate(&[url.to_string()], 0).is_err());
        }
    }
}
