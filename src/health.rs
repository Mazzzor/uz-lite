//! 源健康度跟踪与熔断
//!
//! ## 解决什么问题（E5，2026-12-13）
//!
//! 用户机器上 state.json 只剩一个指向 `127.0.0.1:9920` 的本地镜像源，
//! 镜像服务没启动 → 首页 0 条、搜索 0 条，界面只显示"暂无数据"，看不出原因。
//!
//! 另外：失效源每次请求都要等 4~8 秒超时。10 个源里 8 个失效时，
//! 首页光等超时就 3 秒（并发取最慢者）。这是"首页很慢"的真实来源之一。
//!
//! ## 策略
//!
//! - 每次请求记录成功/失败
//! - 连续失败 ≥3 次 → 熔断 5 分钟，期间直接跳过（不再等超时）
//! - 成功一次立即恢复
//! - 熔断到期后放行一次试探（半开状态）

use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FAIL_THRESHOLD: u32 = 3;
const COOLDOWN: Duration = Duration::from_secs(300);

#[derive(Debug, Clone)]
struct Health {
    ok: u64,
    fail: u64,
    consecutive_fail: u32,
    last_ms: i64,
    tripped_at: Option<Instant>,
    last_error: String,
}

impl Default for Health {
    fn default() -> Self {
        Health {
            ok: 0,
            fail: 0,
            consecutive_fail: 0,
            last_ms: -1,
            tripped_at: None,
            last_error: String::new(),
        }
    }
}

static HEALTH: Lazy<Mutex<HashMap<String, Health>>> = Lazy::new(|| Mutex::new(HashMap::new()));

fn lock() -> std::sync::MutexGuard<'static, HashMap<String, Health>> {
    HEALTH.lock().unwrap_or_else(|e| e.into_inner())
}

/// 是否应跳过该源（熔断中）
pub fn is_tripped(name: &str) -> bool {
    let mut g = lock();
    let h = match g.get_mut(name) {
        Some(h) => h,
        None => return false,
    };
    match h.tripped_at {
        Some(t) if t.elapsed() < COOLDOWN => true,
        Some(_) => {
            // 冷却结束，半开：清标记放行一次
            h.tripped_at = None;
            h.consecutive_fail = 0;
            false
        }
        None => false,
    }
}

/// 记录一次成功
pub fn record_ok(name: &str, ms: i64) {
    let mut g = lock();
    let h = g.entry(name.to_string()).or_default();
    h.ok += 1;
    h.consecutive_fail = 0;
    h.last_ms = ms;
    h.tripped_at = None;
    h.last_error.clear();
}

// 搜索是可选能力，失败需要提示，但不能据此熔断首页和分类。
pub fn record_search_fail(name: &str, err: &str) {
    let mut g = lock();
    let h = g.entry(name.to_string()).or_default();
    h.fail += 1;
    h.last_ms = -1;
    h.last_error = format!("搜索：{}", err.chars().take(120).collect::<String>());
}

/// 记录一次失败
pub fn record_fail(name: &str, err: &str) {
    // 429 不是「源坏了」，是「我们请求太密」。这种情况熔断 5 分钟反而更糟：
    // 用户等 5 分钟后再点，仍然是同一个 IP、同一个配额，只是白白看不到内容。
    // 所以 429 只计数、不累加 consecutive_fail、不触发熔断。
    if is_rate_limited(err) {
        let mut g = lock();
        let h = g.entry(name.to_string()).or_default();
        h.fail += 1;
        h.last_ms = -1;
        h.last_error = err.chars().take(120).collect();
        return;
    }
    let mut g = lock();
    let h = g.entry(name.to_string()).or_default();
    h.fail += 1;
    h.consecutive_fail += 1;
    h.last_ms = -1;
    h.last_error = err.chars().take(120).collect();
    if h.consecutive_fail >= FAIL_THRESHOLD {
        h.tripped_at = Some(Instant::now());
    }
}

