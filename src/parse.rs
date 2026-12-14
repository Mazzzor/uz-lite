//! 轻量解析层
//!
//! 设计要点（基于实测数据，见 OPTIMIZE.md）：
//! - 列表页只需 6 个字段，原实现解析全部 14 个（含 vod_content/vod_play_url 等大字段）
//! - 用 `Cow<'a, str>` 借用输入缓冲：无转义时零分配，有转义时才分配
//! - 实测：相比全字段 String 版本，解析吞吐约 2.0x
//!
//! ## 为什么必须用 Cow 而不是 `&'a str`
//!
//! E1（2026-12-13 实测）：360 源返回的 URL 把斜杠转义成 `\/`：
//!   `"vod_pic":"https:\/\/www.imgzy360.com:7788\/upload\/..."`
//! serde 的 `#[serde(borrow)] &'a str` **无法**借用含转义序列的字符串，
//! 直接报 `invalid type: string, expected a borrowed string`，整个列表解析失败。
//! 而 `ac=list` 恰好不返回 vod_pic，所以旧代码"能用"——但也就没有封面。
//! 改用 `Cow<'a, str>`：无转义时仍借用（零拷贝），有转义时自动分配，两种源都能解析。

use serde::Deserialize;
use std::borrow::Cow;

// 保留普通字符串的零拷贝路径。部分 CMS 的年份、评分是数字，空字段为 null。
fn text<'de: 'a, 'a, D: serde::Deserializer<'de>>(d: D) -> Result<Cow<'a, str>, D::Error> {
    struct Text;
    impl<'de> serde::de::Visitor<'de> for Text {
        type Value = Cow<'de, str>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("string, number or null")
        }
        fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
            Ok(Cow::Borrowed(v))
        }
        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Cow::Owned(v.to_owned()))
        }
        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(Cow::Borrowed(""))
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(Cow::Borrowed(""))
        }
        fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Cow::Owned(v.to_string()))
        }
        fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Cow::Owned(v.to_string()))
        }
        fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
            Ok(Cow::Owned(v.to_string()))
        }
    }
    d.deserialize_any(Text)
}

pub(crate) fn owned_text<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    text(d).map(Cow::into_owned)
}

/// 列表页精简视图（无转义零拷贝，有转义自动分配）
#[derive(Deserialize, Debug, Default, Clone)]
pub struct CardBorrow<'a> {
    #[serde(rename = "vod_id", default, deserialize_with = "de_id")]
    pub id: String,
    #[serde(rename = "vod_name", default, borrow, deserialize_with = "text")]
    pub name: Cow<'a, str>,
    #[serde(rename = "vod_pic", default, borrow, deserialize_with = "text")]
    pub pic: Cow<'a, str>,
    #[serde(rename = "vod_remarks", default, borrow, deserialize_with = "text")]
    pub remarks: Cow<'a, str>,
    #[serde(rename = "type_name", default, borrow, deserialize_with = "text")]
    pub type_name: Cow<'a, str>,
    #[serde(rename = "vod_year", default, borrow, deserialize_with = "text")]
    pub year: Cow<'a, str>,
}

/// vod_id 兼容数字/字符串，统一转 String（仅此字段分配）
fn de_id<'de, D>(d: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize as _;
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

/// 列表响应（只含 list，其余字段按需忽略）
///
/// total / pagecount 用于分类浏览的分页控件：不同源的字段类型不统一
/// （有的是数字 `"total":76942`，有的是字符串 `"total":"76942"`），
/// 统一用自定义反序列化成 u64，取不到就当 0。
#[derive(Deserialize, Debug, Default)]
pub struct ListResp<'a> {
    #[serde(default, borrow, deserialize_with = "null_vec")]
    pub list: Vec<CardBorrow<'a>>,
    #[serde(default, deserialize_with = "de_u64")]
    pub total: u64,
    #[serde(default, deserialize_with = "de_u64")]
    pub pagecount: u64,
}

/// 数字/字符串/缺失 都安全转成 u64
fn de_u64<'de, D>(d: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize as _;
    let v = serde_json::Value::deserialize(d).unwrap_or(serde_json::Value::Null);
    Ok(match v {
        serde_json::Value::Number(n) => n.as_u64().unwrap_or(0),
        serde_json::Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    })
}

// 部分源以 null 表示无列表或无分类，与缺少字段、空数组等价。
pub(crate) fn null_vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    // serde buffers one record at a time; borrowed fields remain borrowed.
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Row<U> {
        Valid(U),
        Invalid(serde::de::IgnoredAny),
    }
    let rows = Option::<Vec<Row<T>>>::deserialize(d)?.unwrap_or_default();
    let count = rows.len();
    let valid: Vec<T> = rows.into_iter().filter_map(|row| match row {
        Row::Valid(value) => Some(value),
        Row::Invalid(_) => None,
    }).collect();
    if count != 0 && valid.is_empty() {
        return Err(serde::de::Error::custom("没有可解析的记录"));
    }
    Ok(valid)
}

