//! 生产路径端到端：完全按 state.json 的源跑首页+搜索+详情
//! 用法：cargo run --release --bin diag_e2e

use std::time::Instant;
use uzlite::model::Source;
use uzlite::vod;

fn user_sources() -> Vec<Source> {
    vec![
        Source::new("360", "http://360zyzz.com/api.php/provide/vod"),
        Source::new("360zy", "https://360zy.com/api.php/provide/vod"),
        Source::new("hhzy", "https://hhzyapi.com/api.php/provide/vod"),
        Source::new("百度云", "https://api.apibdzy.com/api.php/provide/vod"),
        Source::new("最大", "https://api.zuidapi.com/api.php/provide/vod"),
        Source::new("wujin", "https://api.wujinapi.com/api.php/provide/vod"),
    ]
}

#[tokio::main]
async fn main() {
    let srcs = user_sources();

    println!("=== 1. 首页（首次，冷缓存）===");
    let t = Instant::now();
    let home = vod::aggregate(&srcs, "videolist", &[("pg", "1")], 12).await;
    println!("{} 条 · {}ms", home.len(), t.elapsed().as_millis());
    let mut by = std::collections::BTreeMap::new();
    for c in &home { *by.entry(c.source.clone()).or_insert(0) += 1; }
    for (k, v) in &by { println!("  {:<8} {}", k, v); }
    println!("  有封面 {} / {}", home.iter().filter(|c| !c.pic.is_empty()).count(), home.len());

    println!("\n=== 2. 首页（二次，缓存命中）===");
    let t = Instant::now();
    let h2 = vod::aggregate(&srcs, "videolist", &[("pg", "1")], 12).await;
    println!("{} 条 · {}ms", h2.len(), t.elapsed().as_millis());

    println!("\n=== 3. 搜索「流浪地球」（首次）===");
    let t = Instant::now();
    let s = vod::search(&srcs, "流浪地球").await;
    println!("{} 条 · {}ms", s.len(), t.elapsed().as_millis());
    for c in s.iter().take(8) {
        println!("  [{:<6}] {:<22} 封面{:<2} {}", c.source, c.name.chars().take(20).collect::<String>(),
            if c.pic.is_empty() { "无" } else { "有" }, c.year);
    }

    println!("\n=== 4. 搜索（二次，学到的黑名单生效）===");
    let t = Instant::now();
    let s2 = vod::search(&srcs, "复仇者联盟").await;
    println!("{} 条 · {}ms", s2.len(), t.elapsed().as_millis());
    println!("  已拉黑的不支持搜索源：{:?}", vod::search_unsupported(&srcs));

    println!("\n=== 5. 详情 + 播放线路 ===");
    if let Some(f) = s.first() {
        let src = srcs.iter().find(|x| x.name == f.source).unwrap();
        let t = Instant::now();
        match vod::detail(src, &f.id).await {
            Some((d, lines)) => {
                println!("  {} · {}ms · 线路 {} 条", d.vod_name, t.elapsed().as_millis(), lines.len());
                for l in lines.iter().take(2) {
                    println!("    {} {} 集 · {}", l.name, l.episodes.len(),
                        l.episodes.first().map(|e| e.url.as_str()).unwrap_or("-"));
                }
            }
            None => println!("  详情失败"),
        }
    }

    println!("\n=== 6. 封面下载（前 6 条）===");
    for c in home.iter().take(6) {
        if c.pic.is_empty() { println!("  {:<20} 无 URL", c.name.chars().take(18).collect::<String>()); continue; }
        let t = Instant::now();
        match vod::download_image(&c.pic).await {
            Ok(b) => println!("  {:<20} OK {:>7}B {:>5}ms", c.name.chars().take(18).collect::<String>(), b.len(), t.elapsed().as_millis()),
            Err(e) => println!("  {:<20} FAIL {:>5}ms {} ({})", c.name.chars().take(18).collect::<String>(), t.elapsed().as_millis(), e, &c.pic[..c.pic.len().min(40)]),
        }
    }

    println!("\n=== 7. 源健康度 ===");
    for h in uzlite::health::snapshot() {
        println!("  {:<8} ok={:<3} fail={:<3} last={:<6} tripped={} {}",
            h.name, h.ok, h.fail, if h.last_ms < 0 { "-".to_string() } else { format!("{}ms", h.last_ms) },
            h.tripped, h.last_error);
    }
}
