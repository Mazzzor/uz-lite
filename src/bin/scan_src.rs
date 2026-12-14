//! 采集源可用性扫描：并发探测候选源，输出可达 + 有封面 + 可搜索的源
//! 用法：cargo run --release --bin scan_src

use std::time::Instant;

const CANDIDATES: &[(&str, &str)] = &[
    ("360", "http://360zyzz.com/api.php/provide/vod"),
    ("360-https", "https://360zyzz.com/api.php/provide/vod"),
    ("如意", "https://cj.rycjapi.com/api.php/provide/vod"),
    ("ikun", "https://ikunzyapi.com/api.php/provide/vod"),
    ("豆瓣", "https://caiji.dbzy5.com/api.php/provide/vod/at/josn/"),
    ("爱奇艺", "https://iqiyizyapi.com/api.php/provide/vod"),
    ("茅台", "https://caiji.maotaizy.cc/api.php/provide/vod/at/josn/"),
    ("奥斯卡", "https://aosikazy.com/api.php/provide/vod/"),
    ("极速", "https://jszyapi.com/api.php/provide/vod"),
    ("魔都", "https://www.mdzyapi.com/api.php/provide/vod/"),
    ("魔爪", "https://mozhuazy.com/api.php/provide/vod/"),
    ("暴风", "https://bfzyapi.com/api.php/provide/vod"),
    ("非凡", "https://cj.ffzyapi.com/api.php/provide/vod"),
    ("量子", "https://cj.lziapi.com/api.php/provide/vod"),
    ("索尼", "https://suoniapi.com/api.php/provide/vod"),
    ("天涯", "https://tyyszy.com/api.php/provide/vod"),
    ("红牛", "https://www.hongniuzy2.com/api.php/provide/vod"),
    ("快车", "https://caiji.kczyapi.com/api.php/provide/vod"),
    ("卧龙", "https://collect.wolongzyw.com/api.php/provide/vod"),
    ("闪电", "https://sdzyapi.com/api.php/provide/vod"),
    ("最大", "https://api.zuidapi.com/api.php/provide/vod"),
    ("天涯2", "https://tyzyapi.com/api.php/provide/vod"),
    ("新快", "https://xkyapi.com/api.php/provide/vod"),
    ("百度云", "https://api.apibdzy.com/api.php/provide/vod"),
    ("魔饭", "https://api.mofanapi.com/api.php/provide/vod"),
    ("大米", "https://www.damizy.com/api.php/provide/vod"),
    ("闪电2", "https://sdzyapi.com/api.php/provide/vod/at/json/"),
    ("新浪", "https://api.xinlangapi.com/api.php/provide/vod"),
    ("虎牙", "https://api.huyaapi.com/api.php/provide/vod"),
    ("黑木耳", "https://json.heimuer.xyz/api.php/provide/vod"),
    ("茅台2", "https://caiji.maotaizy.cc/api.php/provide/vod/"),
    ("极速2", "https://jszyapi.com/api.php/provide/vod/at/json/"),
    ("非凡2", "https://cj.ffzyapi.com/api.php/provide/vod/at/json/"),
    ("量子2", "https://cj.lziapi.com/api.php/provide/vod/at/json/"),
    ("卧龙2", "https://collect.wolongzyw.com/api.php/provide/vod/at/json/"),
];

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .connect_timeout(std::time::Duration::from_secs(4))
        .pool_max_idle_per_host(4)
        .build()
        .unwrap()
}

async fn probe(c: reqwest::Client, name: &'static str, api: &'static str) -> String {
    let url = format!("{}?ac=list&pg=1", if api.contains('?') { format!("{}&", api) } else { format!("{}?", api) });
    let t = Instant::now();
    let resp = match c.get(&url).header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)").send().await {
        Ok(r) => r,
        Err(e) => return format!("{:<10} FAIL  {:?}  {}", name, t.elapsed(), short(&e.to_string())),
    };
    let code = resp.status().as_u16();
    let b = match resp.bytes().await {
        Ok(b) => b,
        Err(e) => return format!("{:<10} HTTP{}  读体失败 {}", name, code, short(&e.to_string())),
    };
    let ms = t.elapsed().as_millis();
    let r = match uzlite::parse::parse_list(&b) {
        Ok(r) => r,
        Err(e) => return format!("{:<10} HTTP{}  {}ms  解析失败 {}  前80字节={}", name, code, ms, e, preview(&b)),
    };
    let n = r.list.len();
    let with_pic = r.list.iter().filter(|c| !c.pic.is_empty()).count();
    let first = r.list.first().map(|c| c.name.as_ref()).unwrap_or("-");
    format!(
        "{:<10} HTTP{}  {:>5}ms  {:>3}条  有封面{:>3}  首条={}",
        name, code, ms, n, with_pic, &first.chars().take(14).collect::<String>()
    )
}

fn short(s: &str) -> String {
    let s: String = s.chars().take(70).collect();
    s.replace('\n', " ")
}

fn preview(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(&b[..b.len().min(80)]);
    s.replace('\n', " ")
}

#[tokio::main]
async fn main() {
    let c = client();
    let mut tasks = Vec::new();
    for (n, a) in CANDIDATES {
        tasks.push(probe(c.clone(), n, a));
    }
    let out = futures::future::join_all(tasks).await;
    for line in out {
        println!("{}", line);
    }
}
