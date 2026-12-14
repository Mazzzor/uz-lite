//! 在线更新诊断：
//!
//!   cargo run --bin updcheck               只查 GitHub 最新 Release
//!   cargo run --bin updcheck -- --download 查到就下载并走完大小 / MD5 / PE 头校验
//!   cargo run --bin updcheck -- --applytest 在临时目录里实跑一遍自替换脚本
//!                                           （模拟旧程序占着文件 → 退出 → 覆盖 → 启动）
//!
//! `--applytest` 会把自己的副本当成「旧版 / 新版」程序：副本旁边放着
//! `applytest.marker` 时，被 `start` 拉起后会写 `new_started.txt` 再退出；
//! 带 `--sleep` 参数启动的则睡 1.5 秒模拟正在运行的旧版本（占着 exe）。

#[tokio::main]
async fn main() {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        if dir.join("applytest.marker").exists() {
            if std::env::args().any(|a| a == "--sleep") {
                std::thread::sleep(std::time::Duration::from_millis(1500));
            } else {
                let _ = std::fs::write(dir.join("new_started.txt"), "ok");
            }
            return;
        }
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    let download = args.iter().any(|a| a == "--download");
    let applytest = args.iter().any(|a| a == "--applytest");
    println!("当前版本: {}", env!("CARGO_PKG_VERSION"));

    if applytest {
        apply_test();
        return;
    }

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
                        println!(
                            "下载并校验通过: {p} (phase={}, {} 字节)",
                            st.phase, st.downloaded
                        );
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

#[cfg(windows)]
fn apply_test() {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let base = std::env::temp_dir().join("uz_apply_test");
    let _ = std::fs::remove_dir_all(&base);
    let upd_dir = base.join("update");
    std::fs::create_dir_all(&upd_dir).unwrap();
    let me = std::env::current_exe().unwrap();
    std::fs::write(base.join("applytest.marker"), "1").unwrap();
    std::fs::write(upd_dir.join("applytest.marker"), "1").unwrap();

    let new_exe = upd_dir.join("UZLite-test.exe");
    let cur_exe = base.join("UZLite.exe");
    std::fs::copy(&me, &new_exe).unwrap();
    std::fs::copy(&me, &cur_exe).unwrap();
    // 旧副本尾部追加几个字节（PE 允许 overlay，不影响运行），让它的内容
    // 与新版不同，覆盖成功与否才能用哈希区分出来。
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&cur_exe).unwrap();
        f.write_all(b"OLD-VERSION").unwrap();
    }
    let new_hash = uzlite::update::md5(&std::fs::read(&new_exe).unwrap());
    let mut old = Command::new(&cur_exe);
    old.arg("--sleep").creation_flags(0x0800_0000);
    let mut child = old.spawn().expect("启动模拟旧版失败");
    std::thread::sleep(std::time::Duration::from_millis(400));

    let script = base.join("apply.cmd");
    std::fs::write(&script, uzlite::update::apply_script(&new_exe, &cur_exe)).unwrap();
    Command::new("cmd")
        .arg("/C")
        .arg(&script)
        .creation_flags(0x0800_0000)
        .spawn()
        .expect("拉起自替换脚本失败");

    let _ = child.wait();
    let marker = base.join("new_started.txt");
    let mut ok = false;
    for _ in 0..80 {
        if marker.exists() {
            ok = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let copied = std::fs::read(&cur_exe).map(|b| uzlite::update::md5(&b)).unwrap_or([0; 16]);
    println!("新进程被拉起: {ok}");
    println!("覆盖后的 exe 与新版一致: {}", copied == new_hash);
    println!("apply.cmd 是否已自删: {}", !script.exists());
    if !ok || copied != new_hash {
        std::process::exit(1);
    }
}

#[cfg(not(windows))]
fn apply_test() {
    println!("仅支持 Windows");
    std::process::exit(1);
}
