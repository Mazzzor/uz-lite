use crate::cache::TtlCache;
use crate::model::{Episode, PlayLine, Source, SourceFormat, Vod, VodClass, VodView};
use crate::parse;
use once_cell::sync::OnceCell;
use reqwest::Client;
use std::time::Duration;

/// 列表页缓存：5 分钟 TTL，最多 64 个键（首页/各分类/各搜索词）
/// 命中时延迟从「网络往返」降到「内存读取」
static LIST_CACHE: OnceCell<TtlCache<String, Vec<VodView>>> = OnceCell::new();

/// 详情缓存：10 分钟（详情内容变化慢）
static DETAIL_CACHE: OnceCell<TtlCache<String, Vod>> = OnceCell::new();

fn list_cache() -> &'static TtlCache<String, Vec<VodView>> {
    LIST_CACHE.get_or_init(|| TtlCache::new(Duration::from_secs(300), 64))
}

fn detail_cache() -> &'static TtlCache<String, Vod> {
    DETAIL_CACHE.get_or_init(|| TtlCache::new(Duration::from_secs(600), 128))
}

/// 源列表变更时清空缓存（否则新源配置不生效）
pub fn invalidate_caches() {
    list_cache().clear();
    detail_cache().clear();
    crate::health::reset();
    SEARCH_UNSUPPORTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    // 分类探测结果也要清：用户改了源地址后 pid 布局、可用分类都可能变
    if let Ok(mut m) = type_param_cache().lock() {
        m.clear();
    }
    if let Ok(mut m) = type_alive_cache().lock() {
        m.clear();
    }
}

/// 单源列表请求的缓存键
fn list_key(src: &Source, ac: &str, extra: &[(&str, &str)]) -> String {
    let mut k = String::with_capacity(64);
    k.push_str(&src.name);
    k.push('|');
    k.push_str(src.format.label());
    k.push('|');
    k.push_str(&src.api);
    k.push('|');
    k.push_str(ac);
    for (a, b) in extra {
        k.push('|');
        k.push_str(a);
        k.push('=');
        k.push_str(b);
    }
    k
}

/// 采集接口的 HTTP 通道由 `crate::net` 决定：跟随 Windows 系统代理，
/// 首选通道失败再回退另一条（详见 `net.rs` 顶部的可达性实测表）。
///
/// 注意：**不能**直接用 `Client::new()` —— reqwest 默认读 `HTTPS_PROXY`
/// 环境变量，本机该变量被别的进程污染成 10014，通不了图床/部分源。

// Preserve unrelated query parameters (including their original escaping).
// An explicit format controls both the macCMS request and the response parser.
fn build_url(src: &Source, pairs: &[(&str, &str)]) -> Result<url::Url, String> {
    let mut url = url::Url::parse(src.api.trim()).map_err(|_| "无效的采集地址")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("仅支持 HTTP 和 HTTPS".into());
    }
    url.set_fragment(None);
    let explicit = src.format != SourceFormat::Auto;
    let path = url.path().to_owned();
    let trimmed = path.trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    let in_path = lower.ends_with("/at/xml") || lower.ends_with("/at/json");
    let format = src.format.label().to_ascii_lowercase();
    if explicit && in_path {
        let start = trimmed.rfind('/').unwrap() + 1;
        url.set_path(&format!(
            "{}{}{}",
            &trimmed[..start],
            format,
            &path[trimmed.len()..]
        ));
    }
    let mut had_at = false;
    let original = url.query().unwrap_or("").to_owned();
    let mut query = Vec::new();
    for part in original.split('&').filter(|part| !part.is_empty()) {
        let key = part.split('=').next().unwrap_or("");
        if explicit && key.eq_ignore_ascii_case("at") {
            had_at = true;
            continue;
        }
        // A pasted result URL must not constrain other catalog operations.
        if ["ac", "pg", "wd", "ids", "t", "type_id"].iter().any(|k| key.eq_ignore_ascii_case(k)) {
            continue;
        }
        if !pairs.iter().any(|(k, _)| key.eq_ignore_ascii_case(k)) {
            query.push(part.to_owned());
        }
    }
    if explicit && !in_path && (had_at || lower.contains("/provide/vod")) {
        query.push(format!("at={format}"));
    }
    for (k, v) in pairs {
        query.push(format!("{}={}", k, url_encode(v)));
    }
    url.set_query(Some(&query.join("&")));
    Ok(url)
}

pub(crate) const NO_SEARCH: &str = "暂不支持搜索";

struct ResponseBody {
    format: SourceFormat,
    bytes: Vec<u8>,
}

impl ResponseBody {
    fn parse(expected: SourceFormat, mut bytes: Vec<u8>) -> Result<Self, String> {
        if bytes.starts_with(b"\xef\xbb\xbf") {
            bytes.drain(..3);
        }
        let head = bytes.trim_ascii_start();
        if head.len() < 100
            && matches!(
                std::str::from_utf8(head.trim_ascii()).ok(),
                Some("暂不支持搜索" | "不支持搜索" | "搜索功能已关闭" | "暂未开放搜索")
            )
        {
            return Err(NO_SEARCH.to_owned());
        }
        let detected = match head.first() {
            Some(b'{') => SourceFormat::Json,
            Some(b'<')
                if head
                    .get(..5)
                    .is_some_and(|s| s.eq_ignore_ascii_case(b"<html"))
                    || head
                        .get(..9)
                        .is_some_and(|s| s.eq_ignore_ascii_case(b"<!doctype")) =>
            {
                return Err("接口返回网页，不是视频列表，请检查采集地址".into());
            }
            Some(b'<') => SourceFormat::Xml,
            None => return Err("接口返回了空内容".into()),
            _ => return Err("未识别到 JSON 或 XML 视频列表".into()),
        };
        if expected != SourceFormat::Auto && detected != expected {
            return Err(format!(
                "已选 {}，实际返回 {}，请检查地址或改为自动识别",
                expected.label(),
                detected.label()
            ));
        }
        Ok(Self {
            format: detected,
            bytes,
        })
    }
}

fn retryable_detail(error: &str) -> bool {
    error.split('；').all(|e| {
        matches!(e, "读取响应失败" | "接口返回了空内容")
            || e.starts_with("网络错误")
            || e.starts_with("连接超时")
            || matches!(e.strip_prefix("HTTP ").and_then(|s| s.split_whitespace().next()),
                        Some("408" | "500" | "502" | "503" | "504"))
    })
}

// Retry transient failures once per operation, not permanent HTTP failures.
async fn fetch_source_retry(src: &Source, pairs: &[(&str, &str)]) -> Result<ResponseBody, String> {
    match fetch_source(src, pairs).await {
        Err(e) if retryable_detail(&e) => {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            fetch_source(src, pairs).await
        }
        other => other,
    }
}

/// 在详情列表里按 id 找目标影片（macCMS 的 vod_id 可能是数字或字符串）。
fn pick_detail(mut items: Vec<Vod>, id: &str) -> Option<Vod> {
    items.drain(..).find(|v| match &v.vod_id {
        serde_json::Value::String(s) => s == id,
        serde_json::Value::Number(n) => n.to_string() == id,
        _ => false,
    })
}

async fn fetch_source(src: &Source, pairs: &[(&str, &str)]) -> Result<ResponseBody, String> {
    let url = build_url(src, pairs)?;
    let target = url.as_str();
    let mut errors: Vec<String> = Vec::new();
    // 候选顺序：系统代理启用时为 [代理, 直连]，否则 [直连]
    for ch in crate::net::channels_for(target) {
        match fetch_once(&ch.client, target, src.format).await {
            Ok(body) => {
                crate::net::note_channel(target, ch.proxied);
                return Ok(body);
            }
            Err(e) if e == NO_SEARCH => return Err(e),
            Err(e) => errors.push(e),
        }
    }
    Err(if errors.is_empty() {
        "网络错误".to_string()
    } else {
        errors.join("；")
    })
}

async fn fetch_once(cli: &Client, url: &str, format: SourceFormat) -> Result<ResponseBody, String> {
    let response = cli
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "连接超时，请检查网络或稍后重试".to_string()
            } else {
                format!("网络错误：{}", e.without_url())
            }
        })?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let bytes = response.bytes().await.map_err(|_| "读取响应失败")?;
    ResponseBody::parse(format, bytes.to_vec())
}

