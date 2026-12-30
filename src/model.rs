use serde::{Deserialize, Serialize};

/// Interface contract stored per source. Old state files omit the field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceFormat {
    #[default]
    Auto,
    #[serde(alias = "JSON")]
    Json,
    #[serde(alias = "XML")]
    Xml,
}

impl SourceFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Json => "JSON",
            Self::Xml => "XML",
        }
    }

    pub fn hint(api: &str) -> Self {
        let Ok(url) = url::Url::parse(api) else {
            return Self::Auto;
        };
        let path = url.path().trim_end_matches('/').to_ascii_lowercase();
        let at = url
            .query_pairs()
            .find(|(k, _)| k.eq_ignore_ascii_case("at"))
            .map(|(_, v)| v.to_ascii_lowercase())
            .unwrap_or_default();
        if path.ends_with("/at/xml") || path.ends_with(".xml") || at == "xml" {
            Self::Xml
        } else if path.ends_with("/at/json") || path.ends_with(".json") || at == "json" {
            Self::Json
        } else {
            Self::Auto
        }
    }
}

/// 视频源（对应逆向中 uzAio.json 的 vod 项）
///
/// 字段兼容 TVBox 的 `sites[]` 子集：
/// - TVBox `key`     → `name`（唯一标识）
/// - TVBox `name`    → `label`（显示名，可空则回退 name）
/// - TVBox `api`     → `api`
/// - TVBox `type`    → 0 为 XML、1 为 JSON；旧配置默认自动识别
/// - TVBox `searchable` / `quickSearch` / `filter` 无对应，导入时忽略
///
/// 新增 `group` / `weight` 用于排序与分组展示，导出时写进 TVBox 的
/// `ext` 字段（TVBox 会忽略不认识的 ext，互不干扰）。
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Source {
    pub name: String,
    pub api: String,
    #[serde(default)]
    pub format: SourceFormat,
    pub enabled: bool,
    /// 显示名（TVBox 的 name）。空则前端回退用 name
    #[serde(default)]
    pub label: String,
    /// 分组名（如「主力」「备用」「测试」）
    #[serde(default)]
    pub group: String,
    /// 排序权重，小的排前面
    #[serde(default)]
    pub weight: i32,
}

impl Source {
    pub fn new(name: &str, api: &str) -> Self {
        Source {
            name: name.into(),
            api: api.into(),
            format: SourceFormat::Auto,
            enabled: true,
            label: String::new(),
            group: String::new(),
            weight: 0,
        }
    }

    /// 创建但默认禁用（诊断脚本用）
    pub fn disabled(name: &str, api: &str) -> Self {
        let mut s = Source::new(name, api);
        s.enabled = false;
        s
    }

    /// 展示名：优先 label，回退 name
    pub fn display(&self) -> &str {
        if self.label.is_empty() {
            &self.name
        } else {
            &self.label
        }
    }
}

// ---------------- TVBox 兼容格式 ----------------

