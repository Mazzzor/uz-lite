//! TVBox 配置兼容层：导入 / 导出 `{"sites":[...], "parses":[...]}`。
//!
//! ## 为什么做兼容而不是自定义格式
//!
//! 社区里有大量现成的 TVBox 源配置（几百个源打包在一个 JSON 里）。
//! 自定义格式等于要求用户手工抄，兼容格式则「导入即用」。
//!
//! ## 字段映射
//!
//! | TVBox 字段 | 本应用 | 说明 |
//! |---|---|---|
//! | `key`      | `name`  | 唯一标识 |
//! | `name`     | `label` | 显示名，空则回退 key |
//! | `api`      | `api`   | 采集地址 |
//! | `type`     | —       | 接受 1（JSON 采集）和 0（XML 采集），其它跳过 |
//! | `ext`      | —       | 保留原值，导出时原样带回 |
//!
//! 导入时**不覆盖已有源**（按地址和格式去重），避免用户手工改的配置被冲掉。

use crate::model::{
    AppState, ImportReport, ParseApi, Source, SourceFormat, TvBoxConfig, TvBoxParse, TvBoxSite,
};

/// 判断一个 TVBox site 是否能被本应用使用
///
/// TVBox 的 type 语义：
/// - `1` = JSON 采集（`api.php/provide/vod`）—— 一直支持
/// - `0` = XML 采集（`api.php/provide/vod/.../at/xml/`）—— 2026-12-14 起支持
/// - `3` = Spider（需要跑 JS/Java 代码）—— 不支持
///
/// type=0 之前被跳过是因为解析层只有 serde_json，XML 一律失败。
/// 现在 `xmlapi` 会自动识别响应格式，type=0 的源可以正常用，
/// 故一并接受——否则用户从 TVBox 配置导入时会莫名其妙少掉一半源。
fn usable(s: &TvBoxSite) -> Result<(), String> {
    if s.api.trim().is_empty() {
        return Err("api 为空".into());
    }
    // 0 = XML 采集，1 = JSON 采集，两种都能解析
    if let Some(kind) = s.kind.filter(|k| !matches!(k, 0 | 1)) {
        return Err(format!(
            "type={} 不是采集接口（只支持 0=XML / 1=JSON）",
            kind
        ));
    }
    if !url::Url::parse(s.api.trim())
        .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
    {
        return Err("api 不是 http(s) 地址".into());
    }
    Ok(())
}

/// 解析用户贴进来的 JSON 文本（容错：支持带 BOM、前后有空白）
pub fn parse_tvbox(text: &str) -> Result<TvBoxConfig, String> {
    let t = text.trim().trim_start_matches('\u{feff}');
    serde_json::from_str::<TvBoxConfig>(t).map_err(|e| format!("JSON 解析失败: {}", e))
}

// 同一个采集地址可以通过 at 参数分别返回 JSON 和 XML。
// 无格式提示的旧版自动源仍按默认 JSON 接口去重。
pub(crate) fn site_key(api: &str, format: SourceFormat) -> (String, SourceFormat) {
    let effective = match format {
        SourceFormat::Auto if SourceFormat::hint(api) == SourceFormat::Xml => SourceFormat::Xml,
        SourceFormat::Auto => SourceFormat::Json,
        explicit => explicit,
    };
    (normalize_api(api), effective)
}

fn site_format(s: &TvBoxSite) -> SourceFormat {
    // 旧版导出的 XML 路径也可能标成 type=1。
    match s
        .ext
        .as_ref()
        .and_then(|e| e.get("uz_format"))
        .and_then(|v| v.as_str())
    {
        Some("auto") => SourceFormat::Auto,
        Some("xml") => SourceFormat::Xml,
        Some("json") => SourceFormat::Json,
        _ if s.kind == Some(0) || SourceFormat::hint(&s.api) == SourceFormat::Xml => {
            SourceFormat::Xml
        }
        _ if s.kind.is_none() => SourceFormat::Auto,
        _ => SourceFormat::Json,
    }
}

