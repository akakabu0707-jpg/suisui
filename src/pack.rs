//! zipにまとめる、展開する。新しいものを作るだけで、もとのファイルには触らず、上書きもしない。
use crate::ops::{self, Done, Job, Kind, Report};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

/// 進み具合。画面から見て、やめることもできる
#[derive(Default)]
pub struct Prog {
    pub what: String,
    pub done: AtomicU64,
    /// 0なら、どれだけあるか分からない
    pub all: AtomicU64,
    pub stop: AtomicBool,
}
impl Prog {
    fn stopped(&self) -> bool {
        self.stop.load(SeqCst)
    }
}
type Res<T> = Result<T, String>;
const STOP: &str = "やめました";

/// 展開できる種類。zipは自分で、ほかはWindowsに入っている tar に頼む
pub fn can_open(ext: &str) -> bool {
    matches!(ext, "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "zst")
}
fn free(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    (1..).map(|i| dir.join(if i == 1 { format!("{stem}{ext}") } else { format!("{stem} ({i}){ext}") })).find(|p| std::fs::symlink_metadata(p).is_err()).unwrap()
}
fn report(r: Res<PathBuf>, kind: Kind) -> Report {
    match r {
        Ok(p) => Report { made: vec![p.clone()], done: Some(Done { kind, pairs: vec![(p.clone(), p)] }), ..Default::default() },
        Err(e) if e == STOP => Report { quiet: true, ..Default::default() },
        Err(e) => Report { error: Some(e), ..Default::default() },
    }
}
fn say(what: &str, e: std::io::Error) -> String {
    if e.raw_os_error() == Some(if cfg!(windows) { 112 } else { 28 }) { "ドライブの空きが足りません".into() } else { format!("{what}（{e}）") }
}
/// 少しずつ写す。途中でやめられる
fn pour(from: &mut dyn Read, to: &mut dyn Write, prog: &Prog) -> Res<()> {
    let mut b = vec![0u8; 256 * 1024];
    loop {
        if prog.stopped() {
            return Err(STOP.into());
        }
        let n = from.read(&mut b).map_err(|e| say("読めませんでした", e))?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&b[..n]).map_err(|e| say("書けませんでした", e))?;
        prog.done.fetch_add(n as u64, SeqCst);
    }
}

// ---- まとめる ----
pub fn zip(items: &[PathBuf], to: &Path, prog: &Prog) -> Report {
    let one = items.first().map(PathBuf::as_path).unwrap_or(to);
    let from = if items.len() == 1 { one } else { to };
    let name = from.file_name().map_or("まとめ".into(), |n| n.to_string_lossy().into_owned());
    let stem = if items.len() == 1 && !one.is_dir() { Path::new(&name).file_stem().map_or(name.clone(), |s| s.to_string_lossy().into_owned()) } else { name };
    let at = free(to, &stem, ".zip");
    let r = write(items, &at, prog);
    if r.is_err() {
        // いま自分で作った、書きかけのzipだけを片付ける
        let _ = std::fs::remove_file(&at);
    }
    report(r.map(|_| at), Kind::Pack)
}
fn write(items: &[PathBuf], at: &Path, prog: &Prog) -> Res<()> {
    let mut all: Vec<(PathBuf, String, u64, bool)> = vec![];
    let mut todo: Vec<(PathBuf, String)> = items.iter().rev().map(|p| (p.clone(), crate::many::name_of(p))).collect();
    while let Some((p, n)) = todo.pop() {
        if prog.stopped() {
            return Err(STOP.into());
        }
        let m = std::fs::symlink_metadata(&p).map_err(|e| say(&format!("「{n}」を読めませんでした"), e))?;
        // ほかの場所への近道はたどらない
        if m.is_symlink() {
            continue;
        }
        if m.is_dir() {
            let mut v: Vec<_> = std::fs::read_dir(&p).map_err(|e| say(&format!("「{n}」を読めませんでした"), e))?.flatten().map(|e| (e.path(), format!("{n}/{}", e.file_name().to_string_lossy()))).collect();
            v.sort();
            todo.extend(v.into_iter().rev());
        }
        all.push((p, n, if m.is_dir() { 0 } else { m.len() }, m.is_dir()));
    }
    prog.all.store(all.iter().map(|a| a.2).sum(), SeqCst);
    let f = OpenOptions::new().write(true).create_new(true).open(at).map_err(|e| say("zipを作れませんでした", e))?;
    let mut z = zip::ZipWriter::new(std::io::BufWriter::with_capacity(1 << 20, f));
    let bad = |e: zip::result::ZipError| format!("zipを作れませんでした（{e}）");
    for (p, n, size, dir) in all {
        // もう縮んでいるものは、縮めても時間がかかるだけ
        let packed = matches!(crate::files::ext(&n).as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "mp4" | "mov" | "mkv" | "webm" | "avi" | "mp3" | "m4a" | "ogg" | "flac" | "zip" | "7z" | "rar" | "gz" | "docx" | "xlsx" | "pptx");
        let mut o = zip::write::SimpleFileOptions::default().compression_method(if packed || dir { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated }).large_file(size >= 0xf000_0000);
        if let Some(t) = std::fs::metadata(&p).and_then(|m| m.modified()).ok().and_then(crate::sys::local) {
            if let Ok(t) = zip::DateTime::from_date_and_time(t.0.clamp(1980, 2107) as u16, t.1 as u8, t.2 as u8, t.3 as u8, t.4 as u8, 0) {
                o = o.last_modified_time(t);
            }
        }
        if dir {
            z.add_directory(format!("{n}/"), o).map_err(bad)?;
            continue;
        }
        let mut f = File::open(&p).map_err(|e| say(&format!("「{n}」を読めませんでした。使っているアプリを閉じてから試してください"), e))?;
        z.start_file(n, o).map_err(bad)?;
        pour(&mut f, &mut z, prog)?;
    }
    let mut w = z.finish().map_err(bad)?;
    w.flush().map_err(|e| say("zipを作れませんでした", e))
}

