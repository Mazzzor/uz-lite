//! 在线更新诊断：直接调用 `uzlite::update` 查询 GitHub 最新 Release，
//! 可选顺带下载附件并走完大小 / MD5 / PE 头校验。
//!
//! 用法：
//!   cargo run --bin updcheck              # 只查最新版本
//!   cargo run --bin updcheck -- --download # 查到就下载并校验

#[tokio::main]
async fn main() {
    let download = std::env::args().any(|a| a == "--download");
    println!("当前版本: {}", env!("CARGO_PKG_VERSION"));
    match uzlite::update::check().await {
        Ok(info) => {
            println!("最新版本: {}", info.latest);
            println!("是否更新: {}", info.has_update);
            println!("附件: {} ({} 字节)", info.asset_name, info.asset_size);
            println!("附件地址: {}", info.asset_url);
            println!("说明里的 MD5: {:?}", info.asset_md5);
            if download {
                match uzlite::update::download(
                    &info.asset_url,
                    &info.asset_name,
                    info.asset_size,
                    info.asset_md5.as_deref(),
                )
                .await
                {
                    Ok(p) => {
                        let st = uzlite::update::progress();
                        println!("下载并校验通过: {p} (phase={}, {} 字节)", st.phase, st.downloaded);
                    }
                    Err(e) => {
                        println!("下载失败: {e}");
                        std::process::exit(1);
                    }
                }
            }
        }
        Err(e) => {
            println!("检查失败: {e}");
            std::process::exit(1);
        }
    }
}