fn parse_detail(body: &ResponseBody) -> Result<Vec<Vod>, String> {
    if body.format == SourceFormat::Xml {
        let r = crate::xmlapi::parse_list(&body.bytes)?;
        return Ok(r.items.into_iter().map(xml_vod_to_vod).collect());
    }
    #[derive(serde::Deserialize)]
    struct DetailPage {
        #[serde(default, deserialize_with = "crate::parse::null_vec")]
        list: Vec<Vod>,
        #[serde(default)] code: serde_json::Value,
        #[serde(default)] msg: serde_json::Value,
        #[serde(default)] message: serde_json::Value,
    }
    let page = serde_json::from_slice::<DetailPage>(&body.bytes)
        .map_err(|e| format!("JSON 详情解析失败：{e}"))?;
    if page.list.is_empty() {
        let code = page.code.as_str().map(str::to_owned).unwrap_or_else(|| page.code.to_string());
        let message = [&page.msg, &page.message].into_iter()
            .filter_map(|v| v.as_str()).map(str::trim).find(|v| !v.is_empty());
        if !matches!(code.as_str(), "1" | "200" | "true") {
            if let Some(msg) = message {
                return Err(format!("接口提示：{}", msg.chars().take(120).collect::<String>()));
            }
            if !page.code.is_null() {
                return Err(format!("接口返回错误码：{}", code.chars().take(32).collect::<String>()));
            }
        }
    }
    Ok(page.list)
}

/// XML 条目 → 统一 Vod 结构（字段一一对应）
fn xml_vod_to_vod(v: crate::xmlapi::XmlVod) -> Vod {
    Vod {
        vod_id: serde_json::Value::String(v.id),
        vod_name: v.name,
        vod_pic: v.pic,
        vod_remarks: v.remarks,
        type_name: v.type_name,
        vod_year: v.year,
        vod_area: v.area,
        vod_lang: v.lang,
        vod_director: v.director,
        vod_actor: v.actor,
        vod_content: v.content,
        vod_play_from: v.play_from,
        vod_play_url: v.play_url,
        vod_douban_score: String::new(),
    }
}

/// 列表解析的统一结果（屏蔽 JSON / XML 差异）
struct CardsPage {
    items: Vec<VodView>,
    total: u64,
    pagecount: u64,
}

/// 统一解析列表响应：自动识别 JSON / XML
///
/// ## 为什么要分流（2026-12-14）
///
/// 绝大多数 macCMS 源返回 JSON，但带 `at/xml` 参数的源
/// （如 `https://caiji.xgzyapi.com/api.php/provide/vod/from/xiguam3u8/at/xml/`）
/// 只返回 XML。旧代码一律走 `serde_json`，遇到 XML 直接失败，
/// 表现为「源测速失败 / 首页空白 / 分类打不开」，但接口本身是好的。
///
/// 分流放在这一层，首页、搜索、分类浏览、测速、详情全部自动生效。
fn parse_cards(src_name: &str, body: &ResponseBody, limit: usize) -> Result<CardsPage, String> {
    let b = &body.bytes;
    if body.format == SourceFormat::Xml {
        let r = crate::xmlapi::parse_list(b)?;
        let mut items = Vec::with_capacity(r.items.len().min(limit));
        for v in r
            .items
            .into_iter()
            .filter(|v| !v.id.is_empty() && !crate::adfilter::blocked(&v.type_name))
            .take(limit)
        {
            items.push(VodView {
                id: v.id,
                name: v.name,
                pic: v.pic,
                remarks: v.remarks,
                type_name: v.type_name,
                year: v.year,
                source: src_name.to_string(),
            });
        }
        return Ok(CardsPage {
            items,
            total: r.total,
            pagecount: r.pagecount,
        });
    }

    let parsed = parse::parse_list(b).map_err(|e| format!("解析错误: {}", e))?;
    let mut items = Vec::with_capacity(parsed.list.len().min(limit));
    for c in parsed
        .list
        .into_iter()
        .filter(|c| !c.id.is_empty() && !crate::adfilter::blocked(&c.type_name))
        .take(limit)
    {
        items.push(VodView {
            id: c.id,
            // into_owned：无转义时仍是一次分配，有转义时复用已分配的内存
            name: c.name.into_owned(),
            pic: c.pic.into_owned(),
            remarks: c.remarks.into_owned(),
            type_name: c.type_name.into_owned(),
            year: c.year.into_owned(),
            source: src_name.to_string(),
        });
    }
    Ok(CardsPage {
        items,
        total: parsed.total,
        pagecount: parsed.pagecount,
    })
}

/// 列表页精简解析：只取 6 个字段 + 零拷贝借用
/// 相比全字段解析，实测吞吐约 2.5x（见 OPTIMIZE.md）
/// 带 TTL 缓存：命中时零网络开销
///
/// ## 为什么固定用 ac=videolist 而不是 ac=list（E2，2026-12-13 实测）
///
/// mac CMS 的 `ac=list` 是**精简索引**，不返回 `vod_pic` / `vod_year`：
///   360 源 ac=list    → 20 条，pic 字段 0 条，7064 字节
///   360 源 ac=videolist → 20 条，pic 字段 20 条，89302 字节
/// 旧代码用 ac=list，导致**所有卡片都没有封面**，首页/搜索只剩文字。
/// videolist 单页体积更大（约 12x），但换来封面+年份，且解析走零拷贝借用、
/// 结果进 TTL 缓存，重复访问零网络开销——这个取舍是对的。
async fn fetch_cards(
    src: &Source,
    ac: &str,
    extra: &[(&str, &str)],
    limit: usize,
) -> Result<Vec<VodView>, String> {
    let key = list_key(src, ac, extra);
    if let Some(mut hit) = list_cache().get(&key) {
        hit.truncate(limit);
        return Ok(hit);
    }

    // 统一升级为 videolist：list 模式缺封面字段，无法用于卡片渲染
    let ac_real = if ac == "list" { "videolist" } else { ac };
    let mut pairs: Vec<(&str, &str)> = vec![("ac", ac_real)];
    pairs.extend_from_slice(extra);
    let b = fetch_source(src, &pairs).await?;
    if b.format == SourceFormat::Json && extra.iter().any(|(k, _)| *k == "wd") {
        #[derive(serde::Deserialize)]
        struct Status {
            #[serde(default)] msg: serde_json::Value,
            #[serde(default)] message: serde_json::Value,
        }
        if let Ok(status) = serde_json::from_slice::<Status>(&b.bytes) {
            for msg in [&status.msg, &status.message].into_iter().filter_map(|s| s.as_str()) {
                if matches!(msg.trim(), "暂不支持搜索" | "不支持搜索" | "搜索功能已关闭" | "暂未开放搜索") {
                    return Err(NO_SEARCH.into());
                }
            }
        }
    }
    let page = parse_cards(&src.name, &b, limit)?;
    // 缓存完整结果（未截断前的 limit 结果，足够复用）
    list_cache().put(key, page.items.clone());
    Ok(page.items)
}

/// 单源分类分页浏览的结果
///
/// 分类浏览必须绑定单个源：`type_id=1` 在不同源里含义完全不同
/// （360 源是「电影」，别的源可能是「连续剧」），聚合多源会混出一堆不相干内容。
pub struct BrowsePage {
    pub items: Vec<VodView>,
    /// 总条数（源没给就是 0）
    pub total: u64,
    /// 总页数（源没给就是 0，前端据此决定「下一页」是否可点）
    pub pagecount: u64,
    pub page: u32,
    pub error: String,
}

/// 按分类拉取某源的一页数据（不走列表缓存：分页浏览每页内容都不同，
/// 缓存只会白占内存，且翻回去时用户期待看到最新数据）
/// 分类参数名的候选列表，按常见程度排序。
///
/// ## 为什么需要探测（2026-12-14 实测）
///
/// 苹果 CMS 系接口的分类参数名并不统一。实测四个源（360zyzz、百度云、
/// 最大、wujin）**全部忽略 `type_id`**：不管传什么值都返回同一份全量列表
/// （total 与首个 vod_id 完全相同）。而 360 源认的是 `t`——
/// `t=6` 返回 3871 部、`t=7` 返回 4080 部，`type_id=6` 却仍是 76942 部。
///
/// 症状就是「点所有分类内容都一样」，且不报错，极难从日志看出。
///
/// 探测方法：对同一个分类 id 分别用各候选参数名请求，比较返回的
/// 首条 vod_id 与总数。只有「与基线不同」的参数名才算有效——
/// 这样能同时排除「参数名被忽略」和「参数名有效但该分类恰好为空」。
const TYPE_PARAM_CANDIDATES: &[&str] = &["type_id", "t", "type", "tid", "class"];

