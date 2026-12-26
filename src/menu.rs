//! ほかのアプリが足した右クリックの項目（7-Zip、送る、プログラムから開く など）を出す。
//!
//! 項目はほかのアプリの部品なので、すいすいの中には読み込まない。別の小さなプロセス（`suisui.exe --menu`）で出し、
//! そちらが落ちても、すいすいは無事でいられるようにする。
//! 消す、名前を変える、切り取る、コピーは、選ばれても向こうではやらず、すいすいに返す（元に戻せるように）。
use std::path::PathBuf;

/// 出して、すいすい側でやることがあれば知らせる。delete / rename / cut / copy / done / 空（途中で落ちた）
#[cfg(windows)]
pub fn open(items: Vec<PathBuf>, dir: PathBuf, tell: impl Fn(String) + Send + 'static) {
    use std::io::{BufRead, Write};
    use std::os::windows::ffi::OsStrExt;
    use std::process::{Command, Stdio};
    let mut p = windows::Win32::Foundation::POINT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p);
    }
    std::thread::spawn(move || {
        let go = || -> std::io::Result<String> {
            let mut c = Command::new(std::env::current_exe()?).arg("--menu").arg(p.x.to_string()).arg(p.y.to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
            unsafe {
                // これがないと、よそを押してもメニューが閉じない
                let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(c.id());
            }
            let mut b = vec![];
            for p in std::iter::once(&dir).chain(&items) {
                b.extend(p.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes));
            }
            if let Some(mut i) = c.stdin.take() {
                i.write_all(&b)?;
            }
            let mut s = String::new();
            if let Some(o) = c.stdout.take() {
                std::io::BufReader::new(o).read_line(&mut s)?;
            }
            Ok(s.trim().to_string())
        };
        tell(go().unwrap_or_default());
    });
}
#[cfg(not(windows))]
pub fn open(items: Vec<PathBuf>, dir: PathBuf, tell: impl Fn(String) + Send + 'static) {
    eprintln!("menu {} {items:?}", dir.display());
    tell("done".into());
}

#[cfg(windows)]
pub use os::child;
#[cfg(not(windows))]
pub fn child(_: i32, _: i32) {}

