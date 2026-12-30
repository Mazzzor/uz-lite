//! Source interface adaptation: try suffix/format variants of the same catalog
//! base URL and keep the best one that lists videos and supports real search.

use crate::model::{Source, SourceFormat, VodView};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const MAX_CANDIDATES: usize = 14;
const PROBE_BUDGET: Duration = Duration::from_secs(30);
const CONTROLLED_QUERY: &[&str] = &["ac", "pg", "wd", "ids", "t", "type_id", "at"];

static NEXT_PROBE_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateSpec {
    pub api: String,
    pub format: SourceFormat,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ProbeCandidate {
    pub url: String,
    pub format: String,
    pub ok: bool,
    pub categories: usize,
    pub videos: usize,
    pub search_supported: bool,
    pub search_note: String,
    pub ms: u64,
    pub error: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ProbeReport {
    pub base: String,
    pub best: Option<ProbeCandidate>,
    pub candidates: Vec<ProbeCandidate>,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct AdaptReport {
    pub name: String,
    pub url: String,
    pub format: String,
    pub updated: bool,
    pub search_supported: bool,
    pub message: String,
}

pub fn format_name(format: SourceFormat) -> &'static str {
    match format {
        SourceFormat::Auto => "auto",
        SourceFormat::Json => "json",
        SourceFormat::Xml => "xml",
    }
}

pub fn parse_format(text: &str) -> Result<SourceFormat, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Ok(SourceFormat::Auto),
        "json" => Ok(SourceFormat::Json),
        "xml" => Ok(SourceFormat::Xml),
        _ => Err("不支持的接口格式".into()),
    }
}

pub fn is_hg_api(api: &str) -> bool {
    let Ok(url) = url::Url::parse(api.trim()) else {
        return false;
    };
    url.scheme() == "https"
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some("fastly.jsdelivr.net" | "cdn.jsdelivr.net")
        )
        && url.path() == "/npm/hghg-src@1.0.9/hg.json"
}

fn is_valid_line(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(crate) struct SourceBase {
    pub url: url::Url,
    pub base_path: String,
    pub custom_query: String,
    pub lines: Vec<String>,
}

fn parse_source_base(api: &str) -> Result<(SourceBase, url::Url), String> {
    let mut url = url::Url::parse(api.trim()).map_err(|_| "无效的采集地址")?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Err("仅支持 HTTP 和 HTTPS".into());
    }
    url.set_fragment(None);
    let mut original = url.clone();
    original.set_fragment(None);

    let raw_query = url.query().unwrap_or("").to_string();
    let custom_parts: Vec<&str> = raw_query
        .split('&')
        .filter(|part| !part.is_empty())
        .filter(|part| {
            let key = part.split('=').next().unwrap_or("");
            !CONTROLLED_QUERY.iter().any(|k| key.eq_ignore_ascii_case(k))
        })
        .collect();
    let custom_query = custom_parts.join("&");

    let path = url.path().to_string();
    let lower = path.to_ascii_lowercase();
    let mut lines: Vec<String> = Vec::new();
    let mut cut: Option<usize> = None;
    if let Some(from_idx) = lower.find("/from/") {
        let after = &path[from_idx + "/from/".len()..];
        let after_lower = after.to_ascii_lowercase();
        if let Some(at_idx) = after_lower.find("/at/") {
            let rest = &after_lower[at_idx..];
            if matches!(rest, "/at/xml" | "/at/xml/" | "/at/json" | "/at/json/") {
                let line = &after[..at_idx];
                if is_valid_line(line) {
                    lines.push(line.to_string());
                }
                cut = Some(from_idx);
            }
        }
    }
    if cut.is_none() {
        for marker in ["/at/xml", "/at/json"] {
            if let Some(idx) = lower.find(marker) {
                let rest = &lower[idx..];
                if matches!(rest, "/at/xml" | "/at/xml/" | "/at/json" | "/at/json/") {
                    cut = Some(idx);
                    break;
                }
            }
        }
    }
    let mut base_path = match cut {
        Some(idx) => path[..idx].to_string(),
        None => path,
    };
    if base_path.len() > 1 {
        base_path = base_path.trim_end_matches('/').to_string();
    }
    if base_path.is_empty() {
        base_path = "/".into();
    }
    let mut base_url = url.clone();
    base_url.set_path(&base_path);
    base_url.set_query(if custom_query.is_empty() {
        None
    } else {
        Some(&custom_query)
    });
    base_url.set_fragment(None);
    Ok((
        SourceBase {
            url: base_url,
            base_path,
            custom_query,
            lines,
        },
        original,
    ))
}

