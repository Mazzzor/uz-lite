# UZ Lite 官网

纯静态站点，零框架、零构建、零外部请求（唯一的运行时请求是可选的最新 Release 探测：`api.github.com`，失败静默，不影响页面）。目录即发布根目录。

## 目录

```
site/
├── index.html            单页官网（首屏 / 特性 / 截图 / 性能 / 下载 / 版本 / FAQ）
├── robots.txt
├── sitemap.xml
├── .nojekyll             让 GitHub Pages 跳过 Jekyll 处理
├── assets/
│   ├── css/site.css      配色与桌面端一致（#0d1117 / #4aa8ff / #7c5cff）
│   ├── js/site.js        移动端导航、截图切换、复制校验值、渐显、Release 探测
│   └── img/              截图 shot-*.png、分享图 og.png、favicon
└── tools/
    ├── shoot.py          用真实 frontend/ 离线渲染 4 张界面截图（Playwright + 桥接桩）
    ├── og.py             渲染 1200×630 分享图 og.png
    └── check.py          桌面 / 平板 / 移动三视口渲染自检（溢出、破图、console 报错）
```

## 本地预览

直接双击 `site/index.html` 即可；或起本地服务：

```bash
python -m http.server 8080 --directory site
# 打开 http://localhost:8080/
```

工具脚本需要系统 Python（Playwright + Edge）：

```bash
python site/tools/shoot.py   # 重拍 4 张截图（需在 uzlite/ 目录下执行）
python site/tools/og.py      # 重做分享图
python site/tools/check.py   # 渲染自检，截图落在 tools/_check/（已 gitignore）
```

## 发布到 GitHub Pages

站点在 `site/` 子目录，仓库根目录是 Rust 工程，因此用仓库 Actions 发布最省事。新建 `.github/workflows/pages.yml`：

```yaml
name: Pages
on:
  push:
    branches: [master]
    paths: ['site/**']
  workflow_dispatch:
permissions:
  contents: read
  pages: write
  id-token: write
concurrency:
  group: pages
  cancel-in-progress: true
jobs:
  deploy:
    runs-on: ubuntu-latest
    environment:
      name: github-pages
      url: ${{ steps.deployment.outputs.page_url }}
    steps:
      - uses: actions/checkout@v4
      - uses: actions/configure-pages@v5
      - uses: actions/upload-pages-artifact@v3
        with:
          path: site
      - id: deployment
        uses: actions/deploy-pages@v4
```

然后在仓库 **Settings → Pages → Build and deployment → Source** 选 **GitHub Actions**，推一次 `site/` 即可。发布地址：`https://mazzzor.github.io/uz-lite/`。

不用 Actions 的替代做法：`git subtree push --prefix site origin gh-pages`，再把 Pages 源设为 `gh-pages` 分支根目录。

## 换成自定义域名

站内写死的地址只有 `https://mazzzor.github.io/uz-lite/`，出现在 4 处：

1. `index.html` 的 `<link rel="canonical">`、`og:url`、`og:image`、`twitter:image`、JSON-LD 的 `url`
2. `robots.txt` 的 `Sitemap:`
3. `sitemap.xml` 的 `<loc>` 与 `<image:loc>`

全局替换成新域名后，在 `site/` 放一个 `CNAME` 文件写域名即可。

## 发新版时改哪里

| 位置 | 字段 |
|---|---|
| `index.html` | 顶栏按钮、首屏 CTA、下载区按钮的 `releases/download/v1.8.18/UZLite-1.8.18.exe`；首屏与下载区的 `data-dl-version`；下载卡标题；MD5 / SHA256 / 大小三行；JSON-LD 的 `softwareVersion` / `downloadUrl` / `datePublished` / `fileSize`；版本历史第一条 |
| `assets/js/site.js` | `var CURRENT = '1.8.18';`（用于判断 GitHub 上是否有更新版本） |
| `sitemap.xml` | `<lastmod>` |

页面加载时会探测 `api.github.com/repos/Mazzzor/uz-lite/releases/latest`：如果发现比 `CURRENT` 新的版本，会自动把 `[data-dl-link]` 全部指向最新 release 的 exe、把 `[data-dl-version]` 改成新版本号，并显示提示。所以漏改按钮链接不会让用户下到旧版；但 MD5 / SHA256 是静态文案，发版时仍需手工同步（或干脆删掉数字，只保留「以上下方 Release 页为准」）。

## 增长到 100 万浏览量：能做什么、不能承诺什么

**先说清楚：100 万浏览量不是代码能保证的**。官网只负责「来了能看懂、能下载、能被搜到」；浏览量取决于分发渠道和持续时间。下面是可执行的路径和量级测算，按优先级排列。

### 0. 先打通转化链路（本站已完成）

