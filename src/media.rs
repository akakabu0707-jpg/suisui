//! 動画、音声、PDFを「のぞく」。再生もPDFの描画も、Windowsに入っている仕組みに頼む。
//! のぞいている間だけ別のスレッドで動き、閉じたら全部片付ける。
use crate::files::Wake;
use crate::seq::Frame;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Video,
    Sound,
    Pdf,
}
pub fn kind(ext: &str) -> Option<Kind> {
    Some(match ext {
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "m4v" | "mts" | "m2ts" | "3gp" => Kind::Video,
        "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac" | "wma" | "opus" => Kind::Sound,
        "pdf" => Kind::Pdf,
        _ => return None,
    })
}
pub enum Do {
    Play(bool),
    /// 秒、PDFではページ
    Seek(f64),
}
/// 今のようす。画面はこれを見て描く
#[derive(Default, Clone)]
pub struct Now {
    pub at: f64,
    /// 全体の秒、PDFではページ数。まだ分からなければ0
    pub all: f64,
    pub on: bool,
    pub frame: Option<Arc<Frame>>,
    /// 絵が変わるたびに増える
    pub turn: u64,
    pub error: Option<&'static str>,
}
pub struct Media {
    pub kind: Kind,
    now: Arc<Mutex<Now>>,
    ask: Sender<Do>,
    stop: Arc<AtomicBool>,
}
impl Drop for Media {
    fn drop(&mut self) {
        self.stop.store(true, SeqCst);
    }
}
impl Media {
    pub fn new(path: PathBuf, kind: Kind, wake: Wake) -> Media {
        let now = Arc::new(Mutex::new(Now { on: kind != Kind::Pdf, ..Default::default() }));
        let stop = Arc::new(AtomicBool::new(false));
        let (ask, todo) = channel();
        let w = Work { now: now.clone(), stop: stop.clone(), todo, wake };
        std::thread::spawn(move || {
            // 矢印キーで通り過ぎただけのファイルは開かない
            std::thread::sleep(std::time::Duration::from_millis(60));
            if w.live() {
                if let Err(e) = os::run(&path, kind, &w) {
                    w.set(|n| n.error = Some(e));
                }
            }
        });
        Media { kind, now, ask, stop }
    }
    pub fn now(&self) -> Now {
        self.now.lock().unwrap().clone()
    }
    pub fn go(&self, d: Do) {
        let _ = self.ask.send(d);
    }
}
struct Work {
    now: Arc<Mutex<Now>>,
    stop: Arc<AtomicBool>,
    todo: Receiver<Do>,
    wake: Wake,
}
impl Work {
    fn live(&self) -> bool {
        !self.stop.load(SeqCst)
    }
    fn set(&self, f: impl FnOnce(&mut Now)) {
        f(&mut self.now.lock().unwrap());
        (self.wake)();
    }
    fn show(&self, f: Frame) {
        self.set(|n| {
            n.frame = Some(Arc::new(f));
            n.turn += 1;
        });
    }
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::path::Path;
    use std::time::{Duration, Instant};
    use windows::core::*;
    use windows::Data::Pdf::*;
    use windows::Foundation::TimeSpan;
    use windows::Media::Core::MediaSource;
    use windows::Media::Playback::*;
    use windows::Storage::StorageFile;
    use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    type Res = std::result::Result<(), &'static str>;
    struct Com;
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    pub fn run(path: &Path, kind: Kind, w: &Work) -> Res {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let _com = Com;
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str())).and_then(|f| f.join()).map_err(|_| "開けませんでした")?;
        if kind == Kind::Pdf { pdf(&file, w) } else { play(path, &file, kind, w) }
    }

    fn pdf(file: &StorageFile, w: &Work) -> Res {
        let doc = PdfDocument::LoadFromFileAsync(file).and_then(|d| d.join()).map_err(|_| "このPDFは表示できませんでした（パスワードが付いているかもしれません）")?;
        let n = doc.PageCount().unwrap_or(0);
        if n == 0 {
            return Err("ページがありません");
        }
        w.set(|x| x.all = n as f64);
        let mut page = 0;
        loop {
            match draw(&doc, page) {
                Some(f) => w.show(f),
                None => return Err("このページは表示できませんでした"),
            }
            w.set(|x| x.at = page as f64);
            loop {
                if !w.live() {
                    return Ok(());
                }
                if let Ok(Do::Seek(p)) = w.todo.recv_timeout(Duration::from_millis(100)) {
                    // 続けて押された分は、最後だけ描く
                    let p = w.todo.try_iter().filter_map(|d| if let Do::Seek(p) = d { Some(p) } else { None }).last().unwrap_or(p);
                    let p = p.clamp(0.0, (n - 1) as f64) as u32;
                    if p != page {
                        page = p;
                        break;
                    }
                }
            }
        }
    }
    fn draw(doc: &PdfDocument, i: u32) -> Option<Frame> {
        let p = doc.GetPage(i).ok()?;
        let s = p.Size().ok()?;
        // 長いほうを1500ピクセルに
        let z = 1500.0 / s.Width.max(s.Height).max(1.0);
        let o = PdfPageRenderOptions::new().ok()?;
        o.SetDestinationWidth((s.Width * z) as u32).ok()?;
        o.SetDestinationHeight((s.Height * z) as u32).ok()?;
        let m = InMemoryRandomAccessStream::new().ok()?;
        p.RenderWithOptionsToStreamAsync(&m, &o).ok()?.join().ok()?;
        let n = m.Size().ok()? as u32;
        let r = DataReader::CreateDataReader(&m.GetInputStreamAt(0).ok()?).ok()?;
        r.LoadAsync(n).ok()?.join().ok()?;
        let mut b = vec![0u8; n as usize];
        r.ReadBytes(&mut b).ok()?;
        let img = image::load_from_memory(&b).ok()?.into_rgba8();
        let size = [img.width(), img.height()];
        Some(Frame { size: size.map(|v| v as usize), full: size, rgba: img.into_raw() })
    }

    /// 動画の絵だけを読む部品。音と時計は MediaPlayer が受け持つ
    struct Eyes {
        r: IMFSourceReader,
        size: [usize; 2],
        full: [u32; 2],
        flip: bool,
        next: Option<(i64, IMFSample)>,
    }
    const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    impl Eyes {
        fn new(path: &Path) -> Result<Eyes> {
            unsafe {
                let mut a = None;
                MFCreateAttributes(&mut a, 2)?;
                let a = a.ok_or(Error::from_hresult(HRESULT(-1)))?;
                a.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
                a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
                let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), &a)?;
                r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
                r.SetStreamSelection(VIDEO, true)?;
                let v = r.GetNativeMediaType(VIDEO, 0)?.GetUINT64(&MF_MT_FRAME_SIZE)?;
                let (w, h) = ((v >> 32) as u32, v as u32);
                // 画面で見るのに足りる大きさまで縮めて受け取る
                let z = (1280.0 / w.max(h).max(1) as f64).min(1.0);
                let even = |v: u32| (((v as f64 * z) as u32).max(2) + 1) & !1;
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, (even(w) as u64) << 32 | even(h) as u64)?;
                if r.SetCurrentMediaType(VIDEO, None, &t).is_err() {
                    t.DeleteItem(&MF_MT_FRAME_SIZE)?;
                    r.SetCurrentMediaType(VIDEO, None, &t)?;
                }
                let t = r.GetCurrentMediaType(VIDEO)?;
                let v = t.GetUINT64(&MF_MT_FRAME_SIZE)?;
                let flip = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).is_ok_and(|s| (s as i32) < 0);
                Ok(Eyes { r, size: [(v >> 32) as usize, v as u32 as usize], full: [w, h], flip, next: None })
            }
        }
        fn long(&self) -> i64 {
            unsafe { self.r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION) }.ok().and_then(|v| u64::try_from(&v).ok()).unwrap_or(0) as i64
        }
        fn seek(&mut self, t: i64) {
            self.next = None;
            let v = PROPVARIANT::from(t);
            unsafe {
                let _ = self.r.SetCurrentPosition(&GUID::zeroed(), &v);
            }
        }
        fn read(&mut self) -> Option<(i64, IMFSample)> {
            for _ in 0..50 {
                let (mut f, mut t, mut s) = (0u32, 0i64, None);
                unsafe { self.r.ReadSample(VIDEO, 0, None, Some(&mut f), Some(&mut t), Some(&mut s)) }.ok()?;
                if f & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return None;
                }
                if let Some(s) = s {
                    return Some((t, s));
                }
            }
            None
        }
        /// t の時点で見えているはずの絵。前と同じなら None
        fn at(&mut self, t: i64, live: &dyn Fn() -> bool) -> Option<Frame> {
            let mut got = None;
            for _ in 0..600 {
                if self.next.is_none() {
                    self.next = self.read();
                }
                match self.next.take() {
                    Some(n) if n.0 <= t && live() => got = Some(n.1),
                    n => {
                        self.next = n;
                        break;
                    }
                }
            }
            self.paint(&got?)
        }
        fn paint(&self, s: &IMFSample) -> Option<Frame> {
            let [w, h] = self.size;
            unsafe {
                let b = s.ConvertToContiguousBuffer().ok()?;
                let (mut p, mut n) = (std::ptr::null_mut(), 0);
                b.Lock(&mut p, None, Some(&mut n)).ok()?;
                let ok = !p.is_null() && n as usize >= w * h * 4;
                let mut out = Vec::new();
                if ok {
                    let src = std::slice::from_raw_parts(p, w * h * 4);
                    out.reserve_exact(w * h * 4);
                    for y in 0..h {
                        let y = if self.flip { h - 1 - y } else { y };
                        out.extend(src[y * w * 4..(y + 1) * w * 4].chunks_exact(4).flat_map(|c| [c[2], c[1], c[0], 255]));
                    }
                }
                let _ = b.Unlock();
                ok.then_some(Frame { size: self.size, full: self.full, rgba: out })
            }
        }
    }

    /// 再生の時計。ふつうは音を鳴らす MediaPlayer が持つ。音の出口がないPCでは、自分で数える
    enum Clock {
        Player(MediaPlayer, MediaPlaybackSession),
        Own { from: Instant, at: i64, on: bool, all: i64 },
    }
    impl Clock {
        fn player(file: &StorageFile) -> Result<Clock> {
            let p = MediaPlayer::new()?;
            // なぎさなどの「再生中」には出さない
            p.CommandManager()?.SetIsEnabled(false)?;
            p.SetVolume(0.6)?;
            p.SetIsLoopingEnabled(true)?;
            p.SetSource(&MediaSource::CreateFromStorageFile(file)?)?;
            let s = p.PlaybackSession()?;
            p.Play()?;
            Ok(Clock::Player(p, s))
        }
        /// (今の場所, 全体, 動いているか, 準備ができているか)
        fn look(&mut self) -> Result<(i64, i64, bool, bool)> {
            Ok(match self {
                Clock::Player(_, s) => {
                    let (t, all, state) = (s.Position()?.Duration, s.NaturalDuration()?.Duration, s.PlaybackState()?);
                    (t, all, matches!(state, MediaPlaybackState::Playing | MediaPlaybackState::Buffering | MediaPlaybackState::Opening), all > 0 && !matches!(state, MediaPlaybackState::None | MediaPlaybackState::Opening))
                }
                Clock::Own { from, at, on, all } => {
                    let t = *at + if *on { from.elapsed().as_nanos() as i64 / 100 } else { 0 };
                    (t % (*all).max(1), *all, *on, true)
                }
            })
        }
        fn play(&mut self, go: bool) -> Result<()> {
            let t = self.look()?.0;
            match self {
                Clock::Player(p, _) => if go { p.Play() } else { p.Pause() },
                Clock::Own { from, at, on, .. } => {
                    (*from, *at, *on) = (Instant::now(), t, go);
                    Ok(())
                }
            }
        }
        fn seek(&mut self, t: i64) -> Result<()> {
            match self {
                Clock::Player(_, s) => s.SetPosition(TimeSpan { Duration: t }),
                Clock::Own { from, at, .. } => {
                    (*from, *at) = (Instant::now(), t);
                    Ok(())
                }
            }
        }
    }
    impl Drop for Clock {
        fn drop(&mut self) {
            if let Clock::Player(p, _) = self {
                let _ = p.Pause();
                let _ = p.Close();
            }
        }
    }
    fn told(what: &str, e: &Error) {
        if cfg!(test) {
            println!("  （{what}: {e}）");
        }
    }

    fn play(path: &Path, file: &StorageFile, kind: Kind, w: &Work) -> Res {
        const NO: &str = "このWindowsでは再生できない形です。開くと、いつものアプリで再生します";
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|_| NO)?;
        }
        let r = (|| -> Result<()> {
            let mut eyes = if kind == Kind::Video { Some(Eyes::new(path)?) } else { None };
            if let Some(f) = eyes.as_mut().and_then(|e| e.at(0, &|| w.live())) {
                w.show(f);
            }
            let own = |e: &Eyes| Clock::Own { from: Instant::now(), at: 0, on: true, all: e.long() };
            let mut c = match (Clock::player(file), &eyes) {
                (Ok(c), _) => c,
                (Err(e), Some(x)) => {
                    told("音なし", &e);
                    own(x)
                }
                (Err(e), None) => return Err(e),
            };
            let mut last = 0i64;
            let began = Instant::now();
            let mut good = false;
            while w.live() {
                let mut seek = None;
                for d in w.todo.try_iter() {
                    match d {
                        Do::Play(on) => c.play(on)?,
                        Do::Seek(t) => seek = Some(t),
                    }
                }
                let (mut t, all, on, ready) = c.look()?;
                good |= ready;
                if !good && began.elapsed() > Duration::from_secs(4) {
                    // 音の出口がないなどで、始まらない。絵だけでも見せる
                    match &eyes {
                        Some(x) if x.long() > 0 => c = own(x),
                        _ => return Err(Error::from_hresult(HRESULT(-1))),
                    }
                    continue;
                }
                if let Some(to) = seek.filter(|_| all > 0) {
                    t = ((to.max(0.0) * 1e7) as i64).min(all - 1);
                    c.seek(t)?;
                    // 時計が追いつくまで少しかかるので、絵は先に出す
                    if let Some(e) = &mut eyes {
                        e.seek(t);
                    }
                    last = t;
                }
                if let Some(e) = &mut eyes {
                    if t < last - 2_000_000 || t > last + 20_000_000 {
                        e.seek(t);
                    }
                    if let Some(f) = e.at(t, &|| w.live()) {
                        w.show(f);
                    }
                }
                last = t;
                let old = w.now.lock().unwrap().clone();
                if (old.at - t as f64 / 1e7).abs() > 0.05 || old.all != all as f64 / 1e7 || old.on != on {
                    w.set(|n| (n.at, n.all, n.on) = (t as f64 / 1e7, all as f64 / 1e7, on));
                }
                std::thread::sleep(Duration::from_millis(if seek.is_some() { 60 } else if on { 6 } else { 25 }));
            }
            Ok(())
        })();
        unsafe {
            let _ = MFShutdown();
        }
        r.map_err(|e| {
            told("再生できない", &e);
            NO
        })
    }
}

