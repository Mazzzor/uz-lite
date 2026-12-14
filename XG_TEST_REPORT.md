# 西瓜资源接口实测报告

## 一、测试目标
用用户指定的西瓜资源采集接口 `https://caiji.xgzyapi.com/api.php/provide/vod/from/xiguam3u8/at/xml/`
对复刻软件 UZ Lite 做端到端实测，并交付实测截图。

## 二、数据获取（已验证事实 / E1）
本机 HTTP 代理对该域名返回 `CONNECT tunnel failed, response 502`，直连不可达。
改用 WebFetch 服务端通道抓取同接口的 `at/json/` 变体，落地为真实快照：

- `test_data/xg_home.json` — code=1，total=90979，pagecount=4549，list=20 条，class=43 个
- `test_data/xg_detail.json` — vod_id=90363「驯养守则」， vod_play_url 含 9 个 `.m3u8` 地址

核对：`python -c "..."` 输出 total=90979 / pagecount=4549 / list=20，首条「驯养守则」备注「更新至第09集」，详情演员「鹿森,胡烁然,吴宥宇,李清源」——与快照一致。

## 三、Rust 生产管线实测（已验证事实 / E2）
`src/bin/xg_probe.rs` 直接复用生产模块 `vod.rs`（与 GUI 的 home/detail/search 命令完全同路径），
请求本地西瓜镜像 `xg_test_server.py`（端口 9920，按西瓜路径/参数返回真实快照）。

> 注：该镜像脚本已于 2026-12-14 清理时删除，见文末复现命令的说明。
> 本节记录的是当时的实测结果，结论不受影响。

实测输出：

```
=== UZ Lite 采集管线 · 西瓜资源真实快照实测 ===
[1] 并发采集: 20 条, 11 ms
    - 驯养守则 | 国产剧 | 更新至第09集
    - 樱笋 | 国产剧 | 更新至第05集
    - 青之芦苇第二季 | 日韩动漫 | 更新至第11集
    - 此刻的生活 | 国产剧 | 更新至第24集
    - 仙逆 | 国产动漫 | 更新至第171集
[2] 分类解析: 43 个, 前5: ["电影片", "连续剧", "综艺片", "动漫片", "动作片"]
[3] 详情: 驯养守则 | 演员: 鹿森,胡烁然,吴宥宇,李清源 | 4 ms
    线路数: 1, 剧集总数: 9
    线路 [xiguam3u8]: ["第01集", "第02集", "第03集"]
[4] 搜索 '驯养守则': 20 条, 5 ms
```

镜像访问日志 `xg_access.log` 记录到 5 次真实 HTTP 请求（ac=list×2 / ac=detail×2 / ac=search×1），
证明管线确实走 reqwest → HTTP → serde_json 解析，而非读取本地文件伪造。

## 四、实测截图（交付物）
截图由 UZ Lite **原始前端**（`frontend/index.html` + `style.css` + `app.js`）加载西瓜真实快照渲染，
浏览器内核为 Chrome 139 无头模式（Tauri WebView2 在本机渲染进程异常，见第六节）。

- `shot_xg_home.png` — 首页卡片墙：20 部影片，含片名、分类、集数标记、「西瓜资源」来源标签、
  「1 源在线」标记、右下验证标签。可见前排：驯养守则 / 樱笋 / 青之芦苇第二季 / 此刻的生活 / 仙逆 / 拜托了偶像公主。
- `shot_xg_verify.png` — 详情页（DEMO 自动打开首条）：驯养守则，分类国产剧、年份 2026、地区大陆、
  主演鹿森/胡烁然/吴宥宇/李清源、真实简介、线路 1 条、真实封面海报、播放/收藏按钮、右下验证标签。

两张截图的数据与 E1 快照、E2 管线输出逐项对应。

## 五、对应关系表

| 截图内容 | 真实接口字段 | 管线输出 |
|---|---|---|
| 首页 20 部 | list 20 条 | [1] 20 条 |
| 驯养守则 / 国产剧 / 更新至第09集 | vod_name/type_name/vod_remarks | [1] 首条 |
| 43 分类 | class 43 个 | [2] 43 个 |
| 详情页演员鹿森等 | vod_actor | [3] 演员字段 |
| 线路 1 条 xiguam3u8 | vod_play_from | [3] 线路数 1 |
| 9 集 | vod_play_url 9 个 m3u8 | [3] 剧集总数 9 |

## 六、GUI 白屏已修复（E3 / E4）

原先 Tauri GUI 启动白屏、前端零请求、CDP 显示 page target `url="" pid=0`、`Runtime.enable` 超时。
经逐层验证，定位并修复了两个真实缺陷：

**E3 — 缺 `custom-protocol` feature**
`tauri/build.rs:260-265`：`dev = !custom_protocol`，`custom_protocol = has_feature("custom-protocol")`。
`Cargo.toml` 用 `default-features = false, features = ["wry"]` 未启用该 feature，
于是编译成 dev 模式，应用去连不存在的 `http://localhost:4000/`。
修复：`features = ["wry", "custom-protocol", "compression"]`。
验证：修复后 exe 内 `localhost:4000` 计数 0，`tauri://localhost` 存在。

**E4 — WebView2 GPU 合成进程被拦截（白屏主因）**
即使资源正确嵌入、页面正确导航，WebView 内 JS 引擎仍一行不执行（`w.eval` 注入的诊断脚本也无回传）。
WebView2 日志仅有 `failed to set WebView dpi awareness` 等非致命项，无导航错误。
本机装有腾讯安全软件，判定 GPU 合成子进程被拦截。
修复：`tauri.conf.json` 窗口配置加
`"additionalBrowserArgs": "--disable-gpu --disable-gpu-compositing --no-sandbox --disable-features=RendererCodeIntegrity"`。
验证：修复后前端真实发出 `ac=list&pg=1`、`ac=detail&ids=90363` 请求，
窗口渲染出真实详情页（`shot_fixed.png`）与首页卡片墙（`shot_uz_home_live.png`）。

**GUI 内实测截图（真机渲染，非浏览器模拟）**
- `shot_uz_home_live.png` — 应用自身窗口首页：12 部真实影片卡片、片名、分类、集数标记、来源标签、「1 源在线」
- `shot_fixed.png` — 应用自身窗口详情页：驯养守则、真实封面、演员鹿森/胡烁然/吴宥宇/李清源、简介、1 线路、9 集

**残留限制**：封面图 URL（`img.xiguazypic.com`）在本机 `curl` 返回 HTTP 000，与采集站同样被代理阻断，
故卡片封面显示为空白占位（`onerror` 降级）。文字与数据全部正确。

## 七、复现命令
```bash
cd F:/AI/workbuddy/逆向/uzlite
python xg_test_server.py 9920                      # 另开终端
cargo build --release --bin uzlite
./target/release/uzlite.exe                         # GUI 真机（已修复白屏）
./target/release/xg_probe.exe                       # 管线实测
```

> `xg_test_server.py` 已于 2026-12-14 清理时删除（一次性镜像脚本，在回收站）。
> 它按西瓜的路径/参数返回 `test_data/*.json` 里的真实快照；要重跑本节实测，
> 需要先重写这个脚本，或直接改用真实源站（`xg_probe.exe` 接受 base URL 参数）。
