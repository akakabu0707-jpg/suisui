//! Windowsに頼むこと。開く、エクスプローラーで見せる、ドライブの一覧、時刻。
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub struct Flags {
    pub dir: bool,
    pub hidden: bool,
    pub cloud: bool,
}
#[derive(Clone)]
pub struct Drive {
    pub path: PathBuf,
    pub name: String,
    pub used: Option<(u64, u64)>,
}
/// 年 月 日 時 分
pub type Local = (i64, u32, u32, u32, u32);

#[cfg(windows)]
mod os {
    use super::*;
    use std::os::windows::{ffi::OsStrExt, fs::MetadataExt, process::CommandExt};
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::Storage::FileSystem::*;
    use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
    use windows_sys::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain([0]).collect()
    }
    pub fn flags(_: &str, m: Option<&Metadata>) -> Flags {
        let a = m.map_or(0, |m| m.file_attributes());
        Flags {
            dir: a & FILE_ATTRIBUTE_DIRECTORY != 0,
            hidden: a & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0,
            cloud: a & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN) != 0,
        }
    }
    pub fn open(p: &Path) {
        let p = p.to_path_buf();
        std::thread::spawn(move || unsafe {
            CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
            let dir = p.parent().map(|d| wide(d.as_os_str()));
            ShellExecuteW(std::ptr::null_mut(), std::ptr::null(), wide(p.as_os_str()).as_ptr(), std::ptr::null(), dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()), SW_SHOWNORMAL);
        });
    }
    /// 「プログラムから開く」の窓
    pub fn open_with(p: &Path) {
        let p = p.to_path_buf();
        std::thread::spawn(move || unsafe {
            CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
            ShellExecuteW(std::ptr::null_mut(), wide("openas".as_ref()).as_ptr(), wide(p.as_os_str()).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
        });
    }
    pub fn reveal(p: &Path) {
        // ファイル名に「"」は使えないので、これで必ず1つの引数になる
        let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
    }
    pub fn drives() -> Vec<Drive> {
        unsafe {
            SetErrorMode(SEM_FAILCRITICALERRORS);
            let mask = GetLogicalDrives();
            (0..26u8).filter(|i| mask >> i & 1 != 0).map(|i| {
                let letter = (b'A' + i) as char;
                let root = format!("{letter}:\\");
                let w: Vec<u16> = root.encode_utf16().chain([0]).collect();
                let mut label = [0u16; 128];
                let ok = GetVolumeInformationW(w.as_ptr(), label.as_mut_ptr(), 128, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0);
                let n = label.iter().position(|c| *c == 0).unwrap_or(0);
                let label = String::from_utf16_lossy(&label[..n]);
                let (mut total, mut free) = (0u64, 0u64);
                let has = GetDiskFreeSpaceExW(w.as_ptr(), std::ptr::null_mut(), &mut total, &mut free);
                Drive {
                    path: root.into(),
                    name: if ok != 0 && !label.is_empty() { format!("{label} ({letter}:)") } else { format!("ドライブ ({letter}:)") },
                    used: (has != 0 && total > 0).then(|| (total - free.min(total), total)),
                }
            }).collect()
        }
    }
    pub fn local(t: SystemTime) -> Option<Local> {
        // Windowsの時刻は1601年から100ナノ秒ずつ数える
        let d = t.duration_since(SystemTime::UNIX_EPOCH).ok()?;
        let n = d.as_secs() * 10_000_000 + d.subsec_nanos() as u64 / 100 + 116_444_736_000_000_000;
        unsafe {
            let f = FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 };
            let (mut u, mut l): (SYSTEMTIME, SYSTEMTIME) = std::mem::zeroed();
            if FileTimeToSystemTime(&f, &mut u) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &u, &mut l) == 0 {
                return None;
            }
            Some((l.wYear as i64, l.wMonth as u32, l.wDay as u32, l.wHour as u32, l.wMinute as u32))
        }
    }
    /// Windowsの「アニメーション効果」が入っているか
    pub fn lively() -> bool {
        let mut on = 1i32;
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &mut on as *mut _ as _, 0) };
        on != 0
    }
    /// 窓の後ろを、Windowsのすりガラスにする。使えないWindowsでは false で、何も変わらない
    pub fn glass(h: isize, on: bool, dark: bool, bar: [u8; 3]) -> bool {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Dwm::*;
        use windows::Win32::UI::Shell::SetWindowSubclass;
        if h == 0 {
            return false;
        }
        let h = HWND(h as _);
        unsafe {
            let d = windows::core::BOOL::from(dark);
            let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const _ as _, 4);
            // タイトルバーも、下とつながって見える色に
            let bar = u32::from_le_bytes([bar[0], bar[1], bar[2], 0]);
            let _ = DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, &bar as *const _ as _, 4);
            // 「透明効果」がオフなら、灰色がまざるだけなので、はじめから色で塗る
            let on = on && clear_allowed();
            let kind = if on { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_NONE };
            let ok = DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &kind as *const _ as _, 4).is_ok();
            if ok && on {
                let _ = SetWindowSubclass(h, Some(keep), 7, 0);
            }
            ok && on
        }
    }
    fn clear_allowed() -> bool {
        use windows::core::w;
        use windows::Win32::System::Registry::*;
        let (mut v, mut n) = (1u32, 4u32);
        unsafe {
            let _ = RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("EnableTransparency"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n));
        }
        v != 0
    }
    /// ほかの窓を使っている間も、同じ見た目のままにする。何もしないと、Windowsがガラスをただの色に変えてしまう
    unsafe extern "system" fn keep(h: windows::Win32::Foundation::HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM, _: usize, _: usize) -> windows::Win32::Foundation::LRESULT {
        use windows::Win32::Foundation::WPARAM;
        let r = windows::Win32::UI::Shell::DefSubclassProc(h, m, w, l);
        if m == WM_NCACTIVATE && w.0 == 0 {
            windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, m, WPARAM(1), l);
        }
        r
    }
    pub fn alert(s: &str) {
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        unsafe { MessageBoxW(std::ptr::null_mut(), w(s).as_ptr(), w("すいすい").as_ptr(), MB_OK | MB_ICONERROR) };
    }
    pub fn fonts() -> [&'static [&'static str]; 2] {
        [
            &["C:\\Windows\\Fonts\\segoeui.ttf", "C:\\Windows\\Fonts\\YuGothM.ttc#1", "C:\\Windows\\Fonts\\meiryo.ttc#2", "C:\\Windows\\Fonts\\msgothic.ttc", "C:\\Windows\\Fonts\\malgun.ttf", "C:\\Windows\\Fonts\\msyh.ttc", "C:\\Windows\\Fonts\\seguisym.ttf", "C:\\Windows\\Fonts\\seguiemj.ttf"],
            &["C:\\Windows\\Fonts\\seguisb.ttf", "C:\\Windows\\Fonts\\YuGothB.ttc#1", "C:\\Windows\\Fonts\\meiryob.ttc#2"],
        ]
    }
}