#[cfg(not(windows))]
mod os {
    //! 画面の確認用のまねごと
    use super::*;
    pub fn run(path: &std::path::Path, kind: Kind, w: &Work) -> Result<(), &'static str> {
        if path.to_string_lossy().contains("だめ") {
            return Err("このWindowsでは再生できない形です。開くと、いつものアプリで再生します");
        }
        let (mut t, mut on) = (0.0f64, true);
        let all = if kind == Kind::Pdf { 12.0 } else { 95.0 };
        while w.live() {
            for d in w.todo.try_iter() {
                match d {
                    Do::Play(p) => on = p,
                    Do::Seek(p) => t = p.clamp(0.0, all - 1.0),
                }
            }
            let (x, y) = if kind == Kind::Pdf { (600, 848) } else { (960, 540) };
            if kind != Kind::Sound {
                let c = (t * 20.0) as usize % 255;
                w.show(Frame { size: [x, y], full: [x as u32, y as u32], rgba: (0..x * y).flat_map(|i| if kind == Kind::Pdf { [250, 250, 245, 255] } else { [c as u8, (i % x / 4) as u8, (i / x / 3) as u8, 255] }).collect() });
            }
            w.set(|n| (n.at, n.all, n.on) = (t, all, on && kind != Kind::Pdf));
            if on && kind != Kind::Pdf {
                t = (t + 0.05) % all;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    fn wait(m: &Media, f: impl Fn(&Now) -> bool) -> Now {
        let t = Instant::now();
        loop {
            let n = m.now();
            if f(&n) || n.error.is_some() || t.elapsed() > Duration::from_secs(15) {
                return n;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    /// ファイルは、テストを走らせる側で用意する（MEDIA=置き場所）
    #[test]
    fn plays() {
        let Some(d) = std::env::var_os("MEDIA").map(PathBuf::from) else { return };
        let wake: Wake = Arc::new(|| {});
        for (f, k) in [("a.mp4", Kind::Video), ("a.wav", Kind::Sound), ("a.pdf", Kind::Pdf), ("bad.mp4", Kind::Video)] {
            let m = Media::new(d.join(f), k, wake.clone());
            let n = wait(&m, |n| n.all > 0.0 && (k == Kind::Sound || n.turn > 3 || k == Kind::Pdf && n.turn > 0));
            let c = n.frame.as_ref().map(|f| (f.size, f.full, f.rgba[(f.size[1] / 2 * f.size[0] + f.size[0] / 2) * 4..][..4].to_vec()));
            println!("{f}: {:.2} / {:.2} 絵{} {c:?} {:?}", n.at, n.all, n.turn, n.error);
            m.go(Do::Play(false));
            m.go(Do::Seek(2.0));
            let turn = n.turn;
            let n = wait(&m, |n| (n.at - 2.0).abs() < 0.3 && (n.turn > turn || k == Kind::Sound));
            std::thread::sleep(Duration::from_millis(300));
            println!("  2へ: {:.2} 絵{} 止まった{}", n.at, n.turn, !m.now().on);
        }
    }
}