/// 判断一条错误信息是不是源站限流（429）。
///
/// 单独识别它有两个用途：
///   1. `record_fail` 里不把它算进熔断计数（限流是临时的，不是源挂了）；
///   2. 前端/日志可以给出「请求太频繁，稍等几秒」这种能操作的提示，
///      而不是把 `HTTP 429 Too Many Requests` 原样甩给用户。
pub fn is_rate_limited(err: &str) -> bool {
    err.contains("429")
}

/// 单个源的健康快照（供设置页/诊断展示）
#[derive(serde::Serialize, Debug, Clone)]
pub struct SourceHealth {
    pub name: String,
    pub ok: u64,
    pub fail: u64,
    pub last_ms: i64,
    pub tripped: bool,
    pub last_error: String,
}

/// 全部源的健康快照
pub fn snapshot() -> Vec<SourceHealth> {
    let g = lock();
    let mut v: Vec<SourceHealth> = g
        .iter()
        .map(|(k, h)| SourceHealth {
            name: k.clone(),
            ok: h.ok,
            fail: h.fail,
            last_ms: h.last_ms,
            tripped: h
                .tripped_at
                .map(|t| t.elapsed() < COOLDOWN)
                .unwrap_or(false),
            last_error: h.last_error.clone(),
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// 清空健康记录（源列表变更时调用）
pub fn reset() {
    lock().clear();
}

/// 只清除单个源的记录（测试用）
///
/// 测试必须用它而不是 `reset()`：`reset()` 清的是全局 map，
/// 而 cargo test 默认多线程并行跑，三个用例互相清对方的计数器，
/// 导致 `trips_after_threshold` 偶发失败（实测复现）。
#[cfg(test)]
fn clear_one(name: &str) {
    lock().remove(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_search_failures_do_not_trip_catalog() {
        let name = "mixed-search-down";
        clear_one(name);
        for _ in 0..=FAIL_THRESHOLD {
            record_search_fail(name, "服务不可用");
        }
        assert!(!is_tripped(name));
        clear_one(name);
    }

    #[test]
    fn trips_after_threshold() {
        let n = "test-trip";
        clear_one(n);
        assert!(!is_tripped(n));
        for i in 0..FAIL_THRESHOLD {
            assert!(!is_tripped(n), "第 {} 次失败前不该熔断", i);
            record_fail(n, "conn refused");
        }
        assert!(is_tripped(n), "连续失败 {} 次后必须熔断", FAIL_THRESHOLD);
    }

    #[test]
    fn success_resets_trip() {
        let n = "test-reset";
        clear_one(n);
        for _ in 0..FAIL_THRESHOLD {
            record_fail(n, "err");
        }
        assert!(is_tripped(n));
        record_ok(n, 100);
        assert!(!is_tripped(n), "成功后必须恢复");
    }

    #[test]
    fn snapshot_reports_state() {
        let n = "test-snap";
        clear_one(n);
        record_ok(n, 42);
        let s = snapshot();
        let e = s.iter().find(|x| x.name == n).expect("快照应包含该源");
        assert_eq!(e.ok, 1);
        assert_eq!(e.last_ms, 42);
        assert!(!e.tripped);
    }

    #[test]
    fn rate_limit_does_not_trip() {
        // 429 是「我们请求太密」，不是「源挂了」。连续 429 不能熔断，
        // 否则用户等 5 分钟后仍是同一 IP 同一配额，白白看不到内容。
        let n = "test-429";
        clear_one(n);
        for _ in 0..(FAIL_THRESHOLD * 3) {
            record_fail(n, "HTTP 429 Too Many Requests");
        }
        assert!(!is_tripped(n), "429 不能触发熔断");
        // 但普通错误累计到阈值仍然要熔断
        for _ in 0..FAIL_THRESHOLD {
            record_fail(n, "连接超时");
        }
        assert!(is_tripped(n), "普通错误累计到阈值必须熔断");
    }
}
