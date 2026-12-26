//! ファイルを動かす、写す、名前を変える、ごみ箱へ入れる、元に戻す。今あるファイルに手を加えるのは、このファイルの中だけ（zipを新しく作るのは pack.rs）。
//!
//! 自分ではコピーも削除もしない。エクスプローラーと同じ仕組み（IFileOperation）に頼む。
//! 同じ名前があるときの確認や、時間のかかるときの進み具合の窓も、Windowsのものがそのまま出る。
//!
//! 守ること:
//! - 完全には消さない。ごみ箱に入れられないものは、消さずにやめる（Sink の PreDeleteItem）
//! - 黙って上書きしない
//! - Windowsの大事な場所は動かさない
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Copy { items: Vec<PathBuf>, to: PathBuf },
    Move { items: Vec<PathBuf>, to: PathBuf },
    Rename { item: PathBuf, name: String },
    /// まとめて名前を変える。(今の場所, 新しい名前)
    Many { items: Vec<(PathBuf, String)> },
    /// 新しいフォルダー
    Make { dir: PathBuf, name: String },
    Trash { items: Vec<PathBuf> },
    Undo(Done),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Copy,
    Move,
    Rename,
    Make,
    Trash,
    /// zipにまとめた、展開した
    Pack,
    Unpack,
}
/// 終わったこと。元に戻すときに使う。(前の場所, 今の場所)
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub kind: Kind,
    pub pairs: Vec<(PathBuf, PathBuf)>,
}
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub done: Option<Done>,
    /// 本人が選んで、同じ名前のものと置き換えたり混ぜたりした数。これは元に戻せない
    pub mixed: usize,
    /// できあがったものの場所。終わったあとに選んでおく
    pub made: Vec<PathBuf>,
    pub error: Option<String>,
    /// 本人がやめたので、何も言わない
    pub quiet: bool,
}

static BUSY: AtomicUsize = AtomicUsize::new(0);
/// まだ動いている仕事があるか。あるうちは、すいすいを終わらせない
pub fn busy() -> bool {
    BUSY.load(SeqCst) > 0
}
/// 別のスレッドで仕事をして、終わったら知らせる
pub fn start(job: Job, owner: isize, done: impl FnOnce(Report) + Send + 'static) {
    work(move || run(job, owner, false), done);
}
pub fn work(f: impl FnOnce() -> Report + Send + 'static, done: impl FnOnce(Report) + Send + 'static) {
    BUSY.fetch_add(1, SeqCst);
    std::thread::spawn(move || {
        let r = f();
        BUSY.fetch_sub(1, SeqCst);
        done(r);
    });
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}
/// a が b と同じか、b の中にあるか
fn within(a: &Path, b: &Path) -> bool {
    a.ancestors().any(|x| same(x, b))
}

/// 使えない名前なら、その理由
pub fn bad_name(name: &str) -> Option<&'static str> {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    if name.trim().is_empty() {
        Some("名前が空です")
    } else if name.chars().any(|c| "\\/:*?\"<>|".contains(c) || (c as u32) < 32) {
        Some("\\ / : * ? \" < > | は名前に使えません")
    } else if name.ends_with('.') || name.ends_with(' ') {
        Some("名前の最後に「.」や空白は使えません")
    } else if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit() {
        Some("その名前はWindowsが使っています")
    } else if name.encode_utf16().count() > 250 {
        Some("名前が長すぎます")
    } else {
        None
    }
}
/// 「新しいフォルダー」「新しいフォルダー (2)」…のうち、まだないもの
pub fn free_name(dir: &Path, name: &str) -> String {
    (1..).map(|i| if i == 1 { name.to_string() } else { format!("{name} ({i})") }).find(|n| std::fs::symlink_metadata(dir.join(n)).is_err()).unwrap()
}

