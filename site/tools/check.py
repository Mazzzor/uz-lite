"""Render-check the static site at desktop and mobile widths.

Usage: python site/tools/check.py
Outputs screenshots to site/tools/_check/ and prints console errors / layout overflow.
"""
from pathlib import Path
from playwright.sync_api import sync_playwright

SITE = Path(__file__).resolve().parent.parent
OUT = Path(__file__).resolve().parent / "_check"
OUT.mkdir(exist_ok=True)
URL = (SITE / "index.html").as_uri()


def run(pw, name, viewport, full=True, actions=None):
    browser = pw.chromium.launch(channel="msedge")
    ctx = browser.new_context(viewport=viewport, device_scale_factor=1, locale="zh-CN")
    page = ctx.new_page()
    errors = []
    page.on("console", lambda m: errors.append(f"[{m.type}] {m.text}") if m.type in ("error", "warning") else None)
    page.on("pageerror", lambda e: errors.append(f"[pageerror] {e}"))
    page.goto(URL, wait_until="load")
    page.wait_for_timeout(400)
    # Force all reveal elements visible for the full-page shot
    page.evaluate("document.querySelectorAll('.reveal').forEach(el=>el.classList.add('in'))")
    page.wait_for_timeout(200)
    if actions:
        actions(page)
    overflow = page.evaluate("document.documentElement.scrollWidth - window.innerWidth")
    broken = page.evaluate(
        "Array.from(document.images).filter(i=>!i.complete||i.naturalWidth===0).map(i=>i.getAttribute('src'))"
    )
    page.screenshot(path=str(OUT / f"{name}.png"), full_page=full)
    print(f"== {name}: overflow={overflow}px broken_imgs={broken} errors={errors}")
    # extra: report section heights
    heights = page.evaluate(
        "Array.from(document.querySelectorAll('main > section')).map(s=>s.id||s.className.split(' ').pop()+':'+Math.round(s.getBoundingClientRect().height))"
    )
    print(f"   sections: {heights}")
    browser.close()


def mobile_actions(page):
    page.click("#menu-btn")
    page.wait_for_timeout(300)
    opened = page.evaluate("document.getElementById('site-nav').classList.contains('open')")
    page.screenshot(path=str(OUT / "m-nav.png"))
    page.click("#site-nav a[href='#features']")
    page.wait_for_timeout(400)
    closed = page.evaluate("!document.getElementById('site-nav').classList.contains('open')")
    print(f"   mobile nav: opened={opened} closed_after_click={closed}")


def tab_actions(page):
    page.click(".shot-tab[data-shot='player']")
    page.wait_for_timeout(500)
    print("   tab player ->", page.evaluate("document.getElementById('shot-img').getAttribute('src')"))
    print("   title ->", page.evaluate("document.getElementById('shot-title').textContent"))
    page.click(".copy-btn")
    page.wait_for_timeout(200)
    print("   copy btn ->", page.evaluate("document.querySelector('.copy-btn').textContent"))


with sync_playwright() as pw:
    run(pw, "desktop", {"width": 1440, "height": 900}, actions=tab_actions)
    run(pw, "mobile", {"width": 390, "height": 844}, actions=mobile_actions)
    run(pw, "tablet", {"width": 820, "height": 1100}, full=False)
