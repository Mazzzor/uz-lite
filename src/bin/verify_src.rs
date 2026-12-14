//! 可用源能力验证：搜索 + 详情 + 播放线路
//! 用法：cargo run --release --bin verify_src

use uzlite::model::Source;
use uzlite::vod;

fn candidates() -> Vec<Source> {
    vec![
        Source::new("360", "http://360zyzz.com/api.php/provide/vod"),
        Source::new("百度云", "https://api.apibdzy.com/api.php/provide/vod"),
        Source::new("最大", "https://api.zuidapi.com/api.php/provide/vod"),
        Source::new("wujin", "https://api.wujinapi.com/api.php/provide/vod"),
        Source::new("360zy", "https://360zy.com/api.php/provide/vod"),
        Source::new("hhzy", "https://hhzyapi.com/api.php/provide/vod"),
    ]
}

#[tokio::main]
async fn main() {
    let srcs = candidates();

    println!("=== 1. 首页（ac=videolist）===");
    let home = vod::aggregate(&srcs, "videolist", &[("pg", "1")], 12).await;
    println!("总计 {} 条", home.len());
    let mut by_src = std::collections::BTreeMap::new();
    for c in &home {
        *by_src.entry(c.source.clone()).or_insert(0) += 1;
    }
    for (k, v) in &by_src {
        println!("  {:<8} {}", k, v);
    }

    println!("\n=== 2. 搜索「流浪地球」===");
    let s = vod::search(&srcs, "流浪地球").await;
    println!("总计 {} 条", s.len());
    for c in s.iter().take(10) {
        println!(
            "  [{:<6}] {:<20} 封面{:<4} {}",
            c.source,
            c.name.chars().take(18).collect::<String>(),
            if c.pic.is_empty() { "无" } else { "有" },
            c.year
        );
    }

    println!("\n=== 3. 详情 + 播放线路（取搜索结果首条）===");
    if let Some(first) = s.first() {
        let src = srcs.iter().find(|x| x.name == first.source).unwrap();
        let t = std::time::Instant::now();
        match vod::detail(src, &first.id).await {
            Some((d, lines)) => {
                println!("  源={} id={} 耗时 {}ms", src.name, first.id, t.elapsed().as_millis());
                println!("  片名={}", d.vod_name);
                println!("  封面={}", &d.vod_pic[..d.vod_pic.len().min(70)]);
                println!("  线路 {} 条", lines.len());
                for l in lines.iter().take(3) {
                    println!("    {}: {} 集  首集={}", l.name, l.episodes.len(),
                        l.episodes.first().map(|e| e.url.as_str()).unwrap_or("-"));
                }
            }
            None => println!("  详情获取失败"),
        }
    }

    println!("\n=== 4. 封面下载实测（前 5 条）===");
    for c in home.iter().take(5) {
        if c.pic.is_empty() {
            println!("  {:<20} 无封面 URL", c.name.chars().take(16).collect::<String>());
            continue;
        }
        let t = std::time::Instant::now();
        match vod::download_image(&c.pic).await {
            Ok(b) => println!(
                "  {:<20} OK {:>7}B {:>5}ms  {}",
                c.name.chars().take(16).collect::<String>(),
                b.len(),
                t.elapsed().as_millis(),
                &c.pic[..c.pic.len().min(45)]
            ),
            Err(e) => println!(
                "  {:<20} FAIL {:>5}ms {}  {}",
                c.name.chars().take(16).collect::<String>(),
                t.elapsed().as_millis(),
                &c.pic[..c.pic.len().min(45)],
                e
            ),
        }
    }
}
