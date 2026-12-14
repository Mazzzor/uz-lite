// XML 采集源端到端验证：让生产采集管线（vod.rs）实际跑一遍
//
// 前置：先启动本地模拟源（python mock_xml_source.py）
// 运行：cargo run --bin xge2e
//
// 本机 DNS 被污染无法直连 caiji.xgzyapi.com，故用真实响应在本地重放。
// 这验证的是代码逻辑（分流、降级、字段映射），与网络无关。
use uzlite::model::Source;
use uzlite::vod;

const API: &str = "http://127.0.0.1:8899/api.php/provide/vod/from/xiguam3u8/at/xml/";

#[tokio::main]
async fn main() {
    // 模拟源在 127.0.0.1，必须绕过环境代理（本机 http_proxy 指向 2393，通不了本地）
    // vod.rs 的 client() 用 net::direct_client()，本身已 no_proxy，这里无需额外处理。

    let src = Source::new("西瓜XML", API);
    println!("=== XML 采集源端到端验证 ===");
    println!("源地址: {}\n", API);

    let mut pass = 0;
    let mut fail = 0;
    macro_rules! check {
        ($cond:expr, $ok:expr, $bad:expr) => {
            if $cond {
                println!("  ✓ {}", $ok);
                pass += 1;
            } else {
                println!("  ✗ {}", $bad);
                fail += 1;
            }
        };
    }

    // ---------- 1) 首页聚合（ac=list 路径，会自动升级为 videolist）----------
    println!("[1] 首页聚合 aggregate(ac=list)");
    let t = std::time::Instant::now();
    let items = vod::aggregate(&[src.clone()], "list", &[], 30).await;
    let ms = t.elapsed().as_millis();
    println!("    耗时 {} ms，返回 {} 条", ms, items.len());
    check!(!items.is_empty(), format!("有数据（{} 条）", items.len()), "返回空，分流失败");
    if let Some(v) = items.first() {
        println!(
            "    首条: {} | {} | {} | 封面={}",
            v.name,
            v.type_name,
            v.remarks,
            if v.pic.is_empty() { "无" } else { "有" }
        );
        check!(!v.name.is_empty(), "片名解析正确", "片名为空");
        check!(!v.id.is_empty(), "id 解析正确", "id 为空");
        check!(!v.type_name.is_empty(), "分类名解析正确", "分类名为空");
        // 关键：fetch_cards 会把 ac=list 升级为 videolist，所以必须有封面
        check!(
            !v.pic.is_empty(),
            "封面非空（证明 ac=list 已自动升级为 videolist）",
            "封面为空——升级逻辑失效"
        );
        check!(v.pic.starts_with("http"), "封面是 http 地址", "封面不是 URL");
    }

    // ---------- 2) 分类 ----------
    println!("\n[2] 分类 classes()");
    let t = std::time::Instant::now();
    let classes = vod::classes(&src).await;
    println!("    耗时 {} ms，{} 个分类", t.elapsed().as_millis(), classes.len());
    check!(classes.len() == 43, format!("43 个分类（实际 {}）", classes.len()), format!("分类数不对：{}，应为 43", classes.len()));
    if let Some(c) = classes.first() {
        println!("    首个: {} → {}", c.type_id, c.type_name);
        check!(
            c.type_name == "电影片",
            "首个分类是「电影片」",
            format!("首个分类是「{}」，应为「电影片」", c.type_name)
        );
    }
    // 确认没被 <type> 污染
    let polluted = classes
        .iter()
        .filter(|c| c.type_id.as_str() == Some(""))
        .count();
    check!(polluted == 0, "所有分类都有 type_id", format!("{} 个分类缺 id（<type> 污染）", polluted));

    // ---------- 3) 分类浏览（分页元信息）----------
    println!("\n[3] 分类浏览 browse(type_id=42, page=1)");
    let t = std::time::Instant::now();
    let page = vod::browse(&src, "42", 1).await;
    println!(
        "    耗时 {} ms，{} 条，total={} pagecount={} error={:?}",
        t.elapsed().as_millis(),
        page.items.len(),
        page.total,
        page.pagecount,
        page.error
    );
    check!(page.error.is_empty(), "无错误", format!("有错误：{}", page.error));
    check!(!page.items.is_empty(), format!("有数据（{} 条）", page.items.len()), "无数据");
    check!(page.total == 90995, format!("total=90995（实际 {}）", page.total), format!("total 不对：{}", page.total));
    check!(
        page.pagecount == 4550,
        format!("pagecount=4550（实际 {}）", page.pagecount),
        format!("pagecount 不对：{}", page.pagecount)
    );

    // ---------- 4) 详情 + 播放线路（关键：验证 ac=detail 失败后降级）----------
    println!("\n[4] 详情 detail(id=91613) —— 验证 ac=detail→videolist 降级");
    let t = std::time::Instant::now();
    let d = vod::detail(&src, "91613").await;
    let ms = t.elapsed().as_millis();
    match d {
        Some((v, lines)) => {
            println!("    耗时 {} ms", ms);
            println!("    片名: {}", v.vod_name);
            println!("    年份/地区/语言: {} / {} / {}", v.vod_year, v.vod_area, v.vod_lang);
            println!("    线路数: {}", lines.len());
            let total_eps: usize = lines.iter().map(|l| l.episodes.len()).sum();
            println!("    剧集总数: {}", total_eps);
            if let Some(l) = lines.first() {
                println!("    线路名: {}", l.name);
                for e in l.episodes.iter().take(3) {
                    println!("      {} → {}", e.title, e.url);
                }
            }
            check!(v.vod_name.contains("废土黑作坊"), "片名正确", format!("片名错：{}", v.vod_name));
            check!(!lines.is_empty(), format!("解析出 {} 条线路", lines.len()), "无线路——降级失败或解析失败");
            check!(total_eps > 50, format!("{} 集（该片上百集）", total_eps), format!("集数太少：{}", total_eps));
            if let Some(l) = lines.first() {
                check!(
                    l.episodes.iter().all(|e| e.url.starts_with("http")),
                    "所有剧集地址都是 http",
                    "有剧集地址不是 http"
                );
                check!(
                    l.episodes.iter().all(|e| e.url.ends_with(".m3u8")),
                    "所有剧集地址都是 m3u8",
                    "有剧集地址不是 m3u8"
                );
                check!(
                    l.episodes.iter().all(|e| e.title.contains('第')),
                    "所有剧集标题含「第」",
                    "有剧集标题异常"
                );
            }
        }
        None => {
            println!("    ✗ 详情获取失败（ac=detail 与 videolist 降级都失败）");
            fail += 1;
        }
    }

    // ---------- 5) 详情缓存命中 ----------
    println!("\n[5] 详情缓存（第二次请求应命中 10 分钟 TTL）");
    let t = std::time::Instant::now();
    let d2 = vod::detail(&src, "91613").await;
    let ms2 = t.elapsed().as_millis();
    println!("    耗时 {} ms", ms2);
    check!(d2.is_some(), "缓存命中仍返回数据", "缓存命中却返回空");
    check!(ms2 < 5, format!("命中缓存（{} ms < 5ms）", ms2), format!("未命中缓存（{} ms）", ms2));

    // ---------- 6) 测速 bench ----------
    println!("\n[6] 测速 bench()");
    let t = std::time::Instant::now();
    let b = vod::bench(&[src.clone()]).await;
    println!("    总耗时 {} ms，结果 {:?}", t.elapsed().as_millis(), b);
    check!(
        b.first().map(|x| x.1) == Some(b[0].1) && b[0].1 >= 0,
        format!("测速成功（{} ms）", b[0].1),
        format!("测速失败（延迟={}）", b.first().map(|x| x.1).unwrap_or(-999))
    );

    // ---------- 7) 搜索 ----------
    println!("\n[7] 搜索 search(\"废土\")");
    let t = std::time::Instant::now();
    let res = vod::search(&[src.clone()], "废土").await;
    println!("    耗时 {} ms，{} 条", t.elapsed().as_millis(), res.len());
    check!(!res.is_empty(), format!("命中 {} 条", res.len()), "搜索无结果");
    for v in res.iter().take(3) {
        println!("      {} | {}", v.name, v.type_name);
    }

    // ---------- 汇总 ----------
    println!("\n=== 结果: {} 通过 / {} 失败 ===", pass, fail);
    if fail > 0 {
        std::process::exit(1);
    }
}