/// TVBox 配置的顶层结构（只取用得到的部分）
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct TvBoxConfig {
    #[serde(default)]
    pub sites: Vec<TvBoxSite>,
    /// 解析接口（TVBox 的 parses）
    #[serde(default)]
    pub parses: Vec<TvBoxParse>,
    /// 保留其它字段，导出时原样带回去，避免破坏用户配置
    #[serde(flatten, default)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct TvBoxSite {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: Option<i64>,
    #[serde(default)]
    pub api: String,
    #[serde(default)]
    pub searchable: Option<i64>,
    #[serde(default)]
    pub quick_search: Option<i64>,
    #[serde(default)]
    pub filter: Option<bool>,
    #[serde(default)]
    pub ext: Option<serde_json::Value>,
    #[serde(flatten, default)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct TvBoxParse {
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: i64,
    #[serde(default)]
    pub url: String,
    #[serde(flatten, default)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// 导入结果：告诉用户成功几个、跳过几个、为什么跳过
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct ImportReport {
    pub added: usize,
    pub updated: usize,
    pub skipped: usize,
    pub messages: Vec<String>,
    /// 解析接口也一并导入的个数
    pub parses_added: usize,
}

/// m3u8 解析接口（如「量子/非凡/暴风」这类去广告代理）
///
/// 语义（已在 192.168.68.100:1231 实测确认）：
/// - 输入：m3u8 直链（非 m3u8 会被拒，返回 code=400）
/// - 输出：JSON `{code,msg,domain,type,url,ip}`，code=200 时取 `url`
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct ParseApi {
    pub name: String,
    /// URL 模板，用 `{url}` 占位，如 `http://host/jx/?url={url}`
    pub template: String,
    pub enabled: bool,
    #[serde(default)]
    pub weight: i32,
}

impl ParseApi {
    /// 把目标地址填进模板（做 URL 编码）
    pub fn build(&self, target: &str) -> String {
        let enc = url_encode(target);
        self.template.replace("{url}", &enc)
    }
}

/// 极简 URL 编码（只编码会破坏 query 的字符，保留 : / ? = & 等）
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// 采集站返回的 VOD JSON（CMS / mac cms api 结构）
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct VodApiResp {
    #[serde(default)]
    pub code: i64,
    #[serde(default)]
    pub msg: String,
    #[serde(default)]
    pub list: Vec<Vod>,
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub pagecount: i64,
    #[serde(default)]
    pub class: Vec<VodClass>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct VodClass {
    #[serde(rename = "type_id", default)]
    pub type_id: serde_json::Value,
    #[serde(rename = "type_name", default)]
    pub type_name: String,
    /// 父分类 id。`0`/空 = 顶层分类。
    ///
    /// 前端据此过滤掉查不到数据的父分类（实测 360 源：
    /// 父分类「电影」查出来是空列表，子分类「动作片」才有数据）。
    /// JSON 源用 `type_pid`，XML 源用 `<ty pid="...">`，两边都归一到这里。
    #[serde(rename = "type_pid", default, skip_serializing_if = "is_zero_or_empty")]
    pub type_pid: serde_json::Value,
}

fn is_zero_or_empty(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Null => true,
        serde_json::Value::String(s) => s.is_empty() || s == "0",
        serde_json::Value::Number(n) => n.as_f64() == Some(0.0),
        _ => false,
    }
}

/// 单条影片
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Vod {
    #[serde(rename = "vod_id", default)]
    pub vod_id: serde_json::Value,
    #[serde(
        rename = "vod_name",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_name: String,
    #[serde(
        rename = "vod_pic",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_pic: String,
    #[serde(
        rename = "vod_remarks",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_remarks: String,
    #[serde(
        rename = "type_name",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub type_name: String,
    #[serde(
        rename = "vod_year",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_year: String,
    #[serde(
        rename = "vod_area",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_area: String,
    #[serde(
        rename = "vod_lang",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_lang: String,
    #[serde(
        rename = "vod_director",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_director: String,
    #[serde(
        rename = "vod_actor",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_actor: String,
    #[serde(
        rename = "vod_content",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_content: String,
    #[serde(
        rename = "vod_play_from",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_play_from: String,
    #[serde(
        rename = "vod_play_url",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_play_url: String,
    #[serde(
        rename = "vod_douban_score",
        default,
        deserialize_with = "crate::parse::owned_text"
    )]
    pub vod_douban_score: String,
}

/// 前端展示用的精简影片卡片
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct VodView {
    pub id: String,
    pub name: String,
    pub pic: String,
    pub remarks: String,
    pub type_name: String,
    pub year: String,
    pub source: String,
}

impl From<(Vod, String)> for VodView {
    fn from((v, src): (Vod, String)) -> Self {
        let id = match v.vod_id {
            serde_json::Value::String(s) => s,
            serde_json::Value::Number(n) => n.to_string(),
            _ => String::new(),
        };
        VodView {
            id,
            name: v.vod_name,
            pic: v.vod_pic,
            remarks: v.vod_remarks,
            type_name: v.type_name,
            year: v.vod_year,
            source: src,
        }
    }
}

/// 线路 / 剧集
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct PlayLine {
    pub name: String,
    pub episodes: Vec<Episode>,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Episode {
    pub title: String,
    pub url: String,
}

/// 收藏 / 历史
#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Record {
    pub key: String,
    pub source: String,
    pub id: String,
    pub name: String,
    pub pic: String,
    pub remarks: String,
    #[serde(default)]
    pub line: String,
    pub progress: f64,
    pub ts: u64,
}

