// 不显示控制台窗口：没有这行时 release 版会以「控制台程序」启动，
// 双击 exe 会先弹一个黑色 cmd 窗口。debug 构建保留控制台便于看 println。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod hg;
use model::{PlayLine, Record, Settings, Source, VodClass, VodView};
use tauri::Manager;
use uzlite::{adfilter, health, imgcache, model, net, parseapi, store, vod};

// ---------------- 本地状态命令 ----------------

#[tauri::command]
fn get_state() -> model::AppState {
    store::get_state()
}

#[tauri::command]
fn storage_error() -> Option<String> {
    store::read_error()
}

#[tauri::command]
fn storage_status() -> store::StorageStatus {
    store::storage_status()
}

/// 从 state.json.bak 恢复：保留损坏副本、清除只读错误并刷新过滤与缓存
#[tauri::command]
fn restore_backup() -> Result<(), String> {
    store::restore_backup()?;
    let state = store::get_state();
    apply_filter(&state.settings);
    vod::invalidate_caches();
    Ok(())
}

/// 导出个人片库备份（JSON 文本），读取错误状态下拒绝导出
#[tauri::command]
fn export_library() -> Result<String, String> {
    store::export_library()
}

/// 导入个人片库备份：校验通过并写盘成功后才替换内存状态
#[tauri::command]
fn import_library(text: String) -> Result<store::ImportSummary, String> {
    let summary = store::import_library(&text)?;
    let state = store::get_state();
    apply_filter(&state.settings);
    vod::invalidate_caches();
    Ok(summary)
}

#[tauri::command]
fn set_sources(sources: Vec<Source>) -> Result<(), String> {
    store::set_sources(sources)?;
    vod::invalidate_caches();
    Ok(())
}

fn apply_filter(s: &Settings) {
    adfilter::set(if s.ad_filter {
        s.block_classes.clone()
    } else {
        vec![]
    });
}

#[tauri::command]
fn set_settings(s: Settings) -> Result<(), String> {
    store::set_settings(s.clone())?;
    apply_filter(&s);
    vod::invalidate_caches();
    Ok(())
}

#[tauri::command]
fn set_auto_next(enabled: bool) -> Result<(), String> {
    store::set_auto_next(enabled)
}

#[tauri::command]
fn set_volume(volume: f64) -> Result<(), String> {
    store::set_volume(volume)
}

#[tauri::command]
fn add_favorite(r: Record) -> Result<(), String> {
    store::add_favorite(r)
}

#[tauri::command]
fn del_favorite(key: String) -> Result<(), String> {
    store::del_favorite(&key)
}

#[tauri::command]
fn add_history(r: Record) -> Result<(), String> {
    store::add_history(r)
}

#[tauri::command]
fn del_history(key: String) -> Result<(), String> {
    store::del_history(&key)
}

#[tauri::command]
fn clear_history() -> Result<(), String> {
    store::clear_history()
}

#[tauri::command]
fn update_progress(key: String, progress: f64) -> Result<(), String> {
    store::update_progress(&key, progress)
}

#[tauri::command]
fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

// ---------------- 封面图缓存 ----------------

/// 取封面图：先查磁盘缓存，未命中则下载并落盘，返回 data URI 供 <img src> 直接使用。
/// 下载失败返回空串，前端据此降级为占位样式。
#[tauri::command]
async fn cover(url: String) -> String {
    // 1. 命中磁盘缓存
    if let Some(bytes) = imgcache::get(&url) {
        return to_data_uri(&bytes);
    }
    // 2. 下载
    match vod::download_image(&url).await {
        Ok(bytes) => {
            imgcache::put(&url, &bytes);
            to_data_uri(&bytes)
        }
        Err(_) => String::new(),
    }
}