type SourceKey = (String, String, SourceFormat);

fn source_key(src: &Source) -> SourceKey {
    (src.name.clone(), src.api.clone(), src.format)
}

/// 同一源切换格式后，旧任务不能污染新格式的分类探测结果。
///
/// 用 (name, api) 而不是只用 name：用户可能改源地址，改了就要重探。
fn type_param_cache()
-> &'static std::sync::Mutex<std::collections::HashMap<SourceKey, &'static str>> {
    static C: once_cell::sync::OnceCell<
        std::sync::Mutex<std::collections::HashMap<SourceKey, &'static str>>,
    > = once_cell::sync::OnceCell::new();
    C.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// 一次列表请求的「特征值」：首条 vod_id + 总数。
///
/// 只比首条 id 不够：某些源会按热度排序，两个分类的首条可能撞车；
/// 只比总数也不够：翻页源的总数可能被截断。两者一起比最稳。
#[derive(PartialEq, Eq, Debug, Clone, Default)]
struct ProbeSig {
    first: String,
    total: u64,
}

impl ProbeSig {
    fn is_empty(&self) -> bool {
        self.first.is_empty() && self.total == 0
    }

    /// 该分类是否「点进去真的有片子」。
    ///
    /// ## 必须看 `first`，不能看 `total`
    ///
    /// 实测（2026-12-14，wujin 源）：`t=3`（父分类「综艺」）返回
    /// `total:2` 但 `list:[]`——total 是分类下影片总数，list 却是空的。
    /// 只看 `total > 0` 会把它判成「有数据」，于是这个父分类被保留在
    /// 列表里，用户点进去看到一片空白。
    ///
    /// 所以判据只能是「本次响应里真有卡片」。`total` 完全不可信：
    /// 它和当前页是否有内容是两件事。
    fn has_items(&self) -> bool {
        !self.first.is_empty()
    }
}

async fn probe_sig(src: &Source, pairs: &[(&str, &str)]) -> Option<ProbeSig> {
    let b = fetch_source(src, pairs).await.ok()?;
    let p = parse_cards(&src.name, &b, 1).ok()?;
    Some(ProbeSig {
        first: p.items.first().map(|v| v.id.to_string()).unwrap_or_default(),
        total: p.total,
    })
}

/// 取该源有效的分类参数名。
///
/// 有缓存直接用；没有就探测一次并缓存。探测失败（网络错误等）
/// 退回 `type_id`——那是 CMS 标准写法，多数源都认。
///
/// ## 探测必须用「子分类 id」，不能用固定的 `"1"`
///
/// 2026-12-14 实测 360 源：`t=1` 是父分类「电影」，返回
/// `total:0, list:[]`；`t=6` 才是子分类「动作片」，返回 3871 部。
/// 早期版本用 `probe_id="1"` 且要求「返回非空」，于是 `t` 被判为无效，
/// 探测失败、退回 `type_id`，症状就是「点所有分类内容都一样」。
///
/// 现在改成：优先取 `type_pid > 0` 的子分类做探针；判据也放宽为
/// 「与基线不同」——空列表也算不同（空列表同样证明参数名被源站认了）。
///
/// ## 探测请求用 `ac=list` 而不是 `ac=videolist`
///
/// 实测两者都认分类参数，但 `ac=list` 的响应小一个数量级
/// （360 源：6.5KB vs 52KB）。探测要打十几次请求，用轻的省带宽也省时间。
async fn resolve_type_param(src: &Source) -> &'static str {
    let key = source_key(&src);
    if let Some(p) = type_param_cache()
        .lock()
        .ok()
        .and_then(|m| m.get(&key).copied())
    {
        return p;
    }

    // 基线：不带任何分类参数，拿到「全量列表」的特征值
    let Some(baseline) = probe_sig(src, &[("ac", "list"), ("pg", "1")]).await else {
        return "type_id";
    };
    if baseline.is_empty() {
        return "type_id";
    }

    // 探针 id：子分类优先（父分类查出来常是空），没有子分类才退回第一个
    let cls = try_classes(src).await.unwrap_or_default();
    let mut probes: Vec<String> = Vec::with_capacity(2);
    let as_str = |v: &serde_json::Value| -> String {
        match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            _ => String::new(),
        }
    };
    let is_child = |c: &VodClass| -> bool {
        let p = as_str(&c.type_pid);
        !p.is_empty() && p != "0"
    };
    for c in cls.iter().filter(|c| is_child(c)) {
        let id = as_str(&c.type_id);
        if !id.is_empty() {
            probes.push(id);
        }
        if probes.len() >= 2 {
            break;
        }
    }
    if probes.is_empty() {
        // 源不给父子关系：退回第一个分类；连分类都没有就用 "1"
        probes.push(
            cls.first()
                .map(|c| as_str(&c.type_id))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "1".to_string()),
        );
    }

    for cand in TYPE_PARAM_CANDIDATES {
        for pid in &probes {
            let pairs = [("ac", "list"), ("pg", "1"), (*cand, pid.as_str())];
            let Some(sig) = probe_sig(src, &pairs).await else { continue };
            // 与基线不同 = 该参数名真的被源站认了。
            // 注意：空列表也算「不同」——它证明参数名生效，只是该分类没数据。
            if sig != baseline {
                if let Ok(mut m) = type_param_cache().lock() {
                    m.insert(key, cand);
                }
                return cand;
            }
        }
    }

    // 全部候选都无效：源站可能不支持分类过滤。缓存 type_id 避免每次重探
    if let Ok(mut m) = type_param_cache().lock() {
        m.insert(key, "type_id");
    }
    "type_id"
}

/// 诊断用：直接暴露探测结果（`cargo run --bin probe_cat` 用）。
///
/// 生产代码不要调这个——它会在缓存未命中时打网络请求。
pub async fn resolve_type_param_pub(src: &Source) -> &'static str {
    resolve_type_param(src).await
}

/// 诊断用：拿一次请求的「首条 id + 总数」特征值。
pub async fn probe_sig_pub(src: &Source, pairs: &[(&str, &str)]) -> Option<(String, u64)> {
    probe_sig(src, pairs).await.map(|s| (s.first, s.total))
}

/// 「分类是否有数据」的学习结果缓存：(源名, api) → 分类 id → 是否有数据。
///
/// 用 `Option<bool>` 三态而不是只有「有数据的集合」：
///   - `Some(true)`  实测有数据
///   - `Some(false)` 实测为空
///   - 不在表里      还没探过
///
/// ## 为什么需要这个（2026-12-14 实测）
///
/// 分类接口给的分类列表**不等于**有数据的分类：
///
/// | 源 | 分类总数 | 有数据 | 分类接口是否给 pid |
/// |---|---|---|---|
/// | 360 / 360zy | 51 | 44 | 给（`pid=0` 是父分类） |
/// | hhzy | 48 | 44 | 给 |
/// | 百度云 | 54 | 26 | **不给** |
/// | 最大 | 59 | ? | **不给** |
/// | wujin | 63 | ? | **不给** |
///
/// 360 系靠 `pid>0` 能筛出子分类；百度云/最大/wujin 三个源只给
/// `{type_id, type_name}`，没有层级字段，前端无从判断哪个能点。
/// 用户点到空分类就看到一片空白，体验等同 bug。
fn type_alive_cache() -> &'static std::sync::Mutex<
    std::collections::HashMap<SourceKey, std::collections::HashMap<String, bool>>,
