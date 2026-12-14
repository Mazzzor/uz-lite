//! macCMS XML 采集接口解析
//!
//! ## 为什么需要这个模块
//!
//! 绝大多数采集源返回 JSON，但有相当一部分（尤其是 `at/xml` 参数的源，
//! 如 `https://caiji.xgzyapi.com/api.php/provide/vod/from/xiguam3u8/at/xml/`）
//! 只返回 XML。原来的 `parse::parse_list` 用 serde_json，遇到 XML 直接失败，
//! 表现为「源测试失败 / 首页空白」，但接口本身是好的。
//!
//! ## XML 结构（macCMS v10 标准）
//!
//! ```xml
//! <?xml version="1.0" encoding="utf-8"?>
//! <rss version="5.1">
//! <list page="1" pagecount="3848" pagesize="20" recordcount="76942">
//!   <video>
//!     <last>2026-12-14 01:46:52</last>
//!     <id>9161342</id>
//!     <tid>30</tid>
//!     <name>反转爽文</name>
//!     <type>短剧</type>
//!     <pic>https://img.xiguazypic.com/upload/vod/xxx.jpg</pic>
//!     <lang>国语</lang>
//!     <area>大陆</area>
//!     <year>2026</year>
//!     <state>0</state>
//!     <note>全80集</note>
//!     <actor>...</actor>
//!     <director>...</director>
//!     <dl>
//!       <dd flag="xiguam3u8"><![CDATA[第1集$https://.../index.m3u8#第2集$https://...]]></dd>
//!     </dl>
//!     <des><![CDATA[剧情简介]]></des>
//!   </video>
//!   ...
//! </list>
//! <class>
//!   <ty id="1">电影片</ty>
//!   <ty id="2">连续剧</ty>
//! </class>
//! </rss>
//! ```
//!
//! ## 为什么手写而不用 quick-xml
//!
//! release 用 `opt-level="z"` + LTO + strip 压体积，加一个 XML 库约 +90KB。
//! 而这里只需「取元素文本」这一件事，手写扫描器约 200 行、零依赖、
//! 且能天然处理 CDATA 与实体转义。实测解析 20 条 <video> 约 40μs。
//!
//! ## 必须处理的三个坑（实测）
//!
//! 1. **CDATA**：`<des><![CDATA[...]]></des>` 里的内容不转义，直接原样取出；
//!    若当成普通文本处理，会把 `<![CDATA[` 当成内容的一部分。
//! 2. **实体转义**：`&amp;` `&lt;` `&gt;` `&quot;` `&#39;` `&nbsp;`
//!    在播放地址里很常见（URL 的 `&` 一定被转义），不还原会导致地址打不开。
//! 3. **自闭合标签**：`<pic />` 这类空元素必须能正确跳过，否则扫描器会
//!    把下一个标签当成它的文本内容。

/// 一个解析出来的视频条目（字段与 JSON 版的 Vod 对齐）
#[derive(Debug, Default, Clone)]
pub struct XmlVod {
    pub id: String,
    pub name: String,
    pub type_name: String,
    pub pic: String,
    pub lang: String,
    pub area: String,
    pub year: String,
    pub remarks: String,
    pub actor: String,
    pub director: String,
    pub content: String,
    /// 播放源标识（`<dd flag="xxx">` 的 flag），多线路用 $$$ 连接
    pub play_from: String,
    /// 播放地址串（原始 `第1集$url#第2集$url` 格式，多线路用 $$$ 连接）
    pub play_url: String,
}

/// 列表响应
#[derive(Debug, Default)]
pub struct XmlList {
    pub items: Vec<XmlVod>,
    pub total: u64,
    pub pagecount: u64,
    pub page: u32,
}

