use crate::model::{AppState, Record};
use once_cell::sync::OnceCell;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Current on-disk state format version. Older files (missing `version`) read as 0
/// and are migrated by [`migrate`]; newer files are never overwritten.
pub const STATE_VERSION: u32 = 1;
/// Version of the personal-library backup envelope written by `export_library`.
pub const LIBRARY_BACKUP_VERSION: u32 = 1;
pub const LIBRARY_BACKUP_FORMAT: &str = "uzlite-library";

static STATE: OnceCell<Mutex<AppState>> = OnceCell::new();
static PATH: OnceCell<PathBuf> = OnceCell::new();
static READ_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// Directory that holds `state.json` (`%LOCALAPPDATA%\UZLite`).
pub fn data_dir() -> PathBuf {
    let dir = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    dir.join("UZLite")
}

fn data_path() -> PathBuf {
    PATH.get_or_init(|| data_dir().join("state.json")).clone()
}

fn set_read_error(message: String) {
    *READ_ERROR.lock().unwrap() = Some(message);
}

pub fn clear_read_error() {
    *READ_ERROR.lock().unwrap() = None;
}

pub fn read_error() -> Option<String> {
    READ_ERROR.lock().unwrap().clone()
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_else(|| "state.json".into());
    name.push(suffix);
    path.with_file_name(name)
}

pub fn backup_path_for(path: &Path) -> PathBuf {
    sibling(path, ".bak")
}

/// Parse bytes into an `AppState` and apply migrations. Pure: does not touch globals.
pub fn load_state_bytes(bytes: &[u8]) -> Result<AppState, String> {
    let mut state: AppState = serde_json::from_slice(bytes)
        .map_err(|_| "配置文件无法解析，已禁止覆盖。请先备份并修复 state.json".to_string())?;
    if state.version > STATE_VERSION {
        return Err(format!(
            "配置文件来自更新版本的 UZ Lite（数据版本 {}，当前支持 {}），已禁止覆盖。请升级程序，或备份后处理 state.json",
            state.version, STATE_VERSION
        ));
    }
    migrate(&mut state);
    Ok(state)
}

/// Migrate an older state in place. Version 0 is the pre-versioned format with one
/// history row per episode; compress it to one row per movie and mark current.
pub fn migrate(state: &mut AppState) {
    if state.version == 0 {
        compact_history(&mut state.history);
        state.version = STATE_VERSION;
    }
}

