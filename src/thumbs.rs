//! 絵の一覧に出す、ファイルの小さな見本。
//! 作るのはWindows自身（エクスプローラーと同じ見本の置き場所を使うので、2回目からは速い）。
//! Windowsが作れない .blend だけは、ファイルの頭に入っている見本を自分で読む。
use crate::files::{Entry, Msg, Wake};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

#[derive(Clone)]
struct Want {
    path: PathBuf,
    time: Option<SystemTime>,
    px: u32,
    cloud: bool,
}
/// 幅、高さ、透明度を掛け終わったRGBA
pub type Pic = (usize, usize, Vec<u8>);
struct Have {
    time: Option<SystemTime>,
    px: u32,
    /// None は「見本のないファイル」
    tex: Option<egui::TextureHandle>,
    bytes: usize,
    used: u64,
}
#[derive(Default)]
struct Desk {
    queue: Vec<Want>,
    doing: HashSet<PathBuf>,
}
pub struct Thumbs {
    desk: Arc<(Mutex<Desk>, Condvar)>,
    have: HashMap<PathBuf, Have>,
    turn: u64,
    next: Vec<Want>,
    started: bool,
}
/// 覚えておく量の上限。これを超えたら、しばらく見ていないものから忘れる
const MOST: usize = 64 << 20;

impl Thumbs {
    pub fn new() -> Thumbs {
        Thumbs { desk: Default::default(), have: HashMap::new(), turn: 0, next: vec![], started: false }
    }
    /// 今見えているファイルの見本。なければ頼んでおく。古いものがあれば、それを出しておく
    pub fn get(&mut self, e: &Entry, px: u32) -> Option<egui::TextureHandle> {
        let h = self.have.get_mut(&e.path);
        if h.as_ref().is_none_or(|h| h.time != e.time || h.px < px && h.tex.is_some()) {
            self.next.push(Want { path: e.path.clone(), time: e.time, px, cloud: e.cloud });
        }
        h.and_then(|h| {
            h.used = self.turn;
            h.tex.clone()
        })
    }
    /// 1こま描き終わった。見えなくなったものへの頼みは取り下げる
    pub fn flush(&mut self, tx: &Sender<Msg>, wake: &Wake) {
        self.turn += 1;
        let mut v = std::mem::take(&mut self.next);
        if v.is_empty() && !self.started {
            return;
        }
        if !std::mem::replace(&mut self.started, true) {
            for _ in 0..3 {
                let (desk, tx, wake) = (self.desk.clone(), tx.clone(), wake.clone());
                std::thread::spawn(move || work(desk, tx, wake));
            }
        }
        // 後ろから取り出すので、上にあるものから順に出る
        v.reverse();
        if let Ok(mut d) = self.desk.0.lock() {
            v.retain(|w| !d.doing.contains(&w.path));
            let some = !v.is_empty();
            d.queue = v;
            if some {
                self.desk.1.notify_all();
            }
        }
    }
    pub fn put(&mut self, ctx: &egui::Context, path: PathBuf, time: Option<SystemTime>, px: u32, pic: Option<Pic>) {
        let bytes = pic.as_ref().map_or(64, |p| p.2.len());
        let tex = pic.map(|(w, h, b)| ctx.load_texture("thumb", egui::ColorImage::from_rgba_premultiplied([w, h], &b), egui::TextureOptions::LINEAR));
        self.have.insert(path, Have { time, px, tex, bytes, used: self.turn });
        let mut all: usize = self.have.values().map(|h| h.bytes).sum();
        if all > MOST || self.have.len() > 20_000 {
            let mut v: Vec<_> = self.have.iter().map(|(p, h)| (h.used, h.bytes, p.clone())).collect();
            v.sort();
            for (used, b, p) in v {
                // 今見えているものは残す
                if all <= MOST * 3 / 4 && self.have.len() < 15_000 || used + 2 > self.turn {
                    break;
                }
                self.have.remove(&p);
                all -= b;
            }
        }
    }
    pub fn clear(&mut self) {
        self.have.clear();
    }
}

fn work(desk: Arc<(Mutex<Desk>, Condvar)>, tx: Sender<Msg>, wake: Wake) {
    let _com = os::ready();
    loop {
        let w = {
            let Ok(mut d) = desk.0.lock() else { return };
            loop {
                if let Some(w) = d.queue.pop() {
                    d.doing.insert(w.path.clone());
                    break w;
                }
                d = match desk.1.wait(d) {
                    Ok(d) => d,
                    Err(_) => return,
                };
            }
        };
        let pic = os::make(&w.path, w.px, w.cloud).or_else(|| if !w.cloud && crate::files::ext(&w.path.to_string_lossy()) == "blend" { blend(&w.path) } else { None });
        if tx.send(Msg::Thumb { path: w.path.clone(), time: w.time, px: w.px, pic }).is_err() {
            return;
        }
        if let Ok(mut d) = desk.0.lock() {
            d.doing.remove(&w.path);
        }
        wake();
    }
}

