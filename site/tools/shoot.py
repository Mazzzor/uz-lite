# -*- coding: utf-8 -*-
"""用真实前端（frontend/）离线渲染出官网用的界面截图。

不启动桌面程序、不联网：用 Playwright + 桥接桩给 app.js 喂演示数据，
页面文件直接取自 ../../frontend/。生成结果写入 ../assets/img/。

用法： python tools/shoot.py
"""
from pathlib import Path
from urllib.parse import unquote, urlsplit

from playwright.sync_api import sync_playwright

SITE = Path(__file__).resolve().parents[1]
FRONT = SITE.parent / "frontend"
OUT = SITE / "assets" / "img"

STUB = r"""
(() => {
  const makePoster = (seed, ch) => {
    const h = (seed * 47 + 205) % 360;
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="300" height="450" viewBox="0 0 300 450">
      <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0" stop-color="hsl(${h},52%,30%)"/>
        <stop offset="1" stop-color="hsl(${(h + 45) % 360},58%,11%)"/>
      </linearGradient></defs>
      <rect width="300" height="450" fill="url(#g)"/>
      <circle cx="236" cy="86" r="112" fill="hsla(${(h + 50) % 360},72%,62%,.16)"/>
      <circle cx="52" cy="372" r="96" fill="hsla(${(h + 210) % 360},72%,62%,.11)"/>
      <rect x="24" y="392" width="52" height="4" rx="2" fill="rgba(255,255,255,.35)"/>
      <text x="150" y="255" font-family="'Microsoft YaHei','Segoe UI',sans-serif" font-size="132" font-weight="800" fill="rgba(255,255,255,.92)" text-anchor="middle">${ch}</text>
    </svg>`;
    return 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg);
  };

  const SOURCES = [
    {name: '演示源·极光', api: 'https://demo.invalid/api.php/provide/vod', format: 'json', enabled: true, label: '', group: '', weight: 5},
    {name: '演示源·沧海', api: 'https://demo.invalid/xml', format: 'xml', enabled: true, label: '', group: '', weight: 4},
    {name: '演示源·星云', api: 'https://demo.invalid/api2', format: 'auto', enabled: true, label: '', group: '', weight: 3},
    {name: '演示源·流萤', api: 'https://demo.invalid/api3', format: 'json', enabled: true, label: '', group: '', weight: 2},
  ];

  const TITLES = [
    ['星际回响', '更新至12集', '科幻剧', '2026'],
    ['长风渡雪', '全40集', '古装剧', '2026'],
    ['雾城谜案', '更新至08集', '悬疑剧', '2026'],
    ['山海拾光', '已完结', '奇幻剧', '2025'],
    ['午夜信号', '更新至06集', '犯罪剧', '2026'],
    ['溪岸人家', '全36集', '家庭剧', '2026'],
    ['远航纪元', 'HD国语', '科幻片', '2026'],
    ['云上花火', 'HD中字', '爱情片', '2026'],
    ['荒原行者', '更新至10集', '冒险剧', '2026'],
    ['寂静观测站', 'HD国语', '惊悚片', '2025'],
    ['青禾纪事', '全28集', '年代剧', '2026'],
    ['北纬三十度', '更新至04集', '纪录片', '2026'],
    ['归途列车', 'HD中字', '剧情片', '2026'],
    ['晨曦计划', '更新至16集', '动作剧', '2026'],
    ['深蓝回声', '全12集', '科幻剧', '2025'],
    ['白昼流星', 'HD国语', '动作片', '2026'],
    ['旧城书店', '更新至09集', '治愈剧', '2026'],
    ['逐风者', '更新至20集', '运动剧', '2026'],
  ];

  const ITEMS = TITLES.map(([name, remarks, type_name, year], i) => ({
    id: String(100001 + i), name, remarks, type_name, year,
    pic: makePoster(i + 3, name[0]),
    source: SOURCES[i % SOURCES.length].name,
  }));

  const HIST = [
    {...ITEMS[0], key: ITEMS[0].source + '|' + ITEMS[0].id + '|第8集', progress: 0.42, line: '极速线路', ts: Date.now()},
    {...ITEMS[3], key: ITEMS[3].source + '|' + ITEMS[3].id + '|第12集', progress: 0.81, line: '备用线路', ts: Date.now() - 3600e3},
    {...ITEMS[6], key: ITEMS[6].source + '|' + ITEMS[6].id + '|HD', progress: 0.17, line: '极速线路', ts: Date.now() - 7200e3},
    {...ITEMS[9], key: ITEMS[9].source + '|' + ITEMS[9].id + '|HD', progress: 0.64, line: '备用线路', ts: Date.now() - 10800e3},
  ];

  const state = {
    sources: SOURCES,
    favorites: [{...ITEMS[2], key: ITEMS[2].source + '|' + ITEMS[2].id, progress: 0, line: '', remarks: ITEMS[2].remarks, pic: ITEMS[2].pic}],
    history: HIST,
    settings: {speed: 1.0, danmu: false, ad_filter: true, history: true, auto_next: true, auto_next_delay: 5,
      tv_mode: false, font_scale: 1.0, block_classes: ['广告'], volume: 0.8, update_auto: true},
    parses: [{name: '去广告解析', template: 'http://demo.invalid/jx?url={url}', enabled: false, weight: 0}],
  };

  window.__TAURI_INTERNALS__ = {
    invoke: async (cmd, args) => {
      const a = args || {};
      switch (cmd) {
        case 'get_state': return structuredClone(state);
        case 'storage_error': return '';
        case 'version': return '1.8.17';
        case 'home': {
          const src = a.sourceName;
          return ITEMS.filter((_, i) => src ? ITEMS[i % SOURCES.length].source === src : true);
        }
        case 'browse': return {items: ITEMS.filter(it => it.source === a.sourceName), total: 42, pagecount: 3, page: 1, error: ''};
        case 'classes': return [{type_id: '1', type_name: '电影'}, {type_id: '2', type_name: '连续剧'}, {type_id: '3', type_name: '综艺'}, {type_id: '4', type_name: '动漫'}];
        case 'search': return ITEMS.slice(0, 6);
        case 'search_unsupported': return [];
        case 'source_health': return SOURCES.map((s, i) => ({name: s.name, last_ms: 180 + i * 130, last_error: '', ok: 24 + i, fail: 0, tripped: false}));
        case 'cover': return a.url && a.url.startsWith('data:') ? a.url : null;
        case 'detail': {
          const it = ITEMS.find(x => x.id === a.id) || ITEMS[0];
          return {
            vod_id: it.id, vod_name: it.name, vod_pic: it.pic, vod_remarks: it.remarks, type_name: it.type_name,
            vod_year: it.year, vod_area: '中国大陆', vod_director: '演示导演', vod_actor: '演示主演 · 林川 / 苏棠 / 周叙',
            vod_douban_score: '8.4', vod_play_from: '极速线路$$$备用线路',
            vod_content: '一段简短的剧情简介，用来展示详情页的排版与留白。登录后即可收藏、续看与切换线路。',
          };
        }
        case 'play_lines': return [
          {name: '极速线路', episodes: Array.from({length: 12}, (_, i) => ({title: '第' + String(i + 1).padStart(2, '0') + '集', url: 'https://stream.invalid/v1/' + (i + 1) + '.m3u8'}))},
          {name: '备用线路', episodes: Array.from({length: 12}, (_, i) => ({title: '第' + String(i + 1).padStart(2, '0') + '集', url: 'https://stream.invalid/v2/' + (i + 1) + '.m3u8'}))},
        ];
        case 'resolve_play_url': return null;
        case 'update_check': return {current: '1.8.17', latest: '1.8.17', has_update: false, notes: '', html_url: '', published_at: '2026-12-15T08:25:04Z', asset_name: 'UZLite-1.8.17.exe', asset_url: '', asset_size: 3769344, asset_md5: null};
        case 'update_download_state': return {phase: 'idle', downloaded: 0, total: 0, message: ''};
        case 'imgcache_stats': return [24, 2.1 * 1024 * 1024];
        case 'seg_usage': return {bytes: 0, sessions: 0};
        case 'net_routing': return [['系统代理', '未启用，全部直连'], ['绕过清单', '无'], ['策略', '跟随系统代理，失败回退直连；本机回环地址始终直连']];
        case 'set_volume': state.settings.volume = a.volume; return;
        default: return null;
      }
    },
  };
})();
"""


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="msedge")
        ctx = browser.new_context(viewport={"width": 1280, "height": 800}, device_scale_factor=2, locale="zh-CN")

        front_root = FRONT.resolve()
        def route(r):
            parts = urlsplit(r.request.url)
            if parts.scheme == "https" and parts.netloc == "app.invalid":
                rel = unquote(parts.path).lstrip("/")
                target = (FRONT / rel).resolve()
                try:
                    target.relative_to(front_root)
                except ValueError:
                    r.abort()
                    return
                if rel and target.is_file():
                    r.fulfill(path=target)
                    return
            r.abort()

        page = ctx.new_page()
        page.route("**/*", route)
        page.add_init_script(STUB)
        page.goto("https://app.invalid/index.html")
        page.wait_for_selector(".card:not(.skeleton)")
        page.wait_for_timeout(900)

        def shot(name, full=False):
            page.screenshot(path=str(OUT / name), full_page=full)
            print("saved", OUT / name)

        # 1) 首页（最近更新 + 继续观看）
        shot("shot-home.png")

        # 2) 分类页
        page.click('nav [data-nav="cat"]')
        page.wait_for_selector(".chip")
        page.wait_for_timeout(500)
        shot("shot-category.png")

        # 3) 详情页
        page.click('nav [data-nav="home"]')
        page.wait_for_selector(".card:not(.skeleton)")
        page.wait_for_timeout(300)
        page.click(".card")
        page.wait_for_selector("#play-btn")
        page.wait_for_timeout(400)
        shot("shot-detail.png")

        # 4) 播放器页：承接真实播放器结构，用演示画面与进度覆盖“正在加载”占位
        page.click("#play-btn")
        page.wait_for_selector("#player:not(.hidden)")
        page.wait_for_timeout(500)
        page.evaluate("""() => {
          const v = document.querySelector('#video');
          const stage = document.querySelector('.stage');
          v.style.background = 'radial-gradient(120% 90% at 70% 20%, #274069 0%, #16233a 42%, #070b12 100%)';
          stage.style.setProperty('--poster', 'radial-gradient(90% 70% at 60% 40%, rgba(74,168,255,.35), transparent 70%)');
          stage.classList.add('pillarbox');
          const msg = document.querySelector('#stage-msg');
          if (msg) msg.classList.add('hidden');
          const d = document.createElement('div');
          d.id = 'shot-title';
          d.style.cssText = 'position:absolute;left:56px;bottom:150px;z-index:5;color:#fff;text-shadow:0 4px 24px rgba(0,0,0,.7)';
          d.innerHTML = '<div style="font-size:14px;letter-spacing:6px;opacity:.7">UZ LITE · 演示画面</div><div style="font-size:44px;font-weight:800;margin-top:10px">星际回响</div><div style="font-size:15px;opacity:.75;margin-top:8px">第 8 集 · 极速线路 · 1080P</div>';
          stage.appendChild(d);
          const played = document.querySelector('#pl-played');
          if (played) played.style.width = '42%';
          const cur = document.querySelector('#pl-cur');
          if (cur) cur.textContent = '18:32';
          const dur = document.querySelector('#pl-dur');
          if (dur) dur.textContent = '44:10';
          const dot = document.querySelector('#pl-dot');
          if (dot) dot.style.left = '42%';
          const buf = document.querySelector('#pl-buf');
          if (buf) buf.style.width = '51%';
          const route = document.querySelector('#p-route');
          if (route) { route.hidden = false; route.textContent = '原线路'; }
          stage.dispatchEvent(new MouseEvent('mousemove', {bubbles: true, clientX: 640, clientY: 500}));
        }""")
        page.mouse.move(640, 420)
        page.wait_for_timeout(200)
        page.wait_for_timeout(300)
        shot("shot-player.png")
        ctx.close()
        browser.close()


if __name__ == "__main__":
    main()