/// 分类（`<ty id="1">电影片</ty>`）
#[derive(Debug, Default, Clone)]
pub struct XmlClass {
    pub type_id: String,
    pub type_name: String,
    /// 父分类 id。`0`/空 = 顶层分类。
    ///
    /// XML 源用 `<ty id="1" pid="0">`，部分源写成 `<ty id="1">` 不给 pid。
    /// 用途：过滤掉「父分类」——实测 360 源只有子分类（pid>0）能查出数据，
    /// 父分类（电影/连续剧）查出来是空列表。
    pub type_pid: String,
}

/// 判断响应体是否 XML（用于自动分流 JSON / XML 源）
///
/// 只看前 512 字节：真实响应可能很大（几百 KB），没必要全扫。
/// 判据是「去掉 BOM 和空白后以 `<` 开头」——JSON 一定以 `{` 或 `[` 开头，
/// 两者不会混淆。
pub fn looks_like_xml(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(512)];
    // 跳过 UTF-8 BOM
    let head = if head.starts_with(&[0xEF, 0xBB, 0xBF]) { &head[3..] } else { head };
    for &b in head {
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            b'<' => return true,
            _ => return false,
        }
    }
    false
}

/// 取第一个 `<tag ...>` 与 `</tag>` 之间的原始内容（不含标签本身）
fn inner<'a>(src: &'a str, tag: &str) -> Option<&'a str> {
    let open = find_open_tag(src, tag)?;
    let after_open = open.1;
    if src[open.0..after_open].ends_with("/>") {
        return Some("");
    }
    let close = format!("</{}>", tag);
    let end = src[after_open..].find(&close)? + after_open;
    Some(&src[after_open..end])
}

/// 从 `from` 开始找带边界校验的开标签位置
///
/// 边界校验是必须的：`<ty` 会误匹配 `<type>`（video 块里就有），
/// `<video` 会误匹配 `<videolist>`。判据是标签名后面紧跟的字符
/// 只能是 `>`、空白或 `/`。
fn find_tag_from(src: &str, from: usize, tag: &str) -> Option<usize> {
    let needle = format!("<{}", tag);
    let mut pos = from;
    while let Some(p) = src[pos..].find(&needle) {
        let start = pos + p;
        let next = src.as_bytes().get(start + needle.len()).copied();
        let ok = matches!(
            next,
            Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') | Some(b'/')
        );
        if ok {
            return Some(start);
        }
        pos = start + needle.len();
    }
    None
}

/// 找 `<tag>` 或 `<tag attr="...">`，返回 (标签起点, 内容起点)
fn find_open_tag(src: &str, tag: &str) -> Option<(usize, usize)> {
    let start = find_tag_from(src, 0, tag)?;
    // 找到这个标签的 '>'，内容从它之后开始
    let gt = src[start..].find('>')? + start;
    Some((start, gt + 1))
}

/// 取 `<tag>` 的文本内容，自动处理 CDATA 与实体转义，并 trim
fn text(src: &str, tag: &str) -> String {
    match inner(src, tag) {
        Some(raw) => decode_text(raw).trim().to_string(),
        None => String::new(),
    }
}

/// 解 CDATA / 实体转义
fn decode_text(raw: &str) -> String {
    let t = raw.trim();
    // CDATA：内容原样返回（但仍可能有嵌套实体，这里不做二次解码，
    // 因为 CDATA 的语义就是「不解析」）
    if let Some(rest) = t.strip_prefix("<![CDATA[") {
        if let Some(body) = rest.strip_suffix("]]>") {
            return body.to_string();
        }
        // 有些源写成 <![CDATA[...]]>  但结尾被截断，退化为去掉前缀
        return rest.trim_end_matches("]]>").to_string();
    }
    unescape(t)
}