/// .blend の頭のほうにある見本（TEST という区切りの中の、下から上への絵）
fn blend(p: &Path) -> Option<Pic> {
    use std::io::Read;
    let mut f = std::io::BufReader::new(std::fs::File::open(p).ok()?);
    let mut m = [0u8; 4];
    f.read_exact(&mut m).ok()?;
    let f = std::io::Cursor::new(m).chain(f);
    if m == [0x28, 0xb5, 0x2f, 0xfd] {
        // 「圧縮して保存」したもの。見本は頭のほうにあるので、全部はほどかない
        blend_in(&mut Zstd { from: Some(f), now: None })
    } else {
        blend_in(&mut { f })
    }
}
/// 圧縮された .blend は、短く区切った zstd がいくつも並んでいる
struct Zstd<R: std::io::Read> {
    from: Option<R>,
    now: Option<ruzstd::decoding::StreamingDecoder<R, ruzstd::decoding::FrameDecoder>>,
}
impl<R: std::io::Read> std::io::Read for Zstd<R> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.now.is_none() {
                let Some(r) = self.from.take() else { return Ok(0) };
                self.now = Some(ruzstd::decoding::StreamingDecoder::new(r).map_err(std::io::Error::other)?);
            }
            let n = self.now.as_mut().unwrap().read(b)?;
            if n > 0 || b.is_empty() {
                return Ok(n);
            }
            self.from = self.now.take().map(|d| d.into_inner());
        }
    }
}
fn blend_in(f: &mut dyn std::io::Read) -> Option<Pic> {
    use std::io::Read;
    let skip = |f: &mut dyn Read, n: u64| (n < 64 << 20 && std::io::copy(&mut f.take(n), &mut std::io::sink()).is_ok_and(|m| m == n)).then_some(());
    let mut h = [0u8; 12];
    f.read_exact(&mut h).ok()?;
    if &h[..7] != b"BLENDER" {
        return None;
    }
    // Blender 5からは、頭の書き方が新しくなった（BLENDER17-01v0500）
    let new = h[7].is_ascii_digit();
    let wide = new || h[7] == b'-';
    if new {
        skip(f, std::str::from_utf8(&h[7..9]).ok()?.parse::<u64>().ok()?.checked_sub(12)?)?;
    } else if h[8] != b'v' {
        return None;
    }
    let size = if new { 32 } else if wide { 24 } else { 20 };
    for _ in 0..40 {
        let mut b = [0u8; 32];
        f.read_exact(&mut b[..size]).ok()?;
        let len = if new { u64::from_le_bytes(b[16..24].try_into().ok()?) } else { u32::from_le_bytes(b[4..8].try_into().ok()?) as u64 };
        match &b[..4] {
            b"TEST" => {
                let mut d = [0u8; 8];
                f.read_exact(&mut d).ok()?;
                let (w, h) = (u32::from_le_bytes(d[..4].try_into().ok()?) as usize, u32::from_le_bytes(d[4..].try_into().ok()?) as usize);
                if !(1..=1024).contains(&w) || !(1..=1024).contains(&h) || len != (w * h * 4 + 8) as u64 {
                    return None;
                }
                let mut px = vec![0u8; w * h * 4];
                f.read_exact(&mut px).ok()?;
                let mut out: Vec<u8> = px.chunks_exact(w * 4).rev().flatten().copied().collect();
                for p in out.chunks_exact_mut(4) {
                    let a = p[3] as u32;
                    (0..3).for_each(|i| p[i] = (p[i] as u32 * a / 255) as u8);
                }
                return Some((w, h, out));
            }
            b"ENDB" | b"DNA1" | b"DATA" => return None,
            _ => skip(f, len)?,
        };
    }
    None
}

#[cfg(windows)]
mod os {
    use super::*;
    use windows::core::*;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;

