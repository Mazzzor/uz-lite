//! 第三轮源扫描：扩大候选集，只认 HTTP200 + 能解析 + 有封面
//! 用法：cargo run --release --bin scan_src3

use std::time::Instant;

const CANDIDATES: &[(&str, &str)] = &[
    ("360", "http://360zyzz.com/api.php/provide/vod"),
    ("百度云", "https://api.apibdzy.com/api.php/provide/vod"),
    ("暴风", "https://bfzyapi.com/api.php/provide/vod/at/json/"),
    ("非凡", "https://cj.ffzyapi.com/api.php/provide/vod/at/json/"),
    ("量子", "https://cj.lziapi.com/api.php/provide/vod/at/json/"),
    ("红牛", "https://www.hongniuzy2.com/api.php/provide/vod/at/json/"),
    ("快车", "https://caiji.kczyapi.com/api.php/provide/vod/at/json/"),
    ("卧龙", "https://collect.wolongzyw.com/api.php/provide/vod/at/json/"),
    ("闪电", "https://sdzyapi.com/api.php/provide/vod/at/json/"),
    ("最大", "https://api.zuidapi.com/api.php/provide/vod/at/json/"),
    ("天涯", "https://tyyszy.com/api.php/provide/vod/at/json/"),
    ("新快", "https://xkyapi.com/api.php/provide/vod/at/json/"),
    ("魔饭", "https://api.mofanapi.com/api.php/provide/vod/at/json/"),
    ("大米", "https://www.damizy.com/api.php/provide/vod/at/json/"),
    ("新浪", "https://api.xinlangapi.com/api.php/provide/vod/at/json/"),
    ("虎牙", "https://api.huyaapi.com/api.php/provide/vod/at/json/"),
    ("黑木耳", "https://json.heimuer.xyz/api.php/provide/vod/at/json/"),
    ("豆瓣", "https://caiji.dbzy5.com/api.php/provide/vod/at/json/"),
    ("如意", "https://cj.rycjapi.com/api.php/provide/vod/at/json/"),
    ("ikun", "https://ikunzyapi.com/api.php/provide/vod/at/json/"),
    ("爱奇艺", "https://iqiyizyapi.com/api.php/provide/vod/at/json/"),
    ("茅台", "https://caiji.maotaizy.cc/api.php/provide/vod/at/json/"),
    ("奥斯卡", "https://aosikazy.com/api.php/provide/vod/at/json/"),
    ("极速", "https://jszyapi.com/api.php/provide/vod/at/json/"),
    ("魔都", "https://www.mdzyapi.com/api.php/provide/vod/at/json/"),
    ("魔爪", "https://mozhuazy.com/api.php/provide/vod/at/json/"),
    ("索尼", "https://suoniapi.com/api.php/provide/vod/at/json/"),
    ("kuyun", "https://cj.kuyun.com/api.php/provide/vod/at/json/"),
    ("judy", "https://api.judazy.com/api.php/provide/vod/at/json/"),
    ("hongniu", "https://api.hongniuzy.com/api.php/provide/vod/at/json/"),
    ("wujin", "https://api.wujinapi.com/api.php/provide/vod/at/json/"),
    ("yingshi", "https://api.yszyapi.com/api.php/provide/vod/at/json/"),
    ("360zy", "https://360zy.com/api.php/provide/vod/at/json/"),
    ("lz", "https://lzizy.com/api.php/provide/vod/at/json/"),
    ("hhzy", "https://hhzyapi.com/api.php/provide/vod/at/json/"),
    ("ttzy", "https://api.ttzyapi.com/api.php/provide/vod/at/json/"),
    ("czzy", "https://czzyapi.com/api.php/provide/vod/at/json/"),
    ("p2100", "https://p2100.net/api.php/provide/vod/at/json/"),
    ("kuaikan", "https://kuaikan-api.com/api.php/provide/vod/at/json/"),
    ("doubi", "https://api.doubiapi.com/api.php/provide/vod/at/json/"),
];

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(7))
        .connect_timeout(std::time::Duration::from_secs(4))
        .pool_max_idle_per_host(4)
        .build()
        .unwrap()
}

async fn probe(c: reqwest::Client, name: &'static str, api: &'static str) -> (bool, String) {
    let url = format!("{}?ac=videolist&pg=1", api);
    let t = Instant::now();
    let resp = match c
        .get(&url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => return (false, format!("{:<10} FAIL {:>5}ms 连接失败", name, t.elapsed().as_millis())),
    };
    let code = resp.status().as_u16();
    let b = match resp.bytes().await {
        Ok(b) => b,
        Err(_) => return (false, format!("{:<10} HTTP{} 读体失败", name, code)),
    };
    let ms = t.elapsed().as_millis();
    let r = match uzlite::parse::parse_list(&b) {
        Ok(r) => r,
        Err(_) => {
            return (
                false,
                format!("{:<10} HTTP{} {:>5}ms 非JSON {}KB", name, code, ms, b.len() / 1024),
            )
        }
    };
    let n = r.list.len();
    let pic = r.list.iter().filter(|x| !x.pic.is_empty()).count();
    let ok = code == 200 && n > 0 && pic > 0;
    let tag = if ok { "OK  " } else { "EMPTY" };
    (
        ok,
        format!(
            "{:<10} {} HTTP{} {:>5}ms {:>2}条 封面{:>2} {:>4}KB",
            name,
            tag,
            code,
            ms,
            n,
            pic,
            b.len() / 1024
        ),
    )
}

#[tokio::main]
async fn main() {
    let c = client();
    let mut tasks = Vec::new();
    for (n, a) in CANDIDATES {
        tasks.push(probe(c.clone(), n, a));
    }
    let res = futures::future::join_all(tasks).await;
    let mut good = Vec::new();
    for (ok, line) in res {
        println!("{}", line);
        if ok {
            good.push(line);
        }
    }
    println!("\n=== 可用源 {} 个 ===", good.len());
}
