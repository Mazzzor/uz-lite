//! JSON 解析优化对照基准
//! 对比：serde_json 全字段 / serde_json 精简结构 / simd-json 全字段 / simd-json 零拷贝借用
use serde::Deserialize;
use simd_json::prelude::{ValueAsArray, ValueObjectAccess};
use std::time::Instant;

// ---------- A. 当前实现：serde_json + 全字段 + serde_json::Value ----------
#[derive(Deserialize, Default)]
#[allow(dead_code)]
struct VodFull {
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
struct RespFull {
    #[serde(default)]
    list: Vec<VodFull>,
    #[serde(default)]
    #[allow(dead_code)]
    total: i64,
}

// ---------- B. 零拷贝借用：&'a str 直接指向输入缓冲，忽略不需要的字段 ----------
#[derive(Deserialize, Default)]
struct VodBorrow<'a> {
    #[serde(rename = "vod_id", default, deserialize_with = "de_id_str")]
    vod_id: String,
    #[serde(rename = "vod_name", default)]
    vod_name: &'a str,
    #[serde(rename = "vod_pic", default)]
    vod_pic: &'a str,
    #[serde(rename = "vod_remarks", default)]
    vod_remarks: &'a str,
    #[serde(rename = "type_name", default)]
    type_name: &'a str,
    #[serde(rename = "vod_year", default)]
    vod_year: &'a str,
}

/// vod_id 在 JSON 里可能是数字或字符串，统一转 String（仅此一个字段分配）
fn de_id_str<'de, D>(d: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize as _;
    let v = serde_json::Value::deserialize(d)?;
    Ok(match v {
        serde_json::Value::String(s) => s,
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    })
}

#[derive(Deserialize, Default)]
struct RespBorrow<'a> {
    #[serde(default, borrow)]
    list: Vec<VodBorrow<'a>>,
}

fn bench<F: FnMut() -> usize>(name: &str, iters: usize, mut f: F) -> (f64, usize) {
    // 预热
    for _ in 0..(iters / 10).max(1) {
        f();
    }
    let t = Instant::now();
    let mut n = 0usize;
    for _ in 0..iters {
        n += f();
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let per_iter = ms / iters as f64;
    let items_per_sec = (n as f64) / (ms / 1000.0);
    println!(
        "{:<34} {:>9.4} ms/次   {:>13.0} 条/秒   ({} 次, 共 {} 条)",
        name, per_iter, items_per_sec, iters, n
    );
    (per_iter, n)
}

fn main() {
    let path = std::env::args().nth(1).unwrap_or_else(|| "test_data/bench_20.json".into());
    let raw = std::fs::read_to_string(&path).expect("读不到基准文件");
    println!("=== JSON 解析基准 ===");
    println!("数据: {} ({} bytes)\n", path, raw.len());

    let iters = 2000;

    // A. serde_json 全字段（当前实现）
    let a = bench("A. serde_json 全字段(现状)", iters, || {
        let r: RespFull = serde_json::from_str(&raw).unwrap();
        r.list.len()
    });

    // B. simd-json 全字段（需可变字节缓冲，用 copy 模拟真实网络读取）
    let mut buf = raw.as_bytes().to_vec();
    let b = bench("B. simd-json 全字段", iters, || {
        buf.clear();
        buf.extend_from_slice(raw.as_bytes());
        let v: simd_json::OwnedValue = simd_json::to_owned_value(&mut buf).unwrap();
        v.get("list").and_then(|l| l.as_array()).map(|x| x.len()).unwrap_or(0)
    });

    // C. simd-json + 零拷贝借用（最优路径）
    let mut buf2 = raw.as_bytes().to_vec();
    let c = bench("C. simd-json + 零拷贝借用", iters, || {
        buf2.clear();
        buf2.extend_from_slice(raw.as_bytes());
        let r: RespBorrow = simd_json::serde::from_slice(&mut buf2).unwrap();
        r.list.len()
    });

    // D. serde_json + 零拷贝借用（不引 simd，仅减字段/减分配）
    let d = bench("D. serde_json + 零拷贝借用", iters, || {
        let r: RespBorrow = serde_json::from_str(&raw).unwrap();
        r.list.len()
    });

    println!("\n--- 相对 A（当前实现）的加速倍数 ---");
    println!("B. simd-json 全字段      : {:.2}x", a.0 / b.0);
    println!("C. simd-json + 零拷贝    : {:.2}x", a.0 / c.0);
    println!("D. serde_json + 零拷贝   : {:.2}x", a.0 / d.0);
}