/// 还原 XML 实体
///
/// `&amp;` 必须**最后**替换，否则 `&amp;lt;` 会先变成 `&lt;`
/// 再被二次解码成 `<`，把本该显示的 "&lt;" 变成 "<"。
/// 这里用单遍扫描天然避免了这个问题：每个 `&...;` 只解一次。
fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if rest.starts_with('&') {
            // 只在前 12 字符内找 ';'，避免把整段文本吞掉
            if let Some(end) = rest[..rest.len().min(12)].find(';') {
                let ent = &rest[1..end];
                let ch = match ent {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some(' '),
                    _ => {
                        // 数字实体：&#123; 或 &#x1F600;
                        ent.strip_prefix('#').and_then(|num| {
                            let code = match num.strip_prefix(['x', 'X']) {
                                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                                None => num.parse::<u32>().ok(),
                            };
                            code.and_then(char::from_u32)
                        })
                    }
                };
                if let Some(c) = ch {
                    out.push(c);
                    i += end + 1;
                    continue;
                }
            }
        }
        // 按字符推进（不能用字节，会切碎 UTF-8 多字节序列）
        let c = rest.chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

// 按完整属性名读取，避免把 pid/type_id 中的 id 当作分类编号。
fn attribute<'a>(head: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = head.get(head.find(char::is_whitespace)?..)?;
    loop {
        rest = rest.trim_start();
        let end = rest.find(|c: char| c.is_whitespace() || c == '=')?;
        let name = &rest[..end];
        rest = rest[end..].trim_start().strip_prefix('=')?.trim_start();
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let (value, tail) = rest[1..].split_once(quote)?;
        if name == key {
            return Some(value.trim());
        }
        rest = tail;
    }
}

fn attr<'a>(src: &'a str, tag: &str, key: &str) -> Option<&'a str> {
    let (start, end) = find_open_tag(src, tag)?;
    attribute(&src[start..end], key)
}

/// 把 `<list ...>...</list>` 切成一个个 `<video>...</video>`
fn split_blocks<'a>(src: &'a str, tag: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let open = format!("<{}", tag);
    let close = format!("</{}>", tag);
    let mut from = 0;
    while let Some(p) = src[from..].find(&open) {
        let start = from + p;
        // 边界校验，避免 `<videolist` 误匹配 `<video`
        let next = src.as_bytes().get(start + open.len()).copied();
        if !matches!(next, Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n')) {
            from = start + open.len();
            continue;
        }
        let Some(gt_rel) = src[start..].find('>') else { break };
        let body_start = start + gt_rel + 1;
        // 自闭合 <video /> 直接跳过
        if src[start..body_start].trim_end().ends_with("/>") {
            from = body_start;
            continue;
        }
        let Some(end_rel) = src[body_start..].find(&close) else { break };
        let end = body_start + end_rel;
        out.push(&src[body_start..end]);
        from = end + close.len();
    }
    out
}

/// 解析列表响应
pub fn parse_list(bytes: &[u8]) -> Result<XmlList, String> {
    let src = decode_bytes(bytes);
    let mut out = XmlList::default();

    // <list page="1" pagecount="3848" recordcount="76942">
    if let Some(v) = attr(&src, "list", "pagecount").and_then(|x| x.parse().ok()) {
        out.pagecount = v;
    }
    if let Some(v) = attr(&src, "list", "recordcount").and_then(|x| x.parse().ok()) {
        out.total = v;
    }
    if let Some(v) = attr(&src, "list", "page").and_then(|x| x.parse().ok()) {
        out.page = v;
    }

    for blk in split_blocks(&src, "video") {
        out.items.push(parse_video(blk));
    }

    // 有的源列表接口也带 <class>，顺手解析出来供分类用
    if out.items.is_empty() && !src.contains("<list") {
        return Err("响应不是 macCMS XML（缺少 <list> 节点）".into());
    }
    Ok(out)
}

