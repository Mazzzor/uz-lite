"""启动 uzlite 但不让窗口打扰用户。

## 为什么需要这个

默认 `subprocess.Popen([exe])` 会在桌面上弹出一个真实窗口，抢走焦点。
测试期间用户在用电脑，窗口弹到前台是干扰。

## 两种隐藏方式的取舍

1. `STARTUPINFO.wShowWindow = SW_HIDE`——窗口从头就不显示。最安静，
   但 Chromium 有「窗口被遮挡/不可见就停渲染」的优化
   （CalculateNativeWinOcclusion），可能导致 WebView2 不绘制，
   测试拿不到画面。需要配 `--disable-features=CalculateNativeWinOcclusion`
   和 `--disable-renderer-backgrounding` 一起用。

2. 移到屏幕外（`MoveWindow` 到 x=-32000）——窗口仍然「可见」，
   渲染不被降级，但用户看不到。

本模块先试 1，失败就退到 2。两条路都不抢焦点。
"""

import ctypes
import ctypes.wintypes as wt
import os
import subprocess

SW_HIDE = 0
SW_SHOWNOACTIVATE = 4
HWND_TOP = 0

user32 = ctypes.windll.user32
user32.MoveWindow.argtypes = [wt.HWND, ctypes.c_int, ctypes.c_int,
                              ctypes.c_int, ctypes.c_int, wt.BOOL]
user32.ShowWindow.argtypes = [wt.HWND, ctypes.c_int]
user32.IsWindowVisible.argtypes = [wt.HWND]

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


def _offscreen(hwnd):
    rect = wt.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rect))
    w = max(rect.right - rect.left, 100)
    h = max(rect.bottom - rect.top, 100)
    user32.MoveWindow(hwnd, -32000, -32000, w, h, False)


def launch_quiet(args, env=None, cwd=None):
    """启动进程，窗口不出现在用户眼前。

    只把窗口移到屏幕外，不用 `STARTUPINFO.wShowWindow`。实测
    `SW_SHOWNOACTIVATE` 与 `MoveWindow` 组合会让 WebView2 起不来
    （进程活着、窗口句柄在，但调试端口不监听）；单用 MoveWindow 正常。

    移到屏幕外而不是 `SW_HIDE`，是因为 Chromium 对不可见窗口会停绘制，
    测试就拿不到真实画面了。屏幕外的窗口仍算「可见」，渲染不降级。
    """
    proc = subprocess.Popen(args, env=env, cwd=cwd)
    import time
    for _ in range(80):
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
