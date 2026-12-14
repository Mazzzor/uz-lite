//! 单调度器拥有待下载集合；投递即出队，同一片不重复派发。
//! 拖动不等旧批次结束。取消会话直接丢弃所有网络 future（含退避计时器）。
use super::session::Media;
use futures::{stream::FuturesUnordered, StreamExt};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::{
    sync::watch,
    time::{self, Instant},
};

const MAX: usize = 16;
const MAX_PART: usize = 24 * 1024 * 1024;
const PERIOD: Duration = Duration::from_secs(2);

struct Queue {
    pending: BTreeSet<usize>,
    cursor: usize,
}
impl Queue {
    fn new(count: usize, start: usize) -> Self {
        Self {
            pending: (0..count).collect(),
            cursor: start,
        }
    }
    fn take(&mut self) -> Option<usize> {
        let index = self
            .pending
            .range(self.cursor..)
            .next()
            .or_else(|| self.pending.first())
            .copied()?;
        self.pending.remove(&index);
        self.cursor = index + 1;
        Some(index)
    }
}

struct Rate {
    limit: usize,
    last: f64,
    probe: bool,
}
impl Rate {
    fn new() -> Self {
        Self {
            limit: 4,
            last: 0.0,
            probe: false,
        }
    }

    // 新增连接无收益就撤回；下载停滞或错误累计时主动降并发。
    fn sample(&mut self, bps: f64, errors: usize) {
        if errors > 0 || bps <= 0.0 || bps < self.last * 0.75 {
            self.limit = (self.limit / 2).max(2);
            self.probe = false;
        } else if self.probe && bps < self.last * 1.08 {
            self.limit = self.limit.saturating_sub(2).max(2);
            self.probe = false;
        } else if self.last == 0.0 || bps > self.last * 1.08 {
            self.limit = (self.limit + 2).min(MAX);
            self.probe = true;
        } else {
            self.probe = false;
        }
        self.last = bps;
    }
}

#[derive(Debug, PartialEq)]
enum Failure {
    Network,
    Throttled,
    Disk,
    Unsupported,
}

#[derive(Clone, Copy)]
enum Input<'a> {
    Part(&'a Media, usize),
    Key,
    Init,
}

async fn request(media: &Media, url: &str, index: usize) -> Result<Vec<u8>, Failure> {
    get(url, Input::Part(media, index)).await
}

async fn get(url: &str, input: Input<'_>) -> Result<Vec<u8>, Failure> {
    // 分片同样跟随系统代理，首选通道失败换另一条（代理/直连各有利弊，
    // 见 src/net.rs 顶部的实测表）。
    let mut last = Failure::Network;
    for ch in crate::net::channels_for(url) {
        match request_once(&ch.client, url, input).await {
            Ok(data) => {
                crate::net::note_channel(url, ch.proxied);
                return Ok(data);
            }
            Err(f) => last = f,
        }
    }
    Err(last)
}

async fn request_once(
    cli: &reqwest::Client,
    url: &str,
    input: Input<'_>,
) -> Result<Vec<u8>, Failure> {
    let limit = match input {
        Input::Part(..) => MAX_PART,
        Input::Key => 16,
        Input::Init => 2 * 1024 * 1024,
    };
    let mut res = cli
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|_| Failure::Network)?;
    match res.status().as_u16() {
        403 | 429 => return Err(Failure::Throttled),
        200 => {}
        400..=499 => return Err(Failure::Unsupported),
        _ => return Err(Failure::Network),
    }
    if res.content_length().is_some_and(|n| n > limit as u64)
        || res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("text/html"))
    {
        return Err(Failure::Unsupported);
    }
    let mut data = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|_| Failure::Network)? {
        if chunk.len() > limit - data.len() {
            return Err(Failure::Unsupported);
        }
        data.extend_from_slice(&chunk);
        // 收到字节即计入进度：前端用它判断「还在下载」并给起播看门狗续命。
        // 只按整片完成计数会让慢速大分片在下载途中被误判为卡死。
        if let Input::Part(media, index) = input {
            if chunk.is_empty() {
                continue;
            }
            media.update(|p| {
                p.bytes += chunk.len() as u64;
                p.last_rx.insert(index, Instant::now());
            });
        }
    }
    if matches!(input, Input::Key) && data.len() != 16 {
        return Err(Failure::Unsupported);
    }
    if data.is_empty() {
        Err(Failure::Network)
    } else {
        Ok(data)
    }
}

