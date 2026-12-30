"""启动 uzlite 但不让窗口打扰用户。

## 为什么需要这个

默认 `subprocess.Popen([exe])` 会在桌面上弹出一个真实窗口，抢走焦点。
测试期间用户在用电脑，窗口弹到前台是干扰。

## 隐藏方式（2026-12-30 修订）

应用本身遵守 `UZLITE_TEST_QUIET=1`：窗口以 `visible:false` 创建，在 `setup` 里
先移到屏幕外（-32000,-32000）、跳过任务栏、禁止激活，然后才 `show()`。
窗口从头到尾不会出现在用户屏幕上，也不会抢焦点，同时 WebView2 保持「可见」
而正常渲染。

`launch_quiet` 会自动在环境变量里设置 `UZLITE_TEST_QUIET=1`，并用
`CREATE_NO_WINDOW` 启动进程；窗口创建后再 `MoveWindow(-32000)` 仅作为兜底
（旧路径/任何遗漏的情况），不能只靠它——启动瞬间的可见窗口就是打扰用户的
根源，绝不能再依赖「先弹出再挪走」。
"""

import ctypes
import ctypes.wintypes as wt
import os
import subprocess

SW_HIDE = 0
SW_SHOWNOACTIVATE = 4
HWND_TOP = 0
CREATE_NO_WINDOW = getattr(subprocess, 'CREATE_NO_WINDOW', 0)

user32 = ctypes.windll.user32
user32.MoveWindow.argtypes = [wt.HWND, ctypes.c_int, ctypes.c_int,
                              ctypes.c_int, ctypes.c_int, wt.BOOL]
user32.ShowWindow.argtypes = [wt.HWND, ctypes.c_int]
user32.IsWindowVisible.argtypes = [wt.HWND]
user32.GetForegroundWindow.restype = wt.HWND

WNDENUMPROC = ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)


def _windows_of_pid(pid):
    """该进程的所有顶层窗口句柄。"""
    found = []

    def cb(hwnd, _):
        owner = wt.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid:
            found.append(hwnd)
        return True

    user32.EnumWindows(WNDENUMPROC(cb), 0)
    return found


def window_rect(hwnd):
    rect = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rect))
    return rect.left, rect.top, rect.right, rect.bottom


def visible_main_windows(pid, min_width=300, min_height=200):
    """该进程可见的主窗口（排除消息/IME 等小辅助窗口）。"""
    out = []
    for hwnd in _windows_of_pid(pid):
        if not user32.IsWindowVisible(hwnd):
            continue
        left, top, right, bottom = window_rect(hwnd)
        if right - left >= min_width and bottom - top >= min_height:
            out.append(hwnd)
    return out


def _offscreen(hwnd):
    left, top, right, bottom = window_rect(hwnd)
    w = max(right - left, 100)
    h = max(bottom - top, 100)
    user32.MoveWindow(hwnd, -32000, -32000, w, h, False)


def launch_quiet(args, env=None, cwd=None):
    """启动进程，窗口从创建到显示都只在屏幕外，绝不打扰用户。

    强制注入 `UZLITE_TEST_QUIET=1`：应用会在显示窗口前先移到屏幕外、跳过任务栏、
    禁止激活；并用 `CREATE_NO_WINDOW` 防止控制台窗口闪现。
    """
    env = dict(os.environ if env is None else env)
    env['UZLITE_TEST_QUIET'] = '1'
    proc = subprocess.Popen(args, env=env, cwd=cwd,
                            creationflags=CREATE_NO_WINDOW)
    # 兜底：窗口就应该已经由应用放在屏幕外；这里再确认并挪一次，仅作用于
    # 启动后才创建的窗口（应用自身的静默窗口不会出现在用户屏幕上）。
    import time
    for _ in range(80):
        if proc.poll() is not None:
            break
        hwnds = _windows_of_pid(proc.pid)
        if hwnds:
            for h in hwnds:
                _offscreen(h)
            break
        time.sleep(0.05)
    return proc


def keep_offscreen(proc):
    """窗口可能在之后才真正创建，补一次。"""
    import time
    for _ in range(60):
        hwnds = _windows_of_pid(proc.pid)
        if hwnds:
            for h in hwnds:
                _offscreen(h)
            return True
        time.sleep(0.05)
    return False