- 首屏直接给下载按钮 + 版本 + 体积，不用滚屏找。
- 下载区写死 MD5 / SHA256 / 字节数，降低「不敢运行」的流失。
- 截图、性能数字全部来自仓库实测文档，不写无法复现的数字。
- 移动端 320–430px 无横向滚动，微信 / 社交内置浏览器可直接打开。

### 1. 上线当天必做（决定自然流量能不能起来）

1. 启用 Pages（上节），确认 `https://mazzzor.github.io/uz-lite/` 返回 200。
2. 仓库 **About** 里把 Website 填成官网地址，同时补 Topics：`rust`、`tauri`、`tauri-v2`、`video-player`、`hls`、`m3u8`、`tvbox`、`desktop-app`、`webview2`、`windows`。
3. README 顶部第一行加官网链接：`**官网 / 下载：[mazzzor.github.io/uz-lite](https://mazzzor.github.io/uz-lite/)**`。
4. 每个 Release 说明第一行放官网链接。
5. 提交搜索引擎收录：
   - Google Search Console：添加 `https://mazzzor.github.io/uz-lite/`（或用 `mazzzor` 的域名验证），提交 `sitemap.xml`。
   - Bing Webmaster Tools：同上，可一键从 GSC 导入。
   - 百度搜索资源平台：添加站点并提交 sitemap（需验证 `mazzzor.github.io` 归属，可用 HTML 标签验证：把验证 meta 加进 `index.html` 的 `<head>`）。

### 2. 内容与分发（流量的主体）

按「单次曝光能带来的访问量级」排：

| 渠道 | 形式 | 预期量级（单次） | 备注 |
|---|---|---|---|
| Hacker News `Show HN` | 英文标题，指向官网 | 5k–80k PV | 必须在英文语境讲清「为什么小」「怎么做到 58ms」，配英文段落 |
| Reddit r/rust、r/tauri、r/selfhosted | 经验贴 + 链接 | 1k–20k | 先发「技术复盘」再带链接，纯广告会被删 |
| V2EX「分享创造」 | 中文首帖 | 500–5k | 图文完整、附真实体积对比，回复里同步更新 |
| 知乎 / 掘金 / 少数派 | 长文：Rust 重写 29MB 到 3.6MB | 2k–30k，长尾持续 | 每篇底部固定放官网与 Release 链接 |
| B 站 | 3–5 分钟实操录屏 | 长尾 | 标题带数字：3.6MB、58ms |
| GitHub Trending | 依赖 stars 增长 | 20k–200k PV | 只能靠前几波渠道把 star 推上去，不能直接买 |

一篇有数字的技术长文（例如《把 29 MB 的影视聚合端压到 3.6 MB：Tauri 2 实测记录》）通常比官网本身带来的流量多一个数量级——官网是落地页，文章是入口。

### 3. 量级测算（100 万 PV 大概等于什么）

- 1 万独立访客 / 月 × 10 个月 × 每人 1.2 页 = 12 万 PV —— 还差 8 倍。
- 5 万 UV / 月，持续 12 个月 ≈ 72 万 PV。
- 所以 100 万 PV 的现实组合是：**一次 10–30 万 PV 的爆款（HN / Trending / 大号转发） + 6–12 个月每月 3–8 万 PV 的长尾（搜索 + 文章 + 版本更新回访）**。
- 单靠 GitHub 仓库自然流量（当前 0 star）达不到；必须外部引流。

### 4. 度量（不做这一步等于闭眼开车）

GitHub Pages 不提供页面访问量统计。要看到 PV / UV / 来源，接入一行隐私友好的分析脚本（三选一）：

- **Cloudflare Web Analytics**：免费，无 Cookie，加一段 `<script defer src="https://static.cloudflareinsights.com/beacon.min.js" data-cf-beacon='{"token":"..."}'></script>`。
- **Umami / Plausible** 自建或云版。
- **GA4**：功能全，但需加 Cookie 同意提示。

接哪家都只加一个 `<script>`，不影响现有零依赖结构。本站页脚目前写「无统计脚本 · 无 Cookie」，接分析后记得同步改这行文案。

### 5. 不要做的

- 不买刷量、不挂自动刷新脚本：GitHub Pages / 分析平台都能识别，且可能导致 Pages 被限流。
- 不在官网或 README 放任何真实视频源、解析接口、演示采集地址：1.8.12 已刻意移除，放回去有仓库被举报/封禁的风险，也会让项目定位从「工具」变成「盗版入口」。
- 不写「100 万用户」「最轻」之类无法复现的表述：本页所有数字都能在 `README.md` / `BENCHMARK.md` / `OPTIMIZE.md` 里找到出处，这是官网可信度的底线。