/// 设置
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct Settings {
    pub speed: f64,
    pub danmu: bool,
    pub ad_filter: bool,
    pub history: bool,
    /// 旧版资料没有此项，升级后默认开启连续播放。
    #[serde(default = "default_auto_next")]
    pub auto_next: bool,
    /// 连播等待秒数，0 表示直接播放。
    #[serde(default = "default_auto_next_delay")]
    pub auto_next_delay: u16,
    pub tv_mode: bool,
    pub font_scale: f64,
    pub block_classes: Vec<String>,
    /// 上次的音量（0.0~1.0）。用 `serde(default)` 兼容老配置文件，
    /// 缺字段时反序列化会失败，整个配置被重置，那比丢一个音量严重得多。
    #[serde(default = "default_volume")]
    pub volume: f64,
    /// 启动时自动向 GitHub 查询新版本（只读版本信息，可关闭）。
    #[serde(default = "default_update_auto")]
    pub update_auto: bool,
}

fn default_auto_next_delay() -> u16 {
    5
}

fn default_auto_next() -> bool {
    true
}

fn default_volume() -> f64 {
    1.0
}

fn default_update_auto() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            speed: 1.0,
            danmu: true,
            ad_filter: true,
            history: true,
            auto_next: true,
            auto_next_delay: default_auto_next_delay(),
            tv_mode: false,
            font_scale: 1.0,
            block_classes: vec!["广告".into()],
            volume: 1.0,
            update_auto: true,
        }
    }
}

/// 应用状态（序列化到本地 JSON，替代原版的 Isar+ObjectBox 双数据库）
/// 默认不捆绑任何视频源、解析接口、影片或历史，已保存的配置按原值读取。
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct AppState {
    /// 数据格式版本。旧文件缺少该字段时读作 0，由 store 迁移。
    #[serde(default)]
    pub version: u32,
    pub sources: Vec<Source>,
    pub favorites: Vec<Record>,
    pub history: Vec<Record>,
    pub settings: Settings,
    /// m3u8 解析接口列表（去广告代理）
    #[serde(default)]
    pub parses: Vec<ParseApi>,
}

impl Default for AppState {
    fn default() -> Self {
        AppState {
            version: crate::store::STATE_VERSION,
            sources: Vec::new(),
            favorites: Vec::new(),
            history: Vec::new(),
            settings: Settings::default(),
            parses: Vec::new(),
        }
    }
}

#[cfg(test)]
mod source_defaults {
    use super::*;

    #[test]
    fn clean_install_and_export_are_empty() {
        let state = AppState::default();
        assert!(state.sources.is_empty() && state.parses.is_empty());
        assert!(state.history.is_empty() && state.favorites.is_empty());
        assert!(state.settings.auto_next);
        let exported = crate::tvbox::export_tvbox(&state);
        let config = crate::tvbox::parse_tvbox(&exported).unwrap();
        assert!(config.sites.is_empty() && config.parses.is_empty());
    }

    #[test]
    fn saved_sources_are_not_reset_or_repopulated() {
        let mut state = AppState::default();
        state.sources.push(Source::new("mine", "https://example.invalid/vod"));
        let json = serde_json::to_vec(&state).unwrap();
        let mut restored: AppState = serde_json::from_slice(&json).unwrap();
        assert_eq!(restored.sources.len(), 1);
        assert_eq!(restored.sources[0].name, "mine");
        restored.sources.clear();
        let json = serde_json::to_vec(&restored).unwrap();
        assert!(serde_json::from_slice::<AppState>(&json).unwrap().sources.is_empty());
    }
}

#[cfg(test)]
mod autoplay_tests {
    use super::*;

    #[test]
    fn legacy_settings_default_to_auto_next_and_keep_opt_out() {
        let mut old = serde_json::to_value(Settings::default()).unwrap();
        old.as_object_mut().unwrap().remove("auto_next");
        old.as_object_mut().unwrap().remove("auto_next_delay");
        old["volume"] = serde_json::json!(0.42);
        let mut prefs: Settings = serde_json::from_value(old).unwrap();
        assert!(prefs.auto_next);
        assert_eq!(prefs.auto_next_delay, 5);
        prefs.auto_next_delay = 0;
        assert_eq!(prefs.volume, 0.42);
        prefs.auto_next = false;
        let saved = serde_json::to_string(&prefs).unwrap();
        let restored: Settings = serde_json::from_str(&saved).unwrap();
        assert!(!restored.auto_next);
        assert_eq!(restored.auto_next_delay, 0);
    }
}