// 辅助输入只交还当前播放器，绝不写入分片容器，也不计入预载进度。
pub(super) async fn support(url: &str, key: bool) -> Option<Vec<u8>> {
    let input = if key { Input::Key } else { Input::Init };
    time::timeout(Duration::from_secs(4), get(url, input))
        .await
        .ok()?
        .ok()
}

// 仅在预载和浏览器均失败后尝试一次。领取后移除，重复回调不能形成重试循环。
pub(super) async fn repair(media: &Arc<Media>, index: usize) {
    let Some(url) = media.update(|p| p.retryable.remove(&index)) else {
        return;
    };
    let result = time::timeout(Duration::from_secs(4), request(media, &url, index)).await;
    media.update(|p| {
        p.last_rx.remove(&index);
    });
    let Ok(Ok(bytes)) = result else { return };
    let dest = media.clone();
    let saved = tokio::task::spawn_blocking(move || dest.store.put(index as u64, &bytes))
        .await
        .is_ok_and(|r| matches!(r, Ok(true)));
    if saved {
        media.update(|p| {
            if p.failed.remove(&index) {
                p.done += 1;
            }
        });
        media.notify();
    }
}

// 仅对正在阻塞播放的分片尝试一次备用请求，其他慢片不会一起重发。
// 已完成的网络请求不会再次被轮询；赢者返回时另一路 future 自动取消。
async fn fetch_bytes(media: &Media, url: &str, index: usize) -> Result<Vec<u8>, Failure> {
    let mut demand = media.demand.subscribe();
    let rescue_due = async {
        loop {
            if *demand.borrow_and_update() != index {
                if demand.changed().await.is_err() {
                    return;
                }
                continue;
            }
            // 仅在目标片连续 1.4 秒无数据时补救，不与正常的低速下载争带宽。
            let since = Instant::now();
            let idle = Duration::from_millis(1400);
            loop {
                let last = media.last_rx(index).unwrap_or(since).max(since);
                if last.elapsed() >= idle {
                    return;
                }
                tokio::select! {
                    _ = time::sleep_until(last + idle) => {}
                    _ = demand.changed() => break,
                }
            }
        }
    };
    let primary = request(media, url, index);
    tokio::pin!(primary);
    tokio::select! {
        biased;
        result = &mut primary => {
            if result != Err(Failure::Network) { return result; }
            time::sleep(Duration::from_millis(250)).await;
            request(media, url, index).await
        }
        _ = rescue_due => {
            let Ok(_permit) = media.rescue.try_acquire() else { return primary.await; };
            let backup = request(media, url, index);
            tokio::pin!(backup);
            tokio::select! {
                a = &mut primary => match a { Ok(_) => a, Err(_) => backup.await },
                b = &mut backup => match b { Ok(_) => b, Err(_) => primary.await },
            }
        }
    }
}

async fn fetch(media: Arc<Media>, url: &str, index: usize) -> (usize, Result<u64, Failure>) {
    let result = fetch_bytes(&media, url, index).await;
    let saved = match result {
        Ok(bytes) => tokio::task::spawn_blocking(move || {
            media
                .store
                .put(index as u64, &bytes)
                .map(|_| bytes.len() as u64)
                .map_err(|_| Failure::Disk)
        })
        .await
        .unwrap_or(Err(Failure::Disk)),
        Err(reason) => Err(reason),
    };
    (index, saved)
}

