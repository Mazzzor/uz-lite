"""真实路径白屏检测：不设环境变量，让 tauri.conf.json 里的参数生效。

## 为什么必须这么测

`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 环境变量会**覆盖**配置文件里的
`additionalBrowserArgs`。所以：

- 测试脚本设了环境变量 -> 测的是脚本里的参数，**不是**用户双击 exe 时
  实际生效的参数。这是最容易骗过自己的一点。
- 用户双击 exe 时不设任何环境变量 -> 只有配置文件生效。

要回答「用户双击会不会白屏」，只能走后者。

## 前提

配置文件里必须已经写了 `--remote-debugging-port=<port>`，否则连不上 CDP，
本脚本无法检测。用法：

    python tests/check_real_config.py 9361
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
EXE = ROOT / 'target' / 'release' / 'uzlite.exe'


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 9361
    if not EXE.exists():
        raise SystemExit(f'找不到 {EXE}')

    base = tempfile.mkdtemp(prefix='uzreal_')
    env = dict(os.environ, LOCALAPPDATA=base, APPDATA=base,
               WEBVIEW2_USER_DATA_FOLDER=os.path.join(base, 'webview'))
    # 关键：删掉这两个环境变量，让配置文件成为唯一参数来源
    env.pop('WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS', None)
    print(f'WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '
          f'{env.get("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "<未设置>")}')

    p = launch_quiet([str(EXE)], env=env)
    ws = None
    try:
        for _ in range(50):
            time.sleep(0.4)
            try:
                lst = json.load(urllib.request.urlopen(
                    f'http://127.0.0.1:{port}/json/list', timeout=1))
                pg = [t for t in lst
                      if t.get('type') == 'page' and t.get('webSocketDebuggerUrl')]
                if pg:
                    ws = websocket.create_connection(
                        pg[0]['webSocketDebuggerUrl'], timeout=8,
                        origin=f'http://127.0.0.1:{port}')
                    break
            except Exception:
                pass
        if not ws:
            print('结果：CDP 连不上（配置文件里没写 --remote-debugging-port？）')
            return

        seq = [0]

        def call(m, params=None):
            seq[0] += 1
            i = seq[0]
            ws.send(json.dumps({'id': i, 'method': m, 'params': params or {}}))
            while True:
                r = json.loads(ws.recv())
                if r.get('id') == i:
                    return r

        try:
            call('Runtime.enable')
        except Exception as e:
            print(f'结果：白屏（Runtime.enable 超时，渲染进程死锁）{type(e).__name__}')
            return
        try:
            r = call('Runtime.evaluate', {
                'expression': '(function(){return {ready:document.readyState,'
                              'cards:document.querySelectorAll(".card").length,'
                              'sheets:document.styleSheets.length,'
                              'nav:document.querySelectorAll("nav [data-nav]").length}})()',
                'returnByValue': True})
            v = r.get('result', {}).get('result', {}).get('value')
            print(f'结果：正常 {json.dumps(v, ensure_ascii=False)}')
        except Exception as e:
            print(f'结果：白屏（evaluate 超时，渲染进程死锁）{type(e).__name__}')
    finally:
        try:
            if ws:
                ws.close()
        except Exception:
            pass
        p.terminate()
        try:
            p.wait(timeout=8)
        except subprocess.TimeoutExpired:
            p.kill()


if __name__ == '__main__':
    main()