> {
    static C: once_cell::sync::OnceCell<
        std::sync::Mutex<
            std::collections::HashMap<SourceKey, std::collections::HashMap<String, bool>>,
        >,
    > = once_cell::sync::OnceCell::new();
    C.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// 记录一次实测结果：`type_id` 在 `src` 上有没有数据。
///
/// 由 `browse()` 在每次真实请求后回写——**这是最廉价、最准的学习方式**：
/// 用户点了一个分类，我们本来就知道这次请求的结果，顺手记下来，
/// 不需要额外的探测请求。用户点过一遍之后，分类列表就自动收敛到
/// 「只显示有数据的」。
fn learn_type_alive(src: &Source, type_id: &str, alive: bool) {
    if type_id.is_empty() {
        return;
    }
    let key = source_key(&src);
    if let Ok(mut m) = type_alive_cache().lock() {
        m.entry(key).or_default().insert(type_id.to_string(), alive);
    }
}

/// 后台探测的并发上限。
///
/// 实测（2026-12-14，百度云 54 个分类，`ac=list`）：
///
/// | 并发 | 墙钟 | 429 |
/// |---|---|---|
/// | 4 | 13.1s | 0 |
/// | 8 | 7.2s | 0 |
/// | 12 | 5.1s | 0 |
/// | 24 | 2.8s | **大量 429** |
///
/// 串行连打 54 个请求同样零 429，说明源站限的是**并发速率**而非总量。
/// 这里取 4：后台任务，慢一点无所谓，但绝不能把用户的浏览请求挤成 429。
const TYPE_PROBE_CONCURRENCY: usize = 4;

/// 首屏同步探测的分类个数上限。
///
/// ## 为什么首屏必须同步探一点（2026-12-14 实测）
///
/// 纯后台探测有个致命时序问题：用户第一次进分类页时学习缓存是空的，
/// 于是看到的是**未经过滤的全量分类**。实测 wujin 源分类列表开头就是
/// `电影 / 连续剧 / 综艺 / 动漫 / 资讯` 五个父分类，全部返回空列表——
/// 用户点第一个就吃到空白页，观感等同「分类功能坏了」。
///
/// ## 为什么只探前 12 个
///
/// 实测四个源（360 / hhzy / 百度云 / wujin）的父分类都排在列表最前面
/// （id 1~5），前 12 个足够覆盖。并发 4 时约 1.5 秒，用户能接受；
/// 探全部 63 个要 15 秒以上，首屏会明显卡顿。
///
/// 剩下的分类交给后台，用户逛一圈之后就全收敛了。
const SYNC_PROBE_LIMIT: usize = 12;

/// 后台把该源所有分类探一遍，结果写入 `type_alive_cache`。
///
/// 不阻塞调用方：`tokio::spawn` 出去，失败了就算了（下次再探）。
/// 目的不是「立刻筛干净」，而是「用过一次之后就干净了」。
fn spawn_probe_alive(src: Source, ids: Vec<String>) {
    if ids.is_empty() {
        return;
    }
    // 只探还没学过的，避免重复打网络
    let key = source_key(&src);
    let known: std::collections::HashMap<String, bool> = type_alive_cache()
        .lock()
        .ok()
        .and_then(|m| m.get(&key).cloned())
        .unwrap_or_default();
    let todo: Vec<String> = ids.into_iter().filter(|id| !known.contains_key(id)).collect();
    if todo.is_empty() {
        return;
    }

    tokio::spawn(async move {
        let param = resolve_type_param(&src).await;
        for chunk in todo.chunks(TYPE_PROBE_CONCURRENCY) {
            let futs = chunk.iter().map(|id| {
                let src = &src;
                async move {
                    let pairs = [("ac", "list"), ("pg", "1"), (param, id.as_str())];
                    let sig = probe_sig(src, &pairs).await;
                    (id.clone(), sig)
                }
            });
            for (id, sig) in futures::future::join_all(futs).await {
                // 只记录「确定有 / 确定空」；请求失败的留给下次，
                // 不把失败当空——那会把有数据的分类误删掉。
                if let Some(s) = sig {
                    let alive = s.has_items();
                    learn_type_alive(&src, &id, alive);
                }
            }
        }
    });
}

/// 同步探测前 `SYNC_PROBE_LIMIT` 个分类（首屏用）。
///
/// 只探开头这一段，因为父分类都在最前面。探测结果直接写进学习缓存，
/// 返回值是「本次探到的结果」，调用方据此过滤。
async fn probe_alive_blocking(src: &Source, ids: &[String]) {
    if ids.is_empty() {
        return;
    }
    let param = resolve_type_param(src).await;
    for chunk in ids.chunks(TYPE_PROBE_CONCURRENCY) {
        let futs = chunk.iter().map(|id| async move {
            let pairs = [("ac", "list"), ("pg", "1"), (param, id.as_str())];
            let sig = probe_sig(src, &pairs).await;
            (id.clone(), sig)
        });
        for (id, sig) in futures::future::join_all(futs).await {
            if let Some(s) = sig {
                let alive = s.has_items();
                learn_type_alive(src, &id, alive);
            }
        }
    }
}

/// 取该源「能点出数据」的分类列表。
///
/// 三级策略，从零成本到有成本：
///   1. **pid 过滤**（零成本）：有 `type_pid` 的源直接只留子分类。
///      360 / 360zy / hhzy 走这条，父分类（电影/连续剧）一次干掉。
///   2. **已学结果过滤**（零成本）：用户点过的分类，`browse()` 已经
///      把结果回写了，这里直接筛掉已知为空的。
///   3. **后台探测**（不阻塞）：对还没学过的分类 spawn 一个低频后台
///      探测任务。本次调用不等它，下次进来就干净了。
///
/// 这个顺序保证：首屏永远立即返回，且用着用着分类列表自己变干净。
pub async fn live_classes(src: &Source) -> Vec<VodClass> {
    let cls = classes(src).await;
    if cls.is_empty() {
        return cls;
    }

    let as_str = |v: &serde_json::Value| -> String {
        match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            _ => String::new(),
        }
    };

    // 第一级：pid。只要源里出现过非零 pid，就认为它有父子层级，
    // 父分类一律不留（实测父分类查出来都是空列表）。
    let has_hierarchy = cls.iter().any(|c| {
        let p = as_str(&c.type_pid);
        !p.is_empty() && p != "0"
    });
    let pid_filtered: Vec<VodClass> = if has_hierarchy {
        cls.iter()
            .filter(|c| {
                let p = as_str(&c.type_pid);
                !p.is_empty() && p != "0"
            })
            .cloned()
            .collect()
    } else {
        cls.clone()
    };
    // pid 过滤把分类全干掉说明该源 pid 语义和预期不同，退回不过滤
    let base = if pid_filtered.is_empty() {
        cls.clone()
    } else {
        pid_filtered
    };

    let key = source_key(&src);
    let known = type_alive_cache()
        .lock()
        .ok()
        .and_then(|m| m.get(&key).cloned())
        .unwrap_or_default();

    // 首屏同步探开头一段：父分类都排在列表最前面，不先探掉的话
    // 用户第一次进来就会点到空分类（实测 wujin 开头 5 个全是父分类）。
    // 只探还没学过的，探过的不重复打网络。
    if !has_hierarchy {
        let head: Vec<String> = base
            .iter()
            .map(|c| as_str(&c.type_id))
            .filter(|id| !id.is_empty() && !known.contains_key(id))
            .take(SYNC_PROBE_LIMIT)
            .collect();
        if !head.is_empty() {
            probe_alive_blocking(src, &head).await;
        }
    }

    // 同步探测可能刚写入新结果，重新读一遍
    let known = type_alive_cache()
        .lock()
        .ok()
        .and_then(|m| m.get(&key).cloned())
        .unwrap_or_default();

    // 第二级：已知为空的筛掉。未知的（不在表里）先留着——
    // 没有证据就不要删，否则可能把有数据的分类藏起来。
    let filtered: Vec<VodClass> = base
        .iter()
        .filter(|c| known.get(&as_str(&c.type_id)).copied() != Some(false))
        .cloned()
        .collect();
    let out = if filtered.is_empty() { base.clone() } else { filtered };

    // 第三级：还有没学过的分类就后台补探，不阻塞本次返回
    if !has_hierarchy {
        let unknown: Vec<String> = out
            .iter()
            .map(|c| as_str(&c.type_id))
            .filter(|id| !id.is_empty() && !known.contains_key(id))
            .collect();
        if !unknown.is_empty() {
            spawn_probe_alive(src.clone(), unknown);
        }
    }

    out
}

