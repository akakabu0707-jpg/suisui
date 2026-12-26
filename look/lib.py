import ctypes, time, subprocess, base64, io, sys, os
from ctypes import wintypes
from PIL import ImageGrab
u = ctypes.windll.user32; u.SetProcessDPIAware()
W, H = u.GetSystemMetrics(0), u.GetSystemMetrics(1)
SHOT = [0]
def shot(what=''):
    n = SHOT[0]; SHOT[0] += 1
    im = ImageGrab.grab().convert('RGB'); b = io.BytesIO(); im.save(b, 'JPEG', quality=80)
    t = base64.b64encode(b.getvalue()).decode(); print('絵', n, what)
    for i in range(0, len(t), 4000): print('IMG', n, t[i:i+4000])
def move(x, y): u.SetCursorPos(int(x), int(y)); time.sleep(.25)
def click(x, y, right=False, wait=1, n=1):
    move(x, y); d, e = (8, 16) if right else (2, 4)
    for _ in range(n): u.mouse_event(d, 0, 0, 0, 0); time.sleep(.05); u.mouse_event(e, 0, 0, 0, 0); time.sleep(.05)
    time.sleep(wait)
def key(*ks, wait=.4):
    for k in ks: u.keybd_event(k, 0, 0, 0)
    time.sleep(.05)
    for k in reversed(ks): u.keybd_event(k, 0, 2, 0)
    time.sleep(wait)
def wins():
    out = []
    @ctypes.WINFUNCTYPE(ctypes.c_bool, wintypes.HWND, wintypes.LPARAM)
    def f(h, l):
        if u.IsWindowVisible(h):
            a, b = ctypes.create_unicode_buffer(200), ctypes.create_unicode_buffer(200); u.GetWindowTextW(h, a, 200); u.GetClassNameW(h, b, 200)
            p = wintypes.DWORD(); u.GetWindowThreadProcessId(h, ctypes.byref(p))
            r = wintypes.RECT(); u.GetWindowRect(h, ctypes.byref(r)); out.append((b.value, a.value, p.value, (r.left, r.top, r.right, r.bottom), h))
        return True
    u.EnumWindows(f, 0); return out
def show(t):
    print(t)
    for w in wins():
        if w[0] not in ('Shell_TrayWnd', 'Progman', 'WorkerW', 'CASCADIA_HOSTING_WINDOW_CLASS', 'Windows.UI.Core.CoreWindow'): print('  窓', w[0], '/', w[1], w[3])
def procs(n): return subprocess.run(['tasklist', '/fi', f'imagename eq {n}'], capture_output=True, text=True, errors='replace').stdout.count(n)
def kill(n): subprocess.run(['taskkill', '/f', '/im', n], capture_output=True); time.sleep(.7)
def mini():
    for w in wins():
        if w[0] == 'CASCADIA_HOSTING_WINDOW_CLASS': u.ShowWindow(w[4], 6)
    time.sleep(.5)
EXE = os.path.abspath(r'target\release\suisui.exe')
def place():
    r = next(w[3] for w in wins() if 'すいすい' in w[1]); return r
