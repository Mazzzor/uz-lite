# UZ Lite｜从找片工具到个人观影中心

## 目标与衡量

用户下一次打开软件时，能够接着上一次的那一集、那一条线路、那个时间点继续看。即使一个视频源故障、外部数据缺失，或一次写盘失败，也不能悄悄重置用户的选择。产品最终要支持从发现、收藏、追剧到看完的完整流程，而不要求用户理解采集、解析和缓存。

“100 倍质量”是愿景，不是跑分。每版以可复现结果判断：

- 可靠性：把每个影响收藏、历史、设置的线上缺陷变成自动化用例；未通过不发版。用户主动删除之外，不因错误、关闭或迁移丢失数据。
- 易用性：首页一击续播；换线匹配剧集而不猜序号；无封面仍可播放；在 900×600 和 1280×800 都能完成主要流程。
- 响应：跟踪首张可点击卡片、首个视频帧、换线成功率和首次播放失败率；分别测冷启动、热缓存、慢源和断网。不能把微基准当成用户体验指标。
- 可维护性：UI 只提交意图，资料写入由一个入口串行处理。每个新模块必须定义失败、取消、重试和旧数据兼容行为。发行检查不得碰真实观看数据。

## 1.8.3｜防止操作时误选文字

- 导航、按钮、卡片、历史列表、视频源排序和播放器区域不再误选文字，封面不启动浏览器图片拖放。搜索、接口编辑和影片简介仍可选中复制。
- 进度和音量滑条共用鼠标、触控和笔的拖动处理。仅在滑条上接管手势，移出滑条仍可调节，松开、取消、窗口失焦或退出播放即结束拖动。列表保留正常滚动。

## 1.8.2｜自定义连播与按影片续看

- 在“设置 → 播放与记录 → 连播等待时间”填写 0～600 的整数秒数，默认 5 秒。设为 0 时，当前集播完直接播放下一集；关闭“自动播放下一集”则不连播。
- 观看历史按视频源和影片 ID 合并，每部只保留最后实际观看的一集及其进度；回看较早集数也会更新。不同视频源的同名影片各自记录，收藏不变。
- 首次打开时，旧历史按观看时间从新到旧合并，最多保留 200 部，下次保存资料时写回。换集不会沿用上一集的进度。

## 1.8.1｜连续播放

- 旧版资料默认开启连播。播放器“连续播放”按钮和“设置 → 自动播放下一集”共用一项持久化设置，关闭历史记录不影响连播。
- 当前集真正播完才开始 5 秒倒计时；可立即播放或用取消、Esc 放弃本次连播。单集、末集、单集循环、播放失败不自动跳集。换集、切线、退出、重播及拖动都会撤销旧倒计时。
- 控制条和 [ / ] 快捷键可切到上一集、下一集。纯数字集号严格倒序时按集号递增播放，其余按源站顺序。沿用同一线路、倍速及该集已有的续播位置。各集独立建立预加载会话，未开始播放不写历史。
- tests/desktop_smoke.py 使用临时资料、解析接口和本地 HLS，验证连播后第二集在 B 线路以 1.5 倍速出画、第一集已看完、预加载清理、末集停止及关闭连播后重启仍生效。

## 1.8.0｜SegFast 2.0

当前集按需启动、向整集预加载。以播放器选中轨道为准，不再另行读取清单。交付范围及测试见 SEGFAST.md；旧版的加密流跳过、固定顺序和手动缓存清理说明不再适用。

## 1.7.2｜解析播放与原线路回退

- 对启用解析的 M3U8，桌面端读取并验证解析后的首份播放清单，主播放器和进度预览共用它。保留重定向后的地址，支持相对路径与无扩展名的动态清单。原始 MP4 直链不发送给解析服务。解析返回的临时地址不跨会话缓存。
- 全部接口共用 10 秒解析时限。解析未成功、解析流 5 秒内未起播（1.8.6 起；此前为 15 秒）或报告不可恢复的错误时，自动使用原线路，不重复解析。切集、换线和退出都会取消旧播放器的回调。原线路也无法播放时提示手动换线。
- 设置里的测试只确认接口和首份 HLS 清单，不承诺所有视频分段可用。子清单、密钥与分段仍由播放器正常请求，是否支持跨域取决于各自的服务器；未关闭浏览器安全检查。
- 用默认接口与内置示例做了独立对照：1.7.1 在首份清单上报跨域错误，30 秒后进度仍为 0；1.7.2 经解析地址起播，视频宽度 1920，进度超过 1 秒，未回退。这是一次样例验证，不代表所有源或全片播放。

## 1.7.1｜逐源选择接口格式

在“设置 → 视频源管理”里新增或编辑。自动识别保留原接口约定，按返回内容解析；JSON、XML 会对 macCMS 地址设置对应的 at 参数或路径，并检查实际响应。存量配置缺少 format 字段时为 auto。选择“填入西瓜 XML”只预填表单，不在后台添加或启用新源。已有西瓜源建议直接编辑，避免片库标识变化。

- 单源测速区分连接问题、HTTP 错误、网页响应和格式不匹配。成功显示实际格式、分类和影片数。测速成功不代表媒体地址可播。
- 导入和导出 TVBox 时 XML 对应 type=0、JSON 对应 type=1；UZ Lite 额外记录 ext.uz_format 来保留自动模式。旧导出中标成 type=1 的 /at/xml/ 地址可恢复 XML。
- 西瓜 XML 使用 videolist + ids 优先，失败再尝试 detail，返回影片编号须一致。原始样本参与解析测试；桌面测试将外部海报、播放链接替换为本地内容，验证完整操作但不代表公网可用。

## 1.7.0 的边界

- Rust 主程序复用库实现，避免对两份模块重复测试。state.json 沿用旧位置和键，line 可缺省。先保存临时文件，再替换原文件，成功后才更新内存。损坏状态文件拒绝覆盖，需先备份和修复。当前面向单实例；多实例并发写入仍需专门处理。
- frontend/library.js 管理收藏、历史、续播选择和写入顺序。实际开始播放才记历史；暂停、换集、关闭播放器、正常播放约每 10 秒保存。异常断电或强制结束进程可能丢失最后一段进度。已关闭记录时不写新历史，既有历史可手动清除。
- frontend/catalog.js 限制同时发起的源请求数，快源先显示，慢源后追加；旧查询不再更新当前界面。已经发出的请求可能仍在后端完成。新源以单表单编辑，标识用于关联收藏与历史。
- frontend/app.js 仍承担页面与媒体绑定。播放器会话、搜索与详情分别校验异步结果是否过期。下一步拆分播放器状态机和设置表单，保留用户行为测试。
- ~~构建结构沿用项目配置：frontend 与 uzlite 是同级目录，不能只保存 uzlite 的 Git 目录。~~ **已在 1.8.4 后更正**：`frontend/` 移进 `uzlite/`，`frontendDist` 改为 `"frontend"`，见下方「仓库化改造」。

## 回归与发版

在 Windows 的 uzlite 目录运行 `pwsh -File ./verify.ps1`。需要 Rust/MSVC、Node、Edge/WebView2、Python 的 playwright、numpy、opencv-python、cryptography，及已缓存的 Cargo 依赖。生成本机 HLS 样片还需带 libx264 的 FFmpeg（在 PATH 中或通过 UZ_FFMPEG 指定可执行文件）。

本机可直接用（已验证带 libx264，ffmpeg 6.1.1）：

```
set UZ_FFMPEG=D:\Program Files\loomy\resources\ffmpeg-static\ffmpeg.exe
```

Playwright 自带的 `ffmpeg-win64.exe` **不能用**：编译时
`--disable-everything --enable-muxer=webm`，没有 libx264。

测试分组启动临时桌面窗口，不要手动操作。构建使用 Cargo.lock，不下载依赖。

**本机必需 `--no-sandbox`**（2026-12-14 复核）。这台机器的 WebView2 渲染进程沙箱起不来，缺了它页面白屏：CDP 能连上、`Page.captureScreenshot` 也能出图，但 `Runtime.evaluate` 永不返回（渲染进程死锁）。参数必须同时写在两处：

