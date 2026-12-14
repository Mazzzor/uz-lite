//! 端到端解析吞吐对比：旧全字段 String vs 新零拷贝借用
use serde::Deserialize;
use std::time::Instant;

// 旧实现（全字段 + String）
#[derive(Deserialize, Default)]
#[allow(dead_code)]
struct VodOld {
    #[serde(rename = "vod_id", default)]
    vod_id: serde_json::Value,
    #[serde(rename = "vod_name", default)]
    vod_name: String,
    #[serde(rename = "vod_pic", default)]
    vod_pic: String,
    #[serde(rename = "vod_remarks", default)]
    vod_remarks: String,
    #[serde(rename = "type_name", default)]
    type_name: String,
    #[serde(rename = "vod_year", default)]
    vod_year: String,
    #[serde(rename = "vod_area", default)]
    vod_area: String,
    #[serde(rename = "vod_lang", default)]
    vod_lang: String,
    #[serde(rename = "vod_director", default)]
    vod_director: String,
    #[serde(rename = "vod_actor", default)]
    vod_actor: String,
    #[serde(rename = "vod_content", default)]
    vod_content: String,
    #[serde(rename = "vod_play_from", default)]
    vod_play_from: String,
    #[serde(rename = "vod_play_url", default)]
    vod_play_url: String,
    #[serde(rename = "vod_douban_score", default)]
    vod_douban_score: String,
}

#[derive(Deserialize, Default)]
struct RespOld {
    #[serde(default)]
    list: Vec<VodOld>,
}

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| "test_data/bench_20.json".into());
    let raw = std::fs::read(&path).expect("读不到文件");
    println!("=== 生产解析路径对比 ===\n数据: {} ({} bytes)\n", path, raw.len());

    let iters = 3000;

    // 旧：全字段 String
    for _ in 0..300 { let _: RespOld = serde_json::from_slice(&raw).unwrap(); }
    let t = Instant::now();
    let mut n = 0;
    for _ in 0..iters {
        let r: RespOld = serde_json::from_slice(&raw).unwrap();
        n += r.list.len();
    }
    let old_ms = t.elapsed().as_secs_f64() * 1000.0;
    let old_rate = n as f64 / (old_ms / 1000.0);

    // 新：零拷贝借用（生产 parse::parse_list）
    for _ in 0..300 { let _ = uzlite::parse::parse_list(&raw).unwrap(); }
    let t = Instant::now();
    let mut n2 = 0;
    for _ in 0..iters {
        let r = uzlite::parse::parse_list(&raw).unwrap();
        n2 += r.list.len();
    }
    let new_ms = t.elapsed().as_secs_f64() * 1000.0;
    let new_rate = n2 as f64 / (new_ms / 1000.0);

    println!("旧 全字段 String   : {:>8.4} ms/次  {:>10.0} 条/秒", old_ms / iters as f64, old_rate);
    println!("新 零拷贝借用      : {:>8.4} ms/次  {:>10.0} 条/秒", new_ms / iters as f64, new_rate);
    println!();
    println!("加速倍数: {:.2}x", old_ms / new_ms);
}
