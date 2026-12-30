"""SegFast 端到端验证：真实下载、真实落盘、真实清理。

不依赖外网：本地起一个 HLS 服务，用 ffmpeg 生成真实可解码的分片，
然后驱动 release exe 播放，检查：

  1. 分片确实落到 %LOCALAPPDATA%\\UZLite\\seg\\
  2. 每片只请求一次（去重）
  3. 换集后旧目录被删
  4. 关闭播放器后目录被删
  5. 清理按钮能清空残留

与 ux_flow.py 的分工：那个用 mock 桥接测交互逻辑，这个测真实 I/O。
"""

import http.server
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
from pathlib import Path

from _quiet import launch_quiet

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / 'target' / 'release' / 'uzlite.exe'


def free_port():
    s = socket.socket()
    s.bind(('127.0.0.1', 0))
    p = s.getsockname()[1]
    s.close()
    return p


def make_hls(tmp):
    """生成 20 个真实分片，用于观察下载与去重"""
    out = Path(tmp) / 'hls'
    out.mkdir(parents=True, exist_ok=True)
    ff = os.getenv('UZ_FFMPEG', 'ffmpeg')
    subprocess.run([
        ff, '-loglevel', 'error', '-y',
        '-f', 'lavfi', '-i', 'testsrc=size=320x180:rate=25',
        '-f', 'lavfi', '-i', 'sine=frequency=440',
        '-t', '20', '-c:v', 'libx264', '-preset', 'ultrafast',
        '-g', '25', '-c:a', 'aac', '-b:a', '64k',
        '-f', 'hls', '-hls_time', '1', '-hls_list_size', '0',
        '-hls_segment_filename', str(out / 'seg%d.ts'),
        str(out / 'index.m3u8'),
    ], check=True, creationflags=subprocess.CREATE_NO_WINDOW)
    segs = sorted(out.glob('seg*.ts'), key=lambda p: int(re.search(r'\d+', p.stem).group()))
    return out, segs


class Handler(http.server.BaseHTTPRequestHandler):
    # 记录每个分片的请求次数，用于验证「同一分片只下一次」
    hits = {}

    def log_message(self, *a):
        pass

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        name = u.path.lstrip('/')
        # 分片地址是相对清单解析出来的，所以会带 original/ 前缀；
        # 用 basename 匹配，否则会 404，导致「分片数 0 但测试通过」的假绿。
        base = name.rsplit('/', 1)[-1]

        if name in ('index.m3u8', 'original/index.m3u8'):
            body = self.server.manifest
            self._send(body.encode(), 'application/vnd.apple.mpegurl')
            return

        if base.startswith('seg') and base.endswith('.ts'):
            Handler.hits[base] = Handler.hits.get(base, 0) + 1
            f = self.server.hls_dir / base
            if f.exists():
                self._send(f.read_bytes(), 'video/mp2t')
                return
            self.send_error(404)
            return

        if name.startswith('api.php'):
            self._send(self.server.cms.encode(), 'application/xml')
            return

        self.send_error(404)

    def _send(self, body, ctype):
        self.send_response(200)
        self.send_header('Content-Type', ctype)
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Access-Control-Allow-Origin', '*')
        self.end_headers()
        self.wfile.write(body)


def serve(port, hls_dir, manifest, cms):
    srv = http.server.ThreadingHTTPServer(('127.0.0.1', port), Handler)
    srv.hls_dir = hls_dir
    srv.manifest = manifest
    srv.cms = cms
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv


def cms_xml(port):
    # 多集必须用 '#' 分隔而不是换行：CMS 的 dd 内容是「集名$地址#集名$地址」，
    # 换行不是分隔符，会把两集粘成一条、地址里混入换行和下一集名。
    return f'''<?xml version="1.0" encoding="utf-8"?>
<rss version="5.1"><list page="1" pagecount="1" pagesize="20" recordcount="2">
<video><id>1</id><tid>1</tid><name>测试影片</name><type>电影</type>
<pic>http://127.0.0.1:{port}/p.jpg</pic><year>2026</year><state>1</state>
<note>HD</note><dl><dd flag="本地"><![CDATA[
第1集$http://127.0.0.1:{port}/original/index.m3u8#第2集$http://127.0.0.1:{port}/original/index.m3u8]]></dd></dl>
<des><![CDATA[测试]]></des></video>
</list><class><ty id="1">电影</ty></class></rss>'''