- `tauri.conf.json` 的 `additionalBrowserArgs`——用户双击 exe 时只有这里生效；
- 各测试脚本的 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`——该环境变量会**覆盖**配置文件，脚本里不写就等于用别的参数在测，测不出用户实际会遇到的白屏。

复核脚本：`python tests/check_real_config.py <port>`。它刻意**不设**环境变量，只让配置文件生效，走的就是用户双击的路径。

| 检查 | 覆盖 | 未覆盖 |
| --- | --- | --- |
| cargo test | 解析、缓存、过滤、存储策略、写失败回滚等 | 实际视频解码 |
| tests/ux_flow.py | 真实前端配合可控返回顺序、模拟时间轴；缺图、收藏、历史、键盘、换线、过期响应、导入、表单错误、连播、按影片续看、文字选择 | Rust 命令与实际网络 |
| tests/desktop_smoke.py | release EXE、临时用户目录、本机 CMS、VP8 和 H.264/fMP4 HLS，核对磁盘资料、线路、进度、无跨域头清单和失效回退 | 公网 HLS、硬件解码、遥控器 |
| tests/preload_smoke.py | 真实桌面进程，合成 AES-128、故障回源、拖动抢占、慢片补救与临时文件清理 | 全片弱网长测、所有外部线路 |
| tests/seg_e2e.py | 真实 HLS 分片、真实落盘、每片只请求一次、换集/关闭/按钮清理 | 公网 CDN 的分片失序与 302 |
| tests/cat_e2e.py | 真实 EXE + 真实源站，点分类看卡片是否真的变 | 源站改版后的参数名 |
| tests/check_real_config.py | 不设环境变量、只走配置文件的白屏检测 | 无 |

`--no-sandbox` 的参数对照实验最初由 `tests/diag_blank.py` 完成，该脚本在
2026-12-14 清理时删除（一次性探针，结论已固化进 `check_real_config.py`
和本文档的对照表）。需要重做实验时按本文档那张表手动跑即可。

## 后续版本的验收目标（未交付）

1. **找片与换源**：按片名、年份、季和版本聚合同片候选，保留手动切源；同名不同年份不误合并。准备中途断流和失效地址，实测 HLS 重试上限、切源和进度保持。增加搜索历史的独立隐私开关。
2. **追剧中心**：支持在看、想看、已看完，按剧集差异标记更新。引入可取消的自动连播、逐剧片头片尾设置、断点撤销和单条历史删除撤销。完成状态与手动回看分开处理。
3. **客厅模式**：所有页面仅用方向键、确认与返回即可操作；100%～200% 系统缩放、遥控器、长片名、多语言与高对比度实测。保留现有桌面快捷键。
4. **可恢复的个人片库**：引入单实例保护、版本化数据迁移、损坏文件恢复向导、可验证的导出与还原。交付前做强制退出、磁盘满、旧版本升级与回滚演练。
5. **工程治理**：统一管理前后端源码，提取独立播放器生命周期模块，新增长时播放资源占用检查及自动化发布检查。任何新功能都要同时交付失效路径和回归用例。

## 1.8.3 复核记录（2026-12-14）

拿到 `UZLite-1.8.3-source.zip` 后与工作区做了逐字节对比：`frontend/` 与
`uzlite/` 共同文件 **0 处差异**，工作区就是 1.8.3。复核发现一处回归并修复。

### 回归：`--no-sandbox` 在升级中丢失

`tauri.conf.json` 的 `additionalBrowserArgs` 在 1.7.0 到 1.8.3 的每个源码包里
都是 `--disable-gpu --disable-gpu-compositing`，没有 `--no-sandbox`。而这台机器
缺了它会白屏。

**为什么之前的测试没发现**：测试脚本自己设了
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`，该环境变量**覆盖**配置文件。所以
测试跑的是脚本里的参数，用户双击 exe 跑的是配置文件里的参数——两条路径。

**实测对照**（`tests/check_real_config.py`，不设环境变量）：

| 配置文件里的参数 | 结果 |
| --- | --- |
| `--disable-gpu --disable-gpu-compositing` | 白屏（`Runtime.enable` 超时，渲染进程死锁） |
| 追加 `--no-sandbox` | 正常（`ready:complete`, 8 张卡片, 6 个导航项） |

**修复**：`tauri.conf.json` 加 `--no-sandbox`；三个测试脚本
（`cat_e2e.py` / `seg_e2e.py` / `desktop_smoke.py`）的启动参数也补上，
避免测试路径和用户路径再次分叉。

### 一个被撤回的错误结论

复核过程中曾用固定端口 9355 跑对照实验，得出「`--no-sandbox` 仍是唯一
有效因子」，随后重跑却三种配置全部正常。原因不是白屏，而是**上一个进程
没退干净、端口仍被占用**，新进程连不上调试端口，被误读成白屏。

改用动态端口 + 等端口释放（`free_port()` / `wait_port_gone()`）后结果稳定。
教训：白屏的判据只能是 `Runtime.evaluate` 是否返回，而「连不上 CDP」和
「evaluate 超时」必须分开报，否则会把端口问题算到白屏头上。

### 1.8.3 验证结果

| 项 | 结果 |
| --- | --- |
| `cargo build --release` | 通过（仅 `parsebench` 有 dead_code 警告） |
| `cargo test --lib` | 76 passed |
| `tests/ux_flow.py` | 45 passed（含连播、按影片续看、文字选择） |
| `tests/cat_e2e.py 360` | 5 个分类返回 5 种不同首片 |
| `tests/check_real_config.py` | 加 `--no-sandbox` 后正常 |
| `tests/desktop_smoke.py` | 12 passed（含 `xml_source` 项） |
| `tests/preload_smoke.py` | 10 passed |
| `tests/seg_e2e.py` | 10 passed / 0 failed |

全部测试窗口静默运行（`tests/_quiet.py`），不弹到前台。

### 关于「缺 ffmpeg」这个错误结论（必须记住）
上一版这一栏写的是「**未执行**——本机无带 libx264 的 FFmpeg」。**这是错的。**

当时的检查只做了两件事：`command -v ffmpeg`（不在 PATH）、
试了 Playwright 自带的 `ffmpeg-win64.exe`（`--disable-everything
--enable-muxer=webm`，确实没有 libx264）。然后就下了结论。

全盘搜索后本机实际有 **13 个 ffmpeg.exe**，其中 4 个带 libx264：

| 路径 | 体积 |
| --- | --- |
| `F:/AI/chatgpt/聊天项目/晴屿 v1.4/QingYu/tools/ffmpeg.exe` | 105 MB |
| `D:/Program Files/loomy/resources/ffmpeg-static/ffmpeg.exe` | 82 MB |
| `D:/Program Files/loomy/resources/app.asar.unpacked/node_modules/ffmpeg-static/ffmpeg.exe` | 82 MB |
| `F:/AI/workbuddy/M73/_ui_test/package/ffmpeg.exe` | 64 MB |

用 `D:/Program Files/loomy/resources/ffmpeg-static/ffmpeg.exe`
（ffmpeg 6.1.1 gyan.dev essentials build）作为 `UZ_FFMPEG`，
三个测试一次全过，无需改动任何代码。

**教训**：说「环境缺某个依赖」之前必须全盘搜索 + 逐个验证能力。
只查 PATH 就宣布跑不了，是把自己的懒惰说成环境问题。

### 真实缺陷：拖动音量条时音量自己跑（2026-12-14 修复）

跑 `desktop_smoke.py` 时稳定复现：音量拖到 40%，`PL.video.volume` 却是 0.15。

**证据（E1，插桩记录 pointer 事件时的元素 rect）**

| 时刻 | `#pl-vol` left | `#pl-vol` top | 算出的音量 |
| --- | --- | --- | --- |
| pointerdown @307 | 256 | 606 | 0.80 |
| pointermove @305 | 256 | 610 | 0.77 |
| pointermove @303 | **272** | **669** | 0.48 |
| pointerup @282 | 272 | 669 | **0.15** |

`(282-272)/64 = 0.156`，与实测 0.15 完全吻合。

