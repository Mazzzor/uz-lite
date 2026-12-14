//! 网络分流诊断：打印从注册表读到的系统代理状态，并让每个 URL
//! 分别用「系统代理」与「直连」各打一次，直观看出谁通谁不通。
//!
//! 用法：
//!   cargo run --bin netdiag                       # 只看代理状态
//!   cargo run --bin netdiag -- https://a.b/c http://d.e/f

use std::time::{Duration, Instant};

#[tokio::main]
async fn main() {
    println!("== 分流状态 ==");
    for (k, v) in uzlite::net::routing_table() {
        println!("{k}: {v}");
    }

    let urls: Vec<String> = std::env::args().skip(1).collect();
    if urls.is_empty() {
        return;
    }

    let direct = uzlite::net::direct_client().clone();
    let proxied = uzlite::net::proxy_client();

    println!(
        "\n{:<46} {:>8} {:>14} {:>14} {:>18} {:>18}",
        "URL", "需要代理", "代理", "直连", "应用路径第1次", "应用路径第2次"
    );
    println!("{}", "-".repeat(126));

    for url in &urls {
        let proxy_res = match &proxied {
            Some(c) => probe(c, url).await,
            None => "无代理".to_string(),
        };
        let direct_res = probe(&direct, url).await;
        let need = uzlite::net::need_proxy(url);
        let first = app_path(url).await;
        let second = app_path(url).await;
        let short = if url.len() > 45 { &url[..45] } else { url };
        println!(
            "{:<46} {:>8} {:>14} {:>14} {:>18} {:>18}",
            short,
            if need { "是" } else { "否" },
            proxy_res,
            direct_res,
            first,
            second
        );
    }
}

/// 走应用真实代码路径：channels_for 的顺序第一次去试哪个通道就报哪个。
/// 第一次与第二次结果不同 = 通道记忆生效（第二次省掉了失败等待）。
async fn app_path(url: &str) -> String {
    let t = Instant::now();
    let mut err = String::new();
    for ch in uzlite::net::channels_for(url) {
        match ch
            .client
            .get(url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .timeout(Duration::from_secs(10))
            .send()
            .await
        {
            Ok(r) => {
                uzlite::net::note_channel(url, ch.proxied);
                return format!(
                    "{}{}({}ms)",
                    if ch.proxied { "代理" } else { "直连" },
                    r.status().as_u16(),
                    t.elapsed().as_millis()
                );
            }
            Err(e) => err = err_of(e),
        }
    }
    format!("全失败:{}", err)
}

fn err_of(e: reqwest::Error) -> String {
    // 逐层看 source，native-tls/SChannel 的证书错在最内层
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(&e);
    let mut chain = Vec::new();
    while let Some(x) = cur {
        chain.push(x.to_string());
        cur = x.source();
    }
    let all = chain.join(" | ");
    if all.contains("CERTIFICATE") || all.contains("certificate") || all.contains("证书") {
        "证书错".to_string()
    } else if e.is_timeout() {
        "超时".to_string()
    } else if all.contains("10054") {
        "10054".to_string()
    } else if all.contains("No connection") || all.contains("refused") {
        "连不上".to_string()
    } else {
        all.chars().take(16).collect()
    }
}

async fn probe(cli: &reqwest::Client, url: &str) -> String {
    let t = Instant::now();
    match cli
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .timeout(Duration::from_secs(10))
        .send()
        .await
    {
        Ok(r) => format!("{}({}ms)", r.status().as_u16(), t.elapsed().as_millis()),
        Err(e) => format!("{}({}ms)", err_of(e), t.elapsed().as_millis()),
    }
}
