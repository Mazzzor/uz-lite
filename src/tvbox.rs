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
//! 导入时**不覆盖已有源**（按 api 去重），避免用户手工改的配置被冲掉。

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
    let low = s.api.to_lowercase();
    if !(low.starts_with("http://") || low.starts_with("https://")) {
        return Err("api 不是 http(s) 地址".into());
    }
    Ok(())
}

/// 解析用户贴进来的 JSON 文本（容错：支持带 BOM、前后有空白）
pub fn parse_tvbox(text: &str) -> Result<TvBoxConfig, String> {
    let t = text.trim().trim_start_matches('\u{feff}');
    serde_json::from_str::<TvBoxConfig>(t).map_err(|e| format!("JSON 解析失败: {}", e))
}

/// 把 TVBox 配置合并进当前状态，返回导入报告
pub fn import_into(state: &mut AppState, cfg: &TvBoxConfig) -> ImportReport {
    let mut rep = ImportReport::default();

    // 已有 api 集合：同一地址不重复添加
    let mut seen: std::collections::HashSet<String> = state
        .sources
        .iter()
        .map(|s| normalize_api(&s.api))
        .collect();
    let mut seen_names: std::collections::HashSet<String> =
        state.sources.iter().map(|s| s.name.clone()).collect();

    for s in &cfg.sites {
        match usable(s) {
            Ok(()) => {
                let api_key = normalize_api(&s.api);
                if seen.contains(&api_key) {
                    rep.skipped += 1;
                    continue;
                }
                // name 冲突时加后缀，保证唯一
                let mut name = if s.key.trim().is_empty() {
                    host_of(&s.api)
                } else {
                    s.key.trim().to_string()
                };
                let mut n = 2;
                while seen_names.contains(&name) {
                    name = format!("{}_{}", s.key.trim(), n);
                    n += 1;
                }
                seen.insert(api_key);
                seen_names.insert(name.clone());

                state.sources.push(Source {
                    name: name.clone(),
                    api: s.api.trim().to_string(),
                    // Older UZ Lite exports marked every site as type=1, even /at/xml/.
                    format: match s
                        .ext
                        .as_ref()
                        .and_then(|e| e.get("uz_format"))
                        .and_then(|v| v.as_str())
                    {
                        Some("auto") => SourceFormat::Auto,
                        Some("xml") => SourceFormat::Xml,
                        Some("json") => SourceFormat::Json,
                        _ if s.kind == Some(0)
                            || SourceFormat::hint(&s.api) == SourceFormat::Xml =>
                        {
                            SourceFormat::Xml
                        }
                        _ if s.kind.is_none() => SourceFormat::Auto,
                        _ => SourceFormat::Json,
                    },
                    enabled: true,
                    label: s.name.trim().to_string(),
                    group: "导入".into(),
                    weight: 0,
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
        let tpl = if p.url.contains("{url}") {
            p.url.trim().to_string()
        } else if p.url.ends_with('=') {
            format!("{}{{url}}", p.url.trim())
        } else {
            format!("{}?url={{url}}", p.url.trim())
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

    if rep.added > 0 || rep.parses_added > 0 {
        resort(state);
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
            // 导出时把 {url} 去掉，还原成 TVBox 习惯的 "…?url=" 前缀形式
            url: p.template.replace("{url}", ""),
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
    api.trim().trim_end_matches('/').to_lowercase()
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

/// 按 weight 再按名称排序（稳定：weight 相同保持插入顺序）
fn resort(state: &mut AppState) {
    state.sources.sort_by(|a, b| a.weight.cmp(&b.weight));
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
    fn imports_only_standard_sites() {
        let cfg = parse_tvbox(SAMPLE).unwrap();
        // 用空源起步，避免默认源里的 360/hhzy 把导入项按 api 去重掉
        let mut st = AppState::default();
        st.sources.clear();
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
    fn import_dedups_against_existing() {
        // 默认源里已有 360，导入时不应重复添加
        let cfg = parse_tvbox(SAMPLE).unwrap();
        let mut st = AppState::default();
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