**根因（E2）**

`.pl-ctrl` 的 CSS 是 `transition: opacity .2s, transform .2s`，初始
`transform: translateY(10px)`。鼠标进入控制区后它开始过渡到 0，这 0.2 秒里
`getBoundingClientRect()` 每帧都在变。`plBindSlider.apply()` 却在**每次
pointermove** 都重取 rect，于是同一个鼠标位置算出的比例一直在漂。

不是测试脆弱，是产品缺陷：用户拖音量条时手没动，音量会自己跳。

**修复（E3）**

`plBindSlider` 在 `pointerdown` 那一刻把 rect 存进 `PL.drag.rect`，
拖动期间不再重算：

```js
function apply(e) {
  const r = PL.drag?.rect || track.getBoundingClientRect();
  ...
}
```

**验证（E4）**

连跑 3 次 `desktop_smoke.py`，每次 12 项全通过，音量稳定 0.400000095。
注意日志里 `#pl-vol` 的 `x` 仍在 255.9 / 271.9 之间变化——正是这个漂移
以前会把音量算错，现在不影响结果。

### 测试窗口不再弹到前台

用户反馈测试窗口弹出干扰操作。`tests/_quiet.py` 的 `launch_quiet()`
在进程起来后把窗口 `MoveWindow` 到 (-32000, -32000)。

- 不用 `STARTUPINFO.wShowWindow`：实测 `SW_SHOWNOACTIVATE` 与
  `MoveWindow` 组合会让 WebView2 起不来（进程活着、窗口句柄在，
  但调试端口不监听）。单用 MoveWindow 正常。
- 不用 `SW_HIDE`：Chromium 对不可见窗口会停绘制
  （CalculateNativeWinOcclusion），测试拿不到真实画面。屏幕外的窗口
  仍算「可见」，`document.visibilityState` 实测为 `visible`。

接入点：`desktop_smoke.launch`、`seg_e2e`、`cat_e2e`、`check_real_config`。
`preload_smoke` 复用 `desktop_smoke.launch`，自动继承。

## 1.8.4（2026-12-14）

只做一件事：修掉 1.8.3 拖动音量条时音量自己跳的缺陷。没有新功能。

### 改动

| 文件 | 改动 |
| --- | --- |
| `frontend/app.js` | `plBindSlider` 在 pointerdown 锁定 rect，拖动期间不重算 |
| `Cargo.toml` / `tauri.conf.json` | 版本号 1.8.3 -> 1.8.4 |
| `tests/desktop_smoke.py` | 版本断言同步为 1.8.4 |

### 为什么单独发一版

`dist/UZLite-1.8.3.exe`（md5 `a97a3d4f0bc713177ae3c3fac26369a2`）
是用户已经拿到的包，保持原样不动。修复版另存为
`dist/UZLite-1.8.4.exe`（md5 `022224523437018315dad22b800e84b6`），
两个文件并存，谁是哪版一目了然。

### 验证

| 项 | 结果 |
| --- | --- |
| `cargo test --offline` | 76 passed |
| `tests/ux_flow.py` | 45 passed |
| `tests/desktop_smoke.py` | 12 passed（含 1.8.4 版本断言） |
| `tests/preload_smoke.py` | 10 passed |
| `tests/seg_e2e.py` | 10 passed / 0 failed |
| `verify.ps1` 全链路 | exit=0 |

### 注意：改版本号后 `--locked` 会失败

`cargo build --release --locked` 在版本号变化后会报
「cannot update the lock file」。这是 `Cargo.lock` 里记着
`name = "uzlite"` 的 version，改 `Cargo.toml` 就必须同步。
先用 `cargo build --offline`（不加 `--locked`）更新 lock，
之后 `--locked` 才能正常用。

## 仓库化改造（2026-12-14）

把项目上传到 GitHub 前，先解决了「一个仓库装不下两个目录」的结构问题。

### 改动

| 项 | 改前 | 改后 |
| --- | --- | --- |
| 前端位置 | `F:/AI/workbuddy/逆向/frontend`（uzlite 的同级） | `uzlite/frontend` |
| `tauri.conf.json` `frontendDist` | `"../frontend"` | `"frontend"` |
| `verify.ps1:85` node 语法检查路径 | `"../frontend/$file"` | `"frontend/$file"` |
| `tests/ux_flow.py:7` `ROOT` | `parents[2] / "frontend"` | `parents[1] / "frontend"` |

原结构下 `uzlite/.git` 只覆盖后端，前端在仓库外面，克隆下来编译不过。
父目录 `F:/AI/workbuddy/逆向/` 混着十几个无关项目，不能在那里建仓库。

备份：`F:/AI/workbuddy/逆向/frontend.bak.20261214`（迁移前的完整副本）。

### 迁移后验证

`pwsh -File verify.ps1` 全链路 exit=0：

| 项 | 结果 |
| --- | --- |
| node --check（5 个 js） | 通过 |
| `cargo test --offline --locked` | 76 passed |
| `tests/ux_flow.py` | 45 passed / 25.9s |
| `cargo build --release --offline --locked` | 2m47s |
| `tests/desktop_smoke.py` | 12 PASS |
| `tests/preload_smoke.py` | 10 PASS |
| `tests/seg_e2e.py` | 10 通过 / 0 失败 |

## 清理记录（2026-12-14）

按用户确认的 A+B+C 执行。原则：源码和 exe 走回收站（可恢复），
构建缓存永久删除（可重建）。

### 永久删除

| 项 | 体积 |
| --- | --- |
| `target/`（`cargo clean`） | 6.5 GiB / 13,120 文件 |

### 送回收站

| 项 | 数量 |
| --- | --- |
| 根目录一次性诊断脚本（`cdp_*` / `gui_*` / `diag_*` / `verify_xml_*` / `capture_*` 等） | 26 |
| `dist/` 历史版本（1.7.0–1.8.2 + 旧 `uzlite.exe`） | 7 |
| `shot_*.bmp` 截图、`verify_cdp.png`、`verify_final.png` | 6 |
| `verify_xg.html` / `verify_xg_home.html`（生成的验证页） | 2 |
| `tests_data_list.xml`（与 `tests_data/list_slim.xml` 逐字节相同） | 1 |
| `tauri.conf.json.bak`（1.6.45 旧配置）、两个空/日志文件 | 3 |

体积：6.7 GiB -> 约 30 MiB（含重新构建的 target）。

### 明确保留

- `tests_data/` — `src/vod.rs:1205` 用 `include_bytes!` 编译进二进制，删了编译不过
- `test_data/` — `parsebench` / `e2ebench` 的默认数据源
- `gen/schemas/` — Tauri 构建需要
- `dist/UZLite-1.8.3.exe` + `dist/UZLite-1.8.4.exe`
- 所有 `.md` 文档（含历史记录，是证据）

### 清理后验证

| 项 | 结果 |
| --- | --- |
| `cargo build --release --locked` | 成功（全量重编译 4m40s） |
| `tests/ux_flow.py` | 45 passed |
| `tests/desktop_smoke.py` | 12 passed |
| `tests/preload_smoke.py` | 10 passed |
| `tests/seg_e2e.py` | 10 passed |

### 文档同步

删掉的脚本在四份文档里被引用，已逐一加注说明「已删除、在回收站、
需要时重写」，避免后来者照着跑却发现文件不存在：
`BENCHMARK.md`（bench_server）、`OPTIMIZE.md`（gen_bench_data +
bench_server）、`UX_OPTIMIZE.md`（xg_test_server）、
`XG_TEST_REPORT.md`（xg_test_server）。同时修掉了覆盖矩阵里对
已不存在的 `tests/diag_blank.py` 的引用。

## 1.8.5（2026-12-14）：视频源请求跟随 Windows 系统代理

### 用户反馈

开 v2rayN 后浏览器能访问的视频源，应用里「源管理 → 测试」仍然失败。

### 根因（E1-E3，三处都让源请求强制直连）

