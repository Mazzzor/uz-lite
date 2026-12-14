//! 分类参数名探测的诊断工具。
//!
//! 用法：`cargo run --bin probe_cat -- <已配置的源标识>`
//!
//! 输出：
//!   1. 该源分类列表里父/子分类的分布；
//!   2. 每个候选参数名 + 探针 id 的「首条 id / 总数」；
//!   3. 最终 `browse()` 对若干真实子分类的返回，用于判断是否真的区分。

use uzlite::store;
use uzlite::vod;

fn id_str(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

#[tokio::main]
async fn main() {
    let Some(name) = std::env::args().nth(1).filter(|s| !s.trim().is_empty()) else {
        eprintln!("请指定已配置的源标识");
        std::process::exit(2);
    };
    store::init();
    let all = store::enabled_sources(None);
    let Some(src) = all
        .iter()
        .find(|s| s.name == name)
        .cloned()
    else {
        eprintln!(
            "找不到源 {name}；可用：{:?}",
            all.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
        std::process::exit(1);
    };
    println!("源: {}", src.name);

    // ---- 1. 分类分布 ----
    let cls = vod::try_classes(&src).await.unwrap_or_default();
    let child: Vec<&uzlite::model::VodClass> = cls
        .iter()
        .filter(|c| {
            let p = id_str(&c.type_pid);
            !p.is_empty() && p != "0"
        })
        .collect();
    println!(
        "分类总数 {}，其中子分类 {}，父分类 {}",
        cls.len(),
        child.len(),
        cls.len() - child.len()
    );
    for c in cls.iter().take(10) {
        println!(
            "  id={:<4} name={:<10} pid={}",
            id_str(&c.type_id),
            c.type_name,
            id_str(&c.type_pid)
        );
    }

    // ---- 2. 参数名探测明细 ----
    let probes: Vec<String> = if child.is_empty() {
        cls.first().map(|c| id_str(&c.type_id)).into_iter().collect()
    } else {
        child.iter().take(2).map(|c| id_str(&c.type_id)).collect()
    };
    println!("\n=== 探针 id: {:?} ===", probes);

    let base = vod::probe_sig_pub(&src, &[("ac", "videolist"), ("pg", "1")]).await;
    println!("基线（无分类参数）: {:?}", base);
    for cand in ["type_id", "t", "type", "tid", "class"] {
        for p in &probes {
            let sig = vod::probe_sig_pub(
                &src,
                &[("ac", "videolist"), ("pg", "1"), (cand, p.as_str())],
            )
            .await;
            let mark = if sig.is_some() && sig != base {
                "  <== 参数名有效"
            } else {
                ""
            };
            println!("  {:<8}={:<5} -> {:?}{}", cand, p, sig, mark);
        }
    }

    // ---- 3. 真实 browse 验证 ----
    println!(
        "\n=== browse() 逐分类验证（探测结果 {:?}）===",
        vod::resolve_type_param_pub(&src).await
    );
    let mut seen: Vec<(String, Option<String>, u64)> = Vec::new();
    for c in child.iter().take(6) {
        let tid = id_str(&c.type_id);
        let r = vod::browse(&src, &tid, 1).await;
        let first = r
            .items
            .first()
            .map(|v| format!("{}|{}", v.id, v.name))
            .unwrap_or_default();
        println!(
            "  {}(id={}) -> total={} n={} first={} err={}",
            c.type_name,
            tid,
            r.total,
            r.items.len(),
            first,
            r.error
        );
        seen.push((tid, Some(first), r.total));
    }
    let distinct: std::collections::HashSet<_> =
        seen.iter().map(|(_, f, t)| (f.clone(), *t)).collect();
    println!(
        "\n不同分类返回的不同 (首片,total) 组合: {} / {}",
        distinct.len(),
        seen.len()
    );
    if distinct.len() <= 1 && seen.len() > 1 {
        println!("FAIL 仍然全部相同");
    } else {
        println!("OK 分类已区分");
    }

    // ---- 4. live_classes 惰性学习验证 ----
    println!("\n=== live_classes() 惰性学习验证 ===");
    let t0 = std::time::Instant::now();
    let live = vod::live_classes(&src).await;
    println!(
        "第一次调用：原始 {} 个 -> 返回 {} 个（耗时 {:.2}s，不阻塞）",
        cls.len(),
        live.len(),
        t0.elapsed().as_secs_f64()
    );
    // 手动把每个分类真打一遍，模拟用户点遍所有分类（browse 会回写学习缓存）
    println!("模拟用户点遍全部 {} 个分类……", live.len());
    let mut empty_ids = Vec::new();
    for c in &live {
        let tid = id_str(&c.type_id);
        let r = vod::browse(&src, &tid, 1).await;
        if r.total == 0 && r.items.is_empty() && r.error.is_empty() {
            empty_ids.push((tid, c.type_name.clone()));
        }
        if !r.error.is_empty() {
            println!("  {} 请求失败：{}", c.type_name, r.error);
        }
    }
    println!("其中确认空的分类 {} 个: {:?}", empty_ids.len(),
        empty_ids.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>());

    // 再调一次：学过的空分类应该被筛掉
    let live2 = vod::live_classes(&src).await;
    println!(
        "第二次调用：{} 个（第一次 {} 个，筛掉 {} 个空分类）",
        live2.len(),
        live.len(),
        live.len() - live2.len()
    );

    // 抽查：剩下的分类应该全都有数据
    let mut bad = 0;
    for c in live2.iter().take(10) {
        let tid = id_str(&c.type_id);
        let r = vod::browse(&src, &tid, 1).await;
        let ok = r.total > 0 || !r.items.is_empty();
        if !ok {
            bad += 1;
        }
        println!(
            "  {:<10} id={:<4} total={:<7} n={:<3} {}",
            c.type_name,
            tid,
            r.total,
            r.items.len(),
            if ok { "ok" } else { "<== 空！" }
        );
    }
    if bad == 0 {
        println!("OK 学习后的分类全部有数据");
    } else {
        println!("FAIL {bad} 个分类仍然为空");
    }
}