def seg_dir():
    base = os.environ.get('LOCALAPPDATA', tempfile.gettempdir())
    return Path(base) / 'UZLite' / 'seg'


def seg_state():
    """返回 (目录数, 总字节, 文件名集合)"""
    d = seg_dir()
    if not d.exists():
        return 0, 0, set()
    dirs, total, names = 0, 0, set()
    for p in d.iterdir():
        if p.is_dir():
            dirs += 1
            for f in p.iterdir():
                if f.is_file():
                    total += f.stat().st_size
                    names.add(f.name)
    return dirs, total, names


def wait(cond, timeout=30, step=0.3, what=''):
    end = time.time() + timeout
    while time.time() < end:
        if cond():
            return True
        time.sleep(step)
    raise AssertionError(f'超时：{what}')


def main():
    if not EXE.exists():
        sys.exit(f'找不到 {EXE}，先 cargo build --release')

    tmp = tempfile.mkdtemp(prefix='uzseg_')
    profile = Path(tmp) / 'profile'
    profile.mkdir()
    os.environ['LOCALAPPDATA'] = str(profile)

    print('[0] 生成真实 HLS 分片')
    hls_dir, segs = make_hls(tmp)
    print(f'    {len(segs)} 片')

    port = free_port()
    manifest = (hls_dir / 'index.m3u8').read_text()
    srv = serve(port, hls_dir, manifest, cms_xml(port))
    api = f'http://127.0.0.1:{port}/api.php/provide/vod/from/xiguam3u8/at/xml/'
    print(f'    服务 http://127.0.0.1:{port}')

    # 清掉历史残留，从干净状态开始
    shutil.rmtree(seg_dir(), ignore_errors=True)

    env = dict(os.environ)
    env['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = (
        f'--remote-debugging-port={_CDP_PORT} --remote-debugging-address=127.0.0.1 '
        '--remote-allow-origins=* --disable-background-networking '
        # --no-sandbox 必需：本机 WebView2 渲染进程沙箱起不来，缺了它页面
        # 白屏（渲染进程死锁：CDP 能连上，但 evaluate 永不返回）。
        '--disable-gpu --disable-gpu-compositing --no-sandbox')
    for k in ('http_proxy', 'https_proxy', 'HTTP_PROXY', 'HTTPS_PROXY'):
        env.pop(k, None)
    env['NO_PROXY'] = '127.0.0.1,localhost,::1'
    env['LOCALAPPDATA'] = str(profile)
    env['WEBVIEW2_USER_DATA_FOLDER'] = str(profile / 'webview')

    app = launch_quiet([str(EXE)], env=env)
    ok = 0
    fail = 0

    def check(cond, good, bad):
        nonlocal ok, fail
        if cond:
            print(f'  ✓ {good}')
            ok += 1
        else:
            print(f'  ✗ {bad}')
            fail += 1

    try:
        import urllib.request
        try:
            wait(lambda: _cdp_ready(), 30, 0.4, 'CDP 就绪')
        except AssertionError:
            raise AssertionError(f'CDP 连接失败：{_cdp_err}')
        print('[1] 应用已启动')

        js = _Js()
        # 必须等 app.js 把 STATE 建起来再操作：顶层 let 绑定要等脚本执行完
        # 才在全局词法环境里可见，早一步 evaluate 会拿到 ReferenceError。
        wait(lambda: _booted(js), 40, 0.4, '前端初始化')
        print('    前端已初始化')

        # 注入源
        n = js.eval(f'''(async () => {{
            const cur = STATE.sources.map(s => ({{...s}}));
            cur.push({{name:'本地', api:{json.dumps(api)}, enabled:true,
                      format:'xml', label:'本地', group:'测试', weight:99}});
            await window.__TAURI_INTERNALS__.invoke('set_sources', {{sources: cur}});
            await window.__TAURI_INTERNALS__.invoke('reorder_sources',
              {{order: cur.map(x=>x.name)}});
            STATE.sources = cur;
            return cur.length;
        }})()''')
        check(n == 1, f'仅有本次注入的本地源（{n} 个）', f'非预期源数量：{n}')

        # 先单独确认后端能解析出线路与剧集：这是 SegFast 的前置条件，
        # 失败时给出明确原因，而不是让后面的「目录未建立」掩盖真问题。
        lines = js.eval("(async () => await invoke('play_lines',"
                        " {sourceName:'本地', id:'1'}))()")
        print(f'    play_lines -> {json.dumps(lines, ensure_ascii=False)[:400]}')
        check(bool(lines) and bool(lines[0].get('episodes')),
              f'解析到 {len(lines)} 条线路 / '
              f'{len(lines[0]["episodes"]) if lines else 0} 集',
              'play_lines 返回空，检查 CMS XML 与 detail 解析')

        print('[2] 打开详情并播放')
        js.eval('''(async () => {
            const v = {source:'本地', id:'1', name:'测试影片',
                       pic:'', remarks:'HD', type_name:'电影', year:'2026'};
            await openPlayer(v, '第1集');
        })()''')

        wait(lambda: seg_state()[0] > 0, 25, 0.4, '会话目录建立')
        d, total, names = seg_state()
        check(d == 1, f'建立 1 个会话目录', f'目录数异常：{d}')
        check('data.bin' in names, 'data.bin 已创建', f'缺 data.bin：{names}')

        print('[3] 等待分片落地')
        wait(lambda: _seg_done(js), 40, 0.5, '分片下载完成')
        d, total, names = seg_state()
        # 必须真实落盘：3 字节 / 0 个分片曾因服务端 404 而「通过」，
        # 这类假绿比失败更糟，所以对字节数和分片数都设硬下限。
        check(total > 100_000, f'已落盘 {total:,} 字节', f'落盘过小：{total} 字节')
        check(len(Handler.hits) >= 15,
              f'服务端收到 {len(Handler.hits)} 个分片请求',
              f'分片请求过少：{len(Handler.hits)}（清单解析或服务端匹配有问题）')

        # 去重判据：服务端每个分片的请求次数必须恰好为 1。
        #
        # 注意这里统计的是「服务端收到几次」，其中包含：
        #   a) Rust 后台下载器为落地而下的那一次（必需）；
        #   b) hls.js 回源（不该有）。
        # 只要 fLoader 真的生效，hls.js 就不会回源，总数就等于分片数。
        # 若本地加速失效，hls.js 每片都回源，这里就会是 2。
        # 去重判据：服务端每个分片的请求次数必须恰好为 1。
        #
        # 这里统计的是「服务端收到几次」，其中包含：
        #   a) Rust 后台下载器为落地而下的那一次（必需）；
        #   b) hls.js 回源（不该有）。
        # 只要 fLoader 真的生效，hls.js 就不会回源，总数就等于分片数。
        # 若本地加速失效，hls.js 每片都回源，这里就会翻倍。
        #
        # 这是**唯一可信的判据**：它直接观察外部行为，不依赖任何内部计数器。
        dup = {k: v for k, v in Handler.hits.items() if v > 1}
        total_reqs = sum(Handler.hits.values())
        print(f'    服务端总请求 {total_reqs} 次 / {len(Handler.hits)} 个不同分片')
        check(bool(Handler.hits) and not dup,
              f'{len(Handler.hits)} 个分片各只下载 1 次（零回源）',
              f'存在回源重复请求：{dup}')

        print('[4] 换集应清理旧会话')
        old_dir = _first_dir()
        # 直接换集：第 2 集地址与第 1 集相同，正好验证「同 URL 不同集」
        # 不会错误复用（前端按 title 区分集，sessionId 必须重建）
        js.eval('''(async () => {
            const v = {source:'本地', id:'1', name:'测试影片',
                       pic:'', remarks:'HD', type_name:'电影', year:'2026'};
            await openPlayer(v, '第2集');
        })()''')
        time.sleep(1.5)
        new_dir = _first_dir()
        check(new_dir != old_dir, '会话目录已更换',
              f'目录未更换：{old_dir} → {new_dir}')

        print('[5] 关闭播放器应清理')
        js.eval('closePlayer()')
        wait(lambda: seg_state()[0] == 0, 12, 0.4, '关闭后目录清空')
        check(seg_state()[0] == 0, '关闭后无残留', f'仍有 {seg_state()[0]} 个目录')

        print('[6] 清理按钮')
        # 手工造一个残留目录，模拟崩溃
        leftover = seg_dir() / 'crash-leftover'
        leftover.mkdir(parents=True, exist_ok=True)
        (leftover / 'data.bin').write_bytes(b'x' * 4096)
        before = seg_state()
        js.eval('(async () => { await invoke("seg_purge"); })()')
        time.sleep(0.8)
        after = seg_state()
        check(before[0] > 0 and after[0] == 0,
              f'清理按钮清掉 {before[1]:,} 字节',
              f'清理失败：{before} → {after}')

    finally:
        _close_cdp()
        app.terminate()
        try:
            app.wait(timeout=8)
        except subprocess.TimeoutExpired:
            app.kill()
        srv.shutdown()
        shutil.rmtree(tmp, ignore_errors=True)
        shutil.rmtree(seg_dir(), ignore_errors=True)

    print(f'\n{ok} 通过 / {fail} 失败')
    sys.exit(0 if fail == 0 else 1)