| ID | 位置 | 问题 |
| --- | --- | --- |
| E1 | `src/vod.rs:66-68`（旧） | `fn client()` 硬编码 `net::direct_client()`（带 `.no_proxy()`），列表/搜索/详情/测速/测试源永远直连 |
| E2 | `src/net.rs:45-51,139-146`（旧） | `client_for()` 只在命中 5 个写死图床域名时才走代理，用户源域名不在清单里 |
| E3 | `src/net.rs:59-69`（旧） | 系统代理探测是硬猜 7 个端口的 TCP 连接，**不读注册表**；探到了也只给图床用 |

实测（2026-12-14，`netdiag`，native-tls/SChannel）：

| 源 | 直连 | 系统代理 127.0.0.1:10808 |
| --- | --- | --- |
| 桃花 `thzy1.me` | `10054`（46ms） | **200** |
| 精品短剧 `jp98.vip` | `10054`（258ms） | **200** |
| 百度云 `api.apibdzy.com` | **200** | 证书错（`CERTIFICATE_VERIFY_FAILED`） |
| 闪电 `caiji.shandianzy.vip` | **200** | 证书错 |
| 360zy `360zyzz.com` | 200 | 200 |

### 改动

| 文件 | 改动 |
| --- | --- |
| `src/net.rs` | 重写：`RegGetValueW` 读 `ProxyEnable`/`ProxyServer`/`ProxyOverride`；`channels_for()` 返回候选通道 `[首选, 另一条]`；`note_channel()` 记忆每主机上次成功通道；移除域名白名单与端口硬猜 |
| `src/vod.rs` | `fetch_source` / `download_image` 改用 `channels_for` 逐通道重试；删掉 `fn client()` |
| `src/parseapi.rs` / `src/segfast/download.rs` | `get()` / `request()` 同样改为逐通道重试 |
| `src/main.rs` | `net_probe` 报实际成功通道；`net_routing` 直接返回新元组 |
| `src/bin/netdiag.rs` | 新增诊断二进制：打印系统代理状态，逐 URL 对比 代理/直连/应用路径（含通道记忆第二轮） |
| `Cargo.toml` | `windows-sys` features 加 `Win32_System_Registry`；版本 1.8.4 -> 1.8.5 |
| `tauri.conf.json` / `tests/desktop_smoke.py` | 版本号 1.8.5 |
| `NET_ROUTING.md` / `README.md` | 旧「按域名分流」结论标注已废弃，补 1.8.5 策略与实测 |

备份：改前 `net.rs`（196 行）在 git 历史 `710f5f2` 可完整取回。

### 验证

| 项 | 结果 |
| --- | --- |
| `cargo test --offline` | 78 passed（net 层 6 个测试：主机解析 / ProxyServer 两种格式 / socks 忽略 / 绕过清单 / 通配） |
| `netdiag`（v2rayN 开，注册表 ProxyEnable=1） | 5 个源全部 OK；读出 `http://127.0.0.1:10808` + 23 项绕过清单 |
| 通道记忆 | 百度云第 1 次 4304ms → 第 2 次 672ms；闪电 4961ms → 1915ms |
| `verify.ps1` 全链路 | exit=0（78 passed / ux_flow 45 tests / 12 PASS / 10 PASS / seg_e2e 10 通过 0 失败） |
| `dist/UZLite-1.8.5.exe` | md5 `d9a6263ab4130fdf09e08ecf9a1ea493`，与 `target/release/uzlite.exe` 一致 |

## 1.8.6（2026-12-14）：点播即记历史 + 解析 5s 超时 + 复制当集 m3u8 链接

### 用户反馈

新加的视频源播放后历史页里没有该片；另需播放器右上角收藏按钮旁加一个「复制当集 m3u8 链接」按钮。

### 根因（E1-E4）

| ID | 位置 | 问题 |
| --- | --- | --- |
| E1 | `frontend/app.js`（旧）`saveProgress()` | `if (!playback?.started …) return`——`started` 只在 `video.onplaying` 置真，开播前返回/退出/解析卡顿 → 一条历史都不写 |
| E2 | `frontend/app.js:1305`（旧 15000） | 解析线路首帧等待 15s：解析接口返回的坏清单拖满等待时间后再回退原线路重新加载。实测开启解析接口点播到真正 onplaying 需 24.1s |
| E3 | 写入链路 | 无新源过滤：`library.save` 只看 `settings.history`，`store::add_history` → `remember` 只看 `(source,id)`（1.8.5 真实 state.json 副本复现：开播瞬间落盘 `桃花\|158896\|第01集`，7097→7373 字节） |
| E4 | 真实数据目录 | state.json 与父目录 mtime 同为 22:27:41 → 之后无任何写入尝试；seg 根目录最后变动 22:28:07 且为空 ⇒ 不是「写了又被删」，是没走到写入 |

### 改动

| 文件 | 改动 |
| --- | --- |
| `frontend/app.js:1078-1081` | `openPlayer` 末尾 `loadLine(...)` 之后：`if (playback && playerCtx) library.save(playerCtx, playback.title, playback.line, playback.resume \|\| 0)`——点播即记 `progress=0`。**只在本片首次进入播放器时记**，播放器内换集仍等真正开播（避免换集把已有续播进度覆盖为 0） |
| `frontend/app.js:1245` / `:1290-1299` | `playback` 新增 `src: original` 记录原始线路；`loadMedia` 的 `fail()` 重建 `playback` 时保留 `src` |
| `frontend/app.js:1305` | 解析线路首帧超时 `15000` → `5000`（`parsed ? 5000 : 35000`），超时 `fail()` 自动回退原线路 |
| `frontend/app.js:1012-1019` | `#p-copy` 点击：读 `playback?.src`（原始线路，非解析后地址），`navigator.clipboard.writeText`，按 `\.m3u8` 提示「已复制当集 m3u8 链接」/「已复制当集播放链接」 |
| `frontend/index.html:38` | 收藏按钮后新增 `<button id="p-copy" title="复制当前集播放线路的 m3u8 链接">⧉ 复制链接</button>` |
| `tests/ux_flow.py` | `test_no_write_before_first_frame` → `test_records_play_intent_before_first_frame`；新增 `test_new_movie_recorded_when_player_opens`、`test_copy_current_episode_link`、`test_copy_keeps_original_link_when_parser_active`；解析超时用例 16000→6000；`test_auto_next_stays_on_line_and_records_played_episodes`（换集仍不提前写） |
| `Cargo.toml` / `tauri.conf.json` / `tests/desktop_smoke.py:198` | 版本 1.8.5 → 1.8.6 |
| `.gitignore` / `README.md` | 白名单放行 `dist/UZLite-1.8.6.exe`；两处「当前最新」与版本历史 |
| `QUALITY.md:39` | 「解析流 5 秒内未起播」标注 1.8.6 起（此前 15 秒） |

### 验证

| 项 | 结果 |
| --- | --- |
| `verify.ps1` 全链路 | exit=0（78 passed + main 1 / ux_flow 48 tests OK / desktop_smoke 12 PASS / preload_smoke 10 PASS / seg_e2e 10 通过 0 失败） |
| 真实配置副本探针（dist/UZLite-1.8.6.exe + 真实 `state.json` 副本，桃花源） | 点播即记 UI 0.27s / 磁盘 0.27s，写入 `桃花\|159924\|第01集`（line `thm3u8`，progress 0）；`#p-copy` 复制得到 `https://aim3u8.vip/20261214/3e6a8140ce568d9e/index.m3u8`；点播到真正 onplaying **19.9s**（原 24.1s，改善约 4s；剩余为 5s 超时后回退原线路自身的加载/缓冲时间）；播放后 history[0] 仍为该片 progress 0；无 JS 错误 |
| `dist/UZLite-1.8.6.exe` | 3,618,304 字节，md5 `514b9f6ba20be084d3a192349e735050`，与 `target/release/uzlite.exe` 一致 |

### 踩坑（测试环境）

- 孤儿 `msedgewebview2` 进程持有 `com.uz.lite\EBWebView` 时，新启动报 `HRESULT 0x8007139F`、退出码 `3221226505`（`seg_e2e` 未设 `WEBVIEW2_USER_DATA_FOLDER` 故中招）。修法：杀掉命令行含 `com.uz.lite` 的 msedgewebview2 进程后重跑。