/// 把 TVBox 配置合并进当前状态，返回导入报告
pub fn import_into(state: &mut AppState, cfg: &TvBoxConfig) -> ImportReport {
    let mut rep = ImportReport::default();

    // 已有 api 集合：相同地址、相同格式不重复添加
    let mut seen: std::collections::HashSet<_> = state
        .sources
        .iter()
        .map(|s| site_key(&s.api, s.format))
        .collect();
    let mut seen_names: std::collections::HashSet<String> =
        state.sources.iter().map(|s| s.name.clone()).collect();

    seen_names.extend(state.history.iter().chain(&state.favorites).map(|r| r.source.clone()));
    for s in &cfg.sites {
        match usable(s) {
            Ok(()) => {
                let format = site_format(s);
                let api_key = site_key(&s.api, format);
                if seen.contains(&api_key) {
                    rep.skipped += 1;
                    continue;
                }
                // name 冲突时加后缀，保证唯一
                let base = if s.key.trim().is_empty() {
                    host_of(s.api.trim())
                } else {
                    s.key.trim().replace('|', "_")
                };
                let mut name = base.clone();
                let mut n = 2;
                while seen_names.contains(&name) {
                    name = format!("{base}_{n}");
                    n += 1;
                }
                seen.insert(api_key);
                seen_names.insert(name.clone());

                state.sources.push(Source {
                    name: name.clone(),
                    api: s.api.trim().to_string(),
                    format,
                    enabled: s
                        .ext
                        .as_ref()
                        .and_then(|e| e.get("enabled"))
                        .and_then(|v| v.as_bool())
                        .unwrap_or(true),
                    label: s.name.trim().to_string(),
                    group: s
                        .ext
                        .as_ref()
                        .and_then(|e| e.get("group"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("导入")
                        .to_owned(),
                    weight: state.sources.len() as i32,
                });
                rep.added += 1;
            }
            Err(why) => {
                rep.skipped += 1;
                if rep.messages.len() < 12 {
                    let who = if s.key.is_empty() { &s.name } else { &s.key };
                    rep.messages.push(format!("跳过 {}：{}", who, why));
                }
            }
        }
    }

    // 解析接口也一起导入（TVBox 的 parses 有 type=1(json)/0(webview)/2(...)）
    let mut seen_tpl: std::collections::HashSet<String> =
        state.parses.iter().map(|p| p.template.clone()).collect();
    for p in &cfg.parses {
        if p.url.trim().is_empty() {
            continue;
        }
        // TVBox 的 parse url 通常不带 {url} 占位，直接拼在后面
        let raw = p.url.trim();
        let tpl = if raw.contains("{url}") {
            raw.to_owned()
        } else {
            let (base, fragment) = raw
                .split_once('#')
                .map_or((raw, ""), |(b, _)| (b, &raw[b.len()..]));
            let suffix = if base.ends_with('=') {
                ""
            } else if base.ends_with(['?', '&']) {
                "url="
            } else if base.contains('?') {
                "&url="
            } else {
                "?url="
            };
            format!("{base}{suffix}{{url}}{fragment}")
        };
        if seen_tpl.contains(&tpl) {
            continue;
        }
        seen_tpl.insert(tpl.clone());
        state.parses.push(ParseApi {
            name: if p.name.trim().is_empty() {
                "解析".into()
            } else {
                p.name.trim().to_string()
            },
            template: tpl,
            enabled: false, // 导入后默认不启用，让用户自己决定是否走第三方
            weight: 0,
        });
        rep.parses_added += 1;
    }

    // 追加导入，不按新条目的默认权重打乱已有播放源。
    if rep.added > 0 {
        for (i, s) in state.sources.iter_mut().enumerate() {
            s.weight = i as i32;
        }
    }
    rep
}

/// 导出为 TVBox 格式（保留源顺序，附带分组信息）
pub fn export_tvbox(state: &AppState) -> String {
    let sites: Vec<TvBoxSite> = state
        .sources
        .iter()
        .map(|s| TvBoxSite {
            key: s.name.clone(),
            name: if s.label.is_empty() {
                s.name.clone()
            } else {
                s.label.clone()
            },
            kind: Some(match s.format {
                SourceFormat::Xml => 0,
                SourceFormat::Auto if SourceFormat::hint(&s.api) == SourceFormat::Xml => 0,
                _ => 1,
            }),
            api: s.api.clone(),
            searchable: Some(1),
            quick_search: Some(1),
            filter: Some(true),
            // 把本应用特有的分组/排序塞进 ext，TVBox 会忽略，但导出再导入能还原
            ext: Some(serde_json::json!({
                "uz_format": s.format,
                "group": s.group,
                "weight": s.weight,
                "enabled": s.enabled,
            })),
            extra: Default::default(),
        })
        .collect();

    let parses: Vec<TvBoxParse> = state
        .parses
        .iter()
        .map(|p| TvBoxParse {
            name: p.name.clone(),
            kind: 1,
            // 只有标准前缀可以安全省略占位符，后面还有参数时必须保留原模板。
            url: p
                .template
                .strip_suffix("{url}")
                .filter(|s| s.ends_with('='))
                .unwrap_or(&p.template)
                .to_owned(),
            extra: Default::default(),
        })
        .collect();

    let cfg = TvBoxConfig {
        sites,
        parses,
        extra: Default::default(),
    };
    serde_json::to_string_pretty(&cfg).unwrap_or_else(|_| "{}".into())
}

/// 统一 api 形式再比较（去尾部斜杠、转小写 host）
fn normalize_api(api: &str) -> String {
    let Ok(mut url) = url::Url::parse(api.trim()) else {
        return api.trim().to_owned();
    };
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    url.set_fragment(None);
    url.to_string()
}

fn host_of(api: &str) -> String {
    api.split("://")
        .nth(1)
        .unwrap_or(api)
        .split('/')
        .next()
        .unwrap_or("源")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "sites": [
        {"key":"360","name":"360资源","type":1,"api":"http://360zyzz.com/api.php/provide/vod"},
        {"key":"hhzy","name":"豪华资源","type":1,"api":"https://hhzyapi.com/api.php/provide/vod"},
        {"key":"spider","name":"爬虫源","type":3,"api":"csp_Spider"},
        {"key":"bad","name":"空地址","type":1,"api":""},
        {"key":"360dup","name":"重复","type":1,"api":"http://360zyzz.com/api.php/provide/vod/"}
      ],
      "parses": [
        {"name":"去广告","type":1,"url":"http://192.168.68.100:1231/m3u8api/index.php?url="}
      ]
    }"#;

    /// 含 XML 采集源（type=0）的配置
    const SAMPLE_WITH_XML: &str = r#"{
      "sites": [
        {"key":"xgzy","name":"西瓜XML","type":0,"api":"https://caiji.xgzyapi.com/api.php/provide/vod/from/xiguam3u8/at/xml/"},
        {"key":"json","name":"普通JSON","type":1,"api":"https://hhzyapi.com/api.php/provide/vod"},
        {"key":"spider","name":"爬虫源","type":3,"api":"csp_Spider"}
      ]
    }"#;

    #[test]
    fn audit_import_preserves_order_case_and_disabled_groups() {
        let mut s = AppState::default();
        s.sources.clear();
        let config = parse_tvbox(r#"{"sites":[
            {"key":"one","api":"https://Example.invalid/A?key=Ab","ext":{"uz_format":"json","group":"电影","enabled":false}},
            {"key":"two","api":"https://example.invalid/A?key=ab"}]}"#).unwrap();
        assert_eq!(import_into(&mut s, &config).added, 2);
        assert!(!s.sources[0].enabled);
        assert_eq!(s.sources[0].group, "电影");
        s.sources[1].weight = 1;
        let more = parse_tvbox(r#"{"sites":[{"key":"three","api":"https://example.invalid/B"}]}"#)
            .unwrap();
        import_into(&mut s, &more);
        assert_eq!(s.sources[1].name, "two");
        assert_eq!(s.sources[2].weight, 2);
        let back = parse_tvbox(&export_tvbox(&s)).unwrap();
        let mut restored = AppState::default();
        restored.sources.clear();
        import_into(&mut restored, &back);
        assert_eq!(restored.sources[0].group, "电影");
        assert!(!restored.sources[0].enabled);
    }

    #[test]
    fn audit_parse_query_and_placeholder_roundtrip() {
        let cfg = parse_tvbox(
            r#"{"sites":[],"parses":[
            {"name":"A","type":1,"url":"https://example.invalid/parse?key=Ab"},
            {"name":"B","type":1,"url":"https://example.invalid/?u={url}&mode=1"}]}"#,
        )
        .unwrap();
        let mut state = AppState::default();
        import_into(&mut state, &cfg);
        assert_eq!(
            state.parses[0].template,
            "https://example.invalid/parse?key=Ab&url={url}"
        );
        let mut restored = AppState::default();
        import_into(&mut restored, &parse_tvbox(&export_tvbox(&state)).unwrap());
        assert_eq!(restored.parses[1].template, state.parses[1].template);
        assert!(!restored.parses[1].enabled);
    }

    #[test]
    fn imports_only_standard_sites() {
        let cfg = parse_tvbox(SAMPLE).unwrap();
        let mut st = AppState::default();
        let rep = import_into(&mut st, &cfg);
        // 360 / hhzy 可导入；spider(type=3)、bad(空)、360dup(重复) 跳过
        assert_eq!(rep.added, 2, "只应导入 2 个标准源，实际 {:?}", rep);
        assert_eq!(rep.skipped, 3);
        assert_eq!(st.sources.len(), 2);
    }

    /// type=0（XML 采集）必须能导入：解析层已支持 XML
    ///
    /// 之前 type=0 被当作「不支持」跳过，用户从 TVBox 配置导入时
    /// 会莫名少掉一半源，且没有任何提示说明原因。
    #[test]
    fn source_format_survives_tvbox_roundtrip() {
        let mut state = AppState::default();
        state.sources.clear();
        import_into(&mut state, &parse_tvbox(SAMPLE_WITH_XML).unwrap());
        let out = parse_tvbox(&export_tvbox(&state)).unwrap();
        assert_eq!(out.sites[0].kind, Some(0));
        assert_eq!(out.sites[1].kind, Some(1));
        assert_eq!(
            serde_json::to_value(&state.sources[0]).unwrap()["format"],
            "xml"
        );
        assert_eq!(
            serde_json::to_value(&state.sources[1]).unwrap()["format"],
            "json"
        );
    }

    #[test]
    fn legacy_source_still_detects_format_automatically() {
        let src: Source = serde_json::from_str(
            r#"{"name":"legacy","api":"https://test.invalid/vod","enabled":true}"#,
        )
        .unwrap();
        assert_eq!(serde_json::to_value(&src).unwrap()["format"], "auto");
    }

    #[test]
    fn repairs_old_xml_export_and_preserves_auto() {
        let mut s = AppState::default();
        let cfg = parse_tvbox(
            r#"{"sites":[{"key":"xg","api":"https://example.invalid/vod/at/xml/","type":1}]}"#,
        )
        .unwrap();
        import_into(&mut s, &cfg);
        assert_eq!(s.sources.last().unwrap().format, SourceFormat::Xml);
        s.sources.last_mut().unwrap().format = SourceFormat::Auto;
        let out = parse_tvbox(&export_tvbox(&s)).unwrap();
        assert_eq!(out.sites.last().unwrap().kind, Some(0));
        s.sources.clear();
        import_into(&mut s, &out);
        assert_eq!(s.sources.last().unwrap().format, SourceFormat::Auto);
    }

    #[test]
    fn missing_site_type_does_not_force_xml() {
        let mut st = AppState::default();
        let cfg = parse_tvbox(r#"{"sites":[{"key":"new","api":"https://example.invalid/cms"}]}"#)
            .unwrap();
        import_into(&mut st, &cfg);
        assert_eq!(st.sources.last().unwrap().format, SourceFormat::Auto);
    }

    #[test]
    fn imports_xml_sites() {
        let cfg = parse_tvbox(SAMPLE_WITH_XML).unwrap();
        let mut st = AppState::default();
        st.sources.clear();
        let rep = import_into(&mut st, &cfg);
        assert_eq!(rep.added, 2, "XML(0) 与 JSON(1) 都应导入，实际 {:?}", rep);
        assert_eq!(rep.skipped, 1, "只有 spider(type=3) 该跳过");
        assert!(
            st.sources.iter().any(|s| s.api.contains("at/xml")),
            "XML 源应在列表里"
        );
    }

    #[test]
    fn mixed_formats_same_api_roundtrip_and_dedup() {
        let cfg = parse_tvbox(
            r#"{"sites":[
            {"key":"dual","api":"https://example.invalid/api.php/provide/vod","type":0},
            {"key":"dual","api":"https://example.invalid/api.php/provide/vod","type":1}
        ]}"#,
        )
        .unwrap();
        let mut state = AppState::default();
        assert_eq!(import_into(&mut state, &cfg).added, 2);
        assert_ne!(state.sources[0].name, state.sources[1].name);
        let back = parse_tvbox(&export_tvbox(&state)).unwrap();
        assert_eq!(import_into(&mut state, &back).added, 0);
        let mut restored = AppState::default();
        assert_eq!(import_into(&mut restored, &back).added, 2);
        assert_eq!(restored.sources[0].format, SourceFormat::Xml);
        assert_eq!(restored.sources[1].format, SourceFormat::Json);
    }

    #[test]
    fn import_dedups_against_existing() {
        let cfg = parse_tvbox(SAMPLE).unwrap();
        let mut st = AppState::default();
        for site in &cfg.sites[..2] {
            st.sources.push(Source::new(&site.key, &site.api));
        }
        let before = st.sources.len();
        let rep = import_into(&mut st, &cfg);
        // 360 已存在被跳过；hhzy 也已存在被跳过 -> added 应为 0
        assert_eq!(rep.added, 0);
        assert_eq!(st.sources.len(), before);
    }

    #[test]
    fn import_is_idempotent() {
        let cfg = parse_tvbox(SAMPLE).unwrap();
        let mut st = AppState::default();
        import_into(&mut st, &cfg);
        let n = st.sources.len();
        let rep2 = import_into(&mut st, &cfg);
        assert_eq!(rep2.added, 0, "重复导入不应新增");
        assert_eq!(st.sources.len(), n);
    }

    #[test]
    fn import_brings_parses_disabled() {
        let cfg = parse_tvbox(SAMPLE).unwrap();
        let mut st = AppState::default();
        let rep = import_into(&mut st, &cfg);
        assert_eq!(rep.parses_added, 1);
        // 第三方解析默认不启用，避免擅自把用户流量转出去
        assert!(!st.parses[0].enabled);
        assert!(st.parses[0].template.ends_with("{url}"));
    }

    #[test]
    fn export_then_import_roundtrip() {
        let mut st = AppState::default();
        st.sources.push(Source::new("local", "https://example.invalid/vod"));
        st.sources[0].group = "主力".into();
        let json = export_tvbox(&st);
        let cfg = parse_tvbox(&json).unwrap();
        assert_eq!(cfg.sites.len(), st.sources.len());
        assert_eq!(cfg.sites[0].key, st.sources[0].name);
        // 分组信息通过 ext 保留
        let g = cfg.sites[0].ext.as_ref().unwrap()["group"]
            .as_str()
            .unwrap();
        assert_eq!(g, "主力");
    }

    #[test]
    fn parse_api_build_encodes_target() {
        let p = ParseApi {
            name: "去广告".into(),
            template: "http://h/jx?url={url}".into(),
            enabled: true,
            weight: 0,
        };
        let u = p.build("https://a.com/x.m3u8?k=1");
        assert!(u.starts_with("http://h/jx?url=https%3A%2F%2Fa.com"));
        assert!(!u.contains("?k=1"), "query 必须被编码，否则会截断外层参数");
    }
}
