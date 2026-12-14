//! 每个播放器/清晰度有独立会话；会话标识和目录由后端生成。
//! 异步关闭只取消自己的任务，不清空后来打开的剧集。
use super::{
    download, manifest,
    store::{self, Container},
};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{sync::watch, task::JoinHandle};

#[derive(Default)]
pub(super) struct Progress {
    pub done: usize,
    pub bytes: u64,
    pub active: usize,
    pub finished: bool,
    pub failed: HashSet<usize>,
}

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        store::remove_dir(&self.0);
    }
}

pub(super) struct Media {
    pub store: Container,
    state: Mutex<Progress>,
    changed: watch::Sender<()>,
    pub demand: watch::Sender<usize>,
    pub rescue: tokio::sync::Semaphore,
    // 按声明顺序关闭数据文件、解锁，再删除目录。
    _lock: File,
    _folder: Folder,
}
impl Media {
    pub fn update<T>(&self, f: impl FnOnce(&mut Progress) -> T) -> T {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }
    pub fn notify(&self) {
        self.changed.send_replace(());
    }
}

struct Session {
    media: Arc<Media>,
    focus: watch::Sender<usize>,
    job: JoinHandle<()>,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.job.abort();
        self.media.update(|p| p.finished = true);
        self.media.notify();
    }
}

static SESSIONS: LazyLock<Mutex<HashMap<String, Arc<Session>>>> = LazyLock::new(Default::default);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn get_session(id: &str) -> Option<Arc<Session>> {
    SESSIONS.lock().ok()?.get(id).cloned()
}

fn create(total: usize) -> std::io::Result<(String, Arc<Media>)> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let id = format!(
        "v2-{}-{}-{}",
        std::process::id(),
        stamp,
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let root = super::root_dir();
    std::fs::create_dir_all(&root)?;
    let path = root.join(&id);
    std::fs::create_dir(&path)?;
    let folder = Folder(path);
    let lock = File::create_new(folder.0.join("active.lock"))?;
    lock.lock()?;
    let store = Container::open(&folder.0, total)?;
    Ok((
        id,
        Arc::new(Media {
            store,
            state: Mutex::default(),
            changed: watch::channel(()).0,
            demand: watch::channel(usize::MAX).0,
            rescue: tokio::sync::Semaphore::new(1),
            _lock: lock,
            _folder: folder,
        }),
    ))
}

#[tauri::command]
pub async fn seg_begin(urls: Vec<String>, start: usize) -> Result<String, String> {
    manifest::validate(&urls, start)?;
    let total = urls.len();
    let (id, media) = tokio::task::spawn_blocking(move || create(total))
        .await
        .map_err(|_| "无法初始化预加载")?
        .map_err(|_| "临时目录不可用")?;
    let (focus, receiver) = watch::channel(start);
    let mut sessions = SESSIONS.lock().map_err(|_| "无法建立预加载会话")?;
    if sessions.len() >= 3 {
        return Err("已有播放任务".into());
    }
    let job = tokio::spawn(download::run(media.clone(), urls, start, receiver));
    sessions.insert(id.clone(), Arc::new(Session { media, focus, job }));
    Ok(id)
}

fn session_end(id: &str) {
    let old = SESSIONS.lock().ok().and_then(|mut m| m.remove(id));
    drop(old);
}

pub fn shutdown() {
    if let Ok(mut m) = SESSIONS.lock() {
        m.clear();
    }
}

#[tauri::command]
pub async fn seg_end(id: String) {
    session_end(&id);
}

#[tauri::command]
pub fn seg_prioritize(id: String, sn: usize) {
    if let Some(s) = get_session(&id) {
        if sn < s.media.store.total() {
            s.media.demand.send_replace(sn);
            s.focus.send_replace(sn);
        }
    }
}

async fn read_piece(id: &str, index: usize, preview: bool) -> Option<Vec<u8>> {
    let s = get_session(id)?;
    let media = s.media.clone();
    if index >= media.store.total() {
        return None;
    }
    let mut changes = media.changed.subscribe();
    if !preview {
        media.demand.send_replace(index);
        if !media.store.has(index as u64) {
            s.focus.send_replace(index);
        }
    }
    drop(s);
    // 只有主播放器能插队。若服务器卡住，则让原生加载器独立补救。
    let wait = async {
        while !media.store.has(index as u64) {
            if preview || media.update(|p| p.finished || p.failed.contains(&index)) {
                return None;
            }
            changes.changed().await.ok()?;
        }
        Some(())
    };
    tokio::time::timeout(Duration::from_millis(3200), wait)
        .await
        .ok()??;
    tokio::task::spawn_blocking(move || media.store.get(index as u64))
        .await
        .ok()?
}

#[tauri::command]
pub async fn seg_get(session: String, sn: usize, preview: Option<bool>) -> tauri::ipc::Response {
    tauri::ipc::Response::new(
        read_piece(&session, sn, preview.unwrap_or(false))
            .await
            .unwrap_or_default(),
    )
}

#[tauri::command]
pub fn seg_progress(id: String) -> (usize, usize, u64, usize, bool, usize) {
    get_session(&id)
        .map(|s| {
            s.media.update(|p| {
                (
                    p.done,
                    s.media.store.total(),
                    p.bytes,
                    p.active,
                    p.finished,
                    p.failed.len(),
                )
            })
        })
        .unwrap_or((0, 0, 0, 0, true, 0))
}

#[tauri::command]
pub fn seg_ranges(id: String) -> Vec<(u64, u64)> {
    get_session(&id)
        .map(|s| s.media.store.ranges())
        .unwrap_or_default()
}

#[tauri::command]
pub fn seg_usage() -> (u64, usize) {
    super::disk_usage()
}

// 不碰其他实例持有的目录，也不跟随链接。自动清理只处理本版本的临时目录。
fn cleanup(manual: bool) {
    let Ok(entries) = std::fs::read_dir(super::root_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let path = entry.path();
        let Some(id) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if get_session(id).is_some() {
            continue;
        }
        if id.starts_with("v2-") {
            let Ok(lock) = File::options()
                .read(true)
                .write(true)
                .open(path.join("active.lock"))
            else {
                continue;
            };
            if lock.try_lock().is_err() {
                continue;
            }
            drop(lock);
        } else if !manual || !path.join("data.bin").is_file() {
            continue;
        }
        store::remove_dir(&path);
    }
}
pub fn cleanup_stale() {
    cleanup(false);
}

#[tauri::command]
pub async fn seg_purge() -> (u64, usize) {
    tokio::task::spawn_blocking(|| {
        let before = super::disk_usage();
        cleanup(true);
        let after = super::disk_usage();
        (
            before.0.saturating_sub(after.0),
            before.1.saturating_sub(after.1),
        )
    })
    .await
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_session_returns_empty() {
        assert_eq!(seg_progress("no-such".into()).1, 0);
        assert!(seg_ranges("no-such".into()).is_empty());
    }
    #[tokio::test]
    async fn unknown_session_does_not_block() {
        assert!(read_piece("no-such", 0, false).await.is_none());
    }
    #[test]
    fn end_unknown_session_is_noop() {
        session_end("no-such");
    }
}