## 1.8.7（2026-12-14）：解析线路看门狗、复制链接可用性

### 用户反馈

1. 有时候画面/预加载明明已经加载了一些，却突然跳出提示说解析失败。
2. 点「复制链接」提示「当前没有可复制的播放链接」。

### 根因（E1-E3）

| ID | 位置 | 问题 |
| --- | --- | --- |
| E1 | `frontend/app.js:1305`（1.8.6） | 解析线路用**固定 5 秒**首帧等待：`setTimeout(fail, parsed ? 5000 : 35000)`，只在 `video.onplaying` 清除。慢源分片已在正常下载（预加载条有进度、可能已有画面），但首帧超过 5 秒就被判死并回退，弹出「解析线路不可用，已切回原线路」。实测桃花原线路自身起播约 15 秒，5 秒窗口对任何被解析过的慢源都不成立 |
| E2 | `frontend/app.js:1012-1014`（1.8.6） | 复制只读 `playback?.src`。`stopMedia()` 会把 `playback` 置 null：`play_lines` 请求期间、线路未匹配到剧集、播放彻底失败之后都会命中，此时点复制就是「当前没有可复制的播放链接」 |
| E3 | `frontend/app.js:1002` / `:1065` / `:1293` | 上述三处 `stopMedia()` 都没有单独保留「用户刚点的那一集原始地址」，所以连回退/失败后想复制原始链接都拿不到 |

### 改动

| 文件 | 改动 |
| --- | --- |
| `frontend/app.js:1318-1343` | 固定 5 秒改为**停顿看门狗**：解析线路 5 秒没有任何真实进展才回退；分片下载/入缓冲（`FRAG_LOADED` / `FRAG_BUFFERED`）、`video.oncanplay` 都算进展并续命；整条解析线路最长等 20 秒，到期仍未起播同样回退。原线路维持 35 秒不变。`NotAllowedError`（自动播放被拒）置 `waitingTap`，不再被看门狗误杀 |
| `frontend/app.js:1424-1428` | HLS 实例注册 `FRAG_LOADED` / `FRAG_BUFFERED` 进展事件（按 `Hls.Events` 是否存在判断，兼容旧/裁剪版 hls.js） |
| `frontend/app.js:17` / `:27-33` | 新增 `playerSrc` 与 `setCopySource()`：单独保存当前集原始地址，并同步复制按钮可用状态 |
| `frontend/app.js:1025` / `:1015` / `:1079` / `:1260` / `:1934` | 复制读 `playback?.src \|\| playerSrc`；进入播放器、切到无匹配剧集、退出播放器时清空；`playURL` 一拿到地址就置位并解禁按钮 |
| `frontend/index.html` / `style.css` | 复制按钮禁用态样式（`.player-bar button:disabled`） |
| `tests/ux_flow.py` | 新增 5 个用例：慢但持续下载的解析线路不被 5 秒误杀、持续有进展仍受 20 秒总上限约束、地址未知前复制按钮禁用、播放彻底失败后仍可复制原始链接、退出播放器后清空 |

### 验证

| 项 | 结果 |
| --- | --- |
| `tests/ux_flow.py` | 53 passed（原 48 + 新增 5） |
| `verify.ps1` 全链路 | exit=0（78 passed + main 1 / ux_flow 53 / desktop_smoke 12 PASS / preload_smoke 10 PASS / seg_e2e 10 通过 0 失败） |
| `dist/UZLite-1.8.7.exe` | 3,618,304 字节，md5 `a99e2d4f30261e3b27d0973e2c1502cf`，与 `target/release/uzlite.exe` 一致 |

### 取舍

- 解析线路最坏等待仍是 20 秒（而不是无限）：坏清单若持续"假装有进展"也不会无限卡住；无进展的坏清单仍在 5 秒回退，比 1.8.5 的 15 秒快。
- 20 秒上限没有覆盖「起播超过 20 秒但确实能播」的极端慢源；超过即回退原线路，与原线路 35 秒的容差保持不变。

## 1.8.8（2026-12-14）：解析线路起播看门狗改为字节级进度

### 用户反馈

给定 `https://98jpm3u8.vip/20261213/79c3bd85c954c5c0/index.m3u8` 无法正常加载，要求查清原因并避免再犯。

### 排查（E1-E5）

| ID | 手段 | 结论 |
| --- | --- | --- |
| E1 | `netdiag` 读系统代理（已启用 `http://127.0.0.1:10808`）+ WebView2 内核直接 fetch | 排除网络：key 走代理 200(183ms)、直连超时；seg 走代理 200(1812ms)、直连超时/502；Edge 内核直取 m3u8 200/3436B/1783ms、key 200/16B/1359ms、seg 200/1,401,168B/6765ms |
| E2 | 本地 8899 端口纯 hls.js 1.7.5 试验页（无 SegFast、无解析） | 排除 hls.js：6 秒起播，事件 `MANIFEST_PARSED → KEY_LOADED → FRAG_LOADED#0 → FRAG_BUFFERED#0 → playing` |
| E3 | 解析接口 `http://192.168.68.100:1231/m3u8api/index.php?url=…` | 排除解析接口：返回缓存的 m3u8 与原始清单逐字节相同（3436 字节，同一 AES-128 key 与 98cdn 分片）；192.168.* 在代理绕过表内，直连 |
| E4 | 1.8.7 + 真实 `state.json` 副本探针复现该源 | **复现**：8.1s 弹「解析线路不可用，已切回原线路」，而此时 SegFast 面板显示「预加载 0% · 测速中」；单片约 1.4MB 经代理要 5~10s 才下完，`p.bytes` 原先只在下片完成时累加 → 5 秒看门狗看不到任何进展 → `fail()` 回退 → 原线路自身 19.2s 才起播 |
| E5 | 事件面核对 | 1.8.7 看门狗只由 `FRAG_LOADED` / `FRAG_BUFFERED` / `oncanplay` 续命，对「正在下载、还没下完一片」完全无感知；hls.js 1.7.5 也**没有** `FRAG_LOAD_PROGRESS`（源码 grep 0 命中），只能下沉到 SegFast 做字节级进度 |

### 改动

| 文件 | 改动 |
| --- | --- |
| `src/segfast/download.rs:79` / `:95` / `:125` | `request()` / `request_once()` 增加 `media` 参数，收包逐 chunk `media.update(\|p\| p.bytes += chunk.len() as u64)`——字节在传输过程中即计入进度 |
| `src/segfast/download.rs:245` | 完成时只 `p.done += 1`（字节已在收包时累加，不重复计） |
| `src/segfast/download.rs:201` / `:234-236` | 调度器吞吐采样改为字节差（`total = media.update(\|p\| p.bytes)` 与 `sampled` 求差），不再依赖「片完成」计数 |
| `frontend/segfast.js:136-138` | `SegTrack.poll()`：`bytes > c.seenBytes` 即更新并 `this.onProgress?.()`；`seg_progress` 元组语义不变（`_seg_done` 本来就忽略 `bytes` 位） |
| `frontend/segfast.js:188-191` | `segLoader` 未命中走原生 loader 时包装 `callbacks.onProgress`，同样把字节进度上报给 `track.onProgress` |
| `frontend/app.js:1323-1324` | 解析线路总上限 20 秒 → 30 秒；停顿阈值仍 5 秒、原线路 35 秒不变 |
| `frontend/app.js:1401` | `track.onProgress = alive`：字节增长即为进展，给起播看门狗续命 |
| `tests/ux_flow.py` | 新增 `test_seg_byte_progress_keeps_parser_alive`（`seg_progress` 桩持续吐字节，虚拟时间 2×4s 后线路仍存活、未重建）；`test_parser_progress_still_bounded_by_total_wait` 循环 5 → 9 次覆盖 30 秒总上限 |
| `Cargo.toml` / `tauri.conf.json` / `tests/desktop_smoke.py:198` / `.gitignore` / `README.md` | 版本 1.8.7 → 1.8.8、白名单放行 `dist/UZLite-1.8.8.exe`、README 两处「当前最新」与版本历史 |