pub async fn browse(src: &Source, type_id: &str, page: u32) -> BrowsePage {
    let pg = page.max(1).to_string();
    let param = resolve_type_param(src).await;
    let pairs: Vec<(&str, &str)> = vec![("ac", "videolist"), (param, type_id), ("pg", &pg)];
    let t = std::time::Instant::now();
    let parsed = match fetch_source(src, &pairs)
        .await
        .and_then(|body| parse_cards(&src.name, &body, usize::MAX))
    {
        Ok(p) => p,
        Err(e) => {
            crate::health::record_fail(&src.name, &e);
            // 请求失败（含 429）**不写学习缓存**：失败不代表分类是空的。
            // 把限流当成「空分类」会把有数据的分类从列表里误删，
            // 用户再也点不回来——这是最坏的一类假绿。
            //
            // 429 单独翻译成人话：源站限流是「稍等几秒再试」就能解决的，
            // 直接把 `HTTP 429 Too Many Requests` 甩给用户等于没说。
            let msg = if crate::health::is_rate_limited(&e) {
                "源站请求太频繁，稍等几秒再点「重新加载」".to_string()
            } else {
                e
            };
            return BrowsePage {
                items: vec![],
                total: 0,
                pagecount: 0,
                page: page.max(1),
                error: msg,
            };
        }
    };
    crate::health::record_ok(&src.name, t.elapsed().as_millis() as i64);
    // 顺手学习：这次请求成功返回了，就能确定该分类有没有数据。
    // 零额外请求，用户点过一遍后分类列表自动收敛到「只有有数据的」。
    //
    // 判据只看 items 是否非空，不看 total：实测 wujin 的父分类
    // 「综艺」返回 `total:2, list:[]`，按 total 判断会把它当成有数据。
    if let Some(alive) = category_evidence(page, !parsed.items.is_empty()) {
        learn_type_alive(src, type_id, alive);
    }
    BrowsePage {
        items: parsed.items,
        total: parsed.total,
        pagecount: parsed.pagecount,
        page: page.max(1),
        error: String::new(),
    }
}

// 翻过末页不代表整个分类为空；只有首页空结果可以作负面证据。
fn category_evidence(page: u32, has_items: bool) -> Option<bool> {
    (page <= 1 || has_items).then_some(has_items)
}

/// 并发采集所有启用源，返回精简卡片（按源标注），失败源跳过
/// 走轻量解析路径（仅 6 字段 + 零拷贝）+ TTL 缓存
///
/// E5：熔断中的源直接跳过，不再白等 4~8 秒超时
pub async fn aggregate(
    sources: &[Source],
    ac: &str,
    extra: &[(&str, &str)],
    limit: usize,
) -> Vec<VodView> {
    let mut tasks = Vec::with_capacity(sources.len());
    for s in sources.iter().filter(|s| s.enabled) {
        // 熔断跳过：该源连续失败 3 次，5 分钟内不再请求
        if crate::health::is_tripped(&s.name) {
            continue;
        }
        let src = s.clone();
        let ac = ac.to_string();
        let extra_owned: Vec<(String, String)> = extra
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
        tasks.push(async move {
            let extra_ref: Vec<(&str, &str)> = extra_owned
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect();
            let t = std::time::Instant::now();
            match fetch_cards(&src, &ac, &extra_ref, limit).await {
                Ok(v) => {
                    crate::health::record_ok(&src.name, t.elapsed().as_millis() as i64);
                    v
                }
                Err(e) => {
                    if extra_ref.iter().any(|(k, _)| *k == "wd") {
                        if e == NO_SEARCH {
                            mark_no_search(&src);
                        } else {
                            crate::health::record_search_fail(&src.name, &e);
                        }
                    } else {
                        crate::health::record_fail(&src.name, &e);
                    }
                    Vec::new()
                }
            }
        });
    }
    let results = futures::future::join_all(tasks).await;
    let mut out = Vec::new();
    for cards in results {
        out.extend(cards);
    }
    out
}

/// 并发搜索：所有源并行 wd= 搜索，聚合同名结果
///
/// ## 两层过滤（E4，2026-12-13 实测）
///
/// 1. **参数**：`ac=search` 是精简索引（无封面），故统一走 `ac=videolist&wd=`。
/// 2. **结果本地校验**：部分源**忽略 wd 参数直接返回全量列表**。
///    实测「最大」源 wd=流浪地球 返回 20 条、命中 0 条（全是「现在就出发」之类）；
///    「wujin」源同样。若不过滤，搜「流浪地球」会出现一堆无关影片。
///    本地过滤无关条目；仅当零命中且整批复现首页时暂时跳过这个源。
pub async fn search(sources: &[Source], wd: &str) -> Vec<VodView> {
    let kw = wd.trim().to_lowercase();

    // 跳过已确认不支持搜索的源
    let usable: Vec<Source> = {
        let bad = search_unsupported(sources);
        sources
            .iter()
            .filter(|s| s.enabled && !bad.contains(&s.name))
            .cloned()
            .collect()
    };
    if usable.is_empty() {
        return vec![];
    }

    let all = aggregate(&usable, "videolist", &[("wd", wd)], 30).await;

    // 按源统计「返回条数」与「关键词命中条数」
    let mut returned: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut matched: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out = Vec::with_capacity(all.len());
    for v in all {
        *returned.entry(v.source.clone()).or_insert(0) += 1;
        if kw.is_empty() || v.name.to_lowercase().contains(&kw) {
            *matched.entry(v.source.clone()).or_insert(0) += 1;
            out.push(v);
        }
    }

    // 一次别名、演员名或模糊搜索未命中，不足以断言这个源不支持搜索。
    for src in &usable {
        let count = returned.get(&src.name).copied().unwrap_or(0);
        if count < 3 || matched.contains_key(&src.name) {
            continue;
        }
        let home_key = list_key(src, "list", &[("pg", "1")]);
        let query_key = list_key(src, "videolist", &[("wd", wd)]);
        if let (Some(home), Some(result)) =
            (list_cache().get(&home_key), list_cache().get(&query_key))
        {
            if home.len() >= 3
                && result.len() >= home.len()
                && home
                    .iter()
                    .zip(&result)
                    .all(|(a, b)| !a.id.is_empty() && a.id == b.id)
            {
                mark_no_search(src);
            }
        }
    }
    out
}

static SEARCH_UNSUPPORTED: once_cell::sync::Lazy<
    std::sync::Mutex<std::collections::HashMap<SourceKey, std::time::Instant>>,
> = once_cell::sync::Lazy::new(Default::default);

fn mark_no_search(src: &Source) {
    SEARCH_UNSUPPORTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(source_key(src), std::time::Instant::now());
}

pub fn search_unsupported(sources: &[Source]) -> Vec<String> {
    let mut bad = SEARCH_UNSUPPORTED.lock().unwrap_or_else(|e| e.into_inner());
    bad.retain(|_, at| at.elapsed() < Duration::from_secs(300));
    sources
        .iter()
        .filter(|s| s.enabled && bad.contains_key(&source_key(s)))
        .map(|s| s.name.clone())
        .collect()
}

fn parse_categories(body: &ResponseBody) -> Result<Vec<VodClass>, String> {
    if body.format == SourceFormat::Xml {
        return Ok(crate::xmlapi::parse_classes(&body.bytes)?
            .into_iter()
            .map(|c| VodClass {
                type_id: c.type_id.into(),
                type_name: c.type_name,
                type_pid: c.type_pid.into(),
            })
            .collect());
    }
    let result =
        parse::parse_classes(&body.bytes).map_err(|e| format!("JSON 分类解析失败：{e}"))?;
    Ok(result
        .class
        .into_iter()
        .map(|c| {
            // JSON 源两种写法并存：优先 type_pid，退回 type_id_1
            let pid = if c.type_pid.is_empty() { c.type_id_1 } else { c.type_pid };
            VodClass {
                type_id: c.type_id.into(),
                type_name: c.type_name.into_owned(),
                type_pid: pid.into(),
            }
        })
        .collect())
}

pub async fn try_classes(src: &Source) -> Result<Vec<VodClass>, String> {
    let body = fetch_source(src, &[("ac", "list")]).await?;
    parse_categories(&body)
}

pub async fn classes(src: &Source) -> Vec<VodClass> {
    try_classes(src).await.unwrap_or_default()
}

/// Source-adaptation list probe: returns detected format, category count, video
/// count and the first page of cards (used to pick search keywords and detail ids).
pub(crate) struct ProbeList {
    pub format: SourceFormat,
    pub categories: usize,
    pub videos: usize,
    pub items: Vec<VodView>,
}

pub(crate) async fn probe_list(src: &Source) -> Result<ProbeList, String> {
    let body = fetch_source(src, &[("ac", "list"), ("pg", "1")]).await?;
    let categories = parse_categories(&body)?.len();
    let items = parse_cards(&src.name, &body, 30)?.items;
    let videos = items.len();
    if categories == 0 && videos == 0 {
        return Err(format!("{} 未返回分类或影片", body.format.label()));
    }
    Ok(ProbeList {
        format: body.format,
        categories,
        videos,
        items,
    })
}