#[cfg(windows)]
mod os {
    use super::*;
    use std::cell::RefCell;
    use std::io::{Read, Write};
    use std::os::windows::ffi::OsStringExt;
    use std::path::Path;
    use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
    use std::time::{Duration, Instant};
    use windows::core::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Ole::OleInitialize;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::HiDpi::*;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    thread_local!(static MENU: RefCell<Option<IContextMenu>> = const { RefCell::new(None) });
    unsafe extern "system" fn wnd(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe {
            if matches!(m, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
                // 絵の付いた項目や、開いてから作られる中の項目（送る など）のため
                let c = MENU.with(|c| c.try_borrow().ok().and_then(|c| c.clone()));
                if let Some(c) = c {
                    if let Ok(c) = c.cast::<IContextMenu3>() {
                        let mut r = LRESULT(0);
                        if c.HandleMenuMsg2(m, w, l, Some(&mut r)).is_ok() {
                            return if m == WM_INITMENUPOPUP { LRESULT(0) } else { r };
                        }
                    } else if let Ok(c) = c.cast::<IContextMenu2>() {
                        if c.HandleMenuMsg(m, w, l).is_ok() {
                            return LRESULT((m != WM_INITMENUPOPUP) as isize);
                        }
                    }
                }
            }
            DefWindowProcW(h, m, w, l)
        }
    }
    unsafe extern "system" fn seen(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == GetCurrentProcessId() && IsWindowVisible(h).as_bool() {
                *(l.0 as *mut bool) = true;
            }
            true.into()
        }
    }
    fn say(s: &str) {
        let mut o = std::io::stdout();
        let _ = writeln!(o, "{s}");
        let _ = o.flush();
    }
    unsafe fn ask(items: &[PathBuf], dir: &Path, h: HWND) -> Result<IContextMenu> {
        unsafe {
            if items.is_empty() {
                let i: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(dir.as_os_str()), None)?;
                let f: IShellFolder = i.BindToHandler(None, &BHID_SFObject)?;
                return f.CreateViewObject(h);
            }
            let ids: Vec<_> = items.iter().filter_map(|p| {
                let mut id = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(p.as_os_str()), None, &mut id, 0, None).ok().filter(|_| !id.is_null()).map(|_| id as *const _)
            }).collect();
            SHCreateShellItemArrayFromIDLists(&ids)?.BindToHandler(None, &BHID_SFUIObject)
        }
    }
    pub fn child(x: i32, y: i32) {
        let mut b = vec![];
        let _ = std::io::stdin().read_to_end(&mut b);
        let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let mut v: Vec<PathBuf> = w.split(|c| *c == 0).filter(|s| !s.is_empty()).map(|s| std::ffi::OsString::from_wide(s).into()).collect();
        if v.is_empty() {
            return;
        }
        let dir = v.remove(0);
        if let Err(e) = unsafe { show(&v, &dir, x, y) } {
            say(&format!("error {}", e.message()));
        }
    }
    unsafe fn show(items: &[PathBuf], dir: &Path, x: i32, y: i32) -> Result<()> {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            OleInitialize(None)?;
            // 項目が裏で始めた仕事を数える。終わるまで、このプロセスを残しておく
            static LIVE: AtomicI32 = AtomicI32::new(0);
            let mut hold = None;
            if SHCreateThreadRef(LIVE.as_ptr(), &mut hold).is_ok() {
                let _ = SHSetThreadRef(hold.as_ref());
                SHSetInstanceExplorer(hold.as_ref());
            }
            let me = GetModuleHandleW(None)?;
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wnd), hInstance: me.into(), lpszClassName: w!("SuisuiMenu"), ..Default::default() });
            let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("SuisuiMenu"), w!("すいすい"), WS_POPUP, x, y, 0, 0, None, None, Some(me.into()), None)?;
            let calm = LIVE.load(SeqCst);
            let c = ask(items, dir, h)?;
            let m = CreatePopupMenu()?;
            c.QueryContextMenu(m, 0, 1, 0x7fff, CMF_NORMAL | CMF_EXPLORE | CMF_CANRENAME).ok()?;
            MENU.set(Some(c.clone()));
            let _ = ShowWindow(h, SW_SHOWNA);
            let _ = SetForegroundWindow(h);
            let n = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, x, y, h, None).0;
            let _ = ShowWindow(h, SW_HIDE);
            if n > 0 {
                let id = n as usize - 1;
                let mut b = [0u16; 128];
                let verb = c.GetCommandString(id, GCS_VERBW, None, PSTR(b.as_mut_ptr() as _), 128).map(|_| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]).to_lowercase()).unwrap_or_default();
                if !items.is_empty() && matches!(verb.as_str(), "delete" | "rename" | "cut" | "copy") {
                    say(&verb);
                    return Ok(());
                }
                let wdir = HSTRING::from(dir.as_os_str());
                let mut i = CMINVOKECOMMANDINFOEX { cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32, fMask: 0x4000 | 0x2000_0000, hwnd: h, nShow: SW_SHOWNORMAL.0, lpDirectoryW: PCWSTR(wdir.as_ptr()), ptInvoke: POINT { x, y }, ..Default::default() };
                i.lpVerb = PCSTR(id as *const u8);
                i.lpVerbW = PCWSTR(id as *const u16);
                let r = c.InvokeCommand(&i as *const _ as *const CMINVOKECOMMANDINFO);
                say(match r {
                    Err(e) if !matches!(e.code().0 as u32, 0x8007_04c7 | 0x8000_4004 | 0x8027_0000) => format!("error {}", e.message()),
                    _ => "done".into(),
                }.as_str());
            } else {
                say("done");
            }
            MENU.set(None);
            let mut idle = Instant::now();
            while n > 0 && idle.elapsed() < Duration::from_secs(3) {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                let mut open = false;
                let _ = EnumWindows(Some(seen), LPARAM(&mut open as *mut _ as isize));
                if open || LIVE.load(SeqCst) > calm {
                    idle = Instant::now();
                }
                MsgWaitForMultipleObjects(None, false, 50, QS_ALLINPUT);
            }
            // 残っている部品の片付けで落ちないように、すぐ終わる
            std::process::exit(0);
        }
    }
}
