// 西瓜接口实测：直接复用生产采集管线 (vod.rs) 请求本地西瓜镜像
use uzlite::model::Source;
use uzlite::vod;

#[tokio::main]
async fn main() {
    let src = Source::new("西瓜资源", "http://127.0.0.1:9920/api.php/provide/vod/from/xiguam3u8/at/json/");

    println!("=== UZ Lite 采集管线 · 西瓜资源真实快照实测 ===");

    // 1) 首页聚合（ac=list，与生产 home 命令同路径）
    let t = std::time::Instant::now();
    let items = vod::aggregate(&[src.clone()], "list", &[], 30).await;
    println!("[1] 并发采集: {} 条, {} ms", items.len(), t.elapsed().as_millis());
    for v in items.iter().take(5) {
        println!("    - {} | {} | {}", v.name, v.type_name, v.remarks);
    }

    // 2) 分类（ac=list 的 class 字段）
    let classes = vod::classes(&src).await;
    println!("[2] 分类解析: {} 个, 前5: {:?}", classes.len(),
        classes.iter().take(5).map(|c| c.type_name.as_str()).collect::<Vec<_>>());

    // 3) 详情 + 播放线路解析
    let t = std::time::Instant::now();
    if let Some((v, lines)) = vod::detail(&src, "90363").await {
        println!("[3] 详情: {} | 演员: {} | {} ms", v.vod_name, v.vod_actor, t.elapsed().as_millis());
        println!("    线路数: {}, 剧集总数: {}", lines.len(), lines.iter().map(|l| l.episodes.len()).sum::<usize>());
        for l in &lines {
            println!("    线路 [{}]: {:?}", l.name, l.episodes.iter().take(3).map(|e| e.title.as_str()).collect::<Vec<_>>());
        }
    } else {
        println!("[3] 详情获取失败");
    }

    // 4) 搜索
    let t = std::time::Instant::now();
    let res = vod::search(&[src.clone()], "驯养守则").await;
    println!("[4] 搜索 '驯养守则': {} 条, {} ms", res.len(), t.elapsed().as_millis());
}