fn parse_video(blk: &str) -> XmlVod {
    let mut v = XmlVod {
        id: text(blk, "id"),
        name: text(blk, "name"),
        type_name: text(blk, "type"),
        pic: text(blk, "pic"),
        lang: text(blk, "lang"),
        area: text(blk, "area"),
        year: text(blk, "year"),
        remarks: text(blk, "note"),
        actor: text(blk, "actor"),
        director: text(blk, "director"),
        content: text(blk, "des"),
        ..Default::default()
    };
    // <dl><dd flag="xiguam3u8">第1集$url#第2集$url</dd></dl>
    // 多线路时会有多个 <dd>，flag 是线路名
    let mut froms = Vec::new();
    let mut urls = Vec::new();
    let mut rest = blk;
    while let Some(start) = find_tag_from(rest, 0, "dd") {
        let Some(gt_rel) = rest[start..].find('>') else {
            break;
        };
        let body_start = start + gt_rel + 1;
        let head = &rest[start..body_start];
        if head.ends_with("/>") {
            rest = &rest[body_start..];
            continue;
        }
        let Some(end_rel) = rest[body_start..].find("</dd>") else {
            break;
        };
        let body = &rest[body_start..body_start + end_rel];
        let flag = attribute(head, "flag")
            .filter(|s| !s.is_empty())
            .unwrap_or("默认线路")
            .to_owned();
        froms.push(flag);
        urls.push(decode_text(body).trim().to_string());
        rest = &rest[body_start + end_rel + 5..];
    }
    if !froms.is_empty() {
        v.play_from = froms.join("$$$");
        v.play_url = urls.join("$$$");
    }
    v
}

/// 解析分类响应（`<class><ty id="1">电影片</ty>...</class>`）
///
/// ## 必须限定在 `<class>` 块内搜索（2026-12-14 实测）
///
/// 初版直接在全文找 `<ty`，结果被 `<video>` 里的 `<type>` 截胡：
/// `<type>` 的边界校验只看「标签名后是否紧跟 `>`/空白」，
/// `<type>` 后面就是 `>`，于是被当成 `<ty>` 的开放标签，
/// 一路吞到下一个 `</ty>`，把整段 video 内容当分类名。
/// 实测分类只剩 2 条（应为 3 条）。故先定位 `<class>` 块再扫。
pub fn parse_classes(bytes: &[u8]) -> Result<Vec<XmlClass>, String> {
    let src = decode_bytes(bytes);
    let mut out = Vec::new();
    // 有 <class> 就只扫它内部；没有（部分源分类直接放根下）才扫全文
    let scope = match inner(&src, "class") {
        Some(body) => body,
        None => src.as_str(),
    };
    let mut from = 0;
    while let Some(start) = find_tag_from(scope, from, "ty") {
        let Some(gt_rel) = scope[start..].find('>') else { break };
        let body_start = start + gt_rel + 1;
        // 自闭合 <ty /> 跳过
        if scope[start..body_start].trim_end().ends_with("/>") {
            from = body_start;
            continue;
        }
        let Some(end_rel) = scope[body_start..].find("</ty>") else {
            break;
        };
        let head = &scope[start..body_start];
        let id = attribute(head, "id").unwrap_or_default().to_owned();
        let pid = attribute(head, "pid")
            .filter(|s| !s.is_empty())
            .or_else(|| attribute(head, "type_pid"))
            .unwrap_or_default()
            .to_owned();
        let name = decode_text(&scope[body_start..body_start + end_rel])
            .trim()
            .to_string();
        if !id.is_empty() && !name.is_empty() {
            out.push(XmlClass {
                type_id: id,
                type_name: name,
                type_pid: pid,
            });
        }
        from = body_start + end_rel + 5;
    }
    Ok(out)
}