/// Search probe used by source adaptation: same request shape as normal search.
pub(crate) async fn probe_search(src: &Source, wd: &str) -> Result<Vec<VodView>, String> {
    let body = fetch_source(src, &[("ac", "videolist"), ("wd", wd)]).await?;
    if body.format == SourceFormat::Json {
        #[derive(serde::Deserialize)]
        struct Status {
            #[serde(default)]
            msg: serde_json::Value,
            #[serde(default)]
            message: serde_json::Value,
        }
        if let Ok(status) = serde_json::from_slice::<Status>(&body.bytes) {
            for msg in [&status.msg, &status.message]
                .into_iter()
                .filter_map(|s| s.as_str())
            {
                if matches!(
                    msg.trim(),
                    "暂不支持搜索" | "不支持搜索" | "搜索功能已关闭" | "暂未开放搜索"
                ) {
                    return Err(NO_SEARCH.into());
                }
            }
        }
    }
    Ok(parse_cards(&src.name, &body, 30)?.items)
}

/// Raw detail lookup for adaptation (no line filtering, no cache pollution).
pub(crate) async fn probe_detail_vod(src: &Source, id: &str) -> Result<Vod, String> {
    let xml = src.format == SourceFormat::Xml
        || (src.format == SourceFormat::Auto
            && SourceFormat::hint(&src.api) == SourceFormat::Xml);
    let actions = if xml {
        ["videolist", "detail"]
    } else {
        ["detail", "videolist"]
    };
    let mut errors: Vec<String> = Vec::new();
    for ac in actions {
        match fetch_source(src, &[("ac", ac), ("ids", id)]).await {
            Ok(body) => match parse_detail(&body) {
                Ok(items) => {
                    if let Some(v) = pick_detail(items, id) {
                        return Ok(v);
                    }
                    errors.push("源没有返回这部影片的详情".into());
                }
                Err(e) => errors.push(e),
            },
            Err(e) => errors.push(e),
        }
    }
    Err(errors
        .into_iter()
        .next()
        .unwrap_or_else(|| "源没有返回这部影片的详情".into()))
}

// A usable source may have videos but no categories. Never count an HTML error
// page, an arbitrary JSON object or an empty response as a working source.
pub async fn probe(src: &Source) -> Result<(SourceFormat, usize, usize), String> {
    let body = fetch_source(src, &[("ac", "list"), ("pg", "1")]).await?;
    let categories = parse_categories(&body)?.len();
    let videos = if body.format == SourceFormat::Xml && categories > 0 {
        crate::xmlapi::parse_list(&body.bytes).map_or(0, |r| r.items.len())
    } else {
        parse_cards(&src.name, &body, usize::MAX)?.items.len()
    };
    if categories == 0 && videos == 0 {
        return Err(format!("{} 未返回分类或影片", body.format.label()));
    }
    Ok((body.format, categories, videos))
}

/// 获取详情 + 解析播放线路（带 10 分钟缓存）
///
/// ## 为什么要有 ac=videolist 降级（2026-12-14 实测）
///
/// 部分采集源（如 `caiji.xgzyapi.com` 的 `at/xml` 接口）**不支持 `ac=detail`**：
/// 请求 `?ac=detail&ids=91613` 返回 HTTP 521，而 `?ac=videolist&ids=91613`
/// 正常返回完整详情（含 pic / year / dl/dd 播放地址）。
/// 不降级的话，这类源的「点进详情看线路」永远失败——首页能出卡片，
/// 一点就空白，比整个源挂掉更难排查。
///
/// 西瓜 XML 优先使用 videolist；其他源保留 detail 优先，按影片 ID 验证返回结果。
pub async fn detail(src: &Source, id: &str) -> Option<(Vod, Vec<PlayLine>)> {
    detail_checked(src, id).await.ok()
}

/// 同 `detail`，但保留失败原因：
/// - `Ok((v, lines))` 且 `lines` 为空 = 源确实返回了这部片，但没有播放地址；
/// - `Err(reason)` = 请求/解析失败（HTTP 状态、超时、格式不符、id 不存在）。
/// 界面以前把两种情况都显示成「未获取到播放线路」，用户和日志都拿不到线索。
pub async fn detail_checked(src: &Source, id: &str) -> Result<(Vod, Vec<PlayLine>), String> {
    fetch_detail(src, id, false).await
}

pub async fn lines_checked(src: &Source, id: &str) -> Result<Vec<PlayLine>, String> {
    fetch_detail(src, id, true).await.map(|(_, lines)| lines)
}

const NO_M3U8: &str = "该源没有 m3u8 片源";

async fn fetch_detail(src: &Source, id: &str, require_lines: bool) -> Result<(Vod, Vec<PlayLine>), String> {
    let key = list_key(src, "detail", &[("ids", id)]);
    if let Some(v) = detail_cache().get(&key) {
        let lines = parse_play_checked(&v.vod_play_from, &v.vod_play_url)?;
        return Ok((v, lines));
    }
    let xml = src.format == SourceFormat::Xml
        || (src.format == SourceFormat::Auto && SourceFormat::hint(&src.api) == SourceFormat::Xml);
    let actions = if xml {
        ["videolist", "detail"]
    } else {
        ["detail", "videolist"]
    };
    let mut matched = None;
    let mut errors: Vec<String> = Vec::new();
    for ac in actions {
        let body = match fetch_source_retry(src, &[("ac", ac), ("ids", id)]).await {
            Ok(body) => body,
            Err(e) => {
                if !errors.contains(&e) {
                    errors.push(e);
                }
                continue;
            }
        };
        let items = match parse_detail(&body) {
            Ok(items) => items,
            Err(e) => {
                if !errors.contains(&e) {
                    errors.push(e);
                }
                continue;
            }
        };
        if let Some(v) = pick_detail(items, id) {
            match parse_play_checked(&v.vod_play_from, &v.vod_play_url) {
                Ok(lines) if !lines.is_empty() => {
                    detail_cache().put(key, v.clone());
                    return Ok((v, lines));
                }
                Ok(lines) => matched = Some((v, lines)),
                Err(e) => {
                    if !errors.contains(&e) {
                        errors.push(e);
                    }
                }
            }
        }
    }
    if let Some(m) = matched {
        // A source with only non-m3u8 links is an explicit error, never a playable detail.
        if errors.iter().any(|e| e == NO_M3U8) {
            return Err(errors.join("；"));
        }
        // Keep readable metadata even when the alternate playback endpoint failed.
        if require_lines && !errors.is_empty() {
            return Err(errors.join("；"));
        }
        return Ok(m);
    }
    Err(if errors.is_empty() {
        "源没有返回这部影片的详情".to_string()
    } else {
        errors.join("；")
    })
}

/// Only http(s) URLs whose path ends with `.m3u8` (case-insensitive, query/fragment
/// ignored) are kept: other media formats cannot be played by the player pipeline.
fn is_m3u8_url(raw: &str) -> bool {
    url::Url::parse(raw).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.has_host()
            && u.path().to_ascii_lowercase().ends_with(".m3u8")
    })
}

fn has_http_episode(play: &str) -> bool {
    play.split("$$$").any(|block| {
        block.split('#').any(|seg| {
            let (_, raw) = seg.split_once('$').unwrap_or(("", seg));
            url::Url::parse(raw.trim())
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
        })
    })
}

fn parse_play_checked(from: &str, play: &str) -> Result<Vec<PlayLine>, String> {
    let lines = parse_play(from, play);
    if lines.is_empty() && has_http_episode(play) {
        Err(NO_M3U8.into())
    } else {
        Ok(lines)
    }
}

/// 解析 mac cms 播放串：线路用 $$$ 分隔，剧集用 # 分隔，标题$地址
pub fn parse_play(from: &str, play: &str) -> Vec<PlayLine> {
    // 保留空槽的下标，避免中间一条空线路把后面的名称错配给其他地址。
    let names: Vec<_> = from.split("$$$").map(str::trim).collect();
    let mut lines = Vec::new();
    for (i, block) in play.split("$$$").enumerate() {
        let mut episodes = Vec::new();
        for seg in block.split('#') {
            let (label, raw) = seg.split_once('$').unwrap_or(("", seg));
            let url = raw.trim();
            if !is_m3u8_url(url) {
                continue;
            }
            let title = if label.trim().is_empty() {
                format!("第{}集", episodes.len() + 1)
            } else {
                label.trim().to_owned()
            };
            episodes.push(Episode {
                title,
                url: url.to_owned(),
            });
        }
        if episodes.is_empty() {
            continue;
        }
        let name = match names.get(i).copied().unwrap_or_default() {
            "" => format!("线路 {}", i + 1),
            value => value.to_owned(),
        };
        lines.push(PlayLine { name, episodes });
    }
    lines
}

