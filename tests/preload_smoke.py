"""Real WebView2 + loopback HLS: dedup, AES-128, stalls, urgent seek, cleanup."""
import json
import tempfile
import threading
import time
from collections import Counter
from http.server import ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
from playwright.sync_api import sync_playwright
from desktop_smoke import Fixture, launch, make_clip, make_hls


def encrypted(files):
    files = dict(files)
    key = files['sample.key'] = bytes(range(16))
    lines = files['manifest'].decode().splitlines()
    lines.insert(2, '#EXT-X-MEDIA-SEQUENCE:41')
    lines.insert(lines.index('#EXTINF:2,'), '#EXT-X-KEY:METHOD=AES-128,URI="sample.key"')
    files['manifest'] = ('\n'.join(lines)+'\n').encode()
    for i in range(15):
        name = f'{i}.m4s'
        raw = files[name]
        padding = 16 - len(raw) % 16
        enc = Cipher(algorithms.AES(key), modes.CBC((41+i).to_bytes(16,'big'))).encryptor()
        files[name] = enc.update(raw + bytes([padding])*padding) + enc.finalize()
    return files


class VideoFixture(Fixture):
    def do_GET(self):
        s = self.server
        path = urlsplit(self.path).path
        if path.endswith('.m4s'):
            i = int(Path(path).stem)
            s.hits.append(i)
            if s.offline:
                self.send_error(503)
                return
            if s.rescue and i == 0 and s.hits.count(0) == 1:
                s.release.wait(9)
            if s.slow and 3 <= i <= 10:
                s.release.wait(9)
            if s.miss and i == 0 and s.hits.count(i) == 1:
                self.send_error(404)
                return
        try:
            super().do_GET()
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
            pass


def exercise(page, s, root, mode):
    page.on("console",lambda m: print(m.text[:200]) if m.type=="error" else None)
    if mode=='aes':
        # Ensure a jump to 19s cannot hit the already-decoded browser buffer.
        page.evaluate("""() => {
          const attach=Hls.prototype.attachMedia;
          Hls.prototype.attachMedia=function(v){
            this.config.maxBufferLength=3;this.config.maxMaxBufferLength=4;
            this.config.maxBufferSize=512;
            return attach.call(this,v);
          };
        }""")
    page.click('#grid .card')
    start = time.perf_counter()
    page.click('#play-btn')
    try:
        page.wait_for_function("PL.video.videoWidth===320 && PL.video.currentTime>0.1 && !PL.video.paused")
        first = time.perf_counter()-start
        print(mode, 'first frame + 0.1s:', round(first,3), 'seconds')
        page.wait_for_function("!!segSession")
        if mode == 'seek':
            page.wait_for_function("document.querySelector('#seg-stats').textContent.includes('MB') || document.querySelector('#seg-stats').textContent.includes('KB') || document.querySelector('#seg-stats').textContent.includes(' B/s')")
            assert 12 not in s.hits, s.hits
            start = time.perf_counter()
            page.evaluate("PL.video.currentTime=24.1")
            page.wait_for_function("PL.video.currentTime>24.35 && !PL.video.seeking && PL.video.readyState>=2",timeout=4000)
            assert 12 in s.hits and 10 not in s.hits, s.hits
            print('PASS urgent seek: decoded while earlier requests stalled', round(time.perf_counter()-start,3), s.hits)
            s.release.set()
        elif mode == 'rescue':
            assert 1.3 < first < 3.2 and s.hits.count(0)==2, (first,s.hits)
            page.wait_for_function("document.querySelector('#seg-stats').textContent.includes('100%')")
            assert all(s.hits.count(i)==1 for i in range(1,15)), s.hits
            print('PASS delayed first segment: single rescue, all other segments requested once')
            s.release.set()
        elif mode == 'fallback':
            assert s.hits.count(0) == 2, s.hits
            print('PASS native fallback: first Rust request failed, browser retry decoded')
        else:
            page.wait_for_function("document.querySelector('#seg-stats').textContent.includes('100%')")
            assert len(s.manifests)==1 and len(s.resolutions)==1, (s.manifests,s.resolutions)
            assert Counter(s.hits)==Counter(range(15)), s.hits
            data = list(root.glob('UZLite/seg/*/data.bin'))
            assert len(data)==1 and data[0].stat().st_size == sum(len(s.hls[f'{i}.m4s']) for i in range(15))
            assert s.hls['0.m4s'] in data[0].read_bytes()
            assert page.evaluate("document.querySelectorAll('#seg-ranges i').length") == 1
            print('PASS AES-128: 15 segments fetched once, cached ciphertext, one parsed manifest')
            assert page.evaluate("PL.video.buffered.end(PL.video.buffered.length-1)<19")
            s.offline = True
            page.evaluate("PL.video.currentTime=19")
            page.wait_for_function("PL.video.currentTime>20 && PL.video.readyState>=2")
            assert len(s.hits)==15
            print('PASS cached playback with media server unavailable')
            old = page.evaluate("segSession")
            s.offline = False
            page.click('#episodes button:last-child')
            page.wait_for_function("old=>segSession && segSession!==old && PL.video.currentTime>0",arg=old)
            assert not (root/'UZLite/seg'/old).exists()
            print('PASS switch discarded previous session')
        page.click('#p-back')
        for _ in range(40):
            if not list(root.glob('UZLite/seg/*')): break
            time.sleep(.05)
        assert not list(root.glob('UZLite/seg/*'))
        print('PASS close removes temporary files')
    except Exception:
        print('Observed', s.hits,s.manifests,page.evaluate("()=>[segSession,document.querySelector('#seg-stats').textContent,PL.srcURL,hls?.levels?.[0]?.details?.fragments?.length]"))
        raise
    finally:
        s.release.set()


def main():
    with tempfile.TemporaryDirectory(prefix='seg2-', ignore_cleanup_errors=True) as temp, sync_playwright() as pw:
        base=Path(temp)
        video=make_clip(base/'clip.webm')
        media=make_hls(base)
        for mode in ['aes','seek','fallback','rescue']:
            with ThreadingHTTPServer(('127.0.0.1',0),VideoFixture) as s:
                s.video=video
                s.use_hls=True
                s.bad=False
                thread=threading.Thread(target=s.serve_forever,daemon=True)
                thread.start()
                s.release=threading.Event()
                s.offline=False
                s.slow=mode=='seek'
                s.miss=mode=='fallback'
                s.rescue=mode=='rescue'
                s.hls=encrypted(media) if mode=='aes' else media
                s.hits,s.manifests,s.resolutions=[],[],[]
                root=base/mode
                cfg=root/'UZLite/state.json'
                cfg.parent.mkdir(parents=True)
                origin=f'http://127.0.0.1:{s.server_port}'
                src=dict(name='demo',api=origin+'/cms',enabled=True)
                parser=dict(name='demo',template=origin+'/resolve?url={url}',enabled=mode=='aes',weight=0)
                prefs=dict(speed=1,danmu=False,ad_filter=True,history=False,tv_mode=False,font_scale=1,block_classes=[])
                cfg.write_text(json.dumps(dict(sources=[src],settings=prefs,history=[],favorites=[],parses=[parser])),encoding='utf-8')
                try:
                    launch(pw,root,lambda p: exercise(p,s,root,mode))
                finally:
                    s.shutdown()


if __name__=='__main__':
    main()