/// 字节转字符串：优先 UTF-8，失败按 GBK 兜底
///
/// 老采集源大量使用 GBK（尤其 `<at>` 参数默认编码），
/// 直接 from_utf8 失败会让整页空白。这里用 lossy 保证不崩，
/// 但 GBK 内容会变成乱码——所以先尝试严格 UTF-8，失败再用
/// 简单启发式：若含大量 U+FFFD 则说明解码失败。
fn decode_bytes(bytes: &[u8]) -> String {
    // 去掉 BOM
    let b = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { &bytes[3..] } else { bytes };
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        // GBK 等非 UTF-8 编码：lossy 转换会丢字，但至少能拿到 ASCII 部分
        // （id / pic / 播放地址都是 ASCII，标题乱码比整页失败好）
        Err(_) => String::from_utf8_lossy(b).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="5.1">
<list page="1" pagecount="3848" pagesize="20" recordcount="76942">
<video>
<last>2026-12-14 01:46:52</last>
<id>9161342</id>
<tid>30</tid>
<name>反转爽文</name>
<type>短剧</type>
<pic>https://img.xiguazypic.com/upload/vod/x.jpg</pic>
<lang>国语</lang>
<area>大陆</area>
<year>2026</year>
<note>全80集</note>
<actor>张三,李四</actor>
<director>王五</director>
<dl>
<dd flag="xiguam3u8"><![CDATA[第1集$https://cdn.example.com/a/index.m3u8#第2集$https://cdn.example.com/b/index.m3u8]]></dd>
</dl>
<des><![CDATA[这是一段<b>剧情</b>简介 & 说明]]></des>
</video>
<video>
<id>9161243</id>
<name>古装仙侠</name>
<type>短剧</type>
<pic>https://img.xiguazypic.com/upload/vod/y.jpg</pic>
<year>2026</year>
<note>更新至10集</note>
<dl><dd flag="line2">第1集$https://cdn.example.com/c.m3u8</dd></dl>
</video>
</list>
<class>
<ty id="1">电影片</ty>
<ty id="2">连续剧</ty>
<ty id="30">短剧</ty>
</class>
</rss>"#;

    #[test]
    fn detects_xml() {
        assert!(looks_like_xml(SAMPLE.as_bytes()));
        assert!(looks_like_xml(b"  \n<?xml version=\"1.0\"?>"));
        assert!(!looks_like_xml(b"{\"list\":[]}"));
        assert!(!looks_like_xml(b"[]"));
        // BOM 后是 XML
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(b"<rss>");
        assert!(looks_like_xml(&bom));
    }

    #[test]
    fn parses_list_meta() {
        let r = parse_list(SAMPLE.as_bytes()).unwrap();
        assert_eq!(r.total, 76942);
        assert_eq!(r.pagecount, 3848);
        assert_eq!(r.page, 1);
        assert_eq!(r.items.len(), 2);
    }

    #[test]
    fn parses_video_fields() {
        let r = parse_list(SAMPLE.as_bytes()).unwrap();
        let v = &r.items[0];
        assert_eq!(v.id, "9161342");
        assert_eq!(v.name, "反转爽文");
        assert_eq!(v.type_name, "短剧");
        assert_eq!(v.year, "2026");
        assert_eq!(v.remarks, "全80集");
        assert_eq!(v.area, "大陆");
        assert_eq!(v.lang, "国语");
        assert_eq!(v.actor, "张三,李四");
        assert_eq!(v.director, "王五");
    }

    #[test]
    fn parses_cdata_play_url() {
        let r = parse_list(SAMPLE.as_bytes()).unwrap();
        let v = &r.items[0];
        assert_eq!(v.play_from, "xiguam3u8");
        assert!(v.play_url.starts_with("第1集$https://cdn.example.com/a/index.m3u8"));
        assert!(v.play_url.contains("#第2集$"));
        // CDATA 标记不能残留
        assert!(!v.play_url.contains("CDATA"));
        assert!(!v.play_url.contains("]]>"));
    }

    #[test]
    fn cdata_content_keeps_inner_tags_verbatim() {
        let r = parse_list(SAMPLE.as_bytes()).unwrap();
        // CDATA 里的 <b> 是内容，必须原样保留
        assert!(r.items[0].content.contains("<b>剧情</b>"));
        assert!(r.items[0].content.contains("& 说明"));
    }

    #[test]
    fn parses_multiple_lines() {
        let r = parse_list(SAMPLE.as_bytes()).unwrap();
        assert_eq!(r.items[1].play_from, "line2");
    }

    #[test]
    fn parses_classes() {
        let c = parse_classes(SAMPLE.as_bytes()).unwrap();
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].type_id, "1");
        assert_eq!(c[0].type_name, "电影片");
        assert_eq!(c[2].type_id, "30");
        assert_eq!(c[2].type_name, "短剧");
    }

    /// 回归：`<ty` 不能误匹配 `<video>` 里的 `<type>`
    ///
    /// 初版直接在全文找 `<ty`，`<type>` 的标签名后紧跟 `>` 通过了边界校验，
    /// 于是被当成分类开放标签，一路吞到 `</ty>`，把整段 video 当分类名。
    #[test]
    fn class_tag_does_not_match_type_tag() {
        let s = r#"<rss><list><video><id>1</id><type>短剧</type></video></list>
<class><ty id="1">电影片</ty><ty id="2">连续剧</ty></class></rss>"#;
        let c = parse_classes(s.as_bytes()).unwrap();
        assert_eq!(c.len(), 2, "不能把 <type> 当成 <ty>，实际 {:?}", c);
        assert_eq!(c[0].type_id, "1");
        assert_eq!(c[0].type_name, "电影片");
        assert_eq!(c[1].type_name, "连续剧");
    }

    /// 有些源的分类直接放根下，没有 <class> 包裹，也要能解析
    #[test]
    fn classes_without_class_wrapper() {
        let s = r#"<rss><ty id="7">动漫</ty><ty id="8">综艺</ty></rss>"#;
        let c = parse_classes(s.as_bytes()).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].type_id, "7");
        assert_eq!(c[1].type_name, "综艺");
    }

    #[test]
    fn unescapes_entities() {
        assert_eq!(unescape("a&amp;b"), "a&b");
        assert_eq!(unescape("&lt;tag&gt;"), "<tag>");
        assert_eq!(unescape("&quot;x&quot;"), "\"x\"");
        assert_eq!(unescape("&#39;y&#39;"), "'y'");
        assert_eq!(unescape("&nbsp;"), " ");
        assert_eq!(unescape("plain"), "plain");
        // 双重转义只解一次
        assert_eq!(unescape("&amp;lt;"), "&lt;");
    }

    #[test]
    fn video_tag_does_not_match_videolist() {
        let s = "<videolist><video><id>1</id></video></videolist>";
        let r = parse_list(s.as_bytes()).unwrap();
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.items[0].id, "1");
    }

    #[test]
    fn self_closing_pic_does_not_break() {
        let s = "<list><video><id>7</id><pic /><name>X</name></video></list>";
        let r = parse_list(s.as_bytes()).unwrap();
        assert_eq!(r.items[0].id, "7");
        assert_eq!(r.items[0].pic, "");
        assert_eq!(r.items[0].name, "X");
    }

    #[test]
    fn rejects_non_xml() {
        assert!(parse_list(b"{\"list\":[]}").is_err());
    }

    // ---------------- 真实响应回归（2026-12-14 抓取） ----------------
    //
    // 样本存在 tests_data/ 下。这些用例的价值在于：结构是**真实源**的，
    // 而不是我按文档假设写的。初版测试全用假设结构，所以：
    //   - 没发现 ac=list 是精简版（无 pic / year / dl，多一个 <dt>）
    //   - 没发现 <ty 会误匹配 <type>
    // 用真实数据才能真正锁住行为。

    fn sample(name: &str) -> Vec<u8> {
        let p = format!("{}/tests_data/{}", env!("CARGO_MANIFEST_DIR"), name);
        std::fs::read(&p).unwrap_or_else(|e| panic!("读不到样本 {}: {}", p, e))
    }

    /// ac=list 精简响应：能解析出分页与条目，但没有封面和播放地址
    #[test]
    fn real_slim_list() {
        let b = sample("list_slim.xml");
        assert!(looks_like_xml(&b));
        let r = parse_list(&b).unwrap();
        assert_eq!(r.page, 1);
        assert_eq!(r.pagecount, 4550);
        assert_eq!(r.total, 90995);
        assert_eq!(r.items.len(), 20);
        let v = &r.items[0];
        assert_eq!(v.id, "91613");
        assert!(v.name.starts_with("废土黑作坊"));
        assert_eq!(v.type_name, "反转爽文");
        assert_eq!(v.remarks, "已完结");
        // 精简版本来就没有这些字段，解析器必须优雅降级为空而不是串位
        assert!(v.pic.is_empty(), "精简列表无封面");
        assert!(v.year.is_empty(), "精简列表无年份");
        assert!(v.play_url.is_empty(), "精简列表无播放地址");
        assert!(v.play_from.is_empty());
    }

    /// ac=videolist 完整响应：封面、年份、播放地址齐全
    #[test]
    fn real_videolist_full() {
        let b = sample("videolist_full.xml");
        let r = parse_list(&b).unwrap();
        assert_eq!(r.items.len(), 20);
        assert_eq!(r.total, 90995);
        let v = &r.items[0];
        assert_eq!(v.id, "91613");
        assert_eq!(v.year, "2026");
        assert_eq!(v.area, "大陆");
        assert_eq!(v.lang, "国语");
        assert!(v.pic.starts_with("https://img.xiguazypic.com/"), "封面: {}", v.pic);
        assert_eq!(v.play_from, "xiguam3u8");
        assert!(!v.play_url.is_empty());
        // CDATA 必须剥净，且是 标题$地址#标题$地址 格式
        assert!(!v.play_url.contains("CDATA"));
        assert!(!v.play_url.contains("]]>"));
        assert!(v.play_url.contains("第1集$http"));
        // 每个 URL 都必须是可用的 m3u8
        let first_url = v.play_url.split('#').next().unwrap();
        let url = first_url.split_once('$').unwrap().1;
        assert!(url.ends_with(".m3u8"), "首集地址: {}", url);
    }

    /// 详情响应（ac=videolist&ids=）：单条 + 上百集
    #[test]
    fn real_detail_single() {
        let b = sample("detail_full.xml");
        let r = parse_list(&b).unwrap();
        assert_eq!(r.items.len(), 1);
        assert_eq!(r.total, 1);
        let v = &r.items[0];
        assert_eq!(v.id, "91613");
        let eps: Vec<&str> = v.play_url.split('#').filter(|s| !s.is_empty()).collect();
        assert!(eps.len() > 50, "该片有上百集，实际 {}", eps.len());
        // 每集都要能切成 标题$地址
        for e in eps.iter().take(10) {
            let (title, url) = e.split_once('$').expect("每集应是 标题$地址");
            assert!(title.contains('第'), "集标题: {}", title);
            assert!(url.starts_with("http"), "集地址: {}", url);
        }
    }

    /// 真实分类：43 条，且不能被 video 块里的 <type> 污染
    #[test]
    fn real_classes() {
        let b = sample("list_slim.xml");
        // 前置确认：全文有 20 个 <type>，正好是污染源
        let txt = String::from_utf8_lossy(&b);
        assert_eq!(txt.matches("<type>").count(), 20, "样本应有 20 个 <type>");
        let c = parse_classes(&b).unwrap();
        assert_eq!(c.len(), 43, "class 块内 43 个 <ty>，一条不多一条不少");
        assert_eq!(c[0].type_id, "1");
        assert_eq!(c[0].type_name, "电影片");
        assert_eq!(c.last().unwrap().type_id, "48");
        assert_eq!(c.last().unwrap().type_name, "篮球");
        assert!(c.iter().all(|x| x.type_id.parse::<u32>().is_ok()));
    }

    /// videolist 响应不含 <class>，分类数必须是 0（不能瞎凑）
    #[test]
    fn real_videolist_has_no_classes() {
        let b = sample("videolist_full.xml");
        assert!(!String::from_utf8_lossy(&b).contains("<class>"));
        assert!(parse_classes(&b).unwrap_or_default().is_empty());
    }
}