/// 获取详情并解析为线路（供播放命令使用）
pub async fn lines(src: &Source, id: &str) -> Vec<PlayLine> {
    detail(src, id)
        .await
        .map(|(_, lines)| lines)
        .unwrap_or_default()
}

/// 并发测速：返回每个源的延迟(ms)，-1 表示失败；这是并发吞吐的直接体现
/// 注意：必须绕过缓存，否则测到的是缓存命中时间，无意义
pub async fn bench(sources: &[Source]) -> Vec<(String, i64)> {
    let mut tasks = Vec::new();
    for s in sources.iter().filter(|s| s.enabled) {
        tasks.push(async move {
            let t = std::time::Instant::now();
            let ms = if probe(s).await.is_ok() {
                t.elapsed().as_millis() as i64
            } else {
                -1
            };
            (s.name.clone(), ms)
        });
    }
    futures::future::join_all(tasks).await
}

/// 下载图片字节（封面缓存用）。限制大小，避免被塞大文件。
///
/// ## 三处必须的校验（E3，2026-12-13 实测）
///
/// 1. **HTTP 状态码**：旧代码只看 `resp.bytes()`，403/404 的 HTML 错误页会被
///    当作图片存进缓存。实测豆瓣图用错误 Referer 请求返回
///    `403 + 238 字节 HTML`，旧逻辑会把它当封面成功缓存下来。
/// 2. **魔数**：即便状态码 200，也可能返回 HTML（部分 CDN 的软 404）。
///    只接受 JPEG/PNG/GIF/WEBP/BMP 的真实文件头。
/// 3. **Referer 按域名匹配**：豆瓣图床校验 `Referer: https://movie.douban.com/`，
///    用西瓜站的 Referer 会被 403；反过来 360 图床用豆瓣 Referer 也会失败。
pub async fn download_image(url: &str) -> Result<Vec<u8>, String> {
    // 分流由 net 层决定：跟随系统代理，失败回退另一条通道。
    let mut first_err: Option<String> = None;
    for ch in crate::net::channels_for(url) {
        match fetch_image_with(url, &ch.client).await {
            Ok(b) => {
                crate::net::note_channel(url, ch.proxied);
                return Ok(b);
            }
            Err(e) => {
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    Err(first_err.unwrap_or_else(|| "下载失败".into()))
}

async fn fetch_image_with(url: &str, cli: &Client) -> Result<Vec<u8>, String> {
    const MAX: u64 = 5 * 1024 * 1024;
    let resp = cli
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .header("Referer", referer_for(url))
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| format!("下载失败: {}", e))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(format!("HTTP {}", status.as_u16()));
    }
    if let Some(len) = resp.content_length() {
        if len > MAX {
            return Err("图片过大".into());
        }
    }
    let b = resp.bytes().await.map_err(|e| format!("读取失败: {}", e))?;
    if b.len() as u64 > MAX {
        return Err("图片过大".into());
    }
    if !is_image(&b) {
        return Err(format!("非图片内容 ({} 字节)", b.len()));
    }
    Ok(b.to_vec())
}

/// 按图片域名选择 Referer —— 各图床的防盗链策略不同，用错直接 403
fn referer_for(url: &str) -> &'static str {
    if url.contains("doubanio.com") || url.contains("douban.com") {
        "https://movie.douban.com/"
    } else if url.contains("iyf.tv") {
        "https://www.iyf.tv/"
    } else if url.contains("imgzy360.com") || url.contains("360zy") {
        "http://360zyzz.com/"
    } else if url.contains("zuidapic.com") || url.contains("zuidapi.com") {
        "https://api.zuidapi.com/"
    } else {
        "https://www.xiguavod.com/"
    }
}

