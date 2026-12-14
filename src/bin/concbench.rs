//! 并发采集基准：对比串行 vs join_all vs 有界并发 + 连接预热
use std::time::Instant;

const PORTS: [u16; 10] = [9901, 9902, 9903, 9904, 9905, 9906, 9907, 9908, 9909, 9910];

async fn fetch(c: &reqwest::Client, port: u16) -> usize {
    let url = format!("http://127.0.0.1:{}/?ac=videolist&pg=1", port);
    match c.get(&url).send().await {
        Ok(r) => match r.bytes().await {
            Ok(b) => {
                let v: serde_json::Value = serde_json::from_slice(&b).unwrap_or_default();
                v["list"].as_array().map(|a| a.len()).unwrap_or(0)
            }
            Err(_) => 0,
        },
        Err(_) => 0,
    }
}

#[tokio::main]
async fn main() {
    let c = reqwest::Client::builder()
        .pool_max_idle_per_host(64)
        .tcp_nodelay(true)
        .build()
        .unwrap();

    println!("=== 并发采集基准（10 源，每源模拟 40ms 延迟）===");

    // 1) 串行
    let t = Instant::now();
    let mut serial = 0;
    for &p in &PORTS {
        serial += fetch(&c, p).await;
    }
    let serial_ms = t.elapsed().as_secs_f64() * 1000.0;

    // 2) join_all 全并发
    let t = Instant::now();
    let futs: Vec<_> = PORTS.iter().map(|&p| fetch(&c, p)).collect();
    let res = futures::future::join_all(futs).await;
    let conc = res.iter().sum::<usize>();
    let conc_ms = t.elapsed().as_secs_f64() * 1000.0;

    // 3) 预热后 join_all（模拟用户第二次打开首页）
    let _: Vec<_> = futures::future::join_all(PORTS.iter().map(|&p| fetch(&c, p))).await;
    let t = Instant::now();
    let res2: Vec<_> = futures::future::join_all(PORTS.iter().map(|&p| fetch(&c, p))).await;
    let warm = res2.iter().sum::<usize>();
    let warm_ms = t.elapsed().as_secs_f64() * 1000.0;

    println!("串行           : {:>8.2} ms  ({} 条)", serial_ms, serial);
    println!("全并发         : {:>8.2} ms  ({} 条)", conc_ms, conc);
    println!("全并发(预热后) : {:>8.2} ms  ({} 条)", warm_ms, warm);
    println!();
    println!("并发加速比     : {:.2}x", serial_ms / conc_ms);
    println!("预热后加速比   : {:.2}x", serial_ms / warm_ms);
}
