//! ほかのアプリとのやり取り。クリップボード、ドラッグ、プロパティ、スタートメニュー。
//! ここではファイルに手を加えない（ops.rs の仕事）。
use std::path::{Path, PathBuf};

#[cfg(windows)]
mod os {
    use super::*;
    use std::cell::{Cell, RefCell};
    use windows::core::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::*;
    use windows::Win32::System::Ole::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    struct Clip;
    impl Clip {
        /// ほかのアプリが使っている一瞬は待つ
        fn open() -> Option<Clip> {
            (0..20).find_map(|_| unsafe {
                OpenClipboard(None).is_ok().then_some(Clip).or_else(|| {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    None
                })
            })
        }
    }
    impl Drop for Clip {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }
    fn effect() -> u32 {
        unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
    }
    unsafe fn put(format: u32, b: &[u8]) -> Result<()> {
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
            let p = GlobalLock(h) as *mut u8;
            if p.is_null() {
                return Err(Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
            let _ = GlobalUnlock(h);
            // 渡したあとの後片付けは、Windowsがする
            SetClipboardData(format, Some(HANDLE(h.0)))?;
            Ok(())
        }
    }
    /// エクスプローラーに貼り付けられる形で入れる
    pub fn copy(items: &[PathBuf], cut: bool) -> bool {
        use std::os::windows::ffi::OsStrExt;
        let Some(_c) = Clip::open() else { return false };
        let head = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
        let mut b = unsafe { std::slice::from_raw_parts(&head as *const _ as *const u8, size_of::<DROPFILES>()) }.to_vec();
        for p in items {
            b.extend(p.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes));
        }
        b.extend([0, 0]);
        let e = if cut { DROPEFFECT_MOVE.0 } else { DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0 };
        unsafe { EmptyClipboard().is_ok() && put(CF_HDROP.0 as u32, &b).is_ok() && put(effect(), &e.to_le_bytes()).is_ok() }
    }
    /// 入っているファイルと、切り取りかどうか
    pub fn paste() -> Option<(Vec<PathBuf>, bool)> {
        use std::os::windows::ffi::OsStringExt;
        let _c = Clip::open()?;
        unsafe {
            let h = HDROP(GetClipboardData(CF_HDROP.0 as u32).ok()?.0);
            let n = DragQueryFileW(h, u32::MAX, None);
            let v: Vec<PathBuf> = (0..n).map(|i| {
                let mut b = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
                let k = DragQueryFileW(h, i, Some(&mut b)) as usize;
                std::ffi::OsString::from_wide(&b[..k]).into()
            }).collect();
            let mut cut = false;
            if let Ok(e) = GetClipboardData(effect()) {
                let g = HGLOBAL(e.0);
                let p = GlobalLock(g) as *const u32;
                if !p.is_null() {
                    cut = GlobalSize(g) >= 4 && p.read_unaligned() & DROPEFFECT_MOVE.0 != 0 && p.read_unaligned() & DROPEFFECT_COPY.0 == 0;
                    let _ = GlobalUnlock(g);
                }
            }
            (!v.is_empty()).then_some((v, cut))
        }
    }
    pub fn forget() {
        if let Some(_c) = Clip::open() {
            unsafe {
                let _ = EmptyClipboard();
            }
        }
    }
    /// 文字の入っていないクリップボードでは、画面の部品が Ctrl+V を教えてくれないので、キーを直接見る
    pub fn paste_key() -> bool {
        thread_local!(static WAS: Cell<bool> = const { Cell::new(false) });
        unsafe {
            let now = GetKeyState(0x11) < 0 && GetKeyState(0x56) < 0 && GetKeyState(0x12) >= 0;
            now && !WAS.replace(now) || { WAS.set(now); false }
        }
    }