    pub struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    pub fn ready() -> Com {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
        Com
    }
    pub fn make(p: &Path, px: u32, cloud: bool) -> Option<Pic> {
        let icon = matches!(crate::files::ext(&p.to_string_lossy()).as_str(), "exe" | "lnk" | "msi" | "url" | "ico");
        // クラウドにあるファイルは、見本のためだけにダウンロードしない
        let flags = if icon { SIIGBF_ICONONLY } else if cloud { SIIGBF_THUMBNAILONLY | SIIGBF_INCACHEONLY } else { SIIGBF_THUMBNAILONLY };
        unsafe {
            let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None).ok()?;
            let b = f.GetImage(SIZE { cx: px as i32, cy: px as i32 }, flags).ok()?;
            let r = read(b);
            let _ = DeleteObject(b.into());
            r
        }
    }
    unsafe fn read(b: HBITMAP) -> Option<Pic> {
        unsafe {
            let mut m = BITMAP::default();
            if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some(&mut m as *mut _ as _)) == 0 || !(1..=2048).contains(&m.bmWidth) || !(1..=2048).contains(&m.bmHeight.abs()) {
                return None;
            }
            let (w, h) = (m.bmWidth, m.bmHeight.abs());
            let mut i = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut v = vec![0u8; (w * h * 4) as usize];
            let dc = GetDC(None);
            let n = GetDIBits(dc, b, 0, h as u32, Some(v.as_mut_ptr() as _), &mut i, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            if n == 0 {
                return None;
            }
            // 透明度のない絵は、全部0になっている
            let solid = v.chunks_exact(4).all(|p| p[3] == 0);
            for p in v.chunks_exact_mut(4) {
                p.swap(0, 2);
                if solid {
                    p[3] = 255;
                }
            }
            Some((w as usize, h as usize, v))
        }
    }
}
#[cfg(not(windows))]
mod os {
    use super::*;
    pub fn ready() {}
    pub fn make(p: &Path, px: u32, _: bool) -> Option<Pic> {
        if !matches!(crate::files::ext(&p.to_string_lossy()).as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp") {
            return None;
        }
        let i = image::open(p).ok()?.thumbnail(px, px).into_rgba8();
        Some((i.width() as usize, i.height() as usize, i.into_raw()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn place(n: &str) -> PathBuf {
        let p = std::env::temp_dir().canonicalize().unwrap().to_string_lossy().trim_start_matches("\\\\?\\").to_string();
        Path::new(&p).join(format!("suisui-thumb-{}-{n}", std::process::id()))
    }
    #[test]
    fn blend_files() {
        // 2×2、下の段が赤と緑、上の段が青と白
        let px: Vec<u8> = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 255, 255]].concat();
        let body = [&2u32.to_le_bytes()[..], &2u32.to_le_bytes(), &px].concat();
        let old = |code: &[u8; 4], b: &[u8]| [&code[..], &(b.len() as u32).to_le_bytes(), &[0; 16], b].concat();
        let new = |code: &[u8; 4], b: &[u8]| [&code[..], &[0; 12], &(b.len() as u64).to_le_bytes(), &[0; 8], b].concat();
        for (n, f) in [("old.blend", [&b"BLENDER-v402"[..], &old(b"REND", &[0; 72]), &old(b"TEST", &body)].concat()), ("new.blend", [&b"BLENDER17-01v0503"[..], &new(b"REND", &[0; 72]), &new(b"TEST", &body)].concat())] {
            let p = place(n);
            // そのままのものと、2つに区切って圧縮したもの
            let z = |b: &[u8]| ruzstd::encoding::compress_to_vec(b, ruzstd::encoding::CompressionLevel::Fastest);
            for f in [f.clone(), [z(&f[..100]), z(&f[100..])].concat()] {
                std::fs::write(&p, f).unwrap();
                let (w, h, b) = blend(&p).unwrap();
                assert_eq!((w, h, &b[..4], &b[8..12]), (2, 2, &[0u8, 0, 255, 255][..], &[255u8, 0, 0, 255][..]));
            }
            let _ = std::fs::remove_file(p);
        }
        let p = place("broken.blend");
        std::fs::write(&p, b"BLENDER-v402TEST\xff\xff\xff\xff").unwrap();
        assert!(blend(&p).is_none());
        let _ = std::fs::remove_file(p);
    }
    #[test]
    fn pictures() {
        let _c = os::ready();
        let p = place("赤.png");
        image::RgbImage::from_pixel(400, 200, image::Rgb([200, 30, 30])).save(&p).unwrap();
        let (w, h, b) = os::make(&p, 128, false).expect("見本が作れない");
        println!("{w}×{h} {:?}", &b[..4]);
        assert!(w <= 128 && w >= 96 && (h * 2).abs_diff(w) <= 2);
        let m = (h / 2 * w + w / 2) * 4;
        assert!(b[m] > 180 && b[m + 1] < 60 && b[m + 2] < 60 && b[m + 3] == 255);
        let _ = std::fs::remove_file(p);
        let p = place("字.txt");
        std::fs::write(&p, "x").unwrap();
        assert!(os::make(&p, 128, false).is_none());
        let _ = std::fs::remove_file(p);
        #[cfg(windows)]
        assert!(os::make(Path::new("C:\\Windows\\System32\\notepad.exe"), 128, false).is_some());
    }
}
