use crate::model::{AppState, Record};
use once_cell::sync::OnceCell;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

static STATE: OnceCell<Mutex<AppState>> = OnceCell::new();
static PATH: OnceCell<PathBuf> = OnceCell::new();

fn data_path() -> PathBuf {
    PATH.get_or_init(|| {
        let dir = std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        dir.join("UZLite").join("state.json")
    })
    .clone()
}

pub fn init() {
    let p = data_path();
    // Never silently replace a damaged library with an empty one.
    let mut loaded = match fs::read(&p) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            READ_ERROR
                .set("配置文件无法解析，已禁止覆盖。请先备份并修复 state.json".into())
                .ok();
            AppState::default()
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => AppState::default(),
        Err(e) => {
            READ_ERROR.set(format!("读取失败，已禁止覆盖：{e}")).ok();
            AppState::default()
        }
    };
    // 旧版按集存储。启动时先合并内存视图，下一次正常保存时原子写回。
    compact_history(&mut loaded.history);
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

static READ_ERROR: OnceCell<String> = OnceCell::new();

pub fn read_error() -> Option<String> {
    READ_ERROR.get().cloned()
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

fn persist(s: &AppState) -> std::io::Result<()> {
    use std::io::Write;
    let path = data_path();
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let write = || {
        let mut f = fs::File::create(&temp)?;
        f.write_all(&serde_json::to_vec(s)?)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&temp, &path)
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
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
        if !unchanged && state.history.iter().chain(&state.favorites).any(|r| r.source == src.name) {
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
    use crate::model::{Record, Settings};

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
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(clear_history().is_err());
        assert_eq!(get_state().history.len(), 1, "failed writes roll back");
        fs::remove_dir(&path).unwrap();
        fs::remove_dir(&root).unwrap();
    }
}