pub(super) async fn run(
    media: Arc<Media>,
    urls: Vec<String>,
    start: usize,
    mut focus: watch::Receiver<usize>,
) {
    let mut queue = Queue::new(urls.len(), start);
    let mut running = FuturesUnordered::new();
    let mut rate = Rate::new();
    let mut tick = time::interval_at(Instant::now() + PERIOD, PERIOD);
    tick.set_missed_tick_behavior(time::MissedTickBehavior::Skip);
    let mut sample_at = Instant::now();
    let mut sampled = 0u64;
    let mut errors = 0;
    let mut urgent = false;
    let mut cool_until = Instant::now();
    let mut limited = 0;
    let mut first = true;
    loop {
        let cooling = Instant::now() < cool_until;
        let limit = if first { 3 } else { rate.limit.min(MAX - 2) };
        // 保留一个插队名额；慢速分片不会阻塞新时间点。
        if !cooling {
            while running.len() < limit + usize::from(urgent && limit < MAX) {
                let Some(index) = queue.take() else { break };
                running.push(fetch(media.clone(), &urls[index], index));
                urgent = false;
            }
        }
        media.update(|p| p.active = running.len());
        if running.is_empty() && queue.pending.is_empty() {
            break;
        }
        tokio::select! {
            biased;
            changed=focus.changed()=>{
                if changed.is_err(){break;}
                let index=*focus.borrow_and_update();
                queue.cursor=index;
                urgent=queue.pending.contains(&index);
            },
            _=time::sleep_until(cool_until), if cooling=>{},
            _=tick.tick()=>{
                let elapsed=sample_at.elapsed().as_secs_f64().max(0.01);
                // 吞吐按「收到的字节」算（含尚未下载完的分片），不再只算整片完成。
                let total=media.update(|p| p.bytes);
                let delta=total.saturating_sub(sampled);
                sampled=total;
                if !cooling {rate.sample(delta as f64 / elapsed,errors);}
                errors=0;sample_at=Instant::now();
            },
            Some((i,result))=running.next(), if !running.is_empty()=>{
                first=false;
                media.update(|p| p.last_rx.remove(&i));
                match result {
                    // 字节数已在收包时累加，这里只记完成片数，避免重复计数。
                    Ok(_)=>{
                        media.update(|p|{p.done+=1;});
                    },
                    Err(failure)=>{
                        errors+=1;
                        media.update(|p|{
                            p.failed.insert(i);
                            if failure == Failure::Network {
                                p.retryable.insert(i, urls[i].clone());
                            }
                        });
                        match failure {
                            Failure::Disk=>break,
                            Failure::Throttled=>{
                                rate.limit=(rate.limit/2).max(2);
                                limited+=1;
                                if limited>=3 {break;}
                                cool_until=Instant::now()+Duration::from_secs(3);
                            },
                            _=>{}
                        }
                    }
                }
                media.notify();
            }
        }
    }
    media.update(|p| {
        p.finished = true;
        p.active = 0;
    });
    media.notify();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seek_preempts_then_wraps_without_duplicates() {
        let mut q = Queue::new(10, 3);
        assert_eq!(q.take(), Some(3));
        q.cursor = 8;
        assert_eq!(q.take(), Some(8));
        q.cursor = 8;
        assert_eq!(
            std::iter::from_fn(|| q.take()).collect::<Vec<_>>(),
            vec![9, 0, 1, 2, 4, 5, 6, 7]
        );
    }
    #[test]
    fn no_throughput_gain_reverts_probe() {
        let mut r = Rate::new();
        r.sample(100., 0);
        assert_eq!(r.limit, 6);
        r.sample(102., 0);
        assert_eq!(r.limit, 4);
        r.sample(190., 0);
        assert_eq!(r.limit, 6);
        r.sample(0., 0);
        assert_eq!(r.limit, 3);
        r.sample(200., 2);
        assert_eq!(r.limit, 2);
    }
    #[test]
    fn throughput_limits_are_bounded() {
        let mut r = Rate::new();
        for i in 0..25 {
            r.sample(2f64.powi(i), 0);
        }
        assert_eq!(r.limit, MAX);
        for _ in 0..25 {
            r.sample(0., 0);
        }
        assert_eq!(r.limit, 2);
    }
}