/// 分类（借用）
#[derive(Deserialize, Debug, Default, Clone)]
pub struct ClassBorrow<'a> {
    #[serde(rename = "type_id", default, deserialize_with = "de_id")]
    pub type_id: String,
    #[serde(rename = "type_name", default, borrow, deserialize_with = "text")]
    pub type_name: Cow<'a, str>,
    /// 父分类 id。JSON 源里字段名有 `type_pid` 和 `type_id_1` 两种写法，
    /// 缺失时为 0（顶层分类）。用于前端过滤查不到数据的父分类。
    #[serde(rename = "type_pid", default, deserialize_with = "de_id")]
    pub type_pid: String,
    #[serde(rename = "type_id_1", default, deserialize_with = "de_id")]
    pub type_id_1: String,
}

#[derive(Deserialize, Debug, Default)]
pub struct ClassResp<'a> {
    #[serde(default, borrow, deserialize_with = "null_vec")]
    pub class: Vec<ClassBorrow<'a>>,
}

/// 从字节流解析列表页
pub fn parse_list(bytes: &[u8]) -> Result<ListResp<'_>, serde_json::Error> {
    #[derive(Deserialize)]
    struct FastList<'a> {
        #[serde(borrow, default)]
        list: Vec<CardBorrow<'a>>,
        #[serde(default, deserialize_with = "de_u64")]
        total: u64,
        #[serde(default, deserialize_with = "de_u64")]
        pagecount: u64,
    }
    // Only pay for row isolation if the ordinary borrowed parse fails.
    match serde_json::from_slice::<FastList<'_>>(bytes) {
        Ok(r) => Ok(ListResp { list: r.list, total: r.total, pagecount: r.pagecount }),
        Err(_) => serde_json::from_slice(bytes),
    }
}

/// 从字节流解析分类
pub fn parse_classes(bytes: &[u8]) -> Result<ClassResp<'_>, serde_json::Error> {
    serde_json::from_slice(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"code":1,"list":[
        {"vod_id":90363,"vod_name":"驯养守则","vod_pic":"https://x/a.jpg",
         "vod_remarks":"更新至第09集","type_name":"国产剧","vod_year":"2026",
         "vod_content":"很长很长的简介内容不应该被解析","vod_play_url":"第01集$http://x/1.m3u8"},
        {"vod_id":"90364","vod_name":"樱笋","vod_pic":"https://x/b.jpg",
         "vod_remarks":"更新至第05集","type_name":"国产剧","vod_year":"2025"}
    ],"total":90979}"#;

    /// E1 回归用例：URL 里的斜杠被转义成 `\/`（360 源真实格式）
    const ESCAPED_SLASH: &str = r#"{"code":1,"list":[
        {"vod_id":111707,"vod_name":"我用 AI 重修仙路","type_name":"爽文短剧",
         "vod_remarks":"全620集（合全集）",
         "vod_pic":"https:\/\/www.imgzy360.com:7788\/upload\/vod\/20261213-1\/abc.jpg",
         "vod_year":"2026"}
    ]}"#;

    #[test]
    fn parses_borrowed_fields() {
        let r = parse_list(SAMPLE.as_bytes()).unwrap();
        assert_eq!(r.list.len(), 2);
        assert_eq!(r.list[0].id, "90363");
        assert_eq!(r.list[0].name, "驯养守则");
        assert_eq!(r.list[0].remarks, "更新至第09集");
        assert_eq!(r.list[0].type_name, "国产剧");
        assert_eq!(r.list[0].year, "2026");
        // 字符串型 id 也要能解析
        assert_eq!(r.list[1].id, "90364");
        assert_eq!(r.list[1].name, "樱笋");
    }

    /// 无转义时必须走借用分支（零拷贝），否则优化等于白做
    #[test]
    fn unescaped_fields_are_borrowed() {
        let r = parse_list(SAMPLE.as_bytes()).unwrap();
        assert!(
            matches!(r.list[0].name, Cow::Borrowed(_)),
            "无转义字符串应当借用，实际 {:?}",
            r.list[0].name
        );
    }

    /// E1：含 `\/` 转义的 URL 必须能解析，且内容还原正确
    #[test]
    fn parses_escaped_slashes() {
        let r = parse_list(ESCAPED_SLASH.as_bytes()).unwrap();
        assert_eq!(r.list.len(), 1);
        assert_eq!(r.list[0].id, "111707");
        assert_eq!(
            r.list[0].pic,
            "https://www.imgzy360.com:7788/upload/vod/20261213-1/abc.jpg",
            "转义斜杠必须还原为正常斜杠"
        );
        assert!(matches!(r.list[0].pic, Cow::Owned(_)), "含转义的串应当分配");
    }

    #[test]
    fn missing_fields_default_empty() {
        let s = r#"{"list":[{"vod_name":"只有名字"}]}"#;
        let r = parse_list(s.as_bytes()).unwrap();
        assert_eq!(r.list.len(), 1);
        assert_eq!(r.list[0].name, "只有名字");
        assert_eq!(r.list[0].id, "");
        assert_eq!(r.list[0].pic, "");
    }

    #[test]
    fn handles_empty_list() {
        let s = r#"{"code":1,"list":[]}"#;
        let r = parse_list(s.as_bytes()).unwrap();
        assert!(r.list.is_empty());
    }

    #[test]
    fn parses_classes() {
        let s = r#"{"class":[{"type_id":1,"type_name":"电影片"},{"type_id":13,"type_name":"国产剧"}]}"#;
        let r = parse_classes(s.as_bytes()).unwrap();
        assert_eq!(r.class.len(), 2);
        assert_eq!(r.class[1].type_id, "13");
        assert_eq!(r.class[1].type_name, "国产剧");
    }
}
