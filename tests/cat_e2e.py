"""端到端验证「分类点击真的区分内容」——真 exe、真源站、真 UI。

为什么必须真机验证：
  - 单测（probe_cat）只验证了 `vod::browse` 这一层，绕过了前端和后端
    命令之间的类型转换。分类 bug 的历史形态之一就是「后端对了，但前端
    把 typeId 丢了」。
  - 唯一可信判据是**外部可观察行为**：点 A 分类和点 B 分类，UI 上出现
    的影片名必须不同。不看任何内部计数器。

用法：
    python tests/cat_e2e.py <测试接口地址>  # 仅写入本次临时配置
"""
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

import websocket

from _quiet import launch_quiet

ROOT = Path(__file__).resolve().parents[1]
EXE = ROOT / 'target' / 'debug' / 'uzlite.exe'
CDP_PORT = 9347

_ws = None
_seq = [0]
_cdp_err = ''


def wait(fn, timeout, step=0.4, what=''):
    t0 = time.time()
    while time.time() - t0 < timeout:
        try:
            if fn():
                return True
        except Exception as e:
            global _cdp_err
            _cdp_err = f'{type(e).__name__}: {e}'
        time.sleep(step)
    raise AssertionError(f'等待超时（{timeout}s）：{what} {_cdp_err}')


def cdp_ready():
    global _ws, _cdp_err
    if _ws:
        return True
    try:
        lst = json.load(urllib.request.urlopen(
            f'http://127.0.0.1:{CDP_PORT}/json/list', timeout=2))
        pg = [t for t in lst if t.get('type') == 'page' and t.get('webSocketDebuggerUrl')]
        if not pg:
            return False
        _ws = websocket.create_connection(
            pg[0]['webSocketDebuggerUrl'], timeout=8,
            origin=f'http://127.0.0.1:{CDP_PORT}')
        call('Runtime.enable')
        return True
    except Exception as e:
        _cdp_err = f'{type(e).__name__}: {e}'
        _ws = None
        return False


def call(method, params=None):
    _seq[0] += 1
    i = _seq[0]
    _ws.send(json.dumps({'id': i, 'method': method, 'params': params or {}}))
    while True:
        r = json.loads(_ws.recv())
        if r.get('id') == i:
            return r


class Js:
    def eval(self, expr):
        r = call('Runtime.evaluate', {
            'expression': expr, 'returnByValue': True, 'awaitPromise': True})
        res = r.get('result', {})
        if res.get('exceptionDetails'):
            d = res['exceptionDetails']
            raise AssertionError('页面内异常：' + d.get('text', '') + ' ' +
                                 str((d.get('exception') or {}).get('description', ''))[:300])
        v = res.get('result', {})
        return v.get('value', v.get('description'))


