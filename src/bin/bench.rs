// 基准：复用与生产完全相同的采集管线，对比并发 vs 串行
use reqwest::Client;
use serde_json::Value;
use std::time::Instant;

const PORTS: [u16; 10] = [9901, 9902, 9903, 9904, 9905, 9906, 9907, 9908, 9909, 9910];

fn client() -> Client {
    Client::builder()
        .pool_max_idle_per_host(32)
        .build()
        .unwrap()
}

async fn fetch_parse(c: &Client, port: u16) -> usize {
    let url = format!("http://127.0.0.1:{}/?ac=videolist&pg=1", port);
    let text = c.get(&url).send().await.unwrap().text().await.unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    v["list"].as_array().map(|a| a.len()).unwrap_or(0)
}

#[tokio::main]
async fn main() {
    let c = client();

    // 预热连接池
    let _ = fetch_parse(&c, 9901).await;

    // 1) 并发采集 10 源
    let t = Instant::now();
    let mut tasks = Vec::new();
    for &p in &PORTS {
        let c = c.clone();
        tasks.push(async move { fetch_parse(&c, p).await });
    }
    let results = futures::future::join_all(tasks).await;
    let concurrent_ms = t.elapsed().as_millis();
    let total: usize = results.iter().sum();

    // 2) 串行采集 10 源（模拟原版单 isolate 顺序请求）
    let t = Instant::now();
    let mut serial_total = 0usize;
    for &p in &PORTS {
        serial_total += fetch_parse(&c, p).await;
    }
    let serial_ms = t.elapsed().as_millis();

    // 3) 解析吞吐：对 1 条响应做 1000 次 JSON 解析（衡量解析效率）
    let text = reqwest::get("http://127.0.0.1:9901/").await.unwrap().text().await.unwrap();
    let t = Instant::now();
    let mut parsed = 0usize;
    for _ in 0..1000 {
        let v: Value = serde_json::from_str(&text).unwrap();
        parsed += v["list"].as_array().map(|a| a.len()).unwrap_or(0);
    }
    let parse_ms = t.elapsed().as_millis();

    println!("=== UZ Lite 采集管线基准（本地靶标，每源模拟 40ms 延迟）===");
    println!("并发采集 10 源: {} ms, 共 {} 条", concurrent_ms, total);
    println!("串行采集 10 源: {} ms, 共 {} 条", serial_ms, serial_total);
    println!("并发加速比: {:.2}x", serial_ms as f64 / concurrent_ms.max(1) as f64);
    println!("JSON 解析 1000 次 ({} 条/次): {} ms, 共 {} 条", total/10, parse_ms, parsed);
    println!("解析吞吐: {:.0} 条/秒", parsed as f64 / (parse_ms as f64 / 1000.0).max(0.001));
}