fn url_with(base: &SourceBase, suffix: &str, extra_query: Option<&str>) -> String {
    let mut url = base.url.clone();
    let prefix = if base.base_path == "/" {
        ""
    } else {
        &base.base_path
    };
    let path = format!("{prefix}{suffix}");
    if path.is_empty() {
        url.set_path("/");
    } else {
        url.set_path(&path);
    }
    if let Some(extra) = extra_query {
        let query = if base.custom_query.is_empty() {
            extra.to_string()
        } else {
            format!("{}&{}", base.custom_query, extra)
        };
        url.set_query(Some(&query));
    }
    url.to_string()
}

fn push_candidate(
    out: &mut Vec<CandidateSpec>,
    seen: &mut HashSet<(String, &'static str)>,
    api: String,
    format: SourceFormat,
) {
    if out.len() >= MAX_CANDIDATES {
        return;
    }
    if seen.insert((api.clone(), format_name(format))) {
        out.push(CandidateSpec { api, format });
    }
}

fn line_specs(base: &SourceBase, line: &str) -> Vec<CandidateSpec> {
    let mut specs = Vec::new();
    let mut seen = HashSet::new();
    for (suffix, format) in [
        (format!("/from/{line}/at/xml"), SourceFormat::Xml),
        (format!("/from/{line}/at/xml/"), SourceFormat::Xml),
        (format!("/from/{line}/at/json"), SourceFormat::Json),
    ] {
        let api = url_with(base, &suffix, None);
        let key = (api.clone(), format_name(format));
        if seen.insert(key) {
            specs.push(CandidateSpec { api, format });
        }
    }
    specs
}

/// Build the ordered, de-duplicated list of candidate endpoints for a source.
pub fn generate_candidates(api: &str, format: SourceFormat) -> Result<Vec<CandidateSpec>, String> {
    if is_hg_api(api) {
        return Err("HG 源无需适配".into());
    }
    let (base, original) = parse_source_base(api)?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    push_candidate(&mut out, &mut seen, original.to_string(), format);
    push_candidate(&mut out, &mut seen, base.url.to_string(), SourceFormat::Auto);
    push_candidate(
        &mut out,
        &mut seen,
        url_with(&base, "", Some("ac=list")),
        SourceFormat::Auto,
    );
    push_candidate(
        &mut out,
        &mut seen,
        url_with(&base, "/", Some("ac=list")),
        SourceFormat::Auto,
    );
    push_candidate(
        &mut out,
        &mut seen,
        url_with(&base, "/at/xml", None),
        SourceFormat::Xml,
    );
    push_candidate(
        &mut out,
        &mut seen,
        url_with(&base, "/at/xml/", None),
        SourceFormat::Xml,
    );
    push_candidate(
        &mut out,
        &mut seen,
        url_with(&base, "/at/json", None),
        SourceFormat::Json,
    );
    push_candidate(
        &mut out,
        &mut seen,
        url_with(&base, "/at/json/", None),
        SourceFormat::Json,
    );
    for line in base.lines.iter().take(2) {
        for spec in line_specs(&base, line) {
            push_candidate(&mut out, &mut seen, spec.api, spec.format);
        }
    }
    Ok(out)
}

/// True when both URLs point at the same source base: same scheme/host/port,
/// same base path (after stripping `/at/...`, `/from/...`) and same custom query.
pub fn same_source_base(a: &str, b: &str) -> bool {
    let (Ok((sa, _)), Ok((sb, _))) = (parse_source_base(a), parse_source_base(b)) else {
        return false;
    };
    sa.url.scheme().eq_ignore_ascii_case(sb.url.scheme())
        && sa
            .url
            .host_str()
            .map(str::to_ascii_lowercase)
            == sb.url.host_str().map(str::to_ascii_lowercase)
        && sa.url.port_or_known_default() == sb.url.port_or_known_default()
        && sa.base_path == sb.base_path
        && sa.custom_query == sb.custom_query
}

fn candidate_rank(candidate: &ProbeCandidate) -> (u8, u8, u64, usize) {
    let tier = if candidate.ok && candidate.search_supported {
        0
    } else if candidate.ok {
        1
    } else {
        2
    };
    let format = if candidate.format == "auto" { 1 } else { 0 };
    (tier, format, candidate.ms, candidate.url.len())
}

/// Pick the best probed candidate: search-capable list first, then any listable
/// candidate, preferring explicit formats, shorter latency and shorter URLs.
pub fn pick_best(candidates: &[ProbeCandidate]) -> Option<ProbeCandidate> {
    candidates
        .iter()
        .filter(|c| c.ok)
        .min_by_key(|c| candidate_rank(c))
        .cloned()
}

fn candidate_source(spec: &CandidateSpec, name: &str) -> Source {
    let mut source = Source::new(name, &spec.api);
    source.format = spec.format;
    source
}

fn extract_lines(from: &str) -> Vec<String> {
    let mut out = Vec::new();
    for name in from.split("$$$").map(str::trim) {
        if is_valid_line(name) && !out.iter().any(|x| x == name) {
            out.push(name.to_string());
            if out.len() == 2 {
                break;
            }
        }
    }
    out
}

async fn probe_search_support(src: &Source, home: &[VodView]) -> (bool, String) {
    let keywords: Vec<&str> = home
        .iter()
        .map(|v| v.name.trim())
        .filter(|s| !s.is_empty())
        .take(2)
        .collect();
    if keywords.is_empty() {
        return (false, "没有可用于搜索探测的片名".into());
    }
    for (idx, kw) in keywords.iter().enumerate() {
        match crate::vod::probe_search(src, kw).await {
            Err(e) if e == crate::vod::NO_SEARCH => {
                return (false, "该源不支持搜索".into());
            }
            Err(e) => return (false, format!("搜索失败：{e}")),
            Ok(items) => {
                if items.is_empty() {
                    if idx + 1 < keywords.len() {
                        continue;
                    }
                    return (false, "无匹配".into());
                }
                let needle = kw.to_lowercase();
                if items.iter().any(|v| v.name.to_lowercase().contains(&needle)) {
                    return (true, "关键词命中".into());
                }
                let same_as_home = items.len() >= 3
                    && home.len() >= 3
                    && items.len() >= home.len()
                    && items
                        .iter()
                        .zip(home.iter())
                        .all(|(a, b)| !a.id.is_empty() && a.id == b.id);
                if same_as_home || items.len() >= 3 {
                    return (false, "忽略 wd（返回全量）".into());
                }
                return (false, "无关键词命中".into());
            }
        }
    }
    (false, "无匹配".into())
}

/// Network-layer failure (host unreachable, timeout, broken read). HTTP status or
/// parse/format errors mean the host is reachable and other suffixes may work.
pub(crate) fn is_network_error(error: &str) -> bool {
    let parts: Vec<&str> = error
        .split('；')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    !parts.is_empty()
        && parts.iter().all(|part| {
            *part == "读取响应失败"
                || part.starts_with("网络错误")
                || part.starts_with("连接超时")
        })
}

fn over_budget(elapsed: Duration) -> bool {
    elapsed >= PROBE_BUDGET
}

pub async fn probe_source_urls(api: &str, format: &str) -> Result<ProbeReport, String> {
    let format = parse_format(format)?;
    if is_hg_api(api) {
        return Ok(ProbeReport {
            base: api.trim().to_string(),
            best: None,
            candidates: Vec::new(),
            message: "HG 源无需适配".into(),
        });
    }
    let specs = generate_candidates(api, format)?;
    let (source_base, _) = parse_source_base(api)?;
    let base = source_base.url.to_string();
    let probe_name = format!("__probe_{}", NEXT_PROBE_ID.fetch_add(1, Ordering::Relaxed));

    let mut queue: VecDeque<CandidateSpec> = specs.into_iter().collect();
    let mut seen: HashSet<(String, &'static str)> = queue
        .iter()
        .map(|c| (c.api.clone(), format_name(c.format)))
        .collect();
    let mut known_lines = source_base.lines.clone();
    let mut detail_attempts = 0usize;
    let mut candidates: Vec<ProbeCandidate> = Vec::new();
    let mut network_abort: Option<String> = None;
    let mut budget_hit = false;
    let probe_started = Instant::now();

    while let Some(spec) = queue.pop_front() {
        if candidates.len() >= MAX_CANDIDATES {
            break;
        }
        if over_budget(probe_started.elapsed()) {
            budget_hit = true;
            break;
        }
        let src = candidate_source(&spec, &probe_name);
        let started = Instant::now();
        let mut abort_after = false;
        let candidate = match crate::vod::probe_list(&src).await {
            Err(error) => {
                if is_network_error(&error) {
                    network_abort = Some(error.clone());
                    abort_after = true;
                }
                ProbeCandidate {
                    url: spec.api,
                    format: format_name(spec.format).into(),
                    ok: false,
                    categories: 0,
                    videos: 0,
                    search_supported: false,
                    search_note: String::new(),
                    ms: started.elapsed().as_millis() as u64,
                    error,
                }
            }
            Ok(list) => {
                let (search_supported, search_note) = probe_search_support(&src, &list.items).await;
                if !search_supported && detail_attempts < 2 {
                    if let Some(first) = list.items.first() {
                        detail_attempts += 1;
                        if let Ok(vod) = crate::vod::probe_detail_vod(&src, &first.id).await {
                            for line in extract_lines(&vod.vod_play_from) {
                                if known_lines.iter().any(|x| x == &line) {
                                    continue;
                                }
                                known_lines.push(line.clone());
                                for extra in line_specs(&source_base, &line) {
                                    let key = (extra.api.clone(), format_name(extra.format));
                                    if seen.insert(key)
                                        && candidates.len() + queue.len() + 1 < MAX_CANDIDATES
                                    {
                                        queue.push_back(extra);
                                    }
                                }
                            }
                        }
                    }
                }
                ProbeCandidate {
                    url: spec.api,
                    format: format_name(list.format).into(),
                    ok: true,
                    categories: list.categories,
                    videos: list.videos,
                    search_supported,
                    search_note,
                    ms: started.elapsed().as_millis() as u64,
                    error: String::new(),
                }
            }
        };
        let done = candidate.ok && candidate.search_supported;
        candidates.push(candidate);
        if done || abort_after {
            break;
        }
    }

    let best = pick_best(&candidates);
    let message = match &best {
        Some(b) if b.search_supported => {
            format!("已找到支持搜索的最佳接口：{}（{}）", b.url, b.format.to_uppercase())
        }
        Some(b) => format!("该源不支持搜索，已选最佳列片接口：{}", b.url),
        None => {
            let mut msg = "所有候选接口都无法列出影片".to_string();
            if let Some(err) = &network_abort {
                msg.push_str(&format!("：{err}"));
            } else if budget_hit {
                msg.push_str("（探测超时）");
            }
            msg
        }
    };
    Ok(ProbeReport {
        base,
        best,
        candidates,
        message,
    })
}

pub async fn adapt_source(name: &str) -> Result<AdaptReport, String> {
    let state = crate::store::get_state();
    let source = state
        .sources
        .iter()
        .find(|s| s.name == name)
        .cloned()
        .ok_or_else(|| "视频源不存在".to_string())?;
    let current_format = format_name(source.format).to_string();
    if is_hg_api(&source.api) {
        return Ok(AdaptReport {
            name: source.name,
            url: source.api,
            format: current_format,
            updated: false,
            search_supported: false,
            message: "HG 源无需适配".into(),
        });
    }
    let report = probe_source_urls(&source.api, &current_format).await?;
    let Some(best) = report.best else {
        return Err(report.message);
    };
    let best_format = parse_format(&best.format).unwrap_or(SourceFormat::Auto);
    if source.api == best.url && source.format == best_format {
        return Ok(AdaptReport {
            name: source.name,
            url: source.api,
            format: current_format,
            updated: false,
            search_supported: best.search_supported,
            message: if best.search_supported {
                "已是最佳接口（支持搜索）".into()
            } else {
                "已是最佳列片接口（该源不支持搜索）".into()
            },
        });
    }
    crate::store::update_source_endpoint(&source.name, &best.url, best_format)?;
    Ok(AdaptReport {
        name: source.name,
        url: best.url,
        format: best.format.clone(),
        updated: true,
        search_supported: best.search_supported,
        message: if best.search_supported {
            "已更新为支持搜索的最佳接口".into()
        } else {
            "已更新为最佳列片接口（该源不支持搜索）".into()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(specs: &[CandidateSpec]) -> Vec<(String, &'static str)> {
        specs
            .iter()
            .map(|c| (c.api.clone(), format_name(c.format)))
            .collect()
    }

    #[test]
    fn candidates_cover_base_list_at_and_from_variants() {
        let specs = generate_candidates("https://host.example/api.php/provide/vod", SourceFormat::Auto).unwrap();
        let list = urls(&specs);
        assert_eq!(list[0], ("https://host.example/api.php/provide/vod".into(), "auto"));
        assert!(list.contains(&("https://host.example/api.php/provide/vod?ac=list".into(), "auto")));
        assert!(list.contains(&("https://host.example/api.php/provide/vod/?ac=list".into(), "auto")));
        assert!(list.contains(&("https://host.example/api.php/provide/vod/at/xml".into(), "xml")));
        assert!(list.contains(&("https://host.example/api.php/provide/vod/at/xml/".into(), "xml")));
        assert!(list.contains(&("https://host.example/api.php/provide/vod/at/json".into(), "json")));
        assert!(list.contains(&("https://host.example/api.php/provide/vod/at/json/".into(), "json")));
        assert!(specs.len() <= MAX_CANDIDATES);
        // No duplicate (url, format) pairs.
        let unique: HashSet<_> = list.iter().collect();
        assert_eq!(unique.len(), list.len());
    }

    #[test]
    fn candidates_strip_controlled_query_and_keep_custom_parameters() {
        let specs = generate_candidates(
            "https://host.example/api.php/provide/vod/from/xiguam3u8/at/xml/?key=abc",
            SourceFormat::Auto,
        )
        .unwrap();
        let list = urls(&specs);
        assert_eq!(
            list[0],
            (
                "https://host.example/api.php/provide/vod/from/xiguam3u8/at/xml/?key=abc".into(),
                "auto"
            )
        );
        assert!(list.contains(&(
            "https://host.example/api.php/provide/vod?key=abc".into(),
            "auto"
        )));
        assert!(list.contains(&(
            "https://host.example/api.php/provide/vod?key=abc&ac=list".into(),
            "auto"
        )));
        assert!(list.contains(&(
            "https://host.example/api.php/provide/vod/at/xml?key=abc".into(),
            "xml"
        )));
        assert!(list.contains(&(
            "https://host.example/api.php/provide/vod/from/xiguam3u8/at/xml?key=abc".into(),
            "xml"
        )));
        assert!(list.contains(&(
            "https://host.example/api.php/provide/vod/from/xiguam3u8/at/xml/?key=abc".into(),
            "xml"
        )));
        assert!(list.contains(&(
            "https://host.example/api.php/provide/vod/from/xiguam3u8/at/json?key=abc".into(),
            "json"
        )));
    }

    #[test]
    fn candidates_handle_query_at_and_trailing_slash_and_dedup() {
        let specs = generate_candidates(
            "https://host.example/provide/vod/?at=json",
            SourceFormat::Auto,
        )
        .unwrap();
        let list = urls(&specs);
        // Original keeps at=json; base strips it; dedup keeps the first occurrence.
        assert_eq!(list[0], ("https://host.example/provide/vod/?at=json".into(), "auto"));
        assert!(list.contains(&("https://host.example/provide/vod".into(), "auto")));
        assert!(list.contains(&("https://host.example/provide/vod/at/xml".into(), "xml")));

        // Same URL+format twice (input already normalized) is only listed once.
        let base_only = generate_candidates("https://host.example/provide/vod", SourceFormat::Auto).unwrap();
        let count = base_only
            .iter()
            .filter(|c| c.api == "https://host.example/provide/vod" && c.format == SourceFormat::Auto)
            .count();
        assert_eq!(count, 1);
    }

    #[test]
    fn hg_source_is_not_adapted() {
        let api = "https://fastly.jsdelivr.net/npm/hghg-src@1.0.9/hg.json";
        assert!(is_hg_api(api));
        let err = generate_candidates(api, SourceFormat::Auto).unwrap_err();
        assert!(err.contains("HG 源无需适配"), "{err}");
        assert!(!is_hg_api("https://host.example/api.php/provide/vod"));
        assert!(generate_candidates("not a url", SourceFormat::Auto).is_err());
    }

    fn candidate(url: &str, format: &str, ok: bool, search: bool, ms: u64) -> ProbeCandidate {
        ProbeCandidate {
            url: url.into(),
            format: format.into(),
            ok,
            categories: if ok { 1 } else { 0 },
            videos: if ok { 2 } else { 0 },
            search_supported: search,
            search_note: String::new(),
            ms,
            error: if ok { String::new() } else { "失败".into() },
        }
    }

    #[test]
    fn scoring_prefers_search_then_explicit_format_then_speed_then_length() {
        let items = vec![
            candidate("https://h/short", "auto", true, false, 10),
            candidate("https://h/search-long-url", "json", true, true, 90),
            candidate("https://h/fail", "json", false, false, 1),
        ];
        assert_eq!(pick_best(&items).unwrap().url, "https://h/search-long-url");

        let no_search = vec![
            candidate("https://h/auto", "auto", true, false, 5),
            candidate("https://h/json", "json", true, false, 50),
            candidate("https://h/xml-longer-url", "xml", true, false, 50),
            candidate("https://h/fail", "xml", false, false, 1),
        ];
        let best = pick_best(&no_search).unwrap();
        assert_eq!(best.url, "https://h/json");
        assert!(pick_best(&[candidate("https://h/fail", "json", false, false, 1)]).is_none());
        assert!(pick_best(&[]).is_none());
    }

    #[test]
    fn same_source_base_allows_suffix_changes_and_rejects_other_hosts_or_paths() {
        let base = "https://host.example/api.php/provide/vod";
        for variant in [
            "https://host.example/api.php/provide/vod/at/xml/",
            "https://HOST.example/api.php/provide/vod/from/testm3u8/at/json?ac=list",
            "https://host.example/api.php/provide/vod/?at=xml",
        ] {
            assert!(same_source_base(base, variant), "{variant}");
        }
        assert!(!same_source_base(base, "https://host.example/api.php/provide/vod?key=1&at=json"));
        assert!(same_source_base(
            "https://host.example/api.php/provide/vod?key=1",
            "https://host.example/api.php/provide/vod/at/xml/?key=1"
        ));
        assert!(!same_source_base(base, "https://other.example/api.php/provide/vod"));
        assert!(!same_source_base(base, "https://host.example/api.php/provide/vod2"));
        assert!(!same_source_base(base, "http://host.example/api.php/provide/vod"));
    }

    #[test]
    fn network_errors_abort_but_reachable_errors_continue() {
        assert!(is_network_error("网络错误：Connection refused"));
        assert!(is_network_error("连接超时，请检查网络或稍后重试"));
        assert!(is_network_error("读取响应失败"));
        assert!(is_network_error("网络错误：a；连接超时，请检查网络或稍后重试"));
        assert!(!is_network_error("HTTP 404"));
        assert!(!is_network_error("HTTP 500"));
        assert!(!is_network_error("未识别到 JSON 或 XML 视频列表"));
        assert!(!is_network_error("已选 XML，实际返回 JSON，请检查地址或改为自动识别"));
        assert!(!is_network_error("HTTP 500；连接超时，请检查网络或稍后重试"));
        assert!(!is_network_error(""));
        assert!(!over_budget(Duration::from_secs(29)));
        assert!(over_budget(Duration::from_secs(30)));
        assert!(over_budget(Duration::from_secs(31)));
    }

    #[tokio::test]
    async fn unreachable_host_aborts_remaining_candidates_quickly() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let started = Instant::now();
        let report = probe_source_urls(
            &format!("http://127.0.0.1:{port}/api.php/provide/vod"),
            "auto",
        )
        .await
        .unwrap();
        assert!(report.best.is_none());
        assert_eq!(report.candidates.len(), 1, "{:?}", report.candidates);
        assert!(report.message.contains("所有候选接口都无法列出影片"), "{}", report.message);
        assert!(
            report.message.contains("网络错误")
                || report.message.contains("连接超时")
                || report.message.contains("读取响应失败"),
            "{}",
            report.message
        );
        assert!(started.elapsed() < Duration::from_secs(10), "{:?}", started.elapsed());
    }

    #[test]
    fn extract_lines_keeps_valid_unique_names_up_to_two() {
        assert_eq!(
            extract_lines("xiguam3u8$$$bad-line$$$other_line$$$third"),
            vec!["xiguam3u8", "other_line"]
        );
        assert!(extract_lines("").is_empty());
        assert!(extract_lines("$$$ --- $$$").is_empty());
    }
}