### 验证

| 项 | 结果 |
| --- | --- |
| `tests/ux_flow.py` | 54 passed（原 53 + 新增 1） |
| `verify.ps1` 全链路 | exit=0（78 passed + main 1 / ux_flow 54 / desktop_smoke 12 PASS / preload_smoke 10 PASS / seg_e2e 10 通过 0 失败） |
| 真实配置副本探针对比（同一源） | 1.8.7：8.1s 弹「解析线路不可用，已切回原线路」，19.2s 才起播；1.8.8：`toast` 全程为空，SegFast 速度 304 KB/s → 701 KB/s → 1.5 MB/s 逐秒上升，**12.2s 起播**（`playing` @rs4）、13.2s 确认 `currentTime` 1.6s；网络仅 `RESP 200` key 与 `seg_00000.ts` |
| `dist/UZLite-1.8.8.exe` | 3,619,328 字节，md5 `13d225640b950667e2d792e4efccd482`，与 `target/release/uzlite.exe` 一致 |

### 取舍与防再犯

- 字节级进度的语义是「有数据在流动就不算卡死」；整条解析线路仍有 30 秒总上限兜底，坏清单即使持续吐无效字节也不会无限卡住。超过 30 秒即回退原线路，原线路 35 秒容差不变。
- 没有再引入 hls.js 的加载进度事件：1.7.5 无 `FRAG_LOAD_PROGRESS`，且字节进度对所有加载通道（SegFast 快路径 + 原生 loader 回退路径）都成立。
- 防再犯由三段自动化用例构成回归网：①慢但持续下载的解析线路不被 5 秒误杀；②持续有进展仍受总上限约束；③SegFast 字节进度给看门狗续命（本次缺陷的直接形状）。

## 1.8.9（2026-12-15）｜起播与正常播放分离

- 解析线路仅在首次播放前检查 5 秒无进展和 30 秒总等待，原线路保留 35 秒限时。起播后，下载、缓冲、暂停和拖动均不能重新触发起播超时。媒体致命错误仍会切回原线路一次，保留集数和进度。
- 顶栏显示解析中、解析线路或原线路。回退时提示具体原因，可悬停查看；切集、退出和换线清空上一条原因。
- SegFast 仅按阻塞播放的分片本身的收包情况决定补救，慢速持续下载与彻底卡住分开处理。详见 SEGFAST.md。
- 回归覆盖：前端模拟时间推进（非一小时实播）、过期回调、起播后致命错误；桌面本地 HLS 延后末片、持续播放跨过旧回退点；逐块传输首片 4 秒并统计请求次数，另测无响应时仍能启动备用请求。

## 1.8.10（2026-12-15）｜分板块回归检查

| 板块 | 已修复的行为 | 回归入口 |
|---|---|---|
| 首页与封面 | 合并相同请求，失败可重试，损坏图片显示文字；前端最多保存 160 条封面请求 | ux_flow：cover_dedup_and_retry |
| 分类与筛选 | 切源清空旧分类；跳页拒绝无效数字；尾页为空不再隐藏分类；空白或更长的屏蔽词不会误伤短分类名 | ux_flow：empty_source、pager；vod：empty_tail；adfilter：rules |
| 搜索 | 组词中按回车不触发搜索，清空后忽略迟到结果。零命中不足以停用来源；仅有至少 3 条首页记录与结果前缀按 ID 一致时才暂时跳过 5 分钟 | ux_flow：search_ime；vod：search_mismatch |
| JSON / XML 与线路 | 过滤无 ID 和屏蔽项后再计数；跳过空剧集和空线路，保留线路原始序号 | vod：card_limit、empty_lines；desktop_smoke：西瓜 XML 样本 |
| 详情、收藏、历史 | 失效详情也能取消收藏；退出播放器后根据最新一集和进度更新续播按钮 | ux_flow：remove_unavailable_favorite、detail_updates_resume |
| 播放与预加载 | 音量为零时取消静音能恢复声音；换片取消单集循环；组合键不误控播放器；预加载启动期间拖动会在就绪后按最新位置调度 | ux_flow：zero_volume、loop_does_not_leak、seek_during_cache_start |
| 设置、缓存、源与解析接口 | 按顺序保存，失败恢复表单；离开页面后忽略迟到的界面更新；保存期间阻止重复删除，删除最后一项后计数归零 | ux_flow：settings_failure、slow_save、cache_action、double_delete、parser_deletions、parse_count |
| TVBox | 区分路径和参数大小写，保留源顺序、分组和开关；修复带参数的解析地址拼接；刷新完毕后再允许编辑。新导入的解析接口仍默认关闭 | tvbox：import_preserves、parse_query；ux_flow：import_locks |

### 验证结果与边界

- 5 份前端脚本语法检查通过。离线 Rust 测试 86 项库测试、1 项主程序测试通过；浏览器交互 73 项通过。新增 7 项 Rust 回归和 16 项交互回归。
- Windows 发布版配合临时资料、本地样片和本机模拟源：桌面 15 个检查点、预加载 12 个检查点、分片缓存 10 个检查点通过。首次桌面测试遇到 WebView 启动阶段返回不完整响应，完善目标列表轮询的重试后，从头跑完。
- 20 个分片各请求 1 次；慢速传输首片 4 秒未重复下载。另以 0.5 倍速实播 36 秒，末尾 3 片各延迟 1.6 秒，解析播放清单仅请求一次，未误切回原线路。
- 未接入个人配置，未验证所有第三方公网线路或数小时弱网连续播放。解析与播放测试采用本地服务，不代表外部服务的可用性。

## 1.8.11（2026-12-15）｜分片已经预载，关键请求仍可能失败

- 本地复现：测试源的 15 个媒体分片全部返回成功，浏览器请求 AES-128 密钥时持续返回 503。1.8.10 切回原线路，又下载了全部 15 片，界面显示 100% 时仍未起播。此复现证明故障机制，不代表已经确认精品短剧当时的具体请求。
- 1.8.11 只在当前点播会话中补取缺项。已登记的 AES-128 密钥和完整初始化段按需补取，不落盘；网络失败的分片经原生加载仍未成功时，按分片序号补取并回填。未匹配的请求及明确的永久错误不走这条路径。
- 发布版本地脚本验证：密钥 503、密钥逾时、初始化段 503、首分片网络故障分别在 0.697、2.827、0.710、0.873 秒达到首帧后 0.1 秒。每项只取一次播放清单，15 个分片各成功下载一次，磁盘容器只包含媒体分片。测试时间仅代表本地模拟源。
- 界面新增测试：切集后不使用迟到的密钥；不补取清单以外地址；报错区分播放清单、密钥、初始化段和分片，避免显示签名地址。

## 1.8.12（2026-12-15）｜默认不含视频源

- 默认状态不再构造视频源，解析接口、收藏与历史也为空。新增视频源不再提供一键填入预设；解析接口与测试地址需自行输入。删除演示模式的自动采集逻辑。
- 首页、分类、搜索在没有可用源时只提供设置入口。空配置导出不含站点或解析接口；保存过的个人配置按原值读取，升级不主动删除用户数据。
- 真实桌面验证：全新的临时目录首次启动，空导出，手动添加本地接口并加载内容，删除最后一个源并重启，损坏配置保持原文件不变且不补入资源。另测手动 XML 配置、旧版历史、播放、连播和缓存清理。
- 分发仅使用 1.8.12 主程序。开发目录、测试夹具、历史版本和个人数据不应放入分发包。

## 1.8.13（2026-12-15）｜JSON 与 XML 混用

- 同地址、同分类和影片编号的两个临时源，在桌面程序按 JSON → XML → JSON → XML 交替加载分类、详情并播放本地样片；验证并发搜索及 XML 搜索不可用时的首页和 JSON 搜索。
- 单元测试 94 项通过，Chrome 本地交互测试 78 项通过。桌面回归覆盖空配置、旧历史迁移、XML 样例、解析回退、连播；另测预加载中断恢复、拖动与切集清理。
- 公开接口抽测：3 个 JSON、3 个 XML，连续使用三个固定搜索词后每个首页均有 12 条。4 个接口被识别为不支持搜索，应用暂时跳过其搜索，5 分钟后可重试。此项未验证远端影片播放，不代表第三方接口持续可用。

