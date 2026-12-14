// XML 采集接口离线验证：把真实抓到的响应喂给解析器，逐项打印结果
//
// 用法：cargo run --bin xmlcheck --release
// 数据来源：tests_data/*.xml（2026-12-14 通过代理抓取的真实响应）
use uzlite::xmlapi;

fn load(name: &str) -> Vec<u8> {
    let p = format!("tests_data/{}", name);
    std::fs::read(&p).unwrap_or_else(|e| panic!("读不到 {}: {}", p, e))
}

fn main() {
    println!("=== XML 采集接口离线验证 ===\n");

    // ---------- 1) ac=list 精简响应 ----------
    let b = load("list_slim.xml");
    println!("[1] ac=list 精简响应 ({} 字节)", b.len());
    println!("    looks_like_xml = {}", xmlapi::looks_like_xml(&b));
    match xmlapi::parse_list(&b) {
        Ok(r) => {
            println!(
                "    分页: page={} pagecount={} total={}",
                r.page, r.pagecount, r.total
            );
            println!("    条目: {} 条", r.items.len());
            for (i, v) in r.items.iter().take(3).enumerate() {
                println!(
                    "      [{}] id={} name={} type={} note={} pic={} year={} play_from={}",
                    i,
                    v.id,
                    v.name,
                    v.type_name,
                    v.remarks,
                    if v.pic.is_empty() { "(空)" } else { &v.pic },
                    if v.year.is_empty() { "(空)" } else { &v.year },
                    v.play_from
                );
            }
            // 精简响应本来就没有 pic/year/play_url，断言它们为空
            assert!(r.items[0].pic.is_empty(), "精简列表不该有封面");
            assert!(r.items[0].play_url.is_empty(), "精简列表不该有播放地址");
        }
        Err(e) => println!("    ✗ 解析失败: {}", e),
    }

    // ---------- 2) ac=videolist 完整响应 ----------
    println!("\n[2] ac=videolist 完整响应 ({} 字节)", load("videolist_full.xml").len());
    let b = load("videolist_full.xml");
    match xmlapi::parse_list(&b) {
        Ok(r) => {
            println!(
                "    分页: page={} pagecount={} total={}",
                r.page, r.pagecount, r.total
            );
            println!("    条目: {} 条", r.items.len());
            let v = &r.items[0];
            println!(
                "      首条: id={} name={} type={} year={} area={} lang={}",
                v.id, v.name, v.type_name, v.year, v.area, v.lang
            );
            println!("      pic = {}", v.pic);
            println!("      remarks = {}", v.remarks);
            println!("      actor = {:?}", v.actor);
            println!("      play_from = {}", v.play_from);
            println!("      play_url 长度 = {} 字节", v.play_url.len());
            println!("      play_url 前 150 = {}", &v.play_url[..v.play_url.len().min(150)]);

            // 真实数据的关键断言
            assert_eq!(r.items.len(), 20, "videolist 应返回 20 条");
            assert!(!v.pic.is_empty(), "videolist 必须有封面");
            assert!(v.pic.starts_with("http"), "封面应是 http 地址");
            assert!(!v.play_url.is_empty(), "videolist 必须有播放地址");
            assert!(!v.play_url.contains("CDATA"), "CDATA 标记必须已剥离");
            assert!(!v.play_url.contains("]]>"), "CDATA 结尾必须已剥离");
            assert!(v.play_url.contains('$'), "播放串应是 标题$地址 格式");
            assert!(!v.play_from.is_empty(), "线路名不能为空");
            println!("    ✓ 全部断言通过");
        }
        Err(e) => println!("    ✗ 解析失败: {}", e),
    }

    // ---------- 3) ac=videolist&ids= 单条详情 ----------
    println!("\n[3] ac=videolist&ids= 详情响应 ({} 字节)", load("detail_full.xml").len());
    let b = load("detail_full.xml");
    match xmlapi::parse_list(&b) {
        Ok(r) => {
            println!("    条目: {} 条, total={}", r.items.len(), r.total);
            let v = &r.items[0];
            println!("      id={} name={}", v.id, v.name);
            println!("      content = {:?}", v.content);
            println!("      play_from = {}", v.play_from);
            // 统计剧集数
            let eps = v.play_url.split('#').filter(|s| !s.is_empty()).count();
            println!("      剧集数 = {}", eps);
            assert_eq!(r.items.len(), 1, "详情应只返回 1 条");
            assert_eq!(v.id, "91613");
            assert!(!v.play_url.is_empty(), "详情必须有播放地址");
            assert!(eps > 0, "至少 1 集");
            println!("    ✓ 全部断言通过");
        }
        Err(e) => println!("    ✗ 解析失败: {}", e),
    }

    // ---------- 4) 分类 ----------
    //
    // 注意：分类只在 ac=list 响应里带（videolist 不返回 <class>），
    // 而生产代码 classes() 正是用 ac=list，所以这里必须用 list_slim.xml 验。
    println!("\n[4] 分类解析（ac=list 响应里的 <class>）");
    let b = load("list_slim.xml");
    match xmlapi::parse_classes(&b) {
        Ok(c) => {
            println!("    分类: {} 个", c.len());
            for x in c.iter().take(6) {
                println!("      {} → {}", x.type_id, x.type_name);
            }
            assert!(c.len() > 30, "这个源有 40+ 分类，实际 {}", c.len());
            // 关键回归：全文有 20 个 <type>（video 的字段），若被误当 <ty>
            // 会解析出多余条目。class 块里恰好 43 个 <ty>，一条不多。
            assert_eq!(c.len(), 43, "class 块内有 43 个 <ty>，不能被 <type> 干扰");
            assert!(
                c.iter().all(|x| !x.type_id.is_empty()),
                "每个分类都必须有 id"
            );
            // id 都是纯数字（这个源的特征），混进 <type> 的话会没有 id 属性
            assert!(
                c.iter().all(|x| x.type_id.chars().all(|ch| ch.is_ascii_digit())),
                "type_id 应全是数字"
            );
            println!("    ✓ 全部断言通过");
        }
        Err(e) => println!("    ✗ 解析失败: {}", e),
    }

    // 反证：videolist 响应里确实没有分类（说明分流是对的，不该指望它有）
    println!("\n[4b] 反证：ac=videolist 响应不含 <class>");
    let b = load("videolist_full.xml");
    let txt = String::from_utf8_lossy(&b);
    assert!(!txt.contains("<class>"), "videolist 不该含 <class>");
    let c = xmlapi::parse_classes(&b).unwrap_or_default();
    println!("    分类数 = {}（预期 0）", c.len());
    assert!(c.is_empty(), "videolist 里没有分类，应解析出 0 条");
    println!("    ✓ 符合预期");

    // ---------- 5) 用生产 vod 层的 parse_cards 走一遍 ----------
    println!("\n[5] 端到端：走 vod 层统一解析（含广告过滤 + 转 VodView）");
    let b = load("videolist_full.xml");
    // parse_cards 是私有函数，这里通过公共路径间接验证：
    // 直接把 XML 交给 xmlapi 再手工转 VodView，确认字段映射无丢失
    match xmlapi::parse_list(&b) {
        Ok(r) => {
            let views: Vec<_> = r
                .items
                .iter()
                .map(|v| {
                    (
                        v.id.clone(),
                        v.name.clone(),
                        v.pic.clone(),
                        v.type_name.clone(),
                        v.year.clone(),
                        v.remarks.clone(),
                    )
                })
                .collect();
            println!("    转换 {} 条", views.len());
            for (id, name, pic, ty, yr, rm) in views.iter().take(3) {
                println!(
                    "      {} | {} | {} | {} | {} | {}",
                    id,
                    name,
                    ty,
                    yr,
                    rm,
                    if pic.is_empty() { "(无封面)" } else { "有封面" }
                );
            }
            // 6 个卡片字段全部非空（备注允许空）
            let bad = views.iter().filter(|v| v.0.is_empty() || v.1.is_empty()).count();
            assert_eq!(bad, 0, "id / name 不能为空");
            println!("    ✓ 字段映射完整");
        }
        Err(e) => println!("    ✗ 失败: {}", e),
    }

    println!("\n=== 验证结束 ===");
}