# ---------------- CDP 封装 ----------------
#
# 用 websocket-client 直连页面级 target，不用 Playwright 的 connect_over_cdp：
# 实测 Playwright 在 WebView2 上会卡在 browser 级端点的握手（TimeoutError），
# 而页面级的 /json/list → webSocketDebuggerUrl 可以正常连上。
#
# 三个必须项：
#   1. origin 必须显式给 http://127.0.0.1:<port>，否则被 --remote-allow-origins 拒；
#   2. 短超时（8s）——渲染进程死锁时 evaluate 永不返回，靠超时区分「死锁」和「慢」；
#   3. 异步表达式要带 awaitPromise，否则拿到的是 Promise 的 description。

_ws = None
_cdp_err = ''
_CDP_PORT = 9333
_seq = [0]


def _cdp_ready():
    global _ws, _cdp_err
    if _ws:
        return True
    import urllib.request
    import websocket
    try:
        lst = json.load(urllib.request.urlopen(
            f'http://127.0.0.1:{_CDP_PORT}/json/list', timeout=2))
        pg = [t for t in lst if t.get('type') == 'page' and t.get('webSocketDebuggerUrl')]
        if not pg:
            return False
        _ws = websocket.create_connection(
            pg[0]['webSocketDebuggerUrl'], timeout=8,
            origin=f'http://127.0.0.1:{_CDP_PORT}')
        _call('Runtime.enable')
        return True
    except Exception as e:
        _cdp_err = f'{type(e).__name__}: {e}'
        _ws = None
        return False