def main():
    if not EXE.exists():
        sys.exit(f'找不到 {EXE}，先 cargo build --bin uzlite')
    if len(sys.argv) != 2 or not sys.argv[1].startswith(('https://','http://')):
        sys.exit('请提供本次测试使用的 HTTP(S) 接口地址')
    api, target = sys.argv[1], 'test-source'

    tmp = tempfile.mkdtemp(prefix='uzcat_')
    profile = Path(tmp) / 'profile'
    profile.mkdir()

    env = dict(os.environ)
    env['LOCALAPPDATA'] = str(profile)
    env['WEBVIEW2_USER_DATA_FOLDER'] = str(profile / 'webview')
    env['WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS'] = (
        f'--remote-debugging-port={CDP_PORT} --remote-debugging-address=127.0.0.1 '
        '--remote-allow-origins=* --disable-background-networking '
        # --no-sandbox 必需：本机 WebView2 渲染进程沙箱起不来，缺了它页面
        # 白屏（渲染进程死锁：CDP 能连上，但 evaluate 永不返回）。
        '--disable-gpu --disable-gpu-compositing --no-sandbox')

    print(f'[0] 启动 {EXE.name}，目标源 {target}')
    app = launch_quiet([str(EXE)], env=env)
    ok = fail = 0

    def check(cond, good, bad):
        nonlocal ok, fail
        if cond:
            print(f'  ✓ {good}')
            ok += 1
        else:
            print(f'  ✗ {bad}')
            fail += 1

    try:
        wait(cdp_ready, 40, 0.4, 'CDP 就绪')
        print('[1] 应用已启动')
        js = Js()
        wait(lambda: js.eval(
            "(function(){try{return typeof STATE!=='undefined'&&!!STATE}catch(e){return false}})()"),
            40, 0.4, '前端初始化')
        print('    前端已初始化')

        # 首次启动无内置源，只有命令行指定的测试接口参与本次测试。
        source = dict(name=target, api=api, enabled=True, format='auto')
        n = js.eval(f"""(async () => {{
            if (STATE.sources.length) return -1;
            const sources = [{json.dumps(source)}];
            await invoke('set_sources', {{sources}});
            STATE.sources = sources;
            return sources.length;
        }})()""")
        check(n == 1, '仅启用本次测试源', '临时配置不为空或测试源未加载')
        if n != 1:
            raise AssertionError('未能建立独立测试配置')

        # 进分类页
        js.eval("(() => { const b=document.querySelector('nav [data-nav=\"cat\"]'); b&&b.click(); return 1 })()")
        wait(lambda: js.eval("document.querySelectorAll('#cat-list button').length > 0"),
             40, 0.4, '分类列表出现')

        # 当前只有一个显式注入的源，确认页面选中的正是该源。
        cur = js.eval("document.querySelector('#cat-src')?.value || ''")
        check(cur == target, f'当前源确认为 {cur}', f'当前源是 {cur}，不是 {target}')
        if cur != target:
            return
        labels = js.eval(
            "Array.from(document.querySelectorAll('#cat-list button')).map(b=>b.textContent)")
        ncls = js.eval("typeof catClasses!=='undefined' ? catClasses.length : -1")
        print(f'[2] 源 {cur} 分类列表 {len(labels)} 个（后端返回 {ncls} 个）：{labels[:8]}')

        # 依次点前 5 个分类，记录 UI 上出现的首张卡片标题
        results = []
        for i in range(min(5, len(labels))):
            js.eval(f"document.querySelectorAll('#cat-list button')[{i}].click()")
            # 等**真实**卡片出现。注意必须排除 .skeleton：
            # 加载中渲染的是 12 个骨架屏卡片，它们同样带 .card 类，
            # 只等 `.card` 会立刻命中骨架屏，拿到的标题是空串——
            # 表现为「所有分类首片都是空」，看起来像 bug 但其实是测试假红。
            try:
                wait(lambda: js.eval(
                    "document.querySelectorAll('#cat-body .card:not(.skeleton)').length > 0"),
                    30, 0.5, f'第 {i} 个分类出卡片')
                # 标题取 data-name：卡片的 innerText 第一行是角标（"正片"/
                # "第12集"），不是片名。用 data-name 才是稳定的片名判据。
                first = js.eval(
                    "document.querySelector('#cat-body .card:not(.skeleton)')"
                    "?.dataset.name || ''")
                count = js.eval(
                    "document.querySelectorAll('#cat-body .card:not(.skeleton)').length")
                sub = js.eval("document.querySelector('#cat-sub')?.textContent || ''")
                results.append((labels[i], first, count, sub))
                print(f'    [{i}] {labels[i]:<10} -> 首片={first!r} 卡片={count} 副标题={sub!r}')
            except AssertionError:
                results.append((labels[i], '<超时/空>', 0, ''))
                print(f'    [{i}] {labels[i]:<10} -> 超时或空列表')

        # 判据：不同分类的首片标题必须不同
        firsts = [r[1] for r in results if r[1] not in ('', '<超时/空>')]
        distinct = len(set(firsts))
        check(distinct > 1,
              f'{len(firsts)} 个分类返回 {distinct} 种不同首片（已区分）',
              f'{len(firsts)} 个分类首片全部相同：{firsts[:3]}（未区分）')
        # 副标题必须跟着分类名变
        subs = [r[3] for r in results if r[3]]
        check(len(set(subs)) == len(subs),
              f'副标题随分类变化：{subs}',
              f'副标题没有跟着变：{subs}')

    finally:
        app.terminate()
        try:
            app.wait(timeout=10)
        except subprocess.TimeoutExpired:
            app.kill()

    print(f'\n结果：{ok} 通过 / {fail} 失败')
    sys.exit(1 if fail else 0)


if __name__ == '__main__':
    main()