#[cfg(not(windows))]
mod os {
    //! 動作確認用。配るのはWindows版だけ。
    use super::*;
    pub fn flags(name: &str, m: Option<&Metadata>) -> Flags {
        Flags { dir: m.is_some_and(|m| m.is_dir()), hidden: name.starts_with('.'), cloud: false }
    }
    pub fn open(p: &Path) {
        eprintln!("open {}", p.display());
    }
    pub fn open_with(p: &Path) {
        eprintln!("open with {}", p.display());
    }
    pub fn reveal(p: &Path) {
        eprintln!("reveal {}", p.display());
    }
    pub fn drives() -> Vec<Drive> {
        vec![Drive { path: "/".into(), name: "Windows (C:)".into(), used: Some((612 << 30, 931 << 30)) }]
    }
    pub fn local(t: SystemTime) -> Option<Local> {
        let s = t.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs() as i64 + 9 * 3600;
        let (z, r) = (s.div_euclid(86400) + 719468, s.rem_euclid(86400));
        let era = z.div_euclid(146097);
        let doe = z.rem_euclid(146097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
        Some((yoe + era * 400 + (m <= 2) as i64, m as u32, d as u32, (r / 3600) as u32, (r / 60 % 60) as u32))
    }
    pub fn lively() -> bool {
        true
    }
    pub fn glass(_: isize, _: bool, _: bool, _: [u8; 3]) -> bool {
        std::env::var_os("SUISUI_GLASS").is_some()
    }
    pub fn alert(s: &str) {
        eprintln!("{s}");
    }
    pub fn fonts() -> [&'static [&'static str]; 2] {
        [&["/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc#0"], &["/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc#0"]]
    }
}
pub use os::*;

/// 「今日 14:03」のような短い書き方。
pub fn when(t: SystemTime, now: SystemTime) -> String {
    let (Some(a), Some(n)) = (local(t), local(now)) else { return String::new() };
    let day = now.checked_sub(std::time::Duration::from_secs(86400)).and_then(local);
    let same = |x: &Local| (x.0, x.1, x.2) == (a.0, a.1, a.2);
    if same(&n) {
        format!("今日 {:02}:{:02}", a.3, a.4)
    } else if day.as_ref().is_some_and(same) {
        format!("昨日 {:02}:{:02}", a.3, a.4)
    } else if a.0 == n.0 {
        format!("{}月{}日 {:02}:{:02}", a.1, a.2, a.3, a.4)
    } else {
        format!("{}/{:02}/{:02}", a.0, a.1, a.2)
    }
}