def _call(method, params=None):
    _seq[0] += 1
    i = _seq[0]
    _ws.send(json.dumps({'id': i, 'method': method, 'params': params or {}}))
    while True:
        r = json.loads(_ws.recv())
        if r.get('id') == i:
            return r


class _Js:
    def eval(self, expr):
        r = _call('Runtime.evaluate', {
            'expression': expr, 'returnByValue': True, 'awaitPromise': True,
        })
        res = r.get('result', {}).get('result', {})
        if r.get('result', {}).get('exceptionDetails'):
            d = r['result']['exceptionDetails']
            raise AssertionError('页面内异常：' + d.get('text', '') + ' ' +
                                 str((d.get('exception') or {}).get('description', ''))[:300])
        return res.get('value', res.get('description'))


def _close_cdp():
    global _ws
    try:
        if _ws:
            _ws.close()
    except Exception:
        pass
    _ws = None


def _booted(js):
    """app.js 顶层 `let STATE` 只在脚本执行完后才可见，且首页数据是异步拉的。"""
    try:
        return bool(js.eval(
            "(function(){ try { return typeof STATE !== 'undefined' && !!STATE"
            " && typeof segSession !== 'undefined'; } catch(e) { return false; } })()"))
    except Exception:
        return False


def _seg_done(js):
    try:
        v = js.eval('''(async () => {
            if (!segSession) return [0,0,0,0,false,0];
            return await invoke('seg_progress', {id: segSession});
        })()''')
        if not v:
            return False
        done, total, _b, _c, fin, _f = v
        return fin or (total > 0 and done >= total)
    except Exception:
        return False


def _first_dir():
    d = seg_dir()
    if not d.exists():
        return None
    dirs = [p.name for p in d.iterdir() if p.is_dir()]
    return dirs[0] if dirs else None


if __name__ == '__main__':
    main()
