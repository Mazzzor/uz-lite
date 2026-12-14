//! 缓存收益实测：同一请求连打 5 次，看第 2 次起的延迟
use std::time::Instant;
use uzlite::model::Source;
use uzlite::vod;

#[tokio::main]
async fn main() {
    let src = Source::new("西瓜资源", "http://127.0.0.1:9920/api.php/provide/vod/from/xiguam3u8/at/json/");
    let sources = vec![src.clone()];

    println!("=== 缓存收益实测（首页 list，连打 5 次）===");
    println!("{:<6} {:>10} {:>10} {:>8}", "次数", "耗时(ms)", "条数", "状态");

    let mut first_ms = 0.0;
    for i in 1..=5 {
        let t = Instant::now();
        let items = vod::aggregate(&sources, "list", &[("pg", "1")], 30).await;
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        if i == 1 {
            first_ms = ms;
        }
        let status = if i == 1 { "冷（走网络）" } else { "热（命中缓存）" };
        println!("{:<6} {:>10.3} {:>10} {:>8}", i, ms, items.len(), status);
    }

    println!("\n=== 详情缓存（连打 5 次）===");
    println!("{:<6} {:>10} {:>8}", "次数", "耗时(ms)", "状态");
    for i in 1..=5 {
        let t = Instant::now();
        let d = vod::detail(&src, "90363").await;
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let status = if i == 1 { "冷" } else { "热" };
        let name = d.map(|(v, _)| v.vod_name).unwrap_or_default();
        println!("{:<6} {:>10.3} {:>8}  {}", i, ms, status, name);
    }

    println!("\n=== 结论 ===");
    let t = Instant::now();
    let _ = vod::aggregate(&sources, "list", &[("pg", "1")], 30).await;
    let warm_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!("冷启动首次: {:.3} ms", first_ms);
    println!("缓存命中  : {:.3} ms", warm_ms);
    if warm_ms > 0.0 {
        println!("加速比    : {:.1}x", first_ms / warm_ms);
    }
}