fn to_data_uri(bytes: &[u8]) -> String {
    use base64::Engine as _;
    let mime = sniff_mime(bytes);
    format!(
        "data:{};base64,{}",
        mime,
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn sniff_mime(b: &[u8]) -> &'static str {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if b.starts_with(b"\x89PNG") {
        "image/png"
    } else if b.starts_with(b"GIF8") {
        "image/gif"
    } else if b.len() > 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

#[tauri::command]
fn imgcache_stats() -> (usize, u64) {
    imgcache::stats()
}

#[tauri::command]
fn imgcache_clear() {
    imgcache::clear()
}

/// 手动清空列表/详情缓存（设置页「刷新」按钮用）
#[tauri::command]
fn clear_caches() {
    vod::invalidate_caches();
}

/// 源健康度快照：设置页展示每个源的成功/失败次数、延迟、是否熔断
#[tauri::command]
fn source_health() -> Vec<health::SourceHealth> {
    health::snapshot()
}

/// 已被判定为「不支持 wd 搜索」的源名（忽略关键词返回全量）
#[tauri::command]
fn search_unsupported() -> Vec<String> {
    vod::search_unsupported(&store::enabled_sources(None))
}

/// 网络分流策略快照：设置页展示哪个域名走哪条通道，便于排查"某类内容加载不出来"
#[tauri::command]
fn net_routing() -> Vec<(String, String)> {
    net::routing_table()
}

// ---------------- 在线更新（GitHub Releases） ----------------

#[tauri::command]
async fn update_check() -> Result<uzlite::update::UpdateInfo, String> {
    uzlite::update::check().await
}

#[tauri::command]
async fn update_download(
    url: String,
    name: String,
    size: u64,
    md5: Option<String>,
) -> Result<String, String> {
    uzlite::update::download(&url, &name, size, md5.as_deref()).await
}

#[tauri::command]
fn update_download_state() -> uzlite::update::DlState {
    uzlite::update::progress()
}

#[tauri::command]
fn update_apply(app: tauri::AppHandle, path: String) -> Result<(), String> {
    let new_exe = std::path::PathBuf::from(&path);
    if !new_exe.is_file() {
        return Err("更新文件不存在，请重新下载".into());
    }
    let cur_exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序：{e}"))?;
    if new_exe == cur_exe {
        return Err("更新文件与当前程序相同".into());
    }
    #[cfg(not(windows))]
    return Err("仅支持 Windows".into());

    let script_path = uzlite::update::update_dir().join("apply.cmd");
    std::fs::write(&script_path, uzlite::update::apply_script(&new_exe, &cur_exe))
        .map_err(|e| format!("写入更新脚本失败：{e}"))?;
    // 先结束并清理分片会话，再拉起替换脚本；脚本会在本进程退出后才覆盖 exe
    uzlite::segfast::session::shutdown();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .arg("/C")
            .arg(&script_path)
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .map_err(|e| format!("无法启动更新脚本：{e}"))?;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(600));
        app.exit(0);
    });
    Ok(())
}

// ---------------- 源管理 / TVBox 导入导出 ----------------

/// 导入 TVBox 配置文本，返回「新增/更新/跳过」统计
#[tauri::command]
fn import_tvbox(text: String) -> Result<model::ImportReport, String> {
    store::import_tvbox(&text)
}

/// 导出当前配置为 TVBox 兼容 JSON
#[tauri::command]
fn export_tvbox() -> String {
    store::export_tvbox()
}

/// 探测同一基础地址的候选接口后缀，返回最佳候选（不写库）
#[tauri::command]
async fn probe_source_urls(
    api: String,
    format: String,
) -> Result<uzlite::adapt::ProbeReport, String> {
    uzlite::adapt::probe_source_urls(&api, &format).await
}

/// 对已存源探测并写回最佳接口地址与格式
#[tauri::command]
async fn adapt_source(source_name: String) -> Result<uzlite::adapt::AdaptReport, String> {
    let report = uzlite::adapt::adapt_source(&source_name).await?;
    if report.updated {
        uzlite::vod::invalidate_caches();
    }
    Ok(report)
}

/// 按给定顺序重排源（前端拖拽排序后调用）
#[tauri::command]
fn reorder_sources(order: Vec<String>) -> Result<(), String> {
    store::reorder_sources(order)
}

/// 单源测速 + 分类数，用于源管理界面显示"这个源还活着吗"
#[tauri::command]
async fn test_source(source_name: String) -> (bool, i64, usize, String) {
    let state = store::get_state();
    let s = match state.sources.iter().find(|x| x.enabled && x.name == source_name) {
        Some(s) => s.clone(),
        None => return (false, -1, 0, "源不存在".into()),
    };
    let t = std::time::Instant::now();
    let result = vod::probe(&s).await;
    let ms = t.elapsed().as_millis() as i64;
    match result {
        Ok((format, n, count)) => (
            true,
            ms,
            n,
            format!("{} · {} 类 · {} 部", format.label(), n, count),
        ),
        Err(err) => (false, ms, 0, err),
    }
}

// ---------------- 解析接口管理 ----------------

