//! ほかのアプリの「ファイルの場所を表示」に答える。
//!
//! アプリはWindowsに「このフォルダーを開いて、このファイルを選んで」と頼む。Windowsはフォルダーを開いたあと、
//! 開いた窓の一覧（IShellWindows）を探して、その窓に「これを選んで」と伝える。
//! すいすいもその一覧に載って、選ぶものを受け取る。載っていないと、頼んだアプリを20秒ほど待たせてしまう。
use crate::files::{Msg, Wake};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

static STOP: AtomicBool = AtomicBool::new(false);
static ON: AtomicUsize = AtomicUsize::new(0);
/// 一覧から外れるのを待つ。終わるときに呼ぶ
pub fn stop() {
    STOP.store(true, SeqCst);
    for _ in 0..60 {
        if ON.load(SeqCst) == 0 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// `at` は今開いているフォルダー。変わったら一覧のほうも直す
#[cfg(windows)]
pub fn listen(window: isize, at: Arc<Mutex<PathBuf>>, tx: Sender<Msg>, wake: Wake) {
    if window == 0 || !crate::claim::on(crate::claim::What::Folders) {
        return;
    }
    ON.fetch_add(1, SeqCst);
    std::thread::spawn(move || {
        let _ = os::run(window, at, tx, wake);
        ON.fetch_sub(1, SeqCst);
    });
}
#[cfg(not(windows))]
pub fn listen(_: isize, _: Arc<Mutex<PathBuf>>, _: Sender<Msg>, _: Wake) {
    let _ = &ON;
}

#[cfg(windows)]
#[allow(non_snake_case)]
mod os {
    use super::*;
    use std::cell::Cell;
    use std::ffi::c_void;
    use windows::core::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Ole::*;
    use windows::Win32::System::Variant::*;
    use windows::Win32::UI::Controls::{LPFNSVADDPROPSHEETPAGE, TBBUTTON};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// 一覧に載せる「窓」。選ぶこと以外は何もしない
    #[implement(IWebBrowserApp, IServiceProvider, IShellBrowser, IShellView)]
    struct Window {
        hwnd: HWND,
        at: Arc<Mutex<PathBuf>>,
        tx: Sender<Msg>,
        wake: Wake,
    }
    impl IDispatch_Impl for Window_Impl {
        fn GetTypeInfoCount(&self) -> Result<u32> {
            Ok(0)
        }
        fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
            Err(E_NOTIMPL.into())
        }
        fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
            Err(DISP_E_UNKNOWNNAME.into())
        }
        fn Invoke(&self, _: i32, _: *const GUID, _: u32, _: DISPATCH_FLAGS, _: *const DISPPARAMS, _: *mut VARIANT, _: *mut EXCEPINFO, _: *mut u32) -> Result<()> {
            Err(DISP_E_MEMBERNOTFOUND.into())
        }
    }
    impl IWebBrowser_Impl for Window_Impl {
        fn GoBack(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn GoForward(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn GoHome(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn GoSearch(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Navigate(&self, _: &BSTR, _: *const VARIANT, _: *const VARIANT, _: *const VARIANT, _: *const VARIANT) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Refresh(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Refresh2(&self, _: *const VARIANT) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Stop(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Application(&self) -> Result<IDispatch> {
            Err(E_NOTIMPL.into())
        }
        fn Parent(&self) -> Result<IDispatch> {
            Err(E_NOTIMPL.into())
        }
        fn Container(&self) -> Result<IDispatch> {
            Err(E_NOTIMPL.into())
        }
        fn Document(&self) -> Result<IDispatch> {
            // 中身の部品も、この部品が兼ねる。ここから IShellView をたどって「選んで」と言ってくる
            let me: IWebBrowserApp = self.to_interface();
            me.cast()
        }
        fn TopLevelContainer(&self) -> Result<VARIANT_BOOL> {
            Ok(VARIANT_TRUE)
        }
        fn Type(&self) -> Result<BSTR> {
            Err(E_NOTIMPL.into())
        }
        fn Left(&self) -> Result<i32> {
            Err(E_NOTIMPL.into())
        }
        fn SetLeft(&self, _: i32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Top(&self) -> Result<i32> {
            Err(E_NOTIMPL.into())
        }
        fn SetTop(&self, _: i32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Width(&self) -> Result<i32> {
            Err(E_NOTIMPL.into())
        }
        fn SetWidth(&self, _: i32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Height(&self) -> Result<i32> {
            Err(E_NOTIMPL.into())
        }
        fn SetHeight(&self, _: i32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn LocationName(&self) -> Result<BSTR> {
            Err(E_NOTIMPL.into())
        }
        fn LocationURL(&self) -> Result<BSTR> {
            Err(E_NOTIMPL.into())
        }
        fn Busy(&self) -> Result<VARIANT_BOOL> {
            Ok(VARIANT_FALSE)
        }
    }
    impl IWebBrowserApp_Impl for Window_Impl {
        fn Quit(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn ClientToWindow(&self, _: *mut i32, _: *mut i32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn PutProperty(&self, _: &BSTR, _: &VARIANT) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn GetProperty(&self, _: &BSTR) -> Result<VARIANT> {
            Err(E_NOTIMPL.into())
        }
        fn Name(&self) -> Result<BSTR> {
            Ok("すいすい".into())
        }
        fn HWND(&self) -> Result<SHANDLE_PTR> {
            Ok(SHANDLE_PTR(self.hwnd.0 as _))
        }
        fn FullName(&self) -> Result<BSTR> {
            Err(E_NOTIMPL.into())
        }
        fn Path(&self) -> Result<BSTR> {
            Err(E_NOTIMPL.into())
        }
        fn Visible(&self) -> Result<VARIANT_BOOL> {
            Ok(VARIANT_TRUE)
        }
        fn SetVisible(&self, _: VARIANT_BOOL) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn StatusBar(&self) -> Result<VARIANT_BOOL> {
            Err(E_NOTIMPL.into())
        }
        fn SetStatusBar(&self, _: VARIANT_BOOL) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn StatusText(&self) -> Result<BSTR> {
            Err(E_NOTIMPL.into())
        }
        fn SetStatusText(&self, _: &BSTR) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn ToolBar(&self) -> Result<i32> {
            Err(E_NOTIMPL.into())
        }
        fn SetToolBar(&self, _: i32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn MenuBar(&self) -> Result<VARIANT_BOOL> {
            Err(E_NOTIMPL.into())
        }
        fn SetMenuBar(&self, _: VARIANT_BOOL) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn FullScreen(&self) -> Result<VARIANT_BOOL> {
            Err(E_NOTIMPL.into())
        }
        fn SetFullScreen(&self, _: VARIANT_BOOL) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
    }
    impl IServiceProvider_Impl for Window_Impl {
        fn QueryService(&self, _: *const GUID, riid: *const GUID, out: *mut *mut c_void) -> Result<()> {
            let me: IUnknown = self.to_interface();
            unsafe { me.query(riid, out).ok() }
        }
    }
    impl IOleWindow_Impl for Window_Impl {
        fn GetWindow(&self) -> Result<HWND> {
            Ok(self.hwnd)
        }
        fn ContextSensitiveHelp(&self, _: BOOL) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
    }
    impl IShellBrowser_Impl for Window_Impl {
        fn InsertMenusSB(&self, _: HMENU, _: *mut OLEMENUGROUPWIDTHS) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn SetMenuSB(&self, _: HMENU, _: isize, _: HWND) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn RemoveMenusSB(&self, _: HMENU) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn SetStatusTextSB(&self, _: &PCWSTR) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn EnableModelessSB(&self, _: BOOL) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn TranslateAcceleratorSB(&self, _: *const MSG, _: u16) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn BrowseObject(&self, _: *const ITEMIDLIST, _: u32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn GetViewStateStream(&self, _: u32) -> Result<IStream> {
            Err(E_NOTIMPL.into())
        }
        fn GetControlWindow(&self, _: u32) -> Result<HWND> {
            Err(E_NOTIMPL.into())
        }
        fn SendControlMsg(&self, _: u32, _: u32, _: WPARAM, _: LPARAM, _: *mut LRESULT) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn QueryActiveShellView(&self) -> Result<IShellView> {
            Ok(self.to_interface())
        }
        fn OnViewWindowActive(&self, _: Ref<IShellView>) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn SetToolbarItems(&self, _: *const TBBUTTON, _: u32, _: u32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
    }
    impl IShellView_Impl for Window_Impl {
        fn TranslateAccelerator(&self, _: *const MSG) -> HRESULT {
            E_NOTIMPL
        }
        fn EnableModeless(&self, _: BOOL) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn UIActivate(&self, _: u32) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn Refresh(&self) -> Result<()> {
            Ok(())
        }
        fn CreateViewWindow(&self, _: Ref<IShellView>, _: *const FOLDERSETTINGS, _: Ref<IShellBrowser>, _: *const RECT) -> Result<HWND> {
            Err(E_NOTIMPL.into())
        }
        fn DestroyViewWindow(&self) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn GetCurrentInfo(&self) -> Result<FOLDERSETTINGS> {
            Err(E_NOTIMPL.into())
        }
        fn AddPropertySheetPages(&self, _: u32, _: LPFNSVADDPROPSHEETPAGE, _: LPARAM) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
        fn SaveViewState(&self) -> Result<()> {
            Ok(())
        }
        fn SelectItem(&self, item: *const ITEMIDLIST, flags: u32) -> Result<()> {
            // 1: 選ぶ、4: ほかは選ばない
            if item.is_null() || flags & 1 == 0 {
                return Ok(());
            }
            let dir = self.at.lock().map(|d| d.clone()).unwrap_or_default();
            unsafe {
                if let Some(d) = Id::new(&dir) {
                    let all = ILCombine(Some(d.0), Some(item));
                    if !all.is_null() {
                        let mut b = [0u16; 1024];
                        if SHGetPathFromIDListEx(all, &mut b, GPFIDL_DEFAULT).as_bool() {
                            let n = b.iter().position(|c| *c == 0).unwrap_or(0);
                            let _ = self.tx.send(Msg::Select(String::from_utf16_lossy(&b[..n]).into(), flags & 4 != 0));
                            (self.wake)();
                        }
                        ILFree(Some(all));
                    }
                }
            }
            Ok(())
        }
        fn GetItemObject(&self, _: &_SVGIO, _: *const GUID, _: *mut *mut c_void) -> Result<()> {
            Err(E_NOTIMPL.into())
        }
    }

    struct Id(*mut ITEMIDLIST);
    impl Id {
        fn new(p: &std::path::Path) -> Option<Id> {
            let mut id = std::ptr::null_mut();
            unsafe { SHParseDisplayName(&HSTRING::from(p.as_os_str()), None, &mut id, 0, None) }.ok()?;
            (!id.is_null()).then_some(Id(id))
        }
        fn variant(&self) -> Result<VARIANT> {
            unsafe { InitVariantFromBuffer(self.0 as _, ILGetSize(Some(self.0))) }
        }
    }
    impl Drop for Id {
        fn drop(&mut self) {
            unsafe { ILFree(Some(self.0)) }
        }
    }

    pub fn run(window: isize, at: Arc<Mutex<PathBuf>>, tx: Sender<Msg>, wake: Wake) -> Result<()> {
        unsafe {
            OleInitialize(None)?;
            let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
            let me: IWebBrowserApp = Window { hwnd: HWND(window as _), at: at.clone(), tx, wake }.into();
            // 先に「この場所の窓がもうすぐ開く」と知らせてから、窓そのものを載せる。片方だけでは見つけてもらえない
            let first = at.lock().map(|d| d.clone()).unwrap_or_default();
            if let Some(v) = Id::new(&first).and_then(|i| i.variant().ok()) {
                let _ = all.RegisterPending(GetWindowThreadProcessId(HWND(window as _), None) as i32, &v, &VARIANT::default(), SWC_BROWSER);
            }
            let cookie = all.Register(&me, window as i32, SWC_BROWSER)?;
            let now = Cell::new(None::<PathBuf>);
            let go = || {
                let d = at.lock().map(|d| d.clone()).unwrap_or_default();
                if now.take() != Some(d.clone()) {
                    if let Some(v) = Id::new(&d).and_then(|i| i.variant().ok()) {
                        let _ = all.OnNavigate(cookie, &v);
                    }
                }
                now.set(Some(d));
            };
            go();
            while !STOP.load(SeqCst) {
                MsgWaitForMultipleObjects(None, false, 200, QS_ALLINPUT);
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                go();
            }
            let _ = all.Revoke(cookie);
            Ok(())
        }
    }
}