    thread_local! {
        static HELPER: Cell<isize> = const { Cell::new(0) };
        static LOAD: RefCell<(Vec<PathBuf>, isize)> = const { RefCell::new((vec![], 0)) };
    }
    unsafe extern "system" fn helper(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe {
            if m == WM_APP {
                let (items, owner) = LOAD.take();
                let _ = carry(&items, HWND(owner as _));
                // ボタンを離したことが窓に伝わっていないので、教える
                let _ = PostMessageW(Some(HWND(owner as _)), WM_LBUTTONUP, WPARAM(0), LPARAM(0xffff_ffff_u32 as isize));
                return LRESULT(0);
            }
            DefWindowProcW(h, m, w, l)
        }
    }
    unsafe fn carry(items: &[PathBuf], owner: HWND) -> Result<()> {
        unsafe {
            let ids: Vec<_> = items.iter().filter_map(|p| {
                let mut id = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(p.as_os_str()), None, &mut id, 0, None).ok().filter(|_| !id.is_null()).map(|_| id)
            }).collect();
            let list: Vec<_> = ids.iter().map(|p| *p as *const _).collect();
            let r = SHCreateShellItemArrayFromIDLists(&list).and_then(|a| a.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)).and_then(|d| SHDoDragDrop(Some(owner), &d, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK));
            ids.iter().for_each(|p| CoTaskMemFree(Some(*p as _)));
            r.map(|_| ())
        }
    }
    /// ほかのアプリへのドラッグを始める。すぐ戻る
    pub fn drag(items: Vec<PathBuf>, owner: isize) {
        unsafe {
            if HELPER.get() == 0 {
                let Ok(i) = GetModuleHandleW(None) else { return };
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(helper), hInstance: i.into(), lpszClassName: w!("SuisuiHelper"), ..Default::default() });
                let h = CreateWindowExW(Default::default(), w!("SuisuiHelper"), w!(""), Default::default(), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(i.into()), None);
                HELPER.set(h.map_or(0, |h| h.0 as isize));
            }
            if HELPER.get() != 0 {
                LOAD.set((items, owner));
                let _ = PostMessageW(Some(HWND(HELPER.get() as _)), WM_APP, WPARAM(0), LPARAM(0));
            }
        }
    }
    /// マウスの場所（窓の中のピクセル）
    pub fn cursor(owner: isize) -> Option<(f32, f32)> {
        let mut p = POINT::default();
        unsafe { (GetCursorPos(&mut p).is_ok() && ScreenToClient(HWND(owner as _), &mut p).as_bool()).then_some((p.x as f32, p.y as f32)) }
    }
    pub fn properties(p: &Path, owner: isize) {
        unsafe {
            let _ = SHObjectProperties(Some(HWND(owner as _)), SHOP_FILEPATH, &HSTRING::from(p.as_os_str()), PCWSTR::null());
        }
    }
    /// スタートメニューに出るようにする
    pub fn shortcut() {
        let make = || -> Result<()> {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let me = std::env::current_exe().unwrap_or_default();
                let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                l.SetPath(&HSTRING::from(me.as_os_str()))?;
                let to = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs\すいすい.lnk");
                l.cast::<IPersistFile>()?.Save(&HSTRING::from(to.as_os_str()), true)
            }
        };
        let _ = make();
        // 前のアイコンを覚えたままにならないように、exeが変わったことを知らせる
        if let Ok(me) = std::env::current_exe() {
            unsafe { SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW | SHCNF_FLUSHNOWAIT, Some(HSTRING::from(me.as_os_str()).as_ptr() as _), None) };
        }
    }
}

#[cfg(not(windows))]
mod os {
    use super::*;
    use std::sync::Mutex;
    static CLIP: Mutex<Option<(Vec<PathBuf>, bool)>> = Mutex::new(None);
    pub fn copy(items: &[PathBuf], cut: bool) -> bool {
        *CLIP.lock().unwrap() = Some((items.to_vec(), cut));
        true
    }
    pub fn paste() -> Option<(Vec<PathBuf>, bool)> {
        CLIP.lock().unwrap().clone()
    }
    pub fn forget() {
        *CLIP.lock().unwrap() = None;
    }
    pub fn paste_key() -> bool {
        false
    }
    pub fn drag(items: Vec<PathBuf>, _: isize) {
        eprintln!("drag {items:?}");
    }
    pub fn cursor(_: isize) -> Option<(f32, f32)> {
        None
    }
    pub fn properties(p: &Path, _: isize) {
        eprintln!("properties {}", p.display());
    }
    pub fn shortcut() {}
}
pub use os::*;

/// 作ったときのフォルダーに update.bat があれば、画面から更新できる
pub fn updater() -> Option<PathBuf> {
    Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("update.bat")).filter(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipboard() {
        let v: Vec<PathBuf> = vec![std::env::temp_dir().join("日本語 メモ.txt"), std::env::temp_dir()];
        for cut in [false, true] {
            assert!(copy(&v, cut));
            assert_eq!(paste(), Some((v.clone(), cut)));
        }
        forget();
        assert_eq!(paste(), None);
    }
}