#[tauri::command]
fn set_parses(parses: Vec<model::ParseApi>) -> Result<(), String> {
    store::set_parses(parses)
}

/// 测一个解析接口对给定 m3u8 地址的响应
#[tauri::command]
async fn test_parse(template: String, url: String) -> String {
    let p = model::ParseApi {
        name: "测试".into(),
        template,
        enabled: true,
        weight: 0,
    };
    parseapi::probe(&p, &url).await
}

/// 仅返回已验证的解析结果。无结果时播放器直接走原线路。
#[tauri::command]
async fn resolve_play_url(url: String) -> Option<parseapi::Parsed> {
    let parses = store::get_state().parses;
    parseapi::resolve(&parses, &url).await
}

/// 实测某 URL 走当前分流策略是否可达（供"诊断网络"按钮用）
///
/// 按 `clients_for` 的优先级逐个通道试：系统代理启用时先试代理，
/// 失败再试直连；报告实际成功的那条通道，两条都失败则报告全部失败原因。
#[tauri::command]
async fn net_probe(url: String) -> String {
    let t = std::time::Instant::now();
    let mut fails: Vec<String> = Vec::new();
    for ch in net::channels_for(&url) {
        let label = if ch.proxied { "代理" } else { "直连" };
        match ch
            .client
            .get(&url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
        {
            Ok(r) => {
                net::note_channel(&url, ch.proxied);
                return format!(
                    "{} · HTTP {} · {}ms",
                    label,
                    r.status().as_u16(),
                    t.elapsed().as_millis()
                );
            }
            Err(e) => fails.push(format!("{} · 失败: {}", label, e.without_url())),
        }
    }
    if fails.is_empty() {
        "无可用通道".to_string()
    } else {
        fails.join("；")
    }
}

// ---------------- 采集命令（async，全部并行） ----------------

#[tauri::command]
async fn home(source_name: Option<String>) -> Vec<VodView> {
    let sources = store::enabled_sources(source_name.as_deref());
    vod::aggregate(&sources, "list", &[("pg", "1")], 12).await
}

/// 分类浏览：按「源 + 分类 + 页」拉一页。
///
/// 旧的 `list` 命令聚合了所有源，但 `type_id` 是**源内局部**编号，
/// 同一个数字在不同源里指不同分类，聚合结果必然是混杂的垃圾。
/// 分类页必须让用户先选源（或从首页的源标签点进去），再按该源的分类浏览。
#[tauri::command]
async fn browse(source_name: String, type_id: String, page: u32) -> serde_json::Value {
    let state = store::get_state();
    let Some(s) = state.sources.iter().find(|x| x.enabled && x.name == source_name) else {
        return serde_json::json!({
            "items": [], "total": 0, "pagecount": 0, "page": page.max(1),
            "error": format!("源 {} 不存在", source_name)
        });
    };
    let r = vod::browse(s, &type_id, page).await;
    serde_json::json!({
        "items": r.items,
        "total": r.total,
        "pagecount": r.pagecount,
        "page": r.page,
        "error": r.error,
    })
}

#[tauri::command]
async fn search(wd: String, source_name: Option<String>) -> Vec<VodView> {
    let sources = store::enabled_sources(source_name.as_deref());
    vod::search(&sources, &wd).await
}

#[tauri::command]
async fn classes(source_name: String) -> Result<Vec<VodClass>, String> {
    let state = store::get_state();
    let source = state
        .sources
        .iter()
        .find(|s| s.enabled && s.name == source_name)
        .ok_or("视频源不存在")?;
    // 用 live_classes 而不是 try_classes：分类接口给的列表包含大量
    // 「点进去是空白」的分类（父分类、或源站根本没数据的分类）。
    // 实测百度云 54 个分类里只有 26 个有数据，且它不给 pid，
    // 前端无从判断，只能由后端实测筛掉。
    Ok(vod::live_classes(source).await)
}

/// 详情页只暴露实际可播放（经 m3u8 过滤）的线路名，与 play_lines 保持一致。
fn with_available_lines(mut v: model::Vod, lines: &[PlayLine]) -> model::Vod {
    v.vod_play_from = lines
        .iter()
        .map(|line| line.name.as_str())
        .collect::<Vec<_>>()
        .join("$$$");
    v
}

#[tauri::command]
async fn detail(source_name: String, id: String) -> Result<Option<model::Vod>, String> {
    let state = store::get_state();
    let Some(s) = state.sources.iter().find(|s| s.enabled && s.name == source_name) else {
        return Ok(None);
    };
    vod::detail_checked(s, &id)
        .await
        .map(|(v, lines)| Some(with_available_lines(v, &lines)))
}

/// 取播放线路。源不存在仍返回空数组（前端已先校验并给出提示），
/// 请求/解析失败带上具体原因，避免界面只剩一句无法归因的「未获取到播放线路」。
#[tauri::command]
async fn play_lines(source_name: String, id: String) -> Result<Vec<PlayLine>, String> {
    let state = store::get_state();
    let Some(s) = state.sources.iter().find(|s| s.enabled && s.name == source_name) else {
        return Ok(vec![]);
    };
    vod::lines_checked(s, &id).await
}

#[tauri::command]
async fn bench() -> Vec<(String, i64)> {
    let state = store::get_state();
    vod::bench(&state.sources).await
}

/// 静默测试模式显示窗口：用 SW_SHOWNOACTIVATE 让 WebView2 正常渲染，
/// 但不把窗口激活为前台，避免抢走用户正在输入的焦点。
#[cfg(windows)]
fn quiet_foreground_before_window() -> Option<usize> {
    if std::env::var("UZLITE_TEST_QUIET").is_ok_and(|v| v == "1") {
        let hwnd = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        if !hwnd.is_null() {
            return Some(hwnd as usize);
        }
    }
    None
}

#[cfg(not(windows))]
fn quiet_foreground_before_window() -> Option<usize> {
    None
}

#[cfg(windows)]
fn show_quiet_window(w: &tauri::WebviewWindow, previous: Option<usize>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, SW_SHOWNOACTIVATE,
        SetForegroundWindow, SetWindowLongPtrW, ShowWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };
    if let Ok(hwnd) = w.hwnd() {
        let hwnd_addr = hwnd.0 as usize;
        unsafe {
            // Apply WS_EX_NOACTIVATE synchronously before showing: tauri's
            // set_focusable(false) is queued on the window thread and can race
            // with this show, occasionally letting the off-screen window become
            // the foreground window. Also mark it as a tool window for safety.
            let ex = GetWindowLongPtrW(hwnd.0, GWL_EXSTYLE);
            SetWindowLongPtrW(
                hwnd.0,
                GWL_EXSTYLE,
                ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize,
            );
            ShowWindow(hwnd.0, SW_SHOWNOACTIVATE);
            if let Some(previous) = previous.filter(|&p| p != 0 && p != hwnd_addr) {
                if GetForegroundWindow() as usize == hwnd_addr {
                    SetForegroundWindow(previous as *mut _);
                }
                // Some systems still hand the foreground to a newly created
                // window; keep restoring the user's previous window if that happens.
                std::thread::spawn(move || {
                    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    while std::time::Instant::now() < end {
                        if GetForegroundWindow() as usize == hwnd_addr {
                            SetForegroundWindow(previous as *mut _);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                });
            }
        }
    }
}

#[cfg(not(windows))]
fn show_quiet_window(w: &tauri::WebviewWindow, _previous: Option<usize>) {
    let _ = w.show();
}

fn main() {
    // Single-instance guard before touching storage or any files. A second launch
    // focuses the existing window (or tells the user) and exits with code 0.
    let _instance = uzlite::instance::acquire(&store::data_dir());
    if _instance.is_none() {
        uzlite::instance::focus_existing();
        return;
    }
    // Network clients select their proxy explicitly; leave the process environment intact.
    uzlite::segfast::session::cleanup_stale();
    store::init();
    let state = store::get_state();
    apply_filter(&state.settings);

    let quiet_previous = quiet_foreground_before_window();
    tauri::Builder::default()
        .setup(move |app| {
            // 窗口以隐藏状态创建（tauri.conf.json visible=false），在显示前完成就位。
            // 自动化测试（UZLITE_TEST_QUIET=1）：先移到屏幕外、跳过任务栏并禁止激活，
            // 然后才显示——WebView2 可以正常渲染，但屏幕上不会出现窗口，也不会抢焦点。
            // 位置设置失败时不显示，宁可测试失败也不把窗口弹到用户屏幕上。
            if let Some(w) = app.get_webview_window("main") {
                if std::env::var("UZLITE_TEST_QUIET").is_ok_and(|v| v == "1") {
                    // Set focusable(false) before skip_taskbar so the window-thread
                    // style updates both keep WS_EX_NOACTIVATE (never a transient
                    // focusable visible window that Windows could activate).
                    let _ = w.set_focusable(false);
                    let _ = w.set_skip_taskbar(true);
                    let moved = w
                        .set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
                            -32000, -32000,
                        )))
                        .is_ok();
                    // 显示前再核对一次实际位置：确认确实在屏幕外才显示。
                    if moved
                        && w
                            .outer_position()
                            .is_ok_and(|p| p.x <= -1000 && p.y <= -1000)
                    {
                        show_quiet_window(&w, quiet_previous);
                    }
                } else {
                    let _ = w.show();
                }
            }
            // 诊断模式：UZLITE_DIAG=1 时把 WebView 内真实状态回传到本地镜像日志
            if std::env::var("UZLITE_DIAG").is_ok() {
                if let Some(w) = app.get_webview_window("main") {
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(3000));
                        let js = r#"
(function(){
  var r = {
    href: location.href,
    ready: document.readyState,
    title: document.title,
    bodyLen: document.body ? document.body.innerHTML.length : -1,
    text: document.body ? (document.body.innerText||'').slice(0,200) : '',
    internals: typeof window.__TAURI_INTERNALS__,
    invoke: typeof (window.__TAURI_INTERNALS__||{}).invoke,
    bg: getComputedStyle(document.body||document.documentElement).backgroundColor
  };
  try {
    var x = new XMLHttpRequest();
    x.open('POST','http://127.0.0.1:9920/__diag',true);
    x.setRequestHeader('Content-Type','application/json');
    x.send(JSON.stringify(r));
  } catch(e) {}
})();
"#;
                        for _ in 0..3 {
                            let _ = w.eval(js);
                            std::thread::sleep(std::time::Duration::from_millis(2000));
                        }
                    });
                }
            }
            Ok(())
        })
        .on_window_event(|_, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                uzlite::segfast::session::shutdown();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            del_history,
            storage_error,
            storage_status,
            restore_backup,
            export_library,
            import_library,
            set_volume,
            set_auto_next,
            set_sources,
            set_settings,
            add_favorite,
            del_favorite,
            add_history,
            clear_history,
            update_progress,
            home,
            browse,
            search,
            classes,
            detail,
            play_lines,
            bench,
            version,
            cover,
            imgcache_stats,
            imgcache_clear,
            clear_caches,
            source_health,
            search_unsupported,
            net_routing,
            net_probe,
            import_tvbox,
            export_tvbox,
            probe_source_urls,
            adapt_source,
            reorder_sources,
            hg::hg_request,
            test_source,
            set_parses,
            test_parse,
            resolve_play_url,
            update_check,
            update_download,
            update_download_state,
            update_apply,
            uzlite::segfast::session::seg_get,
            uzlite::segfast::session::seg_support,
            uzlite::segfast::session::seg_begin,
            uzlite::segfast::session::seg_end,
            uzlite::segfast::session::seg_progress,
            uzlite::segfast::session::seg_ranges,
            uzlite::segfast::session::seg_purge,
            uzlite::segfast::session::seg_usage,
            uzlite::segfast::session::seg_prioritize,
        ])
        .run(tauri::generate_context!())
        .expect("启动失败");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_lines_only_count_filtered_m3u8_lines() {
        let from = "A$$$B$$$C";
        let play = "第1集$http://h.invalid/a.m3u8$$$第1集$http://h.invalid/b.mp4$$$第1集$http://h.invalid/c.m3u8";
        let lines = vod::parse_play(from, play);
        assert_eq!(lines.len(), 2);
        let raw = model::Vod {
            vod_play_from: from.into(),
            vod_play_url: play.into(),
            ..Default::default()
        };
        let trimmed = with_available_lines(raw, &lines);
        assert_eq!(trimmed.vod_play_from, "A$$$C");
        assert_eq!(
            trimmed.vod_play_from.split("$$$").filter(|s| !s.is_empty()).count(),
            lines.len()
        );
        let empty = with_available_lines(
            model::Vod { vod_play_from: "A".into(), ..Default::default() },
            &[],
        );
        assert_eq!(empty.vod_play_from, "");
    }

    #[test]
    fn turning_off_filter_keeps_rules_but_shows_blocked_classes() {
        let mut s = Settings::default();
        apply_filter(&s);
        assert!(adfilter::blocked("广告"));
        s.ad_filter = false;
        apply_filter(&s);
        assert!(!adfilter::blocked("广告"));
        assert_eq!(s.block_classes, ["广告"]);
    }

}
