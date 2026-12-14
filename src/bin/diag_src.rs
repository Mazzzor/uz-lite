//! 源诊断：逐个源实测 列表/搜索/详情，输出真实状态与解析结果
//! 用法：cargo run --release --bin diag_src

use uzlite::model::Source;
use uzlite::vod;

fn default_sources() -> Vec<Source> {
    vec![
        Source::new("如意", "https://cj.rycjapi.com/api.php/provide/vod"),
        Source::new("ikun", "https://ikunzyapi.com/api.php/provide/vod"),
        Source::new("豆瓣资源", "https://caiji.dbzy5.com/api.php/provide/vod/at/josn/"),
        Source::new("爱奇艺", "https://iqiyizyapi.com/api.php/provide/vod"),
        Source::new("茅台", "https://caiji.maotaizy.cc/api.php/provide/vod/at/josn/"),
        Source::new("奥斯卡", "https://aosikazy.com/api.php/provide/vod/?ac=list"),
        Source::new("极速", "https://jszyapi.com/api.php/provide/vod"),
        Source::new("魔都", "https://www.mdzyapi.com/api.php/provide/vod/?ac=list"),
        Source::new("360", "http://360zyzz.com/api.php/provide/vod"),
        Source::new("魔爪", "https://mozhuazy.com/api.php/provide/vod/?ac=list"),
        Source::new("本地镜像", "http://127.0.0.1:9920/api.php/provide/vod/from/xiguam3u8/at/json/"),
    ]
}

#[tokio::main]
async fn main() {
    let srcs = default_sources();
    println!("{:<10} {:<8} {:<6} {}", "源", "列表", "条数", "首条");
    println!("{}", "-".repeat(90));

    for s in &srcs {
        let cards = vod::aggregate(std::slice::from_ref(s), "list", &[("pg", "1")], 5).await;
        let first = cards
            .first()
            .map(|c| format!("{} | {} | {}", c.name, c.remarks, c.type_name))
            .unwrap_or_else(|| "—".into());
        let status = if cards.is_empty() { "FAIL" } else { "OK" };
        println!("{:<10} {:<8} {:<6} {}", s.name, status, cards.len(), first);
    }

    println!("\n=== 搜索测试（wd=流浪地球）===");
    let kw = "流浪地球";
    for s in &srcs {
        let r = vod::search(std::slice::from_ref(s), kw).await;
        println!("{:<10} {:<6} {}", s.name, r.len(), r.first().map(|c| c.name.as_str()).unwrap_or("—"));
    }
}
