"""Single-instance guard: a second launch against the same data dir exits 0 without touching files.

Both processes run off-screen through _quiet.launch_quiet with UZLITE_TEST_QUIET=1 so
no focus change or MessageBox can appear while the user is working.
"""
import hashlib
import os
import tempfile
import time
from pathlib import Path

from _quiet import launch_quiet, visible_main_windows, window_rect, user32

EXE = Path(__file__).resolve().parents[1] / 'target/release/uzlite.exe'


def snapshot(directory):
    """Content+metadata fingerprint of every file under a directory."""
    if not directory.exists():
        return {}
    out = {}
    for path in sorted(directory.rglob('*')):
        if path.is_file():
            stat = path.stat()
            out[str(path.relative_to(directory))] = (
                stat.st_size, stat.st_mtime_ns, hashlib.sha256(path.read_bytes()).hexdigest())
    return out


def stop(proc):
    if proc is None or proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.wait(timeout=8)
    except Exception:
        proc.kill()
        proc.wait(timeout=8)


def main():
    assert EXE.is_file(), f'missing release build: {EXE}'
    first = second = None
    with tempfile.TemporaryDirectory(prefix='uz-instance-', ignore_cleanup_errors=True) as temp:
        base = Path(temp)
        env = dict(os.environ, LOCALAPPDATA=str(base), APPDATA=str(base),
                   WEBVIEW2_USER_DATA_FOLDER=str(base/'webview'), UZLITE_TEST_QUIET='1')
        for key in ('UZLITE_DEMO', 'UZLITE_DIAG'):
            env.pop(key, None)
        try:
            first = launch_quiet([str(EXE)], env=env, cwd=str(base))
            # The mutex is taken at the very start of main(); wait for the main
            # window to exist so the first process definitely owns the lock.
            deadline = time.monotonic() + 15
            windows = []
            while time.monotonic() < deadline:
                assert first.poll() is None, f'first instance exited early: {first.returncode}'
                windows = visible_main_windows(first.pid)
                if windows:
                    break
                time.sleep(0.05)
            else:
                raise AssertionError('first instance did not create a visible window')
            time.sleep(0.3)
            # Quiet start: the window must be off-screen and never the foreground window.
            main_hwnd = windows[0]
            left, top, right, bottom = window_rect(main_hwnd)
            assert right <= -1000 or left <= -1000, f'quiet window is on screen: {(left, top, right, bottom)}'
            assert user32.GetForegroundWindow() != main_hwnd, 'quiet window took foreground focus'

            data = base/'UZLite'
            before = snapshot(data)
            started = time.monotonic()
            second = launch_quiet([str(EXE)], env=env, cwd=str(base))
            remaining = max(0.1, 5.0 - (time.monotonic() - started))
            try:
                code = second.wait(timeout=remaining)
            except Exception:
                raise AssertionError('second instance did not exit within 5 seconds')
            elapsed = time.monotonic() - started
            assert code == 0, f'second instance exited with {code}'
            assert elapsed <= 5.0, elapsed
            assert first.poll() is None, 'first instance must keep running'
            assert snapshot(data) == before, 'second instance must not write any file'
            print(f'PASS single instance: second launch exited 0 in {elapsed:.2f}s; '
                  f'first stayed alive; data dir untouched')
        finally:
            stop(second)
            stop(first)
            # Give WebView2 children a moment to exit before the temp dir is removed.
            time.sleep(0.5)


if __name__ == '__main__':
    main()
