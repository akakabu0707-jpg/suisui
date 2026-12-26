from lib import *
d = r'C:\ためし'; os.makedirs(d+r'\中', exist_ok=True)
for i in range(30): open(d+f'\\カット{i:02}.txt', 'w').write('x'*100)
mini(); subprocess.run([EXE, '--take']); time.sleep(1)
sh = ctypes.windll.shell32; ctypes.windll.ole32.CoInitialize(None)
sh.ILCreateFromPathW.restype = ctypes.c_void_p; sh.ILCreateFromPathW.argtypes = [ctypes.c_wchar_p]
sh.SHOpenFolderAndSelectItems.argtypes = [ctypes.c_void_p, wintypes.UINT, ctypes.c_void_p, wintypes.DWORD]
def ask(p, what, pic=False):
    t = time.time(); r = sh.SHOpenFolderAndSelectItems(sh.ILCreateFromPathW(p), 0, None, 0)
    print(what, hex(r & 0xffffffff), '%.1f秒' % (time.time()-t)); time.sleep(2.5); print('  ', [w[1] for w in wins() if 'すいすい' in w[1] or w[0] == 'CabinetWClass'])
    if pic: shot(what)
ask(d+r'\カット23.txt', '1回目'); ask(d+r'\カット03.txt', '同じフォルダーで2回目', True)
ask(r'C:\Windows\notepad.exe', '別のフォルダー', True); ask(d+r'\中', 'フォルダーを選ぶ'); ask(r'C:\ためし', 'ドライブの直下', True)
for w in wins():
    if 'すいすい' in w[1]: u.PostMessageW(w[4], 16, 0, 0)
time.sleep(2); print('閉じたあと', procs('suisui.exe')); ask(d+r'\カット11.txt', '閉じたあと'); kill('suisui.exe')
ask(d+r'\カット11.txt', '無理やり終わらせたあと')
subprocess.Popen('explorer.exe /select,"'+d+'\\カット05.txt"'); time.sleep(4); print('explorer /select', [w[1] for w in wins() if 'すいすい' in w[1] or w[0] == 'CabinetWClass'])
for w in wins():
    if w[0] == 'CabinetWClass': u.PostMessageW(w[4], 16, 0, 0)
time.sleep(1); x0, y0, *_ = place(); u.SetForegroundWindow(next(w[4] for w in wins() if 'すいすい' in w[1])); time.sleep(.5)
key(0x24, wait=1)
fx, fy = x0+330, y0+31+56+28+34+17+8
def more(ch):
    u.keybd_event(16, 0, 0, 0); click(fx, fy, right=True, wait=2.5); u.keybd_event(16, 0, 2, 0); time.sleep(.2); key(ch, wait=3)
more(0x53); print('ショートカット', [f for f in os.listdir(d) if f.endswith('.lnk')]); shot('ショートカットを作ったあと')
key(0x24); more(0x44); print('消す', os.path.exists(d+r'\カット00.txt')); shot('消したあと'); key(0x11, 0x5A, wait=2.5); print('Ctrl+Zで戻る', os.path.exists(d+r'\カット00.txt'))
time.sleep(3); print('残ったプロセス', procs('suisui.exe'))
kill('suisui.exe'); subprocess.run([EXE, '--give-back']); time.sleep(1); ask(d+r'\カット11.txt', 'やめたあと')