/// 按文件头判断是否为真实图片
pub fn is_image(b: &[u8]) -> bool {
    if b.len() < 12 {
        return false;
    }
    b.starts_with(&[0xFF, 0xD8, 0xFF])          // JPEG
        || b.starts_with(b"\x89PNG")             // PNG
        || b.starts_with(b"GIF8")                // GIF
        || b.starts_with(b"BM")                  // BMP
        || (&b[0..4] == b"RIFF" && &b[8..12] == b"WEBP") // WEBP
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

#[cfg(test)]
mod interface_tests {
    use super::*;

    #[test]
    fn mixed_format_cache_and_search_are_independent() {
        let mut xml = Source::new("mixed-cache", "https://example.invalid/api.php/provide/vod");
        xml.format = SourceFormat::Xml;
        let json = Source {
            format: SourceFormat::Json,
            ..xml.clone()
        };
        assert_ne!(source_key(&xml), source_key(&json));
        assert_ne!(list_key(&xml, "list", &[]), list_key(&json, "list", &[]));
        for fmt in [SourceFormat::Json, SourceFormat::Xml] {
            let error = ResponseBody::parse(fmt, "暂不支持搜索".as_bytes().to_vec())
                .err()
                .unwrap();
            assert_eq!(error, NO_SEARCH);
        }
        mark_no_search(&xml);
        assert!(search_unsupported(&[json]).is_empty());
        assert_eq!(search_unsupported(&[xml]), ["mixed-cache"]);
    }

    #[test]
    fn mixed_json_scalar_fields_and_detail_metadata() {
        let raw = r#"{"code":"1","pagecount":"2","total":"10","class":null,"list":[
            {"vod_id":42,"vod_name":"Test","vod_pic":null,"vod_year":2026,"vod_remarks":null,
             "vod_douban_score":8.5,"vod_actor":null,"vod_play_from":"JSON","vod_play_url":"A$https://example.invalid/a"}]}"#;
        let body = ResponseBody::parse(SourceFormat::Json, raw.as_bytes().to_vec()).unwrap();
        let page = parse_cards("j", &body, 12).unwrap();
        assert_eq!(page.items[0].year, "2026");
        assert_eq!(page.items[0].pic, "");
        let vod = parse_detail(&body).unwrap().remove(0);
        assert_eq!(vod.vod_douban_score, "8.5");
        assert_eq!(vod.vod_actor, "");
        assert_eq!(vod.vod_play_from, "JSON");
    }

    #[test]
    fn mixed_xml_attributes_and_empty_lines() {
        let raw = r#"<rss><class><ty pid="1" id="7">A</ty><ty type_pid='1' id = '8'>B</ty></class>
            <list pagecount='3'><video><id>42</id><name>Test</name><dl>
            <dd flag="empty"/><dd flag = 'XML'><![CDATA[A$https://example.invalid/b]]></dd>
            </dl></video></list></rss>"#;
        let body = ResponseBody::parse(SourceFormat::Xml, raw.as_bytes().to_vec()).unwrap();
        let cats = parse_categories(&body).unwrap();
        assert_eq!(cats[0].type_id, "7");
        assert_eq!(cats[1].type_id, "8");
        assert_eq!(cats[1].type_pid, "1");
        assert_eq!(parse_cards("x", &body, 12).unwrap().pagecount, 3);
        let vod = parse_detail(&body).unwrap().remove(0);
        assert_eq!(vod.vod_play_from, "XML");
        assert_eq!(vod.vod_play_url, "A$https://example.invalid/b");
    }

    #[test]
    fn audit_empty_lines_and_urls_do_not_shift_episodes() {
        let lines = parse_play(
            " A $$$B$$$ C ",
            "第1集$ https://a.invalid/a.m3u8 #坏集$ $$$$$$第3集$https://c.invalid/c.m3u8",
        );
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].name, "A");
        assert_eq!(lines[1].name, "C");
        assert_eq!(lines[0].episodes.len(), 1);
        assert_eq!(lines[0].episodes[0].url, "https://a.invalid/a.m3u8");
        assert!(parse_play("A", "#空集$ #").is_empty());
    }

    #[test]
    fn audit_card_limit_applies_after_filter() {
        let json = r#"{"list":[{"vod_id":1,"vod_name":"AD","type_name":"广告"},{"vod_id":2,"vod_name":"正片","type_name":"电影"}]}"#;
        let xml = r#"<rss><list><video><id>1</id><name>AD</name><type>广告</type></video><video><id>2</id><name>正片</name><type>电影</type></video></list></rss>"#;
        for text in [json, xml] {
            let body = ResponseBody::parse(SourceFormat::Auto, text.as_bytes().to_vec()).unwrap();
            let cards = parse_cards("test", &body, 1).unwrap().items;
            assert_eq!(cards.len(), 1);
            assert_eq!(cards[0].id, "2");
        }
    }

    #[test]
    fn audit_empty_tail_is_not_an_empty_category() {
        assert_eq!(category_evidence(2, false), None);
        assert_eq!(category_evidence(1, false), Some(false));
        assert_eq!(category_evidence(8, true), Some(true));
    }

    #[tokio::test]
    async fn audit_search_mismatch_must_not_disable_next_keyword() {
        let src = Source::new("audit_search", "https://audit.invalid/vod");
        for wd in ["无关", "目标"] {
            let entry = VodView {
                source: src.name.clone(),
                name: "目标影片".into(),
                id: "1".into(),
                ..Default::default()
            };
            list_cache().put(list_key(&src, "videolist", &[("wd", wd)]), vec![entry]);
        }
        let sources = std::slice::from_ref(&src);
        assert!(search(sources, "无关").await.is_empty());
        assert_eq!(search(sources, "目标").await.len(), 1);
    }

    #[test]
    fn explicit_format_changes_only_format_and_requested_query_fields() {
        let mut s = Source::new(
            "xg",
            "https://example.invalid/api.php/provide/vod/from/xiguam3u8/at/json/?key=a%2Bb&ac=list&at=json&pg=9",
        );
        s.format = SourceFormat::Xml;
        let url = build_url(&s, &[("ac", "videolist"), ("pg", "1"), ("wd", "西瓜 & +")]).unwrap();
        assert!(url.path().ends_with("/from/xiguam3u8/at/xml/"));
        assert_eq!(
            url.query().unwrap(),
            "key=a%2Bb&ac=videolist&pg=1&wd=%E8%A5%BF%E7%93%9C%20%26%20%2B"
        );
        s.api = "https://example.invalid/api.php/provide/vod?at=json".into();
        assert_eq!(
            build_url(&s, &[("ac", "list")]).unwrap().query(),
            Some("at=xml&ac=list")
        );
        s.format = SourceFormat::Auto;
        assert_eq!(
            build_url(&s, &[("ac", "list")]).unwrap().query(),
            Some("at=json&ac=list")
        );
    }

    #[test]
    fn automatic_json_and_explicit_mismatch() {
        let data = b"\xef\xbb\xbf  {\"list\":[{\"vod_id\":42,\"vod_name\":\"demo\"}]}";
        for format in [SourceFormat::Auto, SourceFormat::Json] {
            let body = ResponseBody::parse(format, data.to_vec()).unwrap();
            assert_eq!(parse_cards("demo", &body, 1).unwrap().items[0].id, "42");
        }
        let error = ResponseBody::parse(SourceFormat::Xml, data.to_vec())
            .err()
            .unwrap();
        assert!(error.contains("已选 XML") && error.contains("实际返回 JSON"));
        assert!(ResponseBody::parse(SourceFormat::Json, b"<rss><list/></rss>".to_vec()).is_err());
        assert!(ResponseBody::parse(SourceFormat::Auto, b"<!DOCTYPE html>".to_vec()).is_err());
    }

    #[test]
    fn xigua_xml_from_classes_to_episodes() {
        for format in [SourceFormat::Auto, SourceFormat::Xml] {
            let body = ResponseBody::parse(
                format,
                include_bytes!("../tests_data/list_slim.xml").to_vec(),
            )
            .unwrap();
            assert_eq!(parse_categories(&body).unwrap().len(), 43);
            let body = ResponseBody::parse(
                format,
                include_bytes!("../tests_data/videolist_full.xml").to_vec(),
            )
            .unwrap();
            let cards = parse_cards("xigua", &body, 20).unwrap();
            assert_eq!(cards.items.len(), 20);
            assert_eq!(cards.items[0].id, "91613");
            let body = ResponseBody::parse(
                format,
                include_bytes!("../tests_data/detail_full.xml").to_vec(),
            )
            .unwrap();
            let v = parse_detail(&body).unwrap().pop().unwrap();
            assert_eq!(v.vod_id, "91613");
            let lines = parse_play(&v.vod_play_from, &v.vod_play_url);
            assert_eq!(lines[0].name, "xiguam3u8");
            assert_eq!(lines[0].episodes.len(), 119);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_failure_classification() {
        assert!(retryable_detail("HTTP 503 Service Unavailable"));
        for status in ["HTTP 404 Not Found", "HTTP 403 Forbidden", "HTTP 429 Too Many Requests"] {
            assert!(!retryable_detail(status));
        }
        let lines = parse_play("坏$$$有效", "第一集$暂无播放地址$$$第2集$https://example.invalid/v.m3u8?sig=A%2BB");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].name, "有效");
        assert_eq!(lines[0].episodes[0].url, "https://example.invalid/v.m3u8?sig=A%2BB");
        let body = ResponseBody::parse(SourceFormat::Json,
            r#"{"code":0,"msg":"服务维护","list":[]}"#.as_bytes().to_vec()).unwrap();
        assert!(parse_detail(&body).unwrap_err().contains("服务维护"));
    }

    fn vod(json: &str) -> Vod {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn detail_picks_the_requested_id_only() {
        let items = vec![
            vod(r#"{"vod_id":1,"vod_name":"甲"}"#),
            vod(r#"{"vod_id":"2","vod_name":"乙"}"#),
        ];
        assert_eq!(pick_detail(items.clone(), "1").unwrap().vod_name, "甲");
        assert_eq!(pick_detail(items.clone(), "2").unwrap().vod_name, "乙");
        assert!(pick_detail(items, "3").is_none());
    }

    #[test]
    fn only_m3u8_episode_urls_survive_filtering() {
        let lines = parse_play(
            "A$$$B$$$C",
            "第1集$https://cdn.invalid/a.mp4#第2集$https://cdn.invalid/b.flv\
             #第3集$https://cdn.invalid/c.mkv#第4集$https://cdn.invalid/d.webm\
             #第5集$https://cdn.invalid/page.html#第6集$https://cdn.invalid/noext\
             #第7集$/relative/index.m3u8#第8集$https://cdn.invalid/up.M3U8\
             #第9集$https://cdn.invalid/ok.m3u8?token=x#第10集$https://cdn.invalid/frag.m3u8#t\
             #第11集$第1集$https://cdn.invalid/double.m3u8\
             $$$第1集$https://cdn.invalid/only.mp4$$$第1集$https://cdn.invalid/line.m3u8",
        );
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].name, "A");
        assert_eq!(
            lines[0]
                .episodes
                .iter()
                .map(|e| e.url.as_str())
                .collect::<Vec<_>>(),
            vec![
                "https://cdn.invalid/up.M3U8",
                "https://cdn.invalid/ok.m3u8?token=x",
                "https://cdn.invalid/frag.m3u8",
            ]
        );
        // Line B had only non-m3u8 links: dropped entirely; line C keeps its name slot.
        assert_eq!(lines[1].name, "C");
        assert_eq!(lines[1].episodes.len(), 1);
        assert_eq!(lines[1].episodes[0].url, "https://cdn.invalid/line.m3u8");

        assert!(parse_play("A", "第1集$https://cdn.invalid/a.mp4#第2集$https://cdn.invalid/b.flv").is_empty());
        assert!(parse_play("A$$$B", "第1集$https://cdn.invalid/a.mp4$$$第1集$https://cdn.invalid/b.m3u8").len() == 1);
    }

    #[test]
    fn non_m3u8_only_playlist_is_an_explicit_error() {
        let err = parse_play_checked("A", "第1集$https://cdn.invalid/a.mp4").unwrap_err();
        assert_eq!(err, "该源没有 m3u8 片源");
        assert_eq!(parse_play_checked("A", "第1集$https://cdn.invalid/a.mp4").unwrap_err(), err);
        assert!(parse_play_checked("A", "第1集$https://cdn.invalid/a.m3u8").is_ok());
        // Placeholder/empty playlists keep the existing "no lines" semantics.
        assert!(parse_play_checked("A", "第1集$暂无播放地址").unwrap().is_empty());
        assert!(parse_play_checked("", "").unwrap().is_empty());
    }

    /// 源返回了这部片但没有任何播放地址：能匹配到条目、线路为空，
    /// 调用方据此给出「没有播放地址」而不是「请求失败」。
    #[test]
    fn matched_but_without_play_url_yields_no_lines() {
        let v = vod(r#"{"vod_id":"7","vod_name":"丙","vod_play_from":"","vod_play_url":""}"#);
        assert!(parse_play(&v.vod_play_from, &v.vod_play_url).is_empty());
        assert!(pick_detail(vec![v], "7").is_some());
    }
}
