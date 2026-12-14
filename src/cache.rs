//! 内存 TTL 缓存 + 单飞（single-flight）合并
//!
//! 解决两个真实痛点：
//! 1. 重复打开首页/分类 → 每次都重新采集全部源（5 源 × 100ms = 500ms）
//! 2. 用户快速切换页面 → 同一请求并发触发多次，浪费带宽
//!
//! 实测收益见 OPTIMIZE.md「体验优化」章节。

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 一条缓存项
struct Entry<V> {
    value: V,
    expires: Instant,
}

/// 泛型 TTL 缓存。容量受限，避免长期运行内存膨胀。
pub struct TtlCache<K, V> {
    map: Mutex<HashMap<K, Entry<V>>>,
    ttl: Duration,
    cap: usize,
}

impl<K: Eq + Hash + Clone, V: Clone> TtlCache<K, V> {
    pub fn new(ttl: Duration, cap: usize) -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
            ttl,
            cap,
        }
    }

    pub fn get(&self, k: &K) -> Option<V> {
        let now = Instant::now();
        let mut m = self.map.lock().ok()?;
        match m.get(k) {
            Some(e) if e.expires > now => Some(e.value.clone()),
            Some(_) => {
                m.remove(k); // 过期即清
                None
            }
            None => None,
        }
    }

    pub fn put(&self, k: K, v: V) {
        let now = Instant::now();
        if let Ok(mut m) = self.map.lock() {
            // 容量保护：满了先清过期，仍满则清最旧（简单策略，够用）
            if m.len() >= self.cap {
                m.retain(|_, e| e.expires > now);
                if m.len() >= self.cap {
                    if let Some(oldest) = m
                        .iter()
                        .min_by_key(|(_, e)| e.expires)
                        .map(|(k, _)| k.clone())
                    {
                        m.remove(&oldest);
                    }
                }
            }
            m.insert(
                k,
                Entry {
                    value: v,
                    expires: now + self.ttl,
                },
            );
        }
    }

    pub fn clear(&self) {
        if let Ok(mut m) = self.map.lock() {
            m.clear();
        }
    }

    pub fn len(&self) -> usize {
        self.map.lock().map(|m| m.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 删除匹配前缀的所有键（源列表变更时失效缓存）
    pub fn invalidate_prefix<F: Fn(&K) -> bool>(&self, pred: F) {
        if let Ok(mut m) = self.map.lock() {
            m.retain(|k, _| !pred(k));
        }
    }
}

/// 单飞：同一 key 的并发请求只执行一次，其余等待复用结果。
/// 用 tokio 的 OnceCell 语义 + 共享 future 结果实现。
pub struct SingleFlight<T: Clone> {
    inflight: Arc<Mutex<HashMap<String, Arc<tokio::sync::Notify>>>>,
    done: Arc<Mutex<HashMap<String, T>>>,
}

impl<T: Clone> Default for SingleFlight<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone> SingleFlight<T> {
    pub fn new() -> Self {
        Self {
            inflight: Arc::new(Mutex::new(HashMap::new())),
            done: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 若已有同 key 请求在飞，等待并返回其结果；否则执行 f 并广播结果。
    pub async fn run<F, Fut>(&self, key: String, f: F) -> T
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = T>,
    {
        // 检查是否已有在飞请求
        let wait_notify = {
            let mut m = self.inflight.lock().unwrap();
            if let Some(n) = m.get(&key) {
                Some(n.clone())
            } else {
                let n = Arc::new(tokio::sync::Notify::new());
                m.insert(key.clone(), n.clone());
                None
            }
        };

        if let Some(n) = wait_notify {
            // 等待首个请求完成
            n.notified().await;
            if let Some(v) = self.done.lock().unwrap().get(&key) {
                return v.clone();
            }
            // 极端情况：结果被清理，退化为自行执行
        }

        // 首个请求：执行并广播
        let result = f().await;
        {
            let mut d = self.done.lock().unwrap();
            d.insert(key.clone(), result.clone());
            // 清理 inflight，唤醒等待者
            if let Some(n) = self.inflight.lock().unwrap().remove(&key) {
                n.notify_waiters();
            }
            // done 表只保留短暂时间，避免膨胀
            if d.len() > 64 {
                d.clear();
                d.insert(key, result.clone());
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn cache_hit_and_expire() {
        // 不依赖繁忙构建机能否在 120ms 内调度测试线程。
        let key = String::from("a");
        let c = TtlCache::new(Duration::from_secs(60), 16);
        c.put(key.clone(), 1);
        assert_eq!(c.get(&key), Some(1));
        c.map.lock().unwrap().get_mut(&key).unwrap().expires = Instant::now();
        assert_eq!(c.get(&key), None, "过期后应为 None");
        assert!(c.is_empty());
    }

    #[test]
    fn cache_capacity_evicts() {
        let c: TtlCache<String, i32> = TtlCache::new(Duration::from_secs(60), 3);
        for i in 0..5 {
            c.put(format!("k{}", i), i);
        }
        assert!(c.len() <= 3, "容量应受限，实际 {}", c.len());
    }

    #[test]
    fn invalidate_prefix_works() {
        let c: TtlCache<String, i32> = TtlCache::new(Duration::from_secs(60), 16);
        c.put("home:西瓜".into(), 1);
        c.put("home:如意".into(), 2);
        c.put("detail:1".into(), 3);
        c.invalidate_prefix(|k| k.starts_with("home:"));
        assert_eq!(c.get(&"home:西瓜".into()), None);
        assert_eq!(c.get(&"detail:1".into()), Some(3));
    }

    #[tokio::test]
    async fn single_flight_dedups() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let sf: SingleFlight<i32> = SingleFlight::new();
        let counter = Arc::new(AtomicUsize::new(0));

        let mut handles = Vec::new();
        for _ in 0..5 {
            let sf = &sf;
            let c = counter.clone();
            handles.push(async move {
                sf.run("same".into(), || async {
                    c.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    42
                })
                .await
            });
        }
        let results = futures::future::join_all(handles).await;
        assert!(results.iter().all(|&r| r == 42), "所有等待者应拿到同一结果");
        let calls = counter.load(Ordering::SeqCst);
        assert!(calls < 5, "单飞应合并请求，实际执行 {} 次", calls);
    }
}