// ---- 展開する ----
pub fn unzip(file: &Path, prog: &Prog) -> Report {
    let dir = file.parent().unwrap_or(file).to_path_buf();
    let name = crate::many::name_of(file);
    let mut stem = Path::new(&name).file_stem().map_or(name.clone(), |s| s.to_string_lossy().into_owned());
    if let Some(s) = stem.strip_suffix(".tar") {
        stem = s.into();
    }
    let mut at = None;
    let r = if crate::files::ext(&name) == "zip" { read(file, &dir, &stem, prog, &mut at) } else { tar(file, &dir, &stem, prog, &mut at) };
    if let (Err(_), Some(p)) = (&r, &at) {
        // 途中までのものは、消さずにごみ箱へ
        let t = ops::run(Job::Trash { items: vec![p.clone()] }, 0, true);
        if t.error.is_some() {
            return report(r.map_err(|e| format!("{e}。途中までのものが「{}」に残っています", crate::many::name_of(p))), Kind::Unpack);
        }
    }
    report(r, Kind::Unpack)
}
/// zipの中の名前を、安全な場所の名前に直す。外へ出ようとするものは None
fn inside(name: &str) -> Option<PathBuf> {
    let mut p = PathBuf::new();
    for s in name.split(['/', '\\']).filter(|s| !s.is_empty() && *s != ".") {
        if s == ".." {
            return None;
        }
        let mut s: String = s.chars().map(|c| if "\\/:*?\"<>|".contains(c) || (c as u32) < 32 { '_' } else { c }).collect();
        if s.ends_with(['.', ' ']) {
            s.push('_');
        }
        if ops::bad_name(&s).is_some() {
            s.insert(0, '_');
        }
        p.push(s);
    }
    (!p.as_os_str().is_empty()).then_some(p)
}
/// 日本語の古いzipは、名前がShift_JISで入っている
fn decode(b: &[u8]) -> String {
    std::str::from_utf8(b).map_or_else(|_| encoding_rs::SHIFT_JIS.decode(b).0.into_owned(), Into::into)
}
fn read(file: &Path, dir: &Path, stem: &str, prog: &Prog, at: &mut Option<PathBuf>) -> Res<PathBuf> {
    let f = File::open(file).map_err(|e| say("開けませんでした", e))?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| format!("zipとして読めませんでした。壊れているかもしれません（{e}）"))?;
    let (mut all, mut tops, mut deep) = (0u64, std::collections::BTreeSet::new(), true);
    for i in 0..z.len() {
        let e = z.by_index_raw(i).map_err(|e| e.to_string())?;
        if e.encrypted() {
            return Err("パスワード付きのzipは、すいすいでは開けません。「ほかのアプリの項目」から、7-Zipなどで開いてください".into());
        }
        all = all.saturating_add(e.size());
        let p = inside(&decode(e.name_raw())).ok_or("外のフォルダーに書こうとする、あやしいzipなので、やめました")?;
        deep &= e.is_dir() || p.components().count() > 1;
        tops.extend(p.components().next().map(|c| c.as_os_str().to_os_string()));
    }
    prog.all.store(all, SeqCst);
    // 中身が1つのフォルダーだけなら、フォルダーを二重にしない
    let flat = deep && tops.len() == 1;
    let top = if flat { free(dir, &tops.first().unwrap().to_string_lossy(), "") } else { free(dir, stem, "") };
    std::fs::create_dir(&top).map_err(|e| say("フォルダーを作れませんでした", e))?;
    *at = Some(top.clone());
    let zone = zone(file);
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| format!("この形には対応していません（{e}）"))?;
        let Some(p) = inside(&decode(e.name_raw())) else { continue };
        let p: PathBuf = if flat { p.components().skip(1).collect() } else { p };
        if p.as_os_str().is_empty() {
            continue;
        }
        let to = top.join(p);
        if e.is_dir() {
            std::fs::create_dir_all(&to).map_err(|e| say("フォルダーを作れませんでした", e))?;
            continue;
        }
        if e.is_symlink() {
            continue;
        }
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(|e| say("フォルダーを作れませんでした", e))?;
        }
        let mut o = OpenOptions::new().write(true).create_new(true).open(&to).map_err(|x| say(&format!("「{}」を書けませんでした", crate::many::name_of(&to)), x))?;
        pour(&mut e, &mut o, prog)?;
        drop(o);
        mark(&to, &zone);
    }
    Ok(top)
}
/// 「インターネットから来た」という印。展開したものにも引き継いで、Windowsの警告が働くようにする
fn zone(file: &Path) -> Option<Vec<u8>> {
    if !cfg!(windows) {
        return None;
    }
    let mut s = file.as_os_str().to_os_string();
    s.push(":Zone.Identifier");
    std::fs::read(s).ok().filter(|b| b.len() < 64 * 1024)
}
fn mark(p: &Path, zone: &Option<Vec<u8>>) {
    if let Some(z) = zone {
        let mut s = p.as_os_str().to_os_string();
        s.push(":Zone.Identifier");
        let _ = std::fs::write(s, z);
    }
}
fn tar(file: &Path, dir: &Path, stem: &str, prog: &Prog, at: &mut Option<PathBuf>) -> Res<PathBuf> {
    let exe = std::env::var_os("SystemRoot").map_or("tar".into(), |r| Path::new(&r).join("System32").join("tar.exe"));
    let top = free(dir, stem, "");
    std::fs::create_dir(&top).map_err(|e| say("フォルダーを作れませんでした", e))?;
    *at = Some(top.clone());
    let mut c = std::process::Command::new(exe);
    c.arg("-xkf").arg(file).arg("-C").arg(&top).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    let mut c = c.spawn().map_err(|_| "このWindowsでは、この形を展開できません。「ほかのアプリの項目」から、7-Zipなどで開いてください")?;
    let ok = loop {
        if prog.stopped() {
            let _ = c.kill();
            let _ = c.wait();
            return Err(STOP.into());
        }
        match c.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    };
    if !ok {
        return Err("展開できませんでした。壊れているか、パスワードが付いているか、対応していない形です".into());
    }
    if let Some(z) = zone(file) {
        let z = Some(z);
        let mut todo = vec![top.clone()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
                match e.file_type() {
                    Ok(t) if t.is_dir() => todo.push(e.path()),
                    Ok(t) if t.is_file() => mark(&e.path(), &z),
                    _ => {}
                }
            }
        }
    }
    Ok(top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn place(n: &str) -> PathBuf {
        let d = std::env::temp_dir().canonicalize().unwrap().join(format!("suisui-pack-{n}-{}", std::process::id()));
        let d = PathBuf::from(d.to_string_lossy().trim_start_matches("\\\\?\\"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("課題/中/空")).unwrap();
        fs::write(d.join("課題/日本語 メモ.txt"), "本文".repeat(5000)).unwrap();
        fs::write(d.join("課題/中/絵.png"), [7u8; 3000]).unwrap();
        d
    }
    #[test]
    fn round_trip() {
        let d = place("round");
        let p = Prog::default();
        let r = zip(&[d.join("課題")], &d, &p);
        assert!(r.error.is_none(), "{r:?}");
        assert_eq!(r.made, [d.join("課題.zip")]);
        assert_eq!(p.done.load(SeqCst), p.all.load(SeqCst));
        assert!(fs::metadata(&r.made[0]).unwrap().len() < 6000);
        // もうあるので、上書きせずに (2) を作る
        let u = unzip(&r.made[0], &Prog::default());
        assert_eq!(u.made, [d.join("課題 (2)")], "{u:?}");
        assert_eq!(fs::read_to_string(d.join("課題 (2)/日本語 メモ.txt")).unwrap(), "本文".repeat(5000));
        assert_eq!(fs::read(d.join("課題 (2)/中/絵.png")).unwrap(), [7u8; 3000]);
        assert!(d.join("課題 (2)/中/空").is_dir());
        // ばらばらに選んだものは、フォルダーに入れて展開する
        let r = zip(&[d.join("課題/日本語 メモ.txt"), d.join("課題/中")], &d.join("課題"), &Prog::default());
        assert_eq!(r.made, [d.join("課題/課題.zip")]);
        assert_eq!(unzip(&r.made[0], &Prog::default()).made, [d.join("課題/課題")]);
        assert!(d.join("課題/課題/中/絵.png").is_file());
        // もとに戻すとごみ箱へ。もとのファイルは無事
        assert!(ops::run(Job::Undo(u.done.unwrap()), 0, true).error.is_none());
        assert!(!d.join("課題 (2)").exists() && d.join("課題/日本語 メモ.txt").exists());
        let _ = fs::remove_dir_all(&d);
    }
    #[test]
    fn stops_and_cleans() {
        let d = place("stop");
        let p = Prog::default();
        p.stop.store(true, SeqCst);
        let r = zip(&[d.join("課題")], &d, &p);
        assert!(r.quiet && r.made.is_empty() && !d.join("課題.zip").exists());
        fs::write(d.join("こわれた.zip"), "これはzipではない").unwrap();
        assert!(unzip(&d.join("こわれた.zip"), &Prog::default()).error.is_some());
        assert!(!d.join("こわれた").exists());
        let _ = fs::remove_dir_all(&d);
    }
    #[test]
    fn never_leaves_the_folder() {
        assert_eq!(inside("../悪い.txt"), None);
        assert_eq!(inside("a/../../悪い.txt"), None);
        assert_eq!(inside("C:\\Windows\\x.dll"), Some(["C_", "Windows", "x.dll"].iter().collect()));
        assert_eq!(inside("/etc/x"), Some(["etc", "x"].iter().collect()));
        assert_eq!(inside("a/NUL/x."), Some(["a", "_NUL", "x._"].iter().collect()));
        assert_eq!(inside("//"), None);
        assert_eq!(decode(&[0x8e, 0x91, 0x97, 0xbf]), "資料");
        let d = place("evil");
        let mut z = zip::ZipWriter::new(File::create(d.join("evil.zip")).unwrap());
        z.start_file("../悪い.txt", zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(b"x").unwrap();
        z.finish().unwrap();
        assert!(unzip(&d.join("evil.zip"), &Prog::default()).error.is_some());
        assert!(!d.parent().unwrap().join("悪い.txt").exists() && !d.join("evil").exists());
        let _ = fs::remove_dir_all(&d);
    }
    #[test]
    fn other_kinds() {
        let d = place("tar");
        let ok = std::process::Command::new("tar").arg("-czf").arg(d.join("x.tar.gz")).arg("-C").arg(&d).arg("課題").status().is_ok_and(|s| s.success());
        if ok {
            let u = unzip(&d.join("x.tar.gz"), &Prog::default());
            println!("{u:?}");
            assert_eq!(u.made, [d.join("x")]);
        }
        let _ = fs::remove_dir_all(&d);
    }
}