/// 動かすとWindowsやアプリが壊れる場所
fn precious() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData", "APPDATA", "LOCALAPPDATA", "PUBLIC"].iter().filter_map(|k| std::env::var_os(k)).map(Into::into).collect();
    v.extend([dirs::home_dir(), dirs::desktop_dir(), dirs::download_dir(), dirs::document_dir(), dirs::picture_dir(), dirs::video_dir(), dirs::audio_dir()].into_iter().flatten());
    v
}
/// 動かしたり消したりしてはいけないものなら、その理由
fn guard(p: &Path) -> Result<(), String> {
    if !p.is_absolute() || p.file_name().is_none() {
        return Err("ドライブそのものは動かせません".into());
    }
    // 大事な場所そのものと、それを中に含むフォルダー
    if let Some(x) = precious().iter().find(|x| within(x, p)) {
        return Err(format!("「{}」はWindowsの大事な場所なので、動かせません", x.display()));
    }
    // Windowsフォルダーの中は、丸ごと触らない
    if std::env::var_os("SystemRoot").is_some_and(|w| within(p, Path::new(&w))) {
        return Err("Windowsフォルダーの中は変えられません".into());
    }
    Ok(())
}
fn exists(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

/// まとめて変えるときの手順。入れ替えになるときは、いったん仮の名前にしてから変える
fn steps(items: &[(PathBuf, String)]) -> Vec<Vec<(PathBuf, String)>> {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    let old: std::collections::HashSet<String> = items.iter().map(|(p, _)| low(p)).collect();
    if !items.iter().any(|(p, n)| { let t = p.with_file_name(n); !same(&t, p) && old.contains(&low(&t)) }) {
        return vec![items.to_vec()];
    }
    let tmp = |i: usize| format!("~suisui-{}-{i}", std::process::id());
    vec![
        items.iter().enumerate().map(|(i, (p, _))| (p.clone(), tmp(i))).collect(),
        items.iter().enumerate().map(|(i, (p, n))| (p.with_file_name(tmp(i)), n.clone())).collect(),
    ]
}
/// だめな行と、その理由。1つでもあれば何もしない
pub fn many_bad(items: &[(PathBuf, String)]) -> Option<(usize, String)> {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    let old: std::collections::HashSet<String> = items.iter().map(|(p, _)| low(p)).collect();
    let mut new = std::collections::HashSet::new();
    for (i, (p, n)) in items.iter().enumerate() {
        let to = p.with_file_name(n);
        if let Some(w) = bad_name(n) {
            return Some((i, w.into()));
        } else if !new.insert(low(&to)) {
            return Some((i, format!("「{n}」が2つできてしまいます")));
        } else if !old.contains(&low(&to)) && exists(&to) {
            return Some((i, format!("「{n}」はもうあります")));
        }
    }
    None
}

/// 頼む前の確認。だめなら何もしない
fn check(job: &Job) -> Result<(), String> {
    let there = |items: &[PathBuf]| match items.iter().find(|p| !exists(p)) {
        Some(p) => Err(format!("「{}」が見つかりません", p.file_name().unwrap_or_default().to_string_lossy())),
        None => Ok(()),
    };
    match job {
        Job::Copy { items, to } | Job::Move { items, to } => {
            there(items)?;
            if !to.is_dir() {
                return Err("行き先のフォルダーが見つかりません".into());
            }
            if items.iter().any(|p| p.is_dir() && within(to, p)) {
                return Err("フォルダーを、自分自身の中には入れられません".into());
            }
            if matches!(job, Job::Move { .. }) {
                items.iter().try_for_each(|p| guard(p))?;
            }
            Ok(())
        }
        Job::Trash { items } => {
            there(items)?;
            if items.iter().any(|p| !os::has_bin(p)) {
                return Err("ここにはごみ箱がないので、消しませんでした（消すと元に戻せなくなります）".into());
            }
            items.iter().try_for_each(|p| guard(p))
        }
        Job::Rename { item, name } => {
            there(std::slice::from_ref(item))?;
            guard(item)?;
            if let Some(w) = bad_name(name) {
                return Err(w.into());
            }
            let to = item.with_file_name(name);
            // 大文字と小文字だけを変えるのは、同じものなのでよい
            if exists(&to) && !same(&to, item) {
                return Err(format!("「{name}」はもうあります"));
            }
            Ok(())
        }
        Job::Many { items } => {
            there(&items.iter().map(|i| i.0.clone()).collect::<Vec<_>>())?;
            items.iter().try_for_each(|i| guard(&i.0))?;
            many_bad(items).map_or(Ok(()), |b| Err(b.1))
        }
        Job::Make { dir, name } => match bad_name(name) {
            Some(w) => Err(w.into()),
            None if exists(&dir.join(name)) => Err(format!("「{name}」はもうあります")),
            None => Ok(()),
        },
        Job::Undo(d) => {
            let gone = d.pairs.iter().any(|(_, now)| !exists(now));
            let taken = matches!(d.kind, Kind::Move | Kind::Rename | Kind::Trash) && d.pairs.iter().any(|(old, now)| exists(old) && !same(old, now) && !(d.kind == Kind::Rename && d.pairs.iter().any(|p| same(&p.1, old))));
            let lost = matches!(d.kind, Kind::Move | Kind::Rename | Kind::Trash) && d.pairs.iter().any(|(old, _)| !old.parent().is_some_and(Path::is_dir));
            if gone {
                Err("そのあとで動かされたか消されたので、元に戻せません".into())
            } else if taken {
                Err("元の場所に同じ名前のものがあるので、戻しませんでした".into())
            } else if lost {
                Err("元のフォルダーがなくなっているので、戻せません".into())
            } else {
                Ok(())
            }
        }
    }
}

/// `quiet` は確認の窓を出さない（テスト用）。そのときも上書きはせず、別の名前にする
pub fn run(job: Job, owner: isize, quiet: bool) -> Report {
    let mut job = job;
    if let Job::Move { items, to } = &mut job {
        // もうそこにあるものは、動かさなくてよい
        items.retain(|p| !p.parent().is_some_and(|d| same(d, to)));
        if items.is_empty() {
            return Report::default();
        }
    }
    if let Job::Many { items } = &mut job {
        items.retain(|(p, n)| p.file_name().is_some_and(|o| o.to_string_lossy() != *n));
        if items.is_empty() {
            return Report::default();
        }
    }
    if let Err(e) = check(&job) {
        return Report { error: Some(e), ..Default::default() };
    }
    os::run(job, owner, quiet)
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use windows::core::*;
    use windows::Win32::Foundation::*;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, MSG, PM_REMOVE, SW_SHOWNORMAL};

    /// 1つ終わるごとに (元の場所, できたものの場所, 結果)
    #[derive(Default)]
    struct Log {
        did: Vec<(PathBuf, Option<PathBuf>, HRESULT)>,
        /// ごみ箱に入れられないので止めた
        kept: bool,
    }
    #[implement(IFileOperationProgressSink)]
    struct Sink(Rc<RefCell<Log>>);

    fn path(i: &IShellItem) -> Option<PathBuf> {
        unsafe {
            let p = i.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as _));
            s.map(Into::into)
        }
    }
    impl Sink_Impl {
        fn note(&self, from: Ref<IShellItem>, hr: HRESULT, new: Ref<IShellItem>) {
            if let Some(f) = from.as_ref().and_then(path) {
                self.0.borrow_mut().did.push((f, new.as_ref().and_then(path), hr));
            }
        }
    }
    #[allow(non_snake_case)]
    impl IFileOperationProgressSink_Impl for Sink_Impl {
        fn StartOperations(&self) -> Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostRenameItem(&self, _: u32, i: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
            self.note(i, hr, new);
            Ok(())
        }
        fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostMoveItem(&self, _: u32, i: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
            self.note(i, hr, new);
            Ok(())
        }
        fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostCopyItem(&self, _: u32, i: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
            self.note(i, hr, new);
            Ok(())
        }
        fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Result<()> {
            // ごみ箱ではなく完全に消そうとしていたら、ここで止める
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                self.0.borrow_mut().kept = true;
                return Err(E_ABORT.into());
            }
            Ok(())
        }
        fn PostDeleteItem(&self, _: u32, i: Ref<IShellItem>, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
            self.note(i, hr, new);
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, hr: HRESULT, new: Ref<IShellItem>) -> Result<()> {
            if let Some(p) = new.as_ref().and_then(path) {
                self.0.borrow_mut().did.push((p.clone(), Some(p), hr));
            }
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> Result<()> {
            Ok(())
        }
    }

    struct Com;
    impl Com {
        fn new() -> Com {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            }
            Com
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }

    fn item(p: &Path) -> Result<IShellItem> {
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None) }
    }

    /// ごみ箱のある場所か。ネットワークやUSBメモリーにはない
    pub fn has_bin(p: &Path) -> bool {
        use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW};
        let mut b = [0u16; 1024];
        unsafe { GetVolumePathNameW(&HSTRING::from(p.as_os_str()), &mut b).is_ok() && GetDriveTypeW(PCWSTR(b.as_ptr())) == 3 }
    }

    pub fn run(job: Job, owner: isize, quiet: bool) -> Report {
        let _com = Com::new();
        let r = match &job {
            Job::Undo(d) => undo(d, owner, quiet),
            Job::Many { items } => many(items, owner, quiet),
            _ => ask(&job, owner, quiet),
        };
        r.unwrap_or_else(|e| Report { error: Some(format!("できませんでした（{}）", e.message())), ..Default::default() })
    }

    fn undo(d: &Done, owner: isize, quiet: bool) -> Result<Report> {
        match d.kind {
            // 写したものや作ったものは、消さずにごみ箱へ
            Kind::Copy | Kind::Make | Kind::Pack | Kind::Unpack => ask(&Job::Trash { items: d.pairs.iter().map(|p| p.1.clone()).collect() }, owner, quiet),
            Kind::Rename => many(&d.pairs.iter().map(|(old, now)| (now.clone(), old.file_name().unwrap_or_default().to_string_lossy().into_owned())).collect::<Vec<_>>(), owner, quiet),
            Kind::Move => unsafe {
                let (op, log) = start(owner, quiet)?;
                for (old, now) in &d.pairs {
                    let dir = item(old.parent().unwrap_or(old))?;
                    op.MoveItem(&item(now)?, &dir, &HSTRING::from(old.file_name().unwrap_or_default()), None)?;
                }
                let hr = op.PerformOperations();
                Ok(finish(hr, &log, Kind::Move, d.pairs.len()))
            },
            Kind::Trash => restore(d),
        }
    }

    fn many(items: &[(PathBuf, String)], owner: isize, quiet: bool) -> Result<Report> {
        // 今どこにあるかを、1つずつ追いかける
        let mut now: Vec<(PathBuf, PathBuf)> = items.iter().map(|(p, _)| (p.clone(), p.clone())).collect();
        let mut error = None;
        for s in steps(items) {
            let r = unsafe {
                let (op, log) = start(owner, quiet)?;
                for (p, n) in &s {
                    op.RenameItem(&item(p)?, &HSTRING::from(n), None)?;
                }
                let hr = op.PerformOperations();
                finish(hr, &log, Kind::Rename, s.len())
            };
            let did = r.done.map(|d| d.pairs).unwrap_or_default();
            for (i, (p, _)) in s.iter().enumerate() {
                if let Some(d) = did.iter().find(|d| same(&d.0, p)) {
                    now[i].1 = d.1.clone();
                }
            }
            if did.len() < s.len() {
                error = Some(r.error.unwrap_or("一部の名前を変えられませんでした。Ctrl+Zで、変わった分を戻せます".into()));
                break;
            }
        }
        now.retain(|(old, now)| old != now);
        Ok(Report { made: now.iter().map(|p| p.1.clone()).collect(), done: (!now.is_empty()).then_some(Done { kind: Kind::Rename, pairs: now }), error, ..Default::default() })
    }

    unsafe fn start(owner: isize, quiet: bool) -> Result<(IFileOperation, Rc<RefCell<Log>>)> {
        unsafe {
            let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
            let mut f = FOF_ALLOWUNDO | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE | FOF_NOCONFIRMMKDIR;
            // 大きすぎてごみ箱に入らないものなどは、必ずWindowsに確認してもらう
            f |= if quiet { FOF_SILENT | FOF_NOERRORUI | FOF_NOCONFIRMATION | FOF_RENAMEONCOLLISION } else { FOF_WANTNUKEWARNING };
            op.SetOperationFlags(f)?;
            if owner != 0 {
                op.SetOwnerWindow(HWND(owner as _))?;
            }
            let log = Rc::new(RefCell::new(Log::default()));
            let sink: IFileOperationProgressSink = Sink(log.clone()).into();
            op.Advise(&sink)?;
            Ok((op, log))
        }
    }

    fn ask(job: &Job, owner: isize, quiet: bool) -> Result<Report> {
        unsafe {
            let (op, log) = start(owner, quiet)?;
            let (kind, n) = match job {
                Job::Copy { items, to } | Job::Move { items, to } => {
                    let dir = item(to)?;
                    let mv = matches!(job, Job::Move { .. });
                    // 同じフォルダーへ写すときは、エクスプローラーと同じく「 - コピー」を付ける
                    if !mv && items.iter().all(|p| p.parent().is_some_and(|d| same(d, to))) {
                        op.SetOperationFlags(FOF_ALLOWUNDO | FOFX_ADDUNDORECORD | FOF_NOCONFIRMMKDIR | FOF_RENAMEONCOLLISION | if quiet { FOF_SILENT | FOF_NOERRORUI } else { FILEOPERATION_FLAGS(0) })?;
                    }
                    for p in items {
                        if mv { op.MoveItem(&item(p)?, &dir, PCWSTR::null(), None)? } else { op.CopyItem(&item(p)?, &dir, PCWSTR::null(), None)? }
                    }
                    (if mv { Kind::Move } else { Kind::Copy }, items.len())
                }
                Job::Rename { item: p, name } => {
                    op.RenameItem(&item(p)?, &HSTRING::from(name), None)?;
                    (Kind::Rename, 1)
                }
                Job::Make { dir, name } => {
                    op.NewItem(&item(dir)?, FILE_ATTRIBUTE_DIRECTORY.0, &HSTRING::from(name), PCWSTR::null(), None)?;
                    (Kind::Make, 1)
                }
                Job::Trash { items } => {
                    for p in items {
                        op.DeleteItem(&item(p)?, None)?;
                    }
                    (Kind::Trash, items.len())
                }
                Job::Undo(_) | Job::Many { .. } => unreachable!(),
            };
            // 頼む前からあったもの。同じ場所にできたなら、置き換えたか混ざったということ
            let before: Vec<PathBuf> = match job {
                Job::Copy { items, to } | Job::Move { items, to } => items.iter().filter_map(|p| Some(to.join(p.file_name()?))).filter(|p| exists(p)).collect(),
                _ => vec![],
            };
            let hr = op.PerformOperations();
            let mut r = finish(hr, &log, kind, n);
            // 頼んだものだけを数える（フォルダーの中身は1つずつ数えない）
            let asked: Vec<PathBuf> = match job {
                Job::Copy { items, .. } | Job::Move { items, .. } | Job::Trash { items } => items.clone(),
                Job::Rename { item, .. } => vec![item.clone()],
                _ => vec![],
            };
            if let Some(d) = &mut r.done {
                if !asked.is_empty() {
                    d.pairs.retain(|(old, _)| asked.iter().any(|a| same(a, old)));
                }
                r.made = d.pairs.iter().map(|p| p.1.clone()).collect();
                let all = d.pairs.len();
                d.pairs.retain(|(_, now)| !before.iter().any(|b| same(b, now)));
                r.mixed = all - d.pairs.len();
            }
            r.done = r.done.filter(|d| !d.pairs.is_empty());
            if kind == Kind::Trash {
                r.made.clear();
            }
            Ok(r)
        }
    }

    fn finish(hr: Result<()>, log: &Rc<RefCell<Log>>, kind: Kind, n: usize) -> Report {
        let l = log.borrow();
        let pairs: Vec<_> = l.did.iter().filter(|(_, now, hr)| hr.is_ok() && now.as_ref().is_some_and(|p| exists(p))).map(|(a, b, _)| (a.clone(), b.clone().unwrap())).collect();
        let bad = l.did.iter().find(|d| d.2.is_err() && !matches!(d.2 .0 as u32, 0x8027_0000 | 0x8000_4004 | 0x8007_04c7)).map(|d| d.2);
        let error = if l.kept {
            Some("ごみ箱に入れられない場所なので、消しませんでした".into())
        } else if let Some(h) = bad {
            Some(format!("一部できませんでした（{}）", h.message()))
        } else {
            // 本人がやめたときは、何も言わない
            hr.err().filter(|e| pairs.len() < n && !matches!(e.code().0 as u32, 0x8027_0000 | 0x8000_4004 | 0x8007_04c7)).map(|e| format!("できませんでした（{}）", e.message()))
        };
        Report { made: pairs.iter().map(|p| p.1.clone()).collect(), done: (!pairs.is_empty()).then_some(Done { kind, pairs }), mixed: 0, error, quiet: false }
    }

    /// ごみ箱から戻す。ごみ箱の「元に戻す」と同じことを頼む
    fn restore(d: &Done) -> Result<Report> {
        unsafe {
            let bin: IShellItem = SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
            let e: IEnumShellItems = bin.BindToHandler(None, &BHID_EnumItems)?;
            let mut left: Vec<&(PathBuf, PathBuf)> = d.pairs.iter().collect();
            loop {
                let mut one = [None];
                let mut n = 0;
                if left.is_empty() || e.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let Some(i) = one[0].take() else { break };
                let Some(p) = path(&i) else { continue };
                let Some(k) = left.iter().position(|x| same(&x.1, &p)) else { continue };
                let m: IContextMenu = i.BindToHandler(None, &BHID_SFUIObject)?;
                let c = CMINVOKECOMMANDINFO { cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32, fMask: 0x100 | 0x400, lpVerb: s!("undelete"), nShow: SW_SHOWNORMAL.0, ..Default::default() };
                m.InvokeCommand(&c)?;
                left.remove(k);
            }
            // 戻り終わるまで少し待つ
            for _ in 0..200 {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                if d.pairs.iter().all(|p| exists(&p.0)) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            let made: Vec<_> = d.pairs.iter().map(|p| p.0.clone()).filter(|p| exists(p)).collect();
            let error = (made.len() < d.pairs.len()).then(|| "ごみ箱から戻せなかったものがあります。ごみ箱を確かめてください".to_string());
            Ok(Report { made, error, ..Default::default() })
        }
    }
}

