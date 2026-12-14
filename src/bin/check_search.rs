//! 逐源验证搜索能力：区分「真支持 wd」与「忽略 wd 返回全量」
//! 用法：cargo run --release --bin check_search

use std::time::Instant;

const SRC: &[(&str, &str)] = &[
    ("360", "http://360zyzz.com/api.php/provide/vod"),
    ("百度云", "https://api.apibdzy.com/api.php/provide/vod"),
    ("最大", "https://api.zuidapi.com/api.php/provide/vod"),
    ("wujin", "https://api.wujinapi.com/api.php/provide/vod"),
    ("360zy", "https://360zy.com/api.php/provide/vod"),
    ("hhzy", "https://hhzyapi.com/api.php/provide/vod"),
];

const KW: &str = "流浪地球";

fn enc(s: &str) -> String {
    s.as_bytes()
        .iter()
        .map(|b| format!("%{:02X}", b))
        .collect::<String>()
}

#[tokio::main]
async fn main() {
    let c = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap();

    println!("关键词：{}", KW);
    println!("{:<8} {:>5} {:>6} {:>8}  {}", "源", "条数", "耗时", "命中数", "判定");
    println!("{}", "-".repeat(78));

    for (name, api) in SRC {
        let url = format!("{}?ac=videolist&wd={}", api, enc(KW));
        let t = Instant::now();
        let body = match c
            .get(&url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .send()
            .await
        {
            Ok(r) => match r.bytes().await {
                Ok(b) => b,
                Err(_) => {
                    println!("{:<8} 读体失败", name);
                    continue;
                }
            },
            Err(_) => {
                println!("{:<8} 连接失败", name);
                continue;
            }
        };
        let ms = t.elapsed().as_millis();
        let r = match uzlite::parse::parse_list(&body) {
            Ok(r) => r,
            Err(_) => {
                println!("{:<8} 解析失败", name);
                continue;
            }
        };
        let n = r.list.len();
        let hit = r.list.iter().filter(|x| x.name.contains(KW)).count();
        let verdict = if n == 0 {
            "无结果"
        } else if hit == 0 {
            "忽略 wd，返回全量（不可用于搜索）"
        } else if hit == n {
            "全部命中（精确搜索）"
        } else {
            "部分命中（模糊搜索）"
        };
        println!("{:<8} {:>5} {:>5}ms {:>8}  {}", name, n, ms, hit, verdict);
    }
}
