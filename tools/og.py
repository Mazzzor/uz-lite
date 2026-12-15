"""Render the 1200x630 social share card -> site/assets/img/og.png"""
from pathlib import Path
from playwright.sync_api import sync_playwright

SITE = Path(__file__).resolve().parent.parent
shot = (SITE / "assets/img/shot-home.png").as_uri()
icon = (SITE / "assets/img/favicon.png").as_uri()
html = f"""<!DOCTYPE html><html><head><meta charset="utf-8"><style>
*{{box-sizing:border-box;margin:0}}
body{{width:1200px;height:630px;overflow:hidden;background:#0d1117;font-family:"Microsoft YaHei","Segoe UI",sans-serif;color:#e6edf3;position:relative}}
.bg{{position:absolute;inset:0;background:
 radial-gradient(620px 380px at 12% 8%, rgba(74,168,255,.22), transparent 70%),
 radial-gradient(560px 360px at 88% 92%, rgba(124,92,255,.20), transparent 70%)}}
.wrap{{position:relative;display:flex;align-items:center;height:100%;padding:0 64px;gap:40px}}
.left{{width:520px;flex:none}}
.brand{{display:flex;align-items:center;gap:12px;font-size:24px;font-weight:700;margin-bottom:26px}}
.brand img{{width:42px;height:42px;border-radius:10px}}
h1{{font-size:50px;line-height:1.15;font-weight:800;letter-spacing:-1.2px}}
h1 span{{background:linear-gradient(100deg,#79c2ff,#4aa8ff 40%,#9d86ff 85%);-webkit-background-clip:text;background-clip:text;color:transparent}}
.sub{{margin-top:14px;font-size:22px;color:#c9d4e2;line-height:1.4}}
ul{{list-style:none;margin:26px 0 0;padding:0;display:grid;gap:9px}}
li{{font-size:19px;color:#8b98a9;display:flex;align-items:center;gap:10px}}
li b{{color:#e6edf3;font-weight:600}}
li::before{{content:"";width:8px;height:8px;border-radius:50%;background:#4aa8ff;flex:none}}
.url{{margin-top:30px;font-size:17px;color:#4aa8ff;font-family:Consolas,monospace}}
.right{{flex:1;position:relative}}
.frame{{border-radius:14px;overflow:hidden;border:1px solid rgba(74,168,255,.35);padding:7px;background:#161b22;
 box-shadow:0 30px 80px -20px rgba(0,0,0,.9), 0 0 60px -12px rgba(74,168,255,.35)}}
.frame img{{width:100%;display:block;border-radius:9px}}
.pill{{position:absolute;left:-18px;top:-20px;background:#161b22;border:1px solid rgba(63,185,80,.45);color:#7ee787;
 font-size:16px;font-weight:600;padding:8px 14px;border-radius:999px;display:flex;align-items:center;gap:8px;z-index:2}}
.pill i{{width:8px;height:8px;border-radius:50%;background:#3fb950;display:block}}
</style></head><body><div class="bg"></div><div class="wrap">
<div class="left">
  <div class="brand"><img src="{icon}">UZ Lite</div>
  <h1><span>UZ Lite</span><br>3.6 MB 的影视聚合<br>桌面端</h1>
  <div class="sub">Rust + Tauri 2 + WebView2 原生重写</div>
  <ul>
    <li><b>58 ms</b> 冷启动首个可见窗口</li>
    <li><b>9x</b> 十源并发采集加速</li>
    <li><b>SegFast</b> 当前集边看边缓存 · 按影片续看</li>
    <li>不内置任何视频源，添加自己的接口即用</li>
  </ul>
  <div class="url">github.com/Mazzzor/uz-lite</div>
</div>
<div class="right">
  <div class="pill"><i></i> v1.8.17 · Windows</div>
  <div class="frame"><img src="{shot}"></div>
</div>
</div></body></html>"""

tmp = SITE / "tools" / "_og.html"
tmp.write_text(html, encoding="utf-8")
out = SITE / "assets/img/og.png"
with sync_playwright() as pw:
    b = pw.chromium.launch(channel="msedge")
    pg = b.new_page(viewport={"width": 1200, "height": 630}, device_scale_factor=1)
    pg.goto(tmp.as_uri())
    pg.wait_for_timeout(600)
    pg.screenshot(path=str(out), type="png")
    b.close()
tmp.unlink()
print(out, out.stat().st_size)