## 1.8.14（2026-12-15）｜跨功能回归

- 桌面回归 mixed_audit：使用临时目录、同地址同编号 JSON/XML 测试源、合成视频。禁用源后从收藏、详情、播放入口访问时接口请求数须为零。测试重复编辑、旧标识关联保护、重新启用后核对片名、导出再导入保留两种格式。
- 使用带旧参数和保留参数的地址，断言首页请求只包含当前操作参数和保留参数。正常条目混入 null 或布尔海报字段时保留可用影片；JSON msg 明确关闭搜索时仅暂停该源搜索。
- 单元测试 94 项、Chrome 本地交互测试 78 项通过。未对用户个人数据运行测试。旧版已串片的记录缺少原始源地址，不能自动推断并修复。
## 1.8.15（2026-12-15）｜在线更新（GitHub Releases）

### 需求

在 1.8.14 基础上加「在线更新」：应用自己查 GitHub 上的最新版本，发现新版本可下载并更新，不依赖手动下载替换 exe。

### 实现

| 环节 | 位置 | 说明 |
|---|---|---|
| 查版本 | `src/update.rs` `check()` / `parse_release()` | `GET https://api.github.com/repos/Mazzzor/uz-lite/releases/latest`，走 `net::channels_for` 的代理/直连双通道（与视频源同一条链路，不读环境变量）；取 `tag_name` 去 `v` 前缀与 `CARGO_PKG_VERSION` 做 semver 比较；从 `assets` 里优先挑名字含版本号的 `.exe`，从说明里提取 32 位十六进制 MD5 |
| 下载 | `src/update.rs` `download()` | 流式 `Response::chunk()` 写到 `%LOCALAPPDATA%\UZLite\update\`；进度写全局 `DlState`（phase/downloaded/total），前端轮询 `update_download_state`；校验：大小（附件 size）、MD5（说明里有就查）、PE 头 `MZ` 与文件名白名单（防路径穿越）；失败删残片并换下一条通道重试 |
| 自替换 | `src/main.rs` `update_apply()` + `src/update.rs` `apply_script()` | 运行中的 exe 不能被覆盖：生成 `apply.cmd`（`copy /Y` 重试最多 15 次、间隔约 1 秒，成功则 `start` 原路径；当前目录不可写则兜底 `start` 更新目录里的新版本），以 `CREATE_NO_WINDOW` 拉起批处理，应用 600ms 后 `app.exit(0)`；路径里的 `%` 转义成 `%%` |
| 接口 | `src/main.rs` | `update_check` / `update_download` / `update_download_state` / `update_apply`；`Settings` 新增 `update_auto`（serde default = true，旧配置兼容） |
| 界面 | `frontend/app.js` / `index.html` / `style.css` | 顶栏新增 `↑ 版本号` 徽标（仅发现新版时显示，点击进设置）；设置页新增「关于与更新」：当前版本、「检查更新」、启动自动检查开关、更新面板（版本号 / 日期 / Release 说明 / 文件大小 / 下载进度条 / 「立即重启并更新」）；自动检查为静默请求，失败不提示、不阻塞首页 |
| 诊断 | `src/bin/updcheck.rs` | `cargo run --bin updcheck -- --download` 直接走一遍查询 + 下载 + 校验；`-- --applytest` 在临时目录里模拟「旧程序占着 exe → 退出 → 脚本覆盖 → 拉起新进程 → 自删」，便于排查与回归 |

### 验证

| 项 | 结果 |
|---|---|
| Rust 单测 | 101 库测试 + 1 主程序测试通过（新增 update 8 项：MD5 标准向量、semver 比较、说明里提 MD5、说明里多个 MD5 时按附件所在行取值、Release JSON 解析与附件挑选、坏 JSON 不误报更新、附件名白名单、自替换脚本「退出后覆盖并兜底启动新文件」文本） |
| 交互测试 | `tests/ux_flow.py` 82 项通过（新增 4 项：检查 → 显示说明与大小 → 下载 → 重启并更新的完整点击链、已是最新、检查失败的降级显示、自动检查开关随设置保存） |
| 实测（`updcheck --download`） | 真实请求 `api.github.com` 查到最新 Release v1.8.15；本机 1.8.15 → `has_update=false`；附件 `UZLite-1.8.15.exe`（3,764,736 字节）下载并校验通过（phase=ready，MD5 与说明一致）。此前以 v1.8.14 为最新时也跑通过一次（3,661,312 字节，MD5 `7c1a1e90355c0a044da7ee4ad3b856fb` 一致）。实测 v1.8.15 说明（「验证」段引用了旧版 MD5、「文件」段是本版 MD5）时发现 `find_md5` 取到第一个而拿错值，改为按「与附件名同一行」优先取值并在发布前修正 |
| 实测（`updcheck --applytest`） | 临时目录实跑自替换：「新进程被拉起」「覆盖后的 exe 与新版一致」「apply.cmd 是否已自删」三项均为 true，退出码 0 |
| 构建产物 | `dist/UZLite-1.8.15.exe`，3,764,736 字节，MD5 `7ad567a3cd5bd9ba28d438d2983a2416`（`cargo build --release --offline --locked`） |

### 取舍

- 只信任 `https://` 下载地址、纯 ASCII 且以 `.exe` 结尾的附件名；MD5 来自 Release 说明（与发布流程里记录的一致），说明没写则退化为大小 + PE 头校验，不阻断更新。说明里出现多个 32 位十六进制串时（例如验证段落引用了旧版 MD5），取与附件名同一行的值，其次带 `.exe` 的行，最后才是整篇最后一个。
- 自替换交给一个带重试上限的批处理脚本，而不是在进程内重命名自身：运行中的 exe 无法删除，脚本等进程退出后复制；失败时不会把用户卡在「程序已退出但没有新版本」——兜底直接启动已校验的新 exe（位于 update 目录）。
- 自动检查只在启动时向 `api.github.com` 取一次版本信息，可关闭；不上传任何本地数据，也不在空配置时请求任何影视资源。
- 该功能不做增量更新（每次完整下载约 3.5MB exe），也不支持回退到旧版本。

## 1.8.17（2026-12-15）｜更新与播放错误回归

- 105 项 Rust 测试、85 项 Chrome 交互测试通过。模拟更新下载失败、重试、下载期间离开设置及返回、切页后下载完成；核对唯一进度条和重启入口。未实际安装更新。
- 真实桌面程序连接临时本地服务，核对 7 组线路请求：临时 503 后恢复；持续 404 两种操作各一次；空线路叠加备用接口 503 保留错误；文本占位符不作为地址；纯空线路；备用线路可用；JSON 服务维护。测试版本取自 Cargo.toml。

## 1.8.18（2026-12-15）｜播放器「刷新」按钮

### 需求

播放器界面右上角，在「收藏」「复制链接」旁边再加一个「刷新」按钮：重新向源站要一次当前线路，按原线路、原剧集、原进度续播。

### 实现

| 位置 | 说明 |
|---|---|
| `frontend/index.html` | 播放器顶栏 `.player-bar` 在 `#p-copy` 后新增 `<button id="p-reload" title="重新获取当前线路并停留在当前集与进度">⟳ 刷新</button>`；样式沿用顶栏按钮规则，无需新增 CSS |
| `frontend/app.js` `openPlayer()` | 线路下拉渲染抽成 `setLineOptions(preferName, fallbackIndex)`；新增 `#p-reload` 点击处理：记录当前 `playback.title/line` 与进度（已起播且有 duration 用 `currentTime/duration`，否则用 `resume/last`）→ 再次 `invoke('play_lines')` → 按线路名匹配（找不到回退原下标）→ `loadLine(index, 原剧集名, 进度)`。首次 `play_lines` 失败/空线路时也先绑定了刷新按钮，可直接点击重试（用历史记录的剧集与进度）。`reloading` 防连点；`session !== playerSeq` 的过期结果直接丢弃 |
| `frontend/app.js` `closePlayer()` | 清空 `#p-reload.onclick` 并复位 `disabled` |

