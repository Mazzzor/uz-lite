"""Exercise the release on a private loopback CMS, VP8 test pattern and disposable state."""
import json
import tomllib
import os
import re
from urllib.parse import parse_qs, urlsplit
import socket
import subprocess
import tempfile
import threading
import time
import urllib.request
from pathlib import Path
from http.client import BadStatusLine
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import cv2
import numpy as np
from playwright.sync_api import sync_playwright

from _quiet import launch_quiet

EXE = Path(__file__).resolve().parents[1] / 'target/release/uzlite.exe'


def make_clip(path):
    w = cv2.VideoWriter(str(path), cv2.VideoWriter_fourcc(*'VP80'), 10, (320, 180))
    assert w.isOpened()
    try:
        for i in range(300):
            frame = np.full((180, 320, 3), [80, 44, 16], np.uint8)
            cv2.putText(frame, f'UZ / {i:03}', (40, 100), 0, 1, (255, 220, 180), 2)
            w.write(frame)
    finally:
        w.release()
    return path.read_bytes()


def make_hls(base):
    """Build a deterministic fMP4 VOD from the same 30-second test pattern."""
    out = base/'vod.mp4'
    subprocess.run([os.getenv('UZ_FFMPEG', 'ffmpeg'), '-loglevel', 'error',
                    '-i', str(base/'clip.webm'), '-an', '-c:v', 'libx264',
                    '-g', '20', '-sc_threshold', '0', '-bf', '0', '-pix_fmt', 'yuv420p',
                    '-movflags', '+frag_keyframe+empty_moov+default_base_moof', str(out)],
                   check=True, timeout=30)
    mp4 = out.read_bytes()
    offsets = []
    pos = 0
    while pos < len(mp4):
        length = int.from_bytes(mp4[pos:pos+4], 'big')
        assert 8 <= length <= len(mp4)-pos
        kind = mp4[pos+4:pos+8]
        if kind == b'moof':
            offsets.append(pos)
        if kind == b'mfra':
            break
        pos += length
    assert len(offsets) == 15, offsets
    files = {'init.mp4': mp4[:offsets[0]]}
    lines = ['#EXTM3U', '#EXT-X-VERSION:7', '#EXT-X-TARGETDURATION:2',
             '#EXT-X-PLAYLIST-TYPE:VOD', '#EXT-X-MAP:URI="init.mp4"']
    for i, (start, end) in enumerate(zip(offsets, offsets[1:] + [pos])):
        name = f'{i}.m4s'
        files[name] = mp4[start:end]
        lines.extend(['#EXTINF:2,', name])
    files['manifest'] = ('\n'.join(lines)+'\n#EXT-X-ENDLIST\n').encode()
    return files


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        path = urlsplit(self.path).path
        if path == '/line-test':
            query = parse_qs(urlsplit(self.path).query)
            action, case = query['ac'][0], query['ids'][0]
            self.server.catalog_requests.append(action)
            if case == '404':
                self.send_error(404)
                return
            if ((case == 'mixed' and action == 'videolist') or
                    (case == 'retry' and len(self.server.catalog_requests) == 1)):
                self.send_error(503)
                return
            url = '第1集$http://127.0.0.1/test.mp4'
            if case in ('mixed','empty') or (case == 'fallback' and action == 'detail'):
                url = ''
            elif case == 'bad':
                url = '第1集$暂无播放地址'
            item = dict(vod_id=case, vod_name='测试', vod_play_url=url, vod_play_from='测试')
            payload = dict(code=0, msg='服务维护', list=[]) if case == 'denied' else dict(list=[item])
            data = json.dumps(payload).encode()
            self.send_response(200)
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if path.startswith('/case/'):
            item = dict(vod_id=42, vod_name='正常影片')
            payload = {
                'denied': dict(code=0, msg='暂不支持搜索', list=[]),
                'bad': dict(list=[item, None]),
                'bool': dict(list=[item, dict(vod_id=43, vod_name='另一部', vod_pic=False)]),
            }[path.split('/')[-1]]
            data = json.dumps(payload, ensure_ascii=False).encode()
            self.send_response(200)
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if path == '/api.php/provide/vod':
            self.server.catalog_requests.append(self.path)
            # Both formats share the endpoint, category ID, movie ID and episode number.
            query = parse_qs(urlsplit(self.path).query)
            fmt = query.get('at',[''])[0]
            if fmt not in ('json','xml'):
                self.send_error(400)
                return
            url = f'http://127.0.0.1:{self.server.server_port}/clip.webm?fmt={fmt}'
            total = 1 if query.get('type_id') == ['7'] else 2
            if fmt == 'xml' and query.get('wd') == ['停搜']:
                data = '暂不支持搜索'.encode()
            elif fmt == 'xml':
                data = (f"<rss><class><ty pid='1' id='7'>XML分类</ty></class>"
                        f"<list recordcount='{total}' pagecount='1'><video><id>42</id><name>混合XML</name>"
                        f"<dl><dd flag='missing'/><dd flag='XML'>第1集${url}</dd></dl>"
                        f"</video></list></rss>").encode()
            else:
                item = dict(vod_id=42,vod_name='混合JSON',vod_year=2026,vod_pic=None,
                            vod_actor=None,vod_douban_score=8.5,vod_play_from='JSON',
                            vod_play_url=f'第1集${url}')
                data = json.dumps({'code':'1','total':str(total),'pagecount':'1','list':[item],
                                   'class':[dict(type_id=7,type_pid=1,type_name='JSON分类')]}).encode()
            self.send_response(200)
            self.send_header('Content-Type','text/plain; charset=utf-8')
        elif path == '/resolve':
            original = parse_qs(urlsplit(self.path).query)['url'][0]
            self.server.resolutions.append(original)
            url = f'http://127.0.0.1:{self.server.server_port}/parsed/playlist.php?sig=test'
            data = json.dumps(dict(code='200',url=url)).encode()
            self.send_response(200)
            self.send_header('Content-Type','application/json')
        elif path.startswith(('/parsed/', '/original/')):
            name = path.rsplit('/',1)[1]
            if name in ('playlist.php','index.m3u8'):
                self.server.manifests.append(path)
                data = self.server.hls['manifest']
                if path.startswith('/parsed/') and self.server.bad == 'expired':
                    data = b'<html>expired</html>'
                elif path.startswith('/parsed/') and self.server.bad == 'missing':
                    data = data.replace(b'init.mp4', b'missing.mp4')
                mime = 'application/vnd.apple.mpegurl'
            else:
                if name == 'missing.mp4':
                    self.send_response(404)
                    self.send_header('Access-Control-Allow-Origin','*')
                    self.end_headers()
                    return
                if path == '/parsed/14.m4s' and getattr(self.server, 'delay_tail', False):
                    time.sleep(.9)
                data = self.server.hls[name]
                mime = 'video/mp4'
            self.send_response(200)
            self.send_header('Content-Type',mime)
        elif self.path.startswith('/api.php/provide/vod/from/xiguam3u8/at/xml/'):
            query = parse_qs(urlsplit(self.path).query)
            if query.get('ac') == ['list']:
                sample = 'list_slim.xml'
            elif query.get('ac') == ['videolist']:
                sample = 'detail_full.xml' if query.get('ids') == ['91613'] else 'videolist_full.xml'
            else:
                self.send_error(521)
                return
            txt = (EXE.parents[2]/'tests_data'/sample).read_text(encoding='utf-8')
            # Keep the original metadata and episode names, never access external media.
            txt = re.sub(r'<pic>.*?</pic>', '<pic></pic>', txt, flags=re.S)
            txt = re.sub(r'https?://[^#<\]\s]+\.m3u8',f'http://127.0.0.1:{self.server.server_port}/clip.webm',txt)
            data = txt.encode()
            self.send_response(200)
            self.send_header('Content-Type', 'application/xml; charset=utf-8')
        elif self.path.startswith('/clip.webm'):
            data = self.server.video
            start = int(self.headers.get('Range','bytes=0-').split('=')[1].split('-')[0])
            partial = 'Range' in self.headers
            self.send_response(206 if partial else 200)
            self.send_header('Accept-Ranges', 'bytes')
            self.send_header('Content-Type', 'video/webm')
            if partial:
                self.send_header('Content-Range', f'bytes {start}-{len(data)-1}/{len(data)}')
            data = data[start:]
        else:
            url = f'http://127.0.0.1:{self.server.server_port}/clip.webm'
            if getattr(self.server, 'use_hls', False):
                url = url.replace('/clip.webm','/original/index.m3u8')
            eps = '第1集$'+url+'?ep=1#第5集$'+url+'?ep=5'
            if getattr(self.server,'series',False):
                eps = eps.replace('第5集','第2集').replace('?ep=5','?ep=2')
            item = dict(vod_name='本地演示', vod_pic='', vod_id='42', vod_year='2026',
                        type_name='剧情', vod_play_from='A$$$B', vod_play_url=eps+'$$$'+eps)
            data = json.dumps(dict(code=1,total=1,page=1,pagecount=1,list=[item]),
                              ensure_ascii=False).encode()
            self.send_response(200)
            self.send_header('Content-Type','application/json')
        # The parser serves its manifest without CORS, exactly as on the LAN.
        if path != '/parsed/playlist.php':
            self.send_header('Access-Control-Allow-Origin','*')
        self.send_header('Content-Length',str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def launch(pw, base, test, *, empty=False):
    with socket.socket() as sock:
        sock.bind(('127.0.0.1',0))
        port = sock.getsockname()[1]
    env = dict(os.environ, LOCALAPPDATA=str(base), APPDATA=str(base),
               WEBVIEW2_USER_DATA_FOLDER=str(base/'webview'),
               WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=(
                   f'--remote-debugging-port={port} '
                   '--remote-debugging-address=127.0.0.1 '
                   '--disable-background-networking '
                   # --no-sandbox 必需：本机 WebView2 渲染进程沙箱起不来，
                   # 缺了它页面白屏（渲染进程死锁）。
                   '--disable-gpu --disable-gpu-compositing --no-sandbox'))
    for key in ('UZLITE_DEMO','UZLITE_DIAG'):
        env.pop(key, None)
    # 窗口移到屏幕外，不抢用户焦点（见 _quiet.py）。测试期间用户可能正在用电脑。
    proc = launch_quiet([str(EXE)], env=env, cwd=str(base))
    try:
        endpoint = f'http://127.0.0.1:{port}'
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        for _ in range(100):
            assert proc.poll() is None, proc.returncode
            try:
                with opener.open(endpoint+'/json/list',timeout=.4) as r:
                    if any(t['type']=='page' and 'tauri.localhost' in t['url'] for t in json.load(r)):
                        break
            except (OSError, BadStatusLine, json.JSONDecodeError):
                # WebView 启动时端口可能已打开，但尚未返回完整的目标列表。
                pass
            time.sleep(.15)
        else:
            raise RuntimeError('No application WebView was found')
        browser = pw.chromium.connect_over_cdp(endpoint)
        # CDP may publish the target just before Playwright sees its navigation.
        for _ in range(50):
            p = next((p for ctx in browser.contexts for p in ctx.pages if 'tauri.localhost' in p.url), None)
            if p:
                break
            if browser.contexts[0].pages:
                browser.contexts[0].pages[0].wait_for_timeout(50)
            else:
                browser.contexts[0].wait_for_event('page', timeout=3000)
        if not p:
            raise RuntimeError('WebView navigation did not complete')
        p.set_default_timeout(7500)
        errors = []
        p.on('pageerror',lambda e: errors.append(str(e)))
        try:
            if empty:
                p.wait_for_selector('#diag-set')
                assert '尚未添加视频源' in p.inner_text('#view')
            else:
                p.wait_for_selector('#grid .card:not(.skeleton)')
                assert p.inner_text('#grid .name') == '本地演示'
            with (EXE.parents[2] / 'Cargo.toml').open('rb') as manifest:
                expected = tomllib.load(manifest)['package']['version']
            assert p.evaluate("invoke('version')") == expected
            test(p)
            assert not errors, errors
        except Exception:
            print(p.inner_text('body')[:300],errors)
            print(p.evaluate("()=>{const v=document.querySelector('video');return [v.currentTime,v.duration,v.readyState,v.error?.message]}"))
            raise
        finally:
            browser.close()
    finally:
        if proc.poll() is None:
            proc.terminate()
        proc.wait(timeout=8)


def playing(p):
    p.wait_for_function("()=>{const v=document.querySelector('video');return v.currentTime>15 && v.videoWidth===320 && !v.paused}")
    assert '第5集' in p.inner_text('#p-title')


def watch(p):
    assert p.evaluate("STATE.history.length===1 && STATE.history[0].key.endsWith('第5集')")
    assert p.evaluate('STATE.settings.auto_next_delay===5')
    print('PASS legacy migration: newest timestamp kept; default delay = 5s')
    p.click('#continue button')
    playing(p)
    p.hover('#stage')
    p.hover('#pl-progress')
    for track, fraction in [('#pl-progress',.64),('#pl-vol',.4)]:
        box = p.locator(track).bounding_box()
        x,y,w = box['x'],box['y']+box['height']/2,box['width']
        p.mouse.move(x+w*.55,y)
        p.mouse.down()
        p.mouse.move(x+w*fraction,y+30,steps=5)
        p.mouse.up()
        assert p.evaluate("getSelection().isCollapsed && !document.querySelector('.pl-ctrl .drag')")

    p.wait_for_function("Math.abs(PL.video.volume-.4)<.03 && PL.video.currentTime>18 && PL.video.currentTime<24")
    print('PASS desktop drag: seek and volume outside slider without selecting player text')
    p.evaluate("PL.video.volume=0; PL.video.muted=true")
    p.hover('#stage')
    p.click('#pl-mute')
    assert p.evaluate("!PL.video.muted && PL.video.volume>0")
    print('PASS desktop audio: unmute from zero volume')
    p.select_option('#p-line','1')
    playing(p)
    p.click('#p-fav')
    p.wait_for_selector('#p-fav[aria-pressed=true]')
    p.click('#p-back')
    p.evaluate('library.ready()')
    print('PASS desktop: old-format record, local VP8 playback, switch lines, favorite')


def reopen(p):
    p.click("nav [data-nav=fav]")
    p.click('.card')
    p.wait_for_selector('#fav-btn[aria-pressed=true]')
    p.click('#play-btn')
    playing(p)
    assert p.input_value('#p-line') == '1'
    p.click('#p-back')
    p.evaluate('library.ready()')
    p.click("nav [data-nav=history]")
    p.click('.del')
    p.wait_for_selector('.list-row',state='detached')
    p.click("nav [data-nav=settings]")
    p.uncheck('#hist')
    p.wait_for_function("!STATE.settings.history")
    p.click("nav [data-nav=fav]")
    p.click('.card')
    p.click('#play-btn')
    p.wait_for_function("document.querySelector('#video').currentTime>0")
    p.click('#p-back')
    p.evaluate('library.ready()')
    print('PASS desktop: restarted, resumed saved line and position, deleted history and disabled tracking')


def xml_source(p, port):
    p.click('nav [data-nav=settings]')
    p.click('#add-src')
    assert p.input_value('dialog [name=api]') == ''
    p.fill('dialog [name=name]', 'xgzy')
    p.select_option('dialog [name=format]', 'xml')
    # Misconfigured source: verify the real Rust error is actionable.
    p.fill('dialog [name=api]',f'http://127.0.0.1:{port}/cms')
    p.click('dialog [type=submit]')
    p.click('[data-test="1"]')
    p.wait_for_function("document.querySelector('#lat-1').innerText.includes('实际返回 JSON')")
    p.click('[data-edit="1"]')
    p.fill('dialog [name=api]',f'http://127.0.0.1:{port}/api.php/provide/vod/from/xiguam3u8/at/xml/')
    p.click('dialog [type=submit]')
    p.wait_for_selector('dialog',state='detached')
    p.click('[data-test="1"]')
    p.wait_for_function("document.querySelector('#lat-1').innerText.includes('43 类')")
    p.click('nav [data-nav=home]')
    p.wait_for_selector('#grid [data-src=xgzy]')
    assert p.locator('#grid [data-src=xgzy]').count() == 12
    p.click('nav [data-nav=cat]')
    p.select_option('#cat-src','xgzy')
    p.wait_for_selector('#cat-body [data-src=xgzy]')
    assert p.locator('#cat-list button').count() == 43
    assert p.locator('#cat-body [data-src=xgzy]').count() == 20
    p.click('nav [data-nav=search]')
    p.fill('#kw','废土黑作坊')
    p.press('#kw','Enter')
    p.click('#result [data-src=xgzy][data-vid="91613"]')
    p.click('#play-btn')
    p.wait_for_function("document.querySelectorAll('#episodes button').length === 119")
    p.wait_for_function("document.querySelector('video').videoWidth === 320")
    p.click('#ep-toggle')
    p.click('#episodes button:last-child')
    p.wait_for_function("document.querySelector('video').currentTime > 0")
    assert '第119集' in p.inner_text('#p-title')
    p.click('#p-back')
    exported = json.loads(p.evaluate("invoke('export_tvbox')"))
    assert exported['sites'][1]['type'] == 0
    print('PASS Xigua XML: mismatch feedback, 12 home cards, 43 classes, 20 listings, search, detail, 119 episodes, local clip, type=0')


def parsed_playback(p, server):
    server.delay_tail = True
    p.click('#continue button')
    playing(p)
    assert p.evaluate("PL.srcURL.includes('/parsed/playlist.php') && THUMB.url===PL.srcURL")
    assert server.manifests == ['/parsed/playlist.php'], server.manifests
    assert len(server.resolutions) == 1 and server.resolutions[0].endswith('?ep=5')
    print('PASS HLS: parser, no CORS, relative segments, resumed decoded video')
    # Keep playing beyond the 5s startup timer after later segments have arrived.
    seq = p.evaluate('playSeq')
    p.wait_for_function("PL.video.currentTime>23.5 && !PL.video.paused", timeout=12000)
    assert p.evaluate("playSeq===%d && PL.srcURL.includes('/parsed/') && playback.started" % seq)
    assert server.manifests == ['/parsed/playlist.php'], server.manifests
    print('PASS parsed HLS stays on the same route after later preloads and 7s of playback')
    server.delay_tail = False
    server.bad = 'expired'
    p.select_option('#p-line','1')
    p.wait_for_function("PL.srcURL.includes('/original/index.m3u8')")
    playing(p)
    assert len(server.resolutions) == 2
    assert server.manifests[-2:] == ['/parsed/playlist.php','/original/index.m3u8']
    print('PASS HLS: expired parser result, original stream decoded with progress')
    server.bad = 'missing'
    p.select_option('#p-line','0')
    p.wait_for_function("PL.srcURL.includes('/original/index.m3u8') && playback?.started", timeout=22000)
    playing(p)
    assert len(server.resolutions) == 3
    assert server.manifests[-2:] == ['/parsed/playlist.php','/original/index.m3u8']
    print('PASS HLS: parsed init segment 404, automatic fallback with progress')
    p.click('#p-back')
    p.evaluate('library.ready()')


def autoplay(p, server, base):
    p.click('nav [data-nav=settings]')
    p.fill('#auto-delay','2')
    p.press('#auto-delay','Tab')
    p.wait_for_function('STATE.settings.auto_next_delay===2')
    p.click('nav [data-nav=home]')
    p.click('#grid .card')
    p.click('#play-btn')
    p.wait_for_function("PL.video.currentTime>0.1 && !!segSession")
    assert p.get_attribute('#pl-auto','aria-pressed') == 'true'
    p.select_option('#p-line','1')
    p.wait_for_function("playback?.line==='B' && playback.started && !!segSession")
    old = p.evaluate("segSession")
    p.evaluate("""() => {
        document.querySelector('#pl-speed-pop [data-s="1.5"]').click();
        PL.video.currentTime=PL.video.duration-0.65;
    }""")
    p.wait_for_selector('#up-next')
    assert '第2集' in p.inner_text('#up-next')
    start = time.monotonic()
    p.evaluate('library.ready()')
    assert p.evaluate("STATE.history[0].progress===1 && STATE.history[0].key.endsWith('第1集')")
    p.wait_for_function("id=>segSession && segSession!==id && playback?.started && PL.video.currentTime>0.15 && PL.video.videoWidth===320",arg=old,timeout=11000)
    elapsed=time.monotonic()-start
    assert 1.4 <= elapsed < 4.5, elapsed
    assert '第2集' in p.inner_text('#p-title')
    assert p.input_value('#p-line')=='1' and p.evaluate("PL.video.playbackRate===1.5")
    assert not (base/'UZLite/seg'/old).exists()
    assert server.resolutions[-1].endswith('?ep=2')
    p.evaluate('library.ready()')
    assert p.evaluate("STATE.history.length===1 && STATE.history[0].key.endsWith('第2集') && STATE.history[0].progress<0.2 && STATE.history[0].line==='B'")
    disk = json.loads((base/'UZLite/state.json').read_text(encoding='utf-8'))
    assert len(disk['history'])==1 and disk['history'][0]['key'].endswith('第2集')
    print('PASS autoplay: 2s countdown, real HLS on B at 1.5x, single latest record in memory and on disk',round(elapsed,2))
    p.evaluate("PL.video.currentTime=PL.video.duration-0.5")
    p.wait_for_function("PL.video.ended")
    assert not p.is_visible('#up-next') and p.is_disabled('#pl-next')
    p.click('#pl-prev')
    p.wait_for_function("playback?.title==='第1集' && playback.started && PL.video.currentTime>0")
    p.click('#pl-auto')
    p.wait_for_selector('#pl-auto[aria-pressed=false]:enabled')
    p.click('#p-back')
    p.evaluate('library.ready()')
    p.wait_for_function("document.querySelector('#play-btn')?.textContent.includes('第1集')")
    print('PASS detail resume label follows the latest actual episode')
    print('PASS final episode stops, previous episode plays, opt-out saved')


def confirm_opt_out(p):
    p.click('nav [data-nav=settings]')
    p.wait_for_selector('#auto-next')
    assert not p.is_checked('#auto-next')
    assert p.evaluate('STATE.settings.auto_next===false')
    assert p.input_value('#auto-delay')=='2'
    p.check('#auto-next')
    p.fill('#auto-delay','0')
    p.press('#auto-delay','Tab')
    p.wait_for_function('STATE.settings.auto_next_delay===0 && STATE.settings.auto_next')
    p.click('nav [data-nav=history]')
    p.wait_for_selector('#recs .info')
    assert p.locator('#recs .info').count()==1 and '第1集' in p.inner_text('#recs')
    p.click('#recs .info')
    p.wait_for_function("PL.video.currentTime>0 && playback.started")
    p.evaluate("PL.video.currentTime=PL.video.duration-0.4")
    p.wait_for_function("playback?.title==='第2集' && playback.started && PL.video.videoWidth===320",timeout=3500)
    assert not p.is_visible('#up-next')
    p.click('#p-back')
    p.evaluate('library.ready()')
    assert p.evaluate("STATE.history.length===1 && STATE.history[0].key.endsWith('第2集')")
    print('PASS restart, rewind to earlier episode, zero-delay HLS transition, no duplicate history')


def mixed_formats(p, port):
    endpoint = f'http://127.0.0.1:{port}/api.php/provide/vod'
    cfg = dict(sites=[dict(key='dual',api=endpoint,type=t) for t in (1,0)])
    report = p.evaluate("text=>invoke('import_tvbox',{text})",json.dumps(cfg))
    assert report['added']==2, report
    p.click('nav [data-nav=settings]')
    p.wait_for_function("STATE.sources.length===2")
    assert p.evaluate("STATE.sources.map(s=>s.format)")==['json','xml']
    p.click('nav [data-nav=home]')
    p.wait_for_selector('#grid [data-src=dual]')
    p.wait_for_selector('#grid [data-src=dual_2]')
    p.click('nav [data-nav=cat]')
    for name,fmt in [('dual','json'),('dual_2','xml'),('dual','json'),('dual_2','xml')]:
        p.select_option('#cat-src',name)
        card = f'#cat-body [data-src="{name}"][data-vid="42"]'
        p.wait_for_selector(card)
        assert p.inner_text('#cat-list') == fmt.upper()+'分类'
        assert p.inner_text(card+' .name') == '混合'+fmt.upper()
        p.click(card)
        p.click('#play-btn')
        p.wait_for_function("PL.video.videoWidth===320 && PL.video.currentTime>0")
        assert p.evaluate("playback.line")==fmt.upper()
        assert p.evaluate("PL.srcURL.endsWith('?fmt="+fmt+"')")
        p.click('#p-back')
        p.click('#detail-back')
    print('PASS same endpoint and IDs: JSON / XML / JSON / XML category, detail and actual playback')
    p.click('nav [data-nav=search]')
    p.fill('#kw','混合')
    p.press('#kw','Enter')
    p.wait_for_function("document.querySelectorAll('#result .card:not(.skeleton)').length===2")
    p.fill('#kw','停搜')
    p.press('#kw','Enter')
    p.wait_for_function("document.querySelector('#result').innerText.includes('暂不支持搜索')")
    assert p.evaluate("invoke('search_unsupported')")==['dual_2']
    assert not any(h['tripped'] for h in p.evaluate("invoke('source_health')"))
    p.click('nav [data-nav=home]')
    p.wait_for_selector('#grid [data-src=dual_2]')
    assert len(p.evaluate("invoke('home',{sourceName:'dual_2'})")) == 1
    print('PASS simultaneous search; XML search disabled does not block its home or JSON')


def verify_empty(p):
    state = p.evaluate("invoke('get_state')")
    assert all(state[k] == [] for k in ('sources','parses','history','favorites'))
    export = json.loads(p.evaluate("invoke('export_tvbox')"))
    assert not export['sites'] and not export['parses']
    assert not p.locator('.card').count()
    for tab in ('cat','search'):
        p.click(f'nav [data-nav={tab}]')
        assert '尚未添加视频源' in p.inner_text('#view')
    p.click('#diag-set')
    assert p.inner_text('#src-total') == '0 个'
    assert p.inner_text('#parse-total') == '0 个'


def clean_start(pw, base, api):
    def add_remove(p):
        verify_empty(p)
        p.click('#add-src')
        assert not p.locator('#preset-xigua').count()
        assert not p.input_value('dialog [name=api]')
        p.fill('dialog [name=api]', api)
        p.click('dialog [type=submit]')
        p.wait_for_selector('[data-rm="0"]')
        p.click('nav [data-nav=home]')
        assert p.inner_text('#grid .name') == '本地演示'
        p.click('nav [data-nav=settings]')
        p.once("dialog",lambda dialog:dialog.accept())
        p.click('[data-rm="0"]')
        p.wait_for_function("STATE.sources.length===0")
    base.mkdir()
    launch(pw, base, add_remove, empty=True)
    print('PASS blank first launch, empty export, manual source works and can be removed')
    launch(pw, base, verify_empty, empty=True)
    print('PASS last source stays deleted after restart')
    path = base/'UZLite/state.json'
    path.write_bytes(b'{broken')
    def broken(p):
        p.wait_for_selector('.storage-warning')
        verify_empty(p)
    launch(pw, base, broken, empty=True)
    assert path.read_bytes() == b'{broken'
    print('PASS damaged settings stay protected without loading any default sources')


def mixed_audit(p, server):
    mixed_formats(p, server.server_port)
    ev = p.evaluate
    ev("""async()=>{for(const r of (await invoke('get_state')).history)
        await invoke('add_favorite',{r});
        STATE.favorites=(await invoke('get_state')).favorites}""")
    assert ev("STATE.favorites.length") == 2
    p.click('nav [data-nav=settings]')
    p.click('#srcs [data-en="1"]')
    p.wait_for_function("!STATE.sources[1].enabled")
    server.catalog_requests.clear()
    p.click('nav [data-nav=fav]')
    p.click('#view [data-src=dual_2]')
    assert ev("""async()=>{const a={sourceName:'dual_2',id:'42'};
        return [(await invoke('home',a)).length,await invoke('detail',a),
                (await invoke('play_lines',a)).length]}""") == [0, None, 0]
    assert not server.catalog_requests and not p.locator('#play-btn').count()
    print('PASS disabled favorite, detail, home and playback: zero source requests')
    p.click('nav [data-nav=settings]')
    p.click('#srcs [data-edit="1"]')
    p.select_option('dialog [name=format]', 'json')
    p.click('dialog [type=submit]')
    p.wait_for_function("document.querySelector('dialog .error').innerText.includes('相同')")
    p.fill('dialog [name=api]', f'http://127.0.0.1:{server.server_port}/case/bad')
    p.click('dialog [type=submit]')
    p.wait_for_function("document.querySelector('dialog .error').innerText.includes('关联')")
    p.click('#source-cancel')
    p.click('#srcs [data-en="1"]')
    p.wait_for_function("STATE.sources[1].enabled")
    assert ev("""async()=> (await Promise.all(STATE.favorites.map(async x=>
        (await invoke('detail',{sourceName:x.source,id:x.id})).vod_name===x.name))).every(Boolean)""")
    assert ev("""async()=>{let text=await invoke('export_tvbox');
        await invoke('set_sources',{sources:[]});
        return (await invoke('import_tvbox',{text})).added}""") == 2
    assert ev("async()=> (await invoke('get_state')).sources.every(s=>!['dual','dual_2'].includes(s.name))")
    print('PASS duplicate edit, linked edit, re-enable, export/import and reserved identifiers')
    server.catalog_requests.clear()
    assert ev("""async()=>{let s=(await invoke('get_state')).sources[0];
        s.api+='?ac=detail&ids=99&wd=old&t=7&type_id=8&pg=4&token=keep';
        await invoke('set_sources',{sources:[s]});
        return (await invoke('home',{sourceName:s.name})).length}""") == 1
    assert parse_qs(urlsplit(server.catalog_requests[-1]).query) == dict(
        token=['keep'], at=['json'], ac=['videolist'], pg=['1'])
    for case, count in [('bad',1),('bool',2),('denied',0)]:
        api = f'http://127.0.0.1:{server.server_port}/case/{case}'
        result = ev("""async api=>{
            await invoke('set_sources',{sources:[{name:'tmp',api,format:'json',enabled:true}]});
            const items=api.endsWith('denied')?await invoke('search',{sourceName:'tmp',wd:'test'}):
                await invoke('home',{sourceName:'tmp'});
            return [items.length,await invoke('search_unsupported')]}""", api)
        assert result == [count, ['tmp'] if case == 'denied' else []], result
    print('PASS clean query, isolated malformed JSON rows, boolean fields and JSON search denial')


    ev("api=>invoke('set_sources',{sources:[{name:'probe',api,format:'json',enabled:true}]})",
       f'http://127.0.0.1:{server.server_port}/line-test')
    for case, expected in [('retry','ok'),('404','HTTP 404'),('mixed','HTTP 503'),
                           ('bad',[]),('empty',[]),('fallback','ok'),('denied','服务维护')]:
        server.catalog_requests.clear()
        result = ev("""async id=>{
            try {return await invoke('play_lines',{sourceName:'probe',id})}
            catch(e) {return String(e)}
        }""", case)
        if expected == 'ok':
            assert result[0]['episodes'][0]['url'] == 'http://127.0.0.1/test.mp4', result
        elif isinstance(expected, str):
            assert expected in result, result
        else:
            assert result == expected, result
        actions = ['detail','detail'] if case == 'retry' else ['detail','videolist']
        if case == 'mixed':
            actions.append('videolist')
        assert server.catalog_requests == actions, (case, server.catalog_requests)
        print('PASS line check', case, actions)


def main():
    with tempfile.TemporaryDirectory(prefix='uz-smoke-',ignore_cleanup_errors=True) as temp:
        base = Path(temp)
        path = base/'UZLite/state.json'
        path.parent.mkdir()
        with ThreadingHTTPServer(('127.0.0.1',0),Fixture) as server:
            server.catalog_requests = []
            server.video = make_clip(base/'clip.webm')
            threading.Thread(target=server.serve_forever,daemon=True).start()
            source = dict(name='demo',api=f'http://127.0.0.1:{server.server_port}/cms',enabled=True)
            rec = dict(key='demo|42|第5集',source='demo',id='42',name='本地演示',pic='',remarks='',ts=1,progress=.55)
            prefs = dict(speed=1,danmu=False,ad_filter=True,history=True,tv_mode=False,font_scale=1,block_classes=[])
            older = dict(rec,key='demo|42|第8集',ts=0,progress=.9)
            path.write_text(json.dumps(dict(sources=[source],settings=prefs,history=[older,rec],favorites=[],parses=[])),encoding='utf-8')
            try:
                with sync_playwright() as pw:
                    mixed = base/'mixed'
                    mixed.mkdir()
                    launch(pw,mixed,lambda p: mixed_audit(p,server),empty=True)
                    clean_start(pw,base/'clean',source['api'])
                    launch(pw,base,watch)
                    saved = json.loads(path.read_text(encoding='utf-8'))
                    assert len(saved['history'])==1
                    assert saved['history'][0]['line']=='B' and saved['history'][0]['progress'] >= .5, saved['history']
                    assert len(saved['favorites'])==1
                    launch(pw,base,reopen)
                    saved = json.loads(path.read_text(encoding='utf-8'))
                    assert not saved['history'] and not saved['settings']['history']
                    assert len(saved['favorites'])==1
                    print('PASS disk: no history after opt-out; favorite preserved')
                    launch(pw,base,lambda p: xml_source(p,server.server_port))
                    saved = json.loads(path.read_text(encoding='utf-8'))
                    assert saved['sources'][1]['format'] == 'xml'
                    server.hls = make_hls(base)
                    server.manifests, server.resolutions = [], []
                    server.bad, server.use_hls = False, True
                    parser = dict(name='local',enabled=True,weight=0,
                                  template=f'http://127.0.0.1:{server.server_port}/resolve?url={{url}}')
                    path.write_text(json.dumps(dict(sources=[source],settings=prefs,history=[rec],
                                                    favorites=[],parses=[parser])),encoding='utf-8')
                    launch(pw,base,lambda p: parsed_playback(p,server))
                    server.series, server.bad = True, False
                    path.write_text(json.dumps(dict(sources=[source],settings=prefs,history=[],
                                                    favorites=[],parses=[parser])),encoding='utf-8')
                    launch(pw,base,lambda p: autoplay(p,server,base))
                    assert not json.loads(path.read_text(encoding='utf-8'))['settings']['auto_next']
                    launch(pw,base,confirm_opt_out)
            finally:
                server.shutdown()


if __name__ == '__main__':
    main()