#[cfg(not(windows))]
mod os {
    //! 画面の確認用のまねごと。配るのはWindows版だけ。
    use super::*;
    fn put(from: &Path, to: &Path) -> std::io::Result<()> {
        if from.is_dir() {
            std::fs::create_dir_all(to)?;
            for e in std::fs::read_dir(from)?.flatten() {
                put(&e.path(), &to.join(e.file_name()))?;
            }
            Ok(())
        } else {
            std::fs::copy(from, to).map(|_| ())
        }
    }
    pub fn has_bin(_: &Path) -> bool {
        true
    }
    pub fn run(job: Job, _: isize, _: bool) -> Report {
        let bin = PathBuf::from("/tmp/suisui-bin");
        let _ = std::fs::create_dir_all(&bin);
        let free = |dir: &Path, p: &Path| dir.join(free_name(dir, &p.file_name().unwrap().to_string_lossy()));
        let many = |items: &[(PathBuf, String)]| {
            for s in steps(items) {
                for (p, n) in s {
                    std::fs::rename(&p, p.with_file_name(n)).unwrap();
                }
            }
            let pairs: Vec<_> = items.iter().map(|(p, n)| (p.clone(), p.with_file_name(n))).collect();
            Report { made: pairs.iter().map(|p| p.1.clone()).collect(), done: Some(Done { kind: Kind::Rename, pairs }), ..Default::default() }
        };
        let (kind, list): (Kind, Vec<(PathBuf, PathBuf)>) = match job {
            Job::Many { items } => return many(&items),
            Job::Undo(d) if d.kind == Kind::Rename => return many(&d.pairs.iter().map(|p| (p.1.clone(), p.0.file_name().unwrap().to_string_lossy().into_owned())).collect::<Vec<_>>()),
            Job::Copy { items, to } => (Kind::Copy, items.iter().map(|p| (p.clone(), free(&to, p))).collect()),
            Job::Move { items, to } => (Kind::Move, items.iter().map(|p| (p.clone(), free(&to, p))).collect()),
            Job::Rename { item, name } => (Kind::Rename, vec![(item.clone(), item.with_file_name(name))]),
            Job::Trash { items } => (Kind::Trash, items.iter().map(|p| (p.clone(), free(&bin, p))).collect()),
            Job::Make { dir, name } => (Kind::Make, vec![(dir.join(&name), dir.join(&name))]),
            Job::Undo(d) if matches!(d.kind, Kind::Copy | Kind::Make | Kind::Pack | Kind::Unpack) => (Kind::Trash, d.pairs.iter().map(|p| (p.1.clone(), free(&bin, &p.1))).collect()),
            Job::Undo(d) => (d.kind, d.pairs.iter().map(|p| (p.1.clone(), p.0.clone())).collect()),
        };
        for (a, b) in &list {
            let r = match kind {
                Kind::Copy => put(a, b),
                Kind::Make => std::fs::create_dir(a),
                _ => std::fs::rename(a, b),
            };
            if let Err(e) = r {
                return Report { error: Some(e.to_string()), ..Default::default() };
            }
        }
        Report { made: if kind == Kind::Trash { vec![] } else { list.iter().map(|p| p.1.clone()).collect() }, done: Some(Done { kind, pairs: list }), ..Default::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Place(PathBuf);
    impl Place {
        fn new(n: &str) -> Place {
            let d = std::env::temp_dir().canonicalize().unwrap().join(format!("suisui-test-{n}-{}", std::process::id()));
            // Windowsの「\\?\」付きの形は、シェルが受け付けない
            let d = PathBuf::from(d.to_string_lossy().trim_start_matches("\\\\?\\"));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(d.join("a/中")).unwrap();
            fs::create_dir_all(d.join("b")).unwrap();
            fs::write(d.join("a/日本語 メモ.txt"), "本文1").unwrap();
            fs::write(d.join("a/2.txt"), "本文2").unwrap();
            fs::write(d.join("a/中/深い.txt"), "本文3").unwrap();
            Place(d)
        }
        fn p(&self, s: &str) -> PathBuf {
            s.split('/').fold(self.0.clone(), |d, x| d.join(x))
        }
        fn read(&self, s: &str) -> String {
            fs::read_to_string(self.p(s)).unwrap_or_else(|_| "ない".into())
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn go(j: Job) -> Report {
        let r = run(j.clone(), 0, true);
        println!("{j:?}\n  → {r:?}");
        r
    }

    #[test]
    fn copy_and_undo() {
        let d = Place::new("copy");
        let r = go(Job::Copy { items: vec![d.p("a/日本語 メモ.txt"), d.p("a/中")], to: d.p("b") });
        assert_eq!((d.read("b/日本語 メモ.txt"), d.read("b/中/深い.txt")), ("本文1".into(), "本文3".into()));
        assert!(r.error.is_none());
        assert_eq!(r.made.len(), 2);
        let done = r.done.unwrap();
        assert_eq!(done.pairs.len(), 2);
        assert!(go(Job::Undo(done)).error.is_none());
        assert!(!d.p("b/中").exists() && !d.p("b/日本語 メモ.txt").exists());
        // 元のものは無事
        assert_eq!((d.read("a/日本語 メモ.txt"), d.read("a/中/深い.txt")), ("本文1".into(), "本文3".into()));
    }
    #[test]
    fn copy_beside() {
        let d = Place::new("beside");
        let r = go(Job::Copy { items: vec![d.p("a/2.txt")], to: d.p("a") });
        assert_eq!((r.mixed, r.made.len()), (0, 1));
        assert_ne!(r.made[0], d.p("a/2.txt"));
        assert_eq!(fs::read_to_string(&r.made[0]).unwrap(), "本文2");
    }
    #[test]
    fn move_and_undo() {
        let d = Place::new("move");
        let r = go(Job::Move { items: vec![d.p("a/2.txt"), d.p("a/中")], to: d.p("b") });
        assert_eq!((d.read("b/2.txt"), d.read("b/中/深い.txt")), ("本文2".into(), "本文3".into()));
        assert!(!d.p("a/2.txt").exists() && !d.p("a/中").exists());
        assert!(go(Job::Undo(r.done.unwrap())).error.is_none());
        assert_eq!((d.read("a/2.txt"), d.read("a/中/深い.txt")), ("本文2".into(), "本文3".into()));
        assert!(!d.p("b/2.txt").exists());
    }
    #[test]
    fn nothing_is_overwritten() {
        let d = Place::new("clash");
        fs::write(d.p("b/2.txt"), "先にあった").unwrap();
        for j in [Job::Copy { items: vec![d.p("a/2.txt")], to: d.p("b") }, Job::Move { items: vec![d.p("a/2.txt")], to: d.p("b") }] {
            let r = go(j);
            assert_eq!(d.read("b/2.txt"), "先にあった");
            assert_eq!(fs::read_to_string(&r.made[0]).unwrap(), "本文2");
        }
    }
    #[test]
    fn undo_never_overwrites() {
        let d = Place::new("late");
        let r = go(Job::Move { items: vec![d.p("a/2.txt")], to: d.p("b") });
        fs::write(d.p("a/2.txt"), "あとから作った").unwrap();
        assert!(go(Job::Undo(r.done.unwrap())).error.is_some());
        assert_eq!((d.read("a/2.txt"), d.read("b/2.txt")), ("あとから作った".into(), "本文2".into()));
    }
    #[test]
    fn rename_and_undo() {
        let d = Place::new("name");
        let r = go(Job::Rename { item: d.p("a/2.txt"), name: "新しい名前.txt".into() });
        assert_eq!((d.read("a/新しい名前.txt"), d.p("a/2.txt").exists()), ("本文2".into(), false));
        go(Job::Undo(r.done.unwrap()));
        assert_eq!(d.read("a/2.txt"), "本文2");
        // もうある名前には変えられない
        assert!(go(Job::Rename { item: d.p("a/2.txt"), name: "日本語 メモ.txt".into() }).error.is_some());
        assert_eq!((d.read("a/2.txt"), d.read("a/日本語 メモ.txt")), ("本文2".into(), "本文1".into()));
        // 大文字と小文字だけ変える
        assert!(go(Job::Rename { item: d.p("a/2.txt"), name: "2.TXT".into() }).error.is_none());
        assert!(fs::read_dir(d.p("a")).unwrap().flatten().any(|e| e.file_name() == "2.TXT"));
    }
    #[test]
    fn rename_many_and_undo() {
        let d = Place::new("many");
        for (n, s) in [("1.png", "一"), ("3.png", "三"), ("x.png", "エ")] {
            fs::write(d.p("b").join(n), s).unwrap();
        }
        let list = |v: &[(&str, &str)]| Job::Many { items: v.iter().map(|(a, b)| (d.p("b").join(a), b.to_string())).collect() };
        // 重なるなら、何も変えない
        assert!(go(list(&[("1.png", "5.png"), ("3.png", "5.PNG")])).error.is_some());
        assert!(go(list(&[("1.png", "5.png"), ("3.png", "x.png")])).error.is_some());
        assert_eq!((d.read("b/1.png"), d.read("b/3.png")), ("一".into(), "三".into()));
        // 入れ替えと、ずらすのを一度に
        let r = go(list(&[("1.png", "3.png"), ("3.png", "1.png"), ("x.png", "4.png")]));
        assert!(r.error.is_none());
        assert_eq!((d.read("b/3.png"), d.read("b/1.png"), d.read("b/4.png")), ("一".into(), "三".into(), "エ".into()));
        assert_eq!(fs::read_dir(d.p("b")).unwrap().count(), 3);
        assert!(go(Job::Undo(r.done.unwrap())).error.is_none());
        assert_eq!((d.read("b/1.png"), d.read("b/3.png"), d.read("b/x.png")), ("一".into(), "三".into(), "エ".into()));
        // ただ変えるだけ
        let r = go(list(&[("1.png", "絵_01.png"), ("3.png", "絵_02.png"), ("x.png", "x.png")]));
        assert_eq!(r.made.len(), 2);
        assert_eq!((d.read("b/絵_01.png"), d.read("b/絵_02.png")), ("一".into(), "三".into()));
    }
    #[test]
    fn new_folder() {
        let d = Place::new("make");
        let n = free_name(&d.p("b"), "新しいフォルダー");
        let r = go(Job::Make { dir: d.p("b"), name: n });
        assert!(d.p("b/新しいフォルダー").is_dir());
        assert_eq!(free_name(&d.p("b"), "新しいフォルダー"), "新しいフォルダー (2)");
        go(Job::Undo(r.done.unwrap()));
        assert!(!d.p("b/新しいフォルダー").exists());
    }
    #[test]
    fn trash_and_undo() {
        let d = Place::new("trash");
        let r = go(Job::Trash { items: vec![d.p("a/日本語 メモ.txt"), d.p("a/中")] });
        assert!(!d.p("a/日本語 メモ.txt").exists() && !d.p("a/中").exists());
        let done = r.done.expect("ごみ箱に入ったことが分からない");
        assert_eq!(done.pairs.len(), 2);
        assert!(done.pairs.iter().all(|p| p.1.exists()), "ごみ箱に残っていない");
        let u = go(Job::Undo(done));
        assert!(u.error.is_none());
        assert_eq!((d.read("a/日本語 メモ.txt"), d.read("a/中/深い.txt")), ("本文1".into(), "本文3".into()));
    }
    /// ごみ箱のない場所（ネットワーク越し）では、消さずに止まる
    #[test]
    #[cfg(windows)]
    fn never_deletes_for_good() {
        let d = Place::new("net");
        let s = d.0.to_string_lossy().into_owned();
        let net = PathBuf::from(format!("\\\\localhost\\{}$\\{}", &s[..1], &s[3..]));
        if !net.is_dir() {
            return println!("ネットワーク越しに見られないので、試せませんでした");
        }
        let j = Job::Trash { items: vec![net.join("a").join("2.txt"), net.join("a").join("中")] };
        assert!(go(j.clone()).error.is_some());
        // 最初の確認をすり抜けたとしても、消える直前で止まる
        let r = os::run(j, 0, true);
        println!("  → {r:?}");
        assert!(r.error.is_some());
        assert_eq!((d.read("a/2.txt"), d.read("a/中/深い.txt")), ("本文2".into(), "本文3".into()));
    }
    #[test]
    fn refuses() {
        let d = Place::new("no");
        for j in [
            Job::Move { items: vec![d.p("a")], to: d.p("a/中") },
            Job::Copy { items: vec![d.p("a")], to: d.p("a") },
            Job::Trash { items: vec![dirs::home_dir().unwrap()] },
            Job::Trash { items: vec![d.p("ない")] },
            Job::Trash { items: vec![d.0.ancestors().last().unwrap().into()] },
            Job::Rename { item: d.p("a/2.txt"), name: "a:b".into() },
            Job::Rename { item: d.p("a/2.txt"), name: " ".into() },
            Job::Move { items: vec![dirs::home_dir().unwrap().parent().unwrap().into()], to: d.p("b") },
        ] {
            assert!(go(j).error.is_some());
        }
        #[cfg(windows)]
        for p in ["C:\\Windows", "C:\\Windows\\System32\\notepad.exe", "C:\\Program Files", "C:\\Users"] {
            assert!(check(&Job::Trash { items: vec![p.into()] }).is_err(), "{p}");
        }
        assert_eq!(d.read("a/中/深い.txt"), "本文3");
    }
    #[test]
    fn names() {
        for n in ["", "a/b", "a*", "con", "CON.txt", "com1", "a.", "a "] {
            assert!(bad_name(n).is_some(), "{n}");
        }
        for n in ["console", "メモ.txt", ".gitignore", "a b", "com"] {
            assert!(bad_name(n).is_none(), "{n}");
        }
    }
}