### 行为约定

- 播放中刷新失败（`play_lines` 抛错 / 返回空线路）：不打断当前播放，只 toast「刷新失败：<原因>」或「刷新失败：未获取到播放线路」。
- 首次未取到线路（`playback` 为空）：刷新失败时把原因写回舞台提示（「未获取到播放线路：<原因>」）；成功后直接起播并恢复历史剧集与进度。
- 刷新成功后线路下拉按线路名重新定位（线路列表变化时不会错位），当前剧集按标题而不是序号匹配。
- 刷新后 `#p-copy` 同步为新地址（走 `playURL → setCopySource`）；若原剧集在新线路中不存在，沿用「该线路未匹配到原剧集」提示并禁用复制。

### 验证

| 项 | 结果 |
|---|---|
| 交互测试 | `tests/ux_flow.py` 89 项通过（新增 4 项：刷新重新取线路并保留线路/剧集/进度、刷新失败保留原播放并提示原因、首次线路失败后刷新恢复、关闭播放器后过期刷新结果被丢弃） |
| JS 语法 | `node --check frontend/app.js` 通过 |
| 截图 | `site/tools/shoot.py` 重拍播放器截图，顶栏依次为 返回 / 标题 / 原线路 / 线路下拉 / ☆ 收藏 / ⧉ 复制链接 / ⟳ 刷新 |
| 构建产物 | `dist/UZLite-1.8.18.exe`，3,769,856 字节，MD5 `ca1a937a95bbae6178399d71dae1e32b`（`cargo build --release --offline`） |
| 桌面/冒烟测试 | 未执行（需要真实窗口，避免打扰正在使用电脑的用户；改动仅在前端，由交互测试覆盖） |

## 1.8.19（2026-12-19）｜HG 1.0.9 视频源
- 采用受限的原生网络请求和 Web Crypto 适配，清单以外的远程脚本不执行。不预置视频源，不支持账号及互动。
- 临时配置通过设置页粘贴插件地址，实测首页 20 条、5 个视频分类、翻页 20 条、固定词检索 6 条，首条详情 21 集，获取播放地址成功，封面解码成功。数据量随站点变化，未播放远程正片。
- tests/hg_flow.py 用独立测试服务和本地样片验证分集按需请求与两集解码，需 Python cryptography。89 项 Chrome 交互测试通过；原 JSON/XML 混合源及连播桌面回归通过。

## 1.8.20（2026-12-19）｜影院主题与设置目录

- 无源时显示内嵌矢量插画，不访问外部图片。首页可直接打开添加表单、管理源；顶栏状态可跳转到视频源管理。保留原有页面与快捷键。
- 90 项 Chrome 交互测试通过，包括 900×600、1280×800 首屏尺寸、快捷添加、设置目录及顶栏跳转检查。通过真机桌面程序的 JSON/XML 交替播放，以及 HG 本地两集解码测试；使用独立临时配置和合成样片。

## 1.8.24 后续（未发版）｜个人片库可靠性

- 单实例保护：Windows 命名互斥体按数据目录派生（`Local\UZLite-<fnv1a64>`，路径大小写/分隔符归一）；第二实例聚焦已有窗口或提示后以退出码 0 退出，`UZLITE_TEST_QUIET=1` 时静默退出；锁在 `store::init()` 之前获取。
- state 版本化：`AppState.version`（缺省 0）+ `STATE_VERSION = 1`；`load_state_bytes` / `migrate` 纯函数完成旧版历史压缩与升级；更高版本拒绝覆盖并给出明确错误。
- 自动备份与恢复：每次保存前把上一份可解析 `state.json` 原子写入 `state.json.bak`；新增 `storage_status` / `restore_backup`，恢复前保留 `state.json.corrupt-<毫秒>`，恢复后清除只读错误并刷新过滤与缓存。
- 个人片库导出/还原：`export_library` / `import_library`（format/version/结构/源标识/设置范围/进度范围校验，history 压缩到 200，写盘后才替换内存）；设置页新增「数据与备份」分组；损坏横幅在有可用备份时提供「从备份恢复」按钮。
- 验证：`cargo test --offline --locked` 116 库测试 + 1 主程序测试通过；`tests/ux_flow.py` 99 项通过；`tests/desktop_smoke.py` 全部通过（含无备份损坏、备份恢复、导出导入落盘）；`tests/instance_guard.py` 通过；`powershell -File verify.ps1` 全链路通过（本机无 pwsh，使用 Windows PowerShell 5.1）。

## 1.8.25（2026-12-30）｜片库可靠性、m3u8 片源、源接口自适配与响应式布局

- 个人片库：单实例保护；`state.version` 版本化迁移（更高版本拒绝覆盖）；每次保存保留 `state.json.bak`，损坏时不覆盖原文件并可一键恢复（保留 `state.json.corrupt-*`）；个人片库导出/导入与设置页「数据与备份」。
- 播放线路只保留 HTTP(S) 且路径以 `.m3u8` 结尾的剧集；非 m3u8 线路自动排除，整源无 m3u8 时明确提示。
- 视频源接口自适配：按基础地址生成 `?ac=list`、`/at/xml(/)`、`/at/json(/)`、`/from/<线路>/at/xml(/)` 等候选，逐个验证列片与真实搜索（排除忽略 wd 返回全量），选支持搜索的最佳接口写回 URL 与格式；编辑源有「智能适配」，源列表有「配」与「一键适配」；同基础路径的后缀/格式更新不触发收藏/历史关联保护。
- 响应式布局：窗口最小尺寸降到 480×320，顶栏、设置、弹窗、播放器控制条、按钮组与卡片网格在窄窗口自动换行收缩。
- 工程拆分：前端整理为 `css/`、`js/`、`assets/`，`app.js` 按职责拆为 core/home/catalog/detail/player/history/settings/update/main，播放器生命周期集中在 `player.js`；新增本地发版检查与长时播放采样脚本。
- 验证：Rust 126 库测试 + 1 主程序测试；`tests/ux_flow.py` 102 项；`tests/desktop_smoke.py`、`preload_smoke.py`、`seg_e2e.py`、`hg_flow.py`、`instance_guard.py` 通过；`verify.ps1` 全链路通过。


## 1.8.26（2026-12-31）｜Win11 贴顶贴边无空隙

- 无边框窗口关闭透明阴影边距（`shadow: false`），窗口内容区域与窗口外框一致；拖到屏幕顶部/边缘时自然贴合，不再出现顶部 1px 空隙与四周 8px 透明留白。
- 现有功能与交互不变。


## 1.8.27（2026-12-31）｜分类页当前源搜索、全局搜索并发与适配修复

- 分类页：统一面板（源选择/当前源搜索条/分类 chips），搜索只请求当前选中源（`search(wd, sourceName)`），结果在页内展示并可进详情；支持 Enter/Esc/清除/返回分类、空态、不支持搜索提示、失败重试、过期结果丢弃；480×320 起响应式无横向滚动。
- 全局搜索：先过滤已知不支持搜索的源，再用全部可用源并发流式搜索（不再受 6 并发限制）。
- 一键适配：30s 整体探测预算；网络/超时类失败提前中止剩余候选（HTTP/格式错误继续试后缀）；运行中可点击停止并汇总已处理数量；全部候选失败按失败回报；汇总计数不重叠（其中不支持搜索单列）。
- 详情页：`vod_play_from` 只保留经 m3u8 过滤后的实际可用线路，线路数与 `play_lines` 一致。
- 静默测试窗口：`UZLITE_TEST_QUIET=1` 下强制 `WS_EX_NOACTIVATE|WS_EX_TOOLWINDOW`，避免偶发抢占前台焦点；真实用户路径不变。
- 验证：Rust 128 库测试 + 2 主程序测试；`tests/ux_flow.py` 109 项；`desktop_smoke`、`preload_smoke`、`seg_e2e`、`instance_guard`、`hg_flow`、`verify.ps1` 全通过。