pub fn init() {
    let p = data_path();
    // Never silently replace a damaged or newer-version library with an empty one.
    let loaded = match fs::read(&p) {
        Ok(bytes) => match load_state_bytes(&bytes) {
            Ok(state) => state,
            Err(error) => {
                set_read_error(error);
                AppState::default()
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => AppState::default(),
        Err(e) => {
            set_read_error(format!("读取失败，已禁止覆盖：{e}"));
            AppState::default()
        }
    };
    STATE.set(Mutex::new(loaded)).ok();
    let _ = fs::create_dir_all(p.parent().unwrap());
}

fn with<F, R>(f: F) -> R
where
    F: FnOnce(&AppState) -> R,
{
    let s = STATE.get().unwrap().lock().unwrap();
    f(&s)
}

fn with_mut<R>(f: impl FnOnce(&mut AppState) -> R) -> Result<R, String> {
    try_mut(|s| Ok(f(s)))
}

fn try_mut<R>(f: impl FnOnce(&mut AppState) -> Result<R, String>) -> Result<R, String> {
    if let Some(error) = read_error() {
        return Err(error);
    }
    let mut state = STATE.get().unwrap().lock().unwrap();
    let mut next = state.clone();
    let result = f(&mut next)?;
    persist(&next).map_err(|e| format!("无法保存个人数据：{e}"))?;
    *state = next;
    Ok(result)
}

fn serialize_state(s: &AppState) -> std::io::Result<Vec<u8>> {
    serde_json::to_vec(s).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temp = sibling(path, &format!(".{}.tmp", std::process::id()));
    let write = || {
        let mut f = fs::File::create(&temp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&temp, path)
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Keep the previous parseable state as `state.json.bak` before it is replaced.
/// Best-effort: never blocks the main save, and never replaces a good backup with
/// an unparseable or newer-version file.
fn backup_previous(path: &Path, backup: &Path) {
    let Ok(old) = fs::read(path) else {
        return;
    };
    if load_state_bytes(&old).is_err() {
        return;
    }
    let temp = sibling(backup, &format!(".{}.tmp", std::process::id()));
    let write = || {
        let mut f = fs::File::create(&temp)?;
        f.write_all(&old)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&temp, backup)
    };
    if write().is_err() {
        let _ = fs::remove_file(&temp);
    }
}

fn persist_at(path: &Path, s: &AppState) -> std::io::Result<()> {
    let bytes = serialize_state(s)?;
    backup_previous(path, &backup_path_for(path));
    write_atomic(path, &bytes)
}

fn persist(s: &AppState) -> std::io::Result<()> {
    persist_at(&data_path(), s)
}

/// Restore `state.json` from its `.bak` at the file level. Validates the backup
/// before touching anything; preserves the current (possibly corrupt) file as
/// `state.json.corrupt-<unix-ms>` without overwriting an existing copy.
pub fn restore_backup_at(path: &Path) -> Result<AppState, String> {
    let backup = backup_path_for(path);
    let bytes = fs::read(&backup)
        .map_err(|_| format!("没有可用的备份文件（{} 不存在）", backup.display()))?;
    let restored =
        load_state_bytes(&bytes).map_err(|e| format!("备份文件也无法恢复：{e}"))?;
    if path.exists() {
        let current = fs::read(path).map_err(|e| format!("读取当前配置文件失败：{e}"))?;
        let mut stamp = now_millis();
        loop {
            let copy = sibling(path, &format!(".corrupt-{stamp}"));
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&copy)
            {
                Ok(mut f) => {
                    f.write_all(&current)
                        .and_then(|_| f.sync_all())
                        .map_err(|e| format!("保留损坏文件副本失败：{e}"))?;
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => stamp += 1,
                Err(e) => return Err(format!("保留损坏文件副本失败：{e}")),
            }
        }
    }
    let bytes = serialize_state(&restored).map_err(|e| format!("无法保存恢复的数据：{e}"))?;
    write_atomic(path, &bytes).map_err(|e| format!("写入恢复的数据失败：{e}"))?;
    Ok(restored)
}

/// Restore the in-memory library from the backup after a startup read error.
pub fn restore_backup() -> Result<(), String> {
    let path = data_path();
    let restored = restore_backup_at(&path)?;
    if let Some(state) = STATE.get() {
        *state.lock().unwrap() = restored;
    }
    clear_read_error();
    Ok(())
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct StorageStatus {
    pub error: Option<String>,
    pub has_backup: bool,
    pub backup_mtime_ms: Option<u64>,
    pub data_dir: String,
}

fn backup_info(path: &Path) -> (bool, Option<u64>) {
    let backup = backup_path_for(path);
    let usable = fs::read(&backup).is_ok_and(|b| load_state_bytes(&b).is_ok());
    if !usable {
        return (false, None);
    }
    let mtime = fs::metadata(&backup)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64);
    (true, mtime)
}

pub fn storage_status_at(path: &Path) -> StorageStatus {
    let (has_backup, backup_mtime_ms) = backup_info(path);
    StorageStatus {
        error: read_error(),
        has_backup,
        backup_mtime_ms,
        data_dir: path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
    }
}

pub fn storage_status() -> StorageStatus {
    storage_status_at(&data_path())
}

// ---------------- 个人片库备份导出 / 还原 ----------------

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct LibraryBackup {
    pub format: String,
    pub version: u32,
    pub exported_at: u64,
    pub state: AppState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImportSummary {
    pub sources: usize,
    pub parses: usize,
    pub favorites: usize,
    pub history: usize,
}

impl LibraryBackup {
    pub fn new(state: &AppState, now_ms: u64) -> Self {
        LibraryBackup {
            format: LIBRARY_BACKUP_FORMAT.into(),
            version: LIBRARY_BACKUP_VERSION,
            exported_at: now_ms,
            state: state.clone(),
        }
    }
}

pub fn export_library() -> Result<String, String> {
    if let Some(error) = read_error() {
        return Err(format!("当前处于只读保护状态，无法导出：{error}"));
    }
    let backup = LibraryBackup::new(&get_state(), now_millis());
    serde_json::to_string(&backup).map_err(|e| format!("导出失败：{e}"))
}

fn import_summary(state: &AppState) -> ImportSummary {
    ImportSummary {
        sources: state.sources.len(),
        parses: state.parses.len(),
        favorites: state.favorites.len(),
        history: state.history.len(),
    }
}

/// Validate a backup's state in place: reject invalid identifiers/duplicates and
/// out-of-range settings/progress, then compress history and mark current version.
pub fn validate_import_state(state: &mut AppState) -> Result<(), String> {
    if state.version > STATE_VERSION {
        return Err(format!(
            "备份数据来自更新版本的 UZ Lite（数据版本 {}，当前支持 {}）",
            state.version, STATE_VERSION
        ));
    }
    let mut names = std::collections::HashSet::new();
    let mut endpoints = std::collections::HashSet::new();
    for src in &state.sources {
        if src.name.trim().is_empty() || src.name.contains('|') {
            return Err("备份中的视频源标识无效".into());
        }
        if !names.insert(src.name.clone()) {
            return Err(format!("备份中存在重复的视频源标识：{}", src.name));
        }
        if !endpoints.insert(crate::tvbox::site_key(&src.api, src.format)) {
            return Err("备份中存在相同地址和格式的视频源".into());
        }
    }
    let cfg = &state.settings;
    if !cfg.font_scale.is_finite() || !(0.8..=1.5).contains(&cfg.font_scale) {
        return Err("备份中的字体缩放应在 0.8 到 1.5 之间".into());
    }
    if cfg.auto_next_delay > 600 {
        return Err("备份中的连播等待时间应在 0 到 600 秒之间".into());
    }
    if !cfg.volume.is_finite() || !(0.0..=1.0).contains(&cfg.volume) {
        return Err("备份中的音量应在 0 到 1 之间".into());
    }
    if state
        .history
        .iter()
        .chain(&state.favorites)
        .any(|r| !r.progress.is_finite() || !(0.0..=1.0).contains(&r.progress))
    {
        return Err("备份中的播放进度超出范围".into());
    }
    // Apply the existing rule: newest first, one row per movie, at most 200.
    compact_history(&mut state.history);
    state.version = STATE_VERSION;
    Ok(())
}

pub fn parse_library_backup(text: &str) -> Result<AppState, String> {
    let mut backup: LibraryBackup = serde_json::from_str(text)
        .map_err(|e| format!("不是有效的 UZ Lite 个人数据备份：{e}"))?;
    if backup.format != LIBRARY_BACKUP_FORMAT {
        return Err("不是 UZ Lite 个人数据备份（format 不匹配）".into());
    }
    if backup.version > LIBRARY_BACKUP_VERSION {
        return Err(format!(
            "备份格式版本过新（{}），请升级 UZ Lite 后再导入",
            backup.version
        ));
    }
    validate_import_state(&mut backup.state)?;
    Ok(backup.state)
}

pub fn import_library(text: &str) -> Result<ImportSummary, String> {
    if let Some(error) = read_error() {
        return Err(format!("当前处于只读保护状态，无法导入：{error}"));
    }
    let next = parse_library_backup(text)?;
    let summary = import_summary(&next);
    try_mut(move |s| {
        *s = next;
        Ok(summary)
    })
}

pub fn enabled_sources(name: Option<&str>) -> Vec<crate::model::Source> {
    with(|s| {
        s.sources
            .iter()
            .filter(|x| x.enabled && name.is_none_or(|n| n == x.name))
            .cloned()
            .collect()
    })
}

pub fn get_state() -> AppState {
    with(|s| s.clone())
}

pub fn set_sources(mut sources: Vec<crate::model::Source>) -> Result<(), String> {
    for (i, source) in sources.iter_mut().enumerate() {
        source.weight = i as i32;
    }
    try_mut(|s| {
        validate_sources(s, &sources)?;
        s.sources = sources;
        Ok(())
    })
}

fn validate_sources(state: &AppState, sources: &[crate::model::Source]) -> Result<(), String> {
    use std::collections::HashSet;
    let mut names = HashSet::new();
    let mut endpoints = std::collections::HashMap::new();
    for src in sources {
        if src.name.trim().is_empty() || src.name.contains('|') || !names.insert(&src.name) {
            return Err("视频源标识无效或重复".into());
        }
        let old = state.sources.iter().find(|s| s.name == src.name);
        let unchanged = old.is_some_and(|s| s.api == src.api && s.format == src.format);
        // 同一源基础路径下的后缀/format 变化（接口自适配）不改变片源身份，
        // 不应因已关联收藏/历史而被拦截；换域名或换基础路径仍按原规则拒绝。
        let same_base = old.is_some_and(|s| crate::adapt::same_source_base(&s.api, &src.api));
        if !unchanged && !same_base && state.history.iter().chain(&state.favorites).any(|r| r.source == src.name) {
            return Err("该标识已关联历史或收藏，请用新标识另建视频源，避免记录串片".into());
        }
        let key = crate::tvbox::site_key(&src.api, src.format);
        // Existing duplicate rows may be disabled or removed, never added.
        let previously_unchanged = endpoints.insert(key, unchanged);
        if previously_unchanged.is_some_and(|prior| !prior || !unchanged) {
            return Err("已存在相同地址和格式的视频源".into());
        }
    }
    Ok(())
}

/// Update an existing source to another endpoint of the same source base
/// (suffix/format adaptation). Linked favorites/history stay attached to the same
/// source name; changing host/base path is rejected. Other fields are preserved.
pub fn update_source_endpoint(
    name: &str,
    api: &str,
    format: crate::model::SourceFormat,
) -> Result<(), String> {
    let api = api.trim().to_string();
    try_mut(|s| {
        let idx = s
            .sources
            .iter()
            .position(|x| x.name == name)
            .ok_or_else(|| "视频源不存在".to_string())?;
        if !crate::adapt::same_source_base(&s.sources[idx].api, &api) {
            return Err("只能更新为同一源基础路径的接口地址".into());
        }
        let key = crate::tvbox::site_key(&api, format);
        if s.sources
            .iter()
            .enumerate()
            .any(|(i, x)| i != idx && crate::tvbox::site_key(&x.api, x.format) == key)
        {
            return Err("已存在相同地址和格式的视频源".into());
        }
        s.sources[idx].api = api;
        s.sources[idx].format = format;
        Ok(())
    })?;
    crate::vod::invalidate_caches();
    Ok(())
}

pub fn add_favorite(r: crate::model::Record) -> Result<(), String> {
    with_mut(|s| {
        if !s.favorites.iter().any(|x| x.key == r.key) {
            s.favorites.insert(0, r);
        }
    })
}

pub fn del_favorite(key: &str) -> Result<(), String> {
    with_mut(|s| s.favorites.retain(|x| x.key != key))
}

const HISTORY_LIMIT: usize = 200;

fn compact_history(history: &mut Vec<Record>) {
    // 稳定排序，同一毫秒内的写入沿用原列表顺序（最新在前）。
    history.sort_by_key(|r| std::cmp::Reverse(r.ts));
    let mut seen = std::collections::HashSet::new();
    history.retain(|r| seen.insert((r.source.clone(), r.id.clone())));
    history.truncate(HISTORY_LIMIT);
}

fn remember(history: &mut Vec<Record>, mut r: Record) {
    // key 仍保留集名，供续播和旧版读取；唯一性由视频源 + 影片 ID 决定。
    if let Some(i) = history.iter().position(|x| x.source == r.source && x.id == r.id) {
        let old = history.remove(i);
        if old.key == r.key && r.progress == 0.0 {
            r.progress = old.progress;
        }
    }
    history.insert(0, r);
    history.truncate(HISTORY_LIMIT);
}

pub fn add_history(r: Record) -> Result<(), String> {
    if !(0.0..=1.0).contains(&r.progress) {
        return Err("无效的播放进度".into());
    }
    with_mut(|s| {
        if s.settings.history {
            remember(&mut s.history, r);
        }
    })
}

pub fn del_history(key: &str) -> Result<(), String> {
    with_mut(|s| s.history.retain(|x| x.key != key))
}

pub fn clear_history() -> Result<(), String> {
    with_mut(|s| s.history.clear())
}

pub fn update_progress(key: &str, progress: f64) -> Result<(), String> {
    if !(0.0..=1.0).contains(&progress) {
        return Err("无效的播放进度".into());
    }
    with_mut(|s| {
        if s.settings.history {
            if let Some(r) = s.history.iter_mut().find(|x| x.key == key) {
                r.progress = progress;
            }
        }
    })
}

pub fn set_settings(v: crate::model::Settings) -> Result<(), String> {
    if !(0.8..=1.5).contains(&v.font_scale) {
        return Err("字体缩放应在 0.8 到 1.5 之间".into());
    }
    if v.auto_next_delay > 600 {
        return Err("连播等待时间应在 0 到 600 秒之间".into());
    }
    with_mut(|s| s.settings = v)
}

pub fn set_auto_next(enabled: bool) -> Result<(), String> {
    with_mut(|s| s.settings.auto_next = enabled)
}

pub fn set_volume(volume: f64) -> Result<(), String> {
    if !(0.0..=1.0).contains(&volume) {
        return Err("无效音量".into());
    }
    with_mut(|s| s.settings.volume = volume)
}

pub fn set_parses(v: Vec<crate::model::ParseApi>) -> Result<(), String> {
    with_mut(|s| s.parses = v)
}

pub fn replace_all(
    sources: Vec<crate::model::Source>,
    parses: Vec<crate::model::ParseApi>,
) -> Result<(), String> {
    try_mut(|s| {
        validate_sources(s, &sources)?;
        s.sources = sources;
        s.parses = parses;
        Ok(())
    })?;
    crate::vod::invalidate_caches();
    Ok(())
}

/// 导入 TVBox 配置（合并模式），返回报告
pub fn import_tvbox(text: &str) -> Result<crate::model::ImportReport, String> {
    let cfg = crate::tvbox::parse_tvbox(text)?;
    let rep = with_mut(|s| crate::tvbox::import_into(s, &cfg))?;
    crate::vod::invalidate_caches();
    Ok(rep)
}

/// 导出为 TVBox 格式的 JSON 文本
pub fn export_tvbox() -> String {
    with(|s| crate::tvbox::export_tvbox(s))
}

/// 源排序：按 weight 升序，稳定
pub fn reorder_sources(order: Vec<String>) -> Result<(), String> {
    with_mut(|s| {
        // 按传入的名字顺序重排，未提到的保持末尾
        let mut idx: std::collections::HashMap<String, usize> = Default::default();
        for (i, n) in order.iter().enumerate() {
            idx.insert(n.clone(), i);
        }
        s.sources
            .sort_by_key(|x| idx.get(&x.name).copied().unwrap_or(usize::MAX));
        // 同步 weight，保证持久化后顺序不变
        for (i, x) in s.sources.iter_mut().enumerate() {
            x.weight = i as i32;
        }
    })?;
    crate::vod::invalidate_caches();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ParseApi, Record, Settings, Source, SourceFormat};

    fn watched(source: &str, id: &str, episode: u32, ts: u64) -> Record {
        Record {
            key: format!("{source}|{id}|第{episode}集"),
            source: source.into(),
            id: id.into(),
            name: "同名影片".into(),
            ts,
            progress: 0.65,
            ..Default::default()
        }
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "uzlite-store-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_state() -> AppState {
        let mut s = AppState::default();
        s.sources.push(Source::new("mine", "https://example.invalid/vod"));
        s.parses.push(ParseApi {
            name: "去广告".into(),
            template: "https://parse.invalid/?url={url}".into(),
            enabled: true,
            weight: 0,
        });
        let mut fav = watched("mine", "42", 1, 5);
        fav.key = "mine|42".into();
        fav.progress = 0.0;
        s.favorites.push(fav);
        s.history.push(watched("mine", "42", 3, 10));
        s.settings.font_scale = 1.2;
        s.settings.auto_next_delay = 7;
        s
    }

    #[test]
    fn legacy_history_keeps_latest_not_highest_and_separates_sources() {
        let mut records = vec![
            watched("a", "1", 12, 10),
            watched("b", "1", 3, 20),
            watched("a", "1", 2, 30),
            watched("a", "2", 4, 5),
            watched("a", "1", 1, 30),
        ];
        compact_history(&mut records);
        compact_history(&mut records);
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].key, "a|1|第2集");
        assert_eq!(records[1].key, "b|1|第3集");
        assert_eq!(records[2].key, "a|2|第4集");
    }

    #[test]
    fn episode_change_preserves_only_the_new_position() {
        let mut records = vec![watched("a", "1", 8, 10), watched("a", "2", 2, 8)];
        let mut fresh = watched("a", "2", 1, 12);
        fresh.progress = 0.0;
        fresh.line = "B".into();
        remember(&mut records, fresh);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].progress, 0.0);
        assert_eq!(records[0].line, "B");
        assert_eq!(records[0].key, "a|2|第1集");
        assert_eq!(records[1].key, "a|1|第8集");
    }

    #[test]
    fn history_policy_survives_restart_and_failed_writes() {
        let root = std::env::temp_dir().join(format!("uzlite-regression-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("state.json");
        PATH.set(path.clone()).unwrap();
        init();
        let mut bad = Settings::default();
        bad.auto_next_delay = 601;
        assert!(set_settings(bad).is_err());
        assert_eq!(get_state().settings.auto_next_delay, 5);
        let rec = Record {
            key: "a|42|第五集".into(),
            progress: 0.55,
            ..Default::default()
        };
        let _ = set_settings(Settings {
            history: false,
            ..Default::default()
        });
        let _ = add_history(rec.clone());
        assert!(
            get_state().history.is_empty(),
            "privacy switch must stop writes"
        );
        let _ = set_settings(Settings::default());
        let _ = add_history(rec.clone());
        let _ = add_history(Record {
            progress: 0.0,
            ..rec.clone()
        });
        let disk: AppState = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            disk.history[0].progress, 0.55,
            "opening cannot reset progress"
        );
        let _ = set_settings(Settings {
            history: false,
            ..Default::default()
        });
        let _ = update_progress(&rec.key, 0.9);
        assert_eq!(get_state().history[0].progress, 0.55);
        add_favorite(rec.clone()).unwrap();
        del_history(&rec.key).unwrap();
        assert!(get_state().history.is_empty());
        assert_eq!(get_state().favorites.len(), 1);
        set_settings(Settings::default()).unwrap();
        add_history(rec.clone()).unwrap();
        // A future-version file enters read-only protection: writes are rejected
        // and its bytes stay untouched.
        let future = serde_json::to_vec(&serde_json::json!({
            "version": 999,
            "sources": [], "favorites": [], "history": [], "settings": Settings::default(), "parses": []
        }))
        .unwrap();
        fs::write(&path, &future).unwrap();
        set_read_error(
            load_state_bytes(&future).err().expect("future version is rejected"),
        );
        assert!(add_favorite(rec.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), future);
        clear_read_error();
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(clear_history().is_err());
        assert_eq!(get_state().history.len(), 1, "failed writes roll back");
        fs::remove_dir(&path).unwrap();
        let _ = fs::remove_file(backup_path_for(&path));
        fs::remove_dir(&root).unwrap();
    }

    #[test]
    fn legacy_state_without_version_is_compacted_and_migrated() {
        let mut value = serde_json::to_value(AppState {
            history: vec![
                watched("a", "1", 12, 10),
                watched("b", "1", 3, 20),
                watched("a", "1", 2, 30),
            ],
            ..Default::default()
        })
        .unwrap();
        value.as_object_mut().unwrap().remove("version");
        let bytes = serde_json::to_vec(&value).unwrap();
        let migrated = load_state_bytes(&bytes).unwrap();
        assert_eq!(migrated.version, STATE_VERSION);
        assert_eq!(migrated.history.len(), 2);
        assert_eq!(migrated.history[0].key, "a|1|第2集");
        assert_eq!(migrated.history[1].key, "b|1|第3集");
    }

    #[test]
    fn future_version_state_is_rejected_without_migration() {
        let bytes = serde_json::to_vec(&serde_json::json!({
            "version": 999,
            "sources": [], "favorites": [], "history": [],
            "settings": Settings::default(), "parses": []
        }))
        .unwrap();
        let err = load_state_bytes(&bytes).unwrap_err();
        assert!(err.contains("更新版本"), "{err}");
    }

    #[test]
    fn save_keeps_previous_parseable_state_as_backup() {
        let dir = temp_dir("backup");
        let path = dir.join("state.json");
        let first = sample_state();
        persist_at(&path, &first).unwrap();
        assert!(!backup_path_for(&path).exists(), "no previous file yet");

        let mut second = first.clone();
        second.settings.font_scale = 1.3;
        persist_at(&path, &second).unwrap();
        let bak = load_state_bytes(&fs::read(backup_path_for(&path)).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&bak).unwrap(), serde_json::to_value(&first).unwrap());

        let mut third = second.clone();
        third.settings.font_scale = 1.4;
        persist_at(&path, &third).unwrap();
        let bak = load_state_bytes(&fs::read(backup_path_for(&path)).unwrap()).unwrap();
        assert_eq!(bak.settings.font_scale, 1.3, "only one backup, the previous one");

        // A corrupt file must not replace the good backup.
        fs::write(&path, b"{broken").unwrap();
        persist_at(&path, &fourth()).unwrap();
        let bak = load_state_bytes(&fs::read(backup_path_for(&path)).unwrap()).unwrap();
        assert_eq!(bak.settings.font_scale, 1.3);
        let disk = load_state_bytes(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk.settings.font_scale, 1.5);
        fs::remove_dir_all(&dir).unwrap();
    }

    fn fourth() -> AppState {
        let mut s = sample_state();
        s.settings.font_scale = 1.5;
        s
    }

    #[test]
    fn backup_failure_does_not_block_main_save() {
        let dir = temp_dir("bakfail");
        let path = dir.join("state.json");
        persist_at(&path, &sample_state()).unwrap();
        // A directory where the backup file should go makes the backup rename fail.
        fs::create_dir(backup_path_for(&path)).unwrap();
        let mut next = sample_state();
        next.settings.font_scale = 1.2;
        persist_at(&path, &next).unwrap();
        let disk = load_state_bytes(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk.settings.font_scale, 1.2);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restore_uses_good_backup_and_preserves_corrupt_copy() {
        let dir = temp_dir("restore");
        let path = dir.join("state.json");
        let old = sample_state();
        persist_at(&path, &old).unwrap();
        let mut newer = old.clone();
        newer.history.clear();
        persist_at(&path, &newer).unwrap();
        fs::write(&path, b"{broken").unwrap();

        let restored = restore_backup_at(&path).unwrap();
        assert_eq!(serde_json::to_value(&restored).unwrap(), serde_json::to_value(&old).unwrap());
        let disk = load_state_bytes(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(disk.version, STATE_VERSION);
        assert_eq!(disk.history.len(), 1);
        assert_eq!(disk.sources.len(), 1);
        let copies: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with("state.json.corrupt-"))
            .collect();
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(fs::read(dir.join(&copies[0])).unwrap(), b"{broken");

        // After recovery, normal saves work again.
        let mut again = restored.clone();
        again.settings.font_scale = 1.1;
        persist_at(&path, &again).unwrap();
        assert_eq!(load_state_bytes(&fs::read(&path).unwrap()).unwrap().settings.font_scale, 1.1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restore_without_good_backup_leaves_files_untouched() {
        let dir = temp_dir("nobak");
        let path = dir.join("state.json");
        fs::write(&path, b"{broken").unwrap();
        let err = restore_backup_at(&path).unwrap_err();
        assert!(err.contains("没有可用的备份"), "{err}");
        assert_eq!(fs::read(&path).unwrap(), b"{broken");
        assert!(!backup_path_for(&path).exists());

        fs::write(backup_path_for(&path), b"not json").unwrap();
        let err = restore_backup_at(&path).unwrap_err();
        assert!(err.contains("备份文件"), "{err}");
        assert_eq!(fs::read(&path).unwrap(), b"{broken");
        assert_eq!(fs::read(backup_path_for(&path)).unwrap(), b"not json");
        assert!(!fs::read_dir(&dir)
            .unwrap()
            .any(|e| e.unwrap().file_name().to_string_lossy().contains(".corrupt-")));

        let future = serde_json::to_vec(&serde_json::json!({
            "version": 999,
            "sources": [], "favorites": [], "history": [],
            "settings": Settings::default(), "parses": []
        }))
        .unwrap();
        fs::write(backup_path_for(&path), &future).unwrap();
        assert!(restore_backup_at(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{broken");
        assert_eq!(fs::read(backup_path_for(&path)).unwrap(), future);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn storage_status_reports_usable_backup() {
        let dir = temp_dir("status");
        let path = dir.join("state.json");
        persist_at(&path, &sample_state()).unwrap();
        let status = storage_status_at(&path);
        assert!(!status.has_backup, "only one save so far");
        persist_at(&path, &fourth()).unwrap();
        let status = storage_status_at(&path);
        assert!(status.has_backup);
        assert!(status.backup_mtime_ms.is_some());
        assert_eq!(status.data_dir, dir.to_string_lossy().to_string());
        fs::write(backup_path_for(&path), b"bad").unwrap();
        assert!(!storage_status_at(&path).has_backup);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn library_export_import_roundtrip_preserves_everything() {
        let mut state = sample_state();
        state.history.push(watched("mine", "43", 1, 9));
        let exported = serde_json::to_string(&LibraryBackup::new(&state, 1234)).unwrap();
        let envelope: serde_json::Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(envelope["format"], "uzlite-library");
        assert_eq!(envelope["version"], 1);
        assert_eq!(envelope["exported_at"], 1234);
        assert_eq!(envelope["state"]["version"], STATE_VERSION);

        let parsed = parse_library_backup(&exported).unwrap();
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            serde_json::to_value(&state).unwrap()
        );
        assert_eq!(import_summary(&parsed), ImportSummary {
            sources: 1, parses: 1, favorites: 1, history: 2
        });

        // Import over an existing file writes the new state and backs up the old one.
        let dir = temp_dir("import");
        let path = dir.join("state.json");
        let original = AppState::default();
        persist_at(&path, &original).unwrap();
        let next = parse_library_backup(&exported).unwrap();
        persist_at(&path, &next).unwrap();
        let disk = load_state_bytes(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&disk).unwrap(), serde_json::to_value(&state).unwrap());
        let bak = load_state_bytes(&fs::read(backup_path_for(&path)).unwrap()).unwrap();
        assert_eq!(serde_json::to_value(&bak).unwrap(), serde_json::to_value(&original).unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn invalid_backups_are_rejected_and_change_nothing() {
        let dir = temp_dir("reject");
        let path = dir.join("state.json");
        let original = sample_state();
        persist_at(&path, &original).unwrap();
        let original_bytes = fs::read(&path).unwrap();
        let good = serde_json::to_value(LibraryBackup::new(&original, 1)).unwrap();

        let mut cases: Vec<serde_json::Value> = Vec::new();
        cases.push(serde_json::Value::String("not json".into()));
        // missing fields
        let mut missing_state = good.clone();
        missing_state.as_object_mut().unwrap().remove("state");
        cases.push(missing_state);
        let mut missing_format = good.clone();
        missing_format.as_object_mut().unwrap().remove("format");
        cases.push(missing_format);
        // wrong format
        let mut wrong_format = good.clone();
        wrong_format["format"] = "other".into();
        cases.push(wrong_format);
        // future envelope version
        let mut future_version = good.clone();
        future_version["version"] = 2.into();
        cases.push(future_version);
        // future state version
        let mut future_state = good.clone();
        future_state["state"]["version"] = 999.into();
        cases.push(future_state);
        // invalid source identifiers / duplicates
        for mutate in [
            |s: &mut serde_json::Value| s["state"]["sources"][0]["name"] = "".into(),
            |s: &mut serde_json::Value| s["state"]["sources"][0]["name"] = "a|b".into(),
            |s: &mut serde_json::Value| {
                let dup = s["state"]["sources"][0].clone();
                let mut different = dup.clone();
                different["name"] = "second".into();
                s["state"]["sources"].as_array_mut().unwrap().push(different);
            },
            |s: &mut serde_json::Value| {
                let mut duplicate_name = s["state"]["sources"][0].clone();
                duplicate_name["api"] = "https://other.invalid/vod".into();
                s["state"]["sources"].as_array_mut().unwrap().push(duplicate_name);
            },
            |s: &mut serde_json::Value| s["state"]["settings"]["font_scale"] = 2.0.into(),
            |s: &mut serde_json::Value| s["state"]["settings"]["font_scale"] = 0.5.into(),
            |s: &mut serde_json::Value| s["state"]["settings"]["auto_next_delay"] = 601.into(),
            |s: &mut serde_json::Value| s["state"]["settings"]["volume"] = 2.0.into(),
            |s: &mut serde_json::Value| s["state"]["history"][0]["progress"] = 1.5.into(),
        ] {
            let mut case = good.clone();
            mutate(&mut case);
            cases.push(case);
        }

        for case in cases {
            let text = match &case {
                serde_json::Value::String(s) => s.clone(),
                _ => case.to_string(),
            };
            assert!(parse_library_backup(&text).is_err(), "should reject: {text}");
        }
        assert_eq!(fs::read(&path).unwrap(), original_bytes);
        assert!(!backup_path_for(&path).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn import_compacts_history_and_accepts_legacy_state_version() {
        let mut history = Vec::new();
        for i in 0..205u64 {
            history.push(watched("a", &i.to_string(), 1, i));
        }
        let mut state = AppState::default();
        state.history = history;
        let mut value = serde_json::to_value(LibraryBackup::new(&state, 1)).unwrap();
        value["state"].as_object_mut().unwrap().remove("version");
        let parsed = parse_library_backup(&value.to_string()).unwrap();
        assert_eq!(parsed.version, STATE_VERSION);
        assert_eq!(parsed.history.len(), 200);
        assert_eq!(parsed.history[0].id, "204");

        // Same-address + same-format duplicates across differing names are rejected.
        let mut dup = serde_json::to_value(LibraryBackup::new(&sample_state(), 1)).unwrap();
        let mut second = dup["state"]["sources"][0].clone();
        second["name"] = "other".into();
        second["format"] = "auto".into();
        dup["state"]["sources"].as_array_mut().unwrap().push(second);
        assert_eq!(
            dup["state"]["sources"][0]["api"],
            dup["state"]["sources"][1]["api"]
        );
        assert!(parse_library_backup(&dup.to_string()).is_err());
        assert_eq!(
            crate::tvbox::site_key("https://example.invalid/vod", SourceFormat::Auto),
            crate::tvbox::site_key("https://example.invalid/vod", SourceFormat::Auto)
        );
    }

    #[test]
    fn linked_source_allows_same_base_adaptation_but_rejects_other_hosts() {
        let mut state = AppState::default();
        let mut src = Source::new("demo", "https://host.example/api.php/provide/vod");
        src.format = SourceFormat::Auto;
        state.sources.push(src.clone());
        state.favorites.push(Record {
            key: "demo|1".into(),
            source: "demo".into(),
            id: "1".into(),
            ..Default::default()
        });
        let mut adapted = src.clone();
        adapted.api =
            "https://host.example/api.php/provide/vod/from/testm3u8/at/xml/".into();
        adapted.format = SourceFormat::Xml;
        assert!(validate_sources(&state, &[adapted.clone()]).is_ok());

        let mut fmt = src.clone();
        fmt.format = SourceFormat::Json;
        assert!(validate_sources(&state, &[fmt]).is_ok());

        let mut other_host = adapted.clone();
        other_host.api = "https://other.example/api.php/provide/vod/from/testm3u8/at/xml/".into();
        assert!(validate_sources(&state, &[other_host]).is_err());
        let mut other_path = adapted.clone();
        other_path.api =
            "https://host.example/api.php/provide/vod2/from/testm3u8/at/xml/".into();
        assert!(validate_sources(&state, &[other_path]).is_err());
    }
}
