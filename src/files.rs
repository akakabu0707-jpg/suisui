//! フォルダーの読み込み、検索、並べ替え、プレビュー。すべて画面とは別のスレッドで動く。
//! ここにはファイルを書き換える・動かす・消す処理は1つもない（それは ops.rs だけ）。
use crate::sys;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    /// 比較と検索に使う形（大文字小文字・全角半角・ひらカナの違いをなくしたもの）
    pub key: String,
    pub path: PathBuf,
    /// 検索結果のときだけ、見つかった場所
    pub place: Option<String>,
    pub dir: bool,
    pub hidden: bool,
    /// 中身がまだクラウドにあるファイル。プレビューすると勝手にダウンロードされてしまう
    pub cloud: bool,
    pub size: u64,
    pub time: Option<SystemTime>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
    Name,
    Time,
    Size,
}

pub enum Preview {
    Image { size: [usize; 2], full: [u32; 2], rgba: Vec<u8> },
    Text(String),
    /// 中身は見せられない。その理由
    None(&'static str),
}

pub enum Msg {
    /// ほかのアプリの項目で、すいすいがやること
    Menu(String),
    /// 「ファイルの場所を表示」で選ぶもの。true なら、ほかの選択はやめる
    #[cfg_attr(not(windows), allow(dead_code))]
    Select(PathBuf, bool),
    Listed { gen: u64, dir: PathBuf, result: Result<Vec<Entry>, String>, took: Duration },
    Found { gen: u64, items: Vec<Entry>, done: bool, full: bool },
    Preview { gen: u64, what: Preview },
    Drives(Vec<sys::Drive>),
    /// 見ているフォルダーに、増えたり減ったりしたものがある
    Changed(PathBuf),
    /// ファイルの見本ができた
    Thumb { path: PathBuf, time: Option<SystemTime>, px: u32, pic: Option<crate::thumbs::Pic> },
    /// 頼んだファイル操作が終わった。`undo` は元に戻す操作だったか
    Did { undo: bool, report: crate::ops::Report },
}

/// 途中で新しい依頼が来たら、古い仕事は自分でやめる。
#[derive(Clone, Default)]
pub struct Gen(Arc<AtomicU64>);
impl Gen {
    pub fn next(&self) -> u64 {
        // 番号は全体で1つの通し番号。どの画面が頼んだものか、番号だけで分かる
        static LAST: AtomicU64 = AtomicU64::new(0);
        let n = LAST.fetch_add(1, Relaxed) + 1;
        self.0.store(n, Relaxed);
        n
    }
    pub fn is(&self, g: u64) -> bool {
        self.0.load(Relaxed) == g
    }
}

pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            // Macで付けた名前は「か」と濁点が別々の文字になっている
            '\u{3099}' | '\u{309a}' => {
                let add = if c == '\u{3099}' { 1 } else { 2 };
                if let Some(p) = out.pop() {
                    let v = if p == 'ウ' { 'ヴ' } else { char::from_u32(p as u32 + add).unwrap_or(p) };
                    out.push(v);
                }
            }
            '\u{ff01}'..='\u{ff5e}' => out.extend(char::from_u32(c as u32 - 0xfee0).unwrap_or(c).to_lowercase()),
            '\u{3000}' => out.push(' '),
            '\u{3041}'..='\u{3096}' => out.push(char::from_u32(c as u32 + 0x60).unwrap_or(c)),
            c if c.is_ascii() => out.push(c.to_ascii_lowercase()),
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// 「2」が「10」より前に来る比べ方。
pub fn natural(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let run = |s: &[u8], mut k: usize| {
                while k < s.len() && s[k] == b'0' {
                    k += 1;
                }
                let from = k;
                while k < s.len() && s[k].is_ascii_digit() {
                    k += 1;
                }
                (from, k)
            };
            let ((af, at), (bf, bt)) = (run(a, i), run(b, j));
            let o = (at - af).cmp(&(bt - bf)).then_with(|| a[af..at].cmp(&b[bf..bt]));
            if o != Ordering::Equal {
                return o;
            }
            (i, j) = (at, bt);
        } else {
            if a[i] != b[j] {
                return a[i].cmp(&b[j]);
            }
            i += 1;
            j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

pub fn sort(v: &mut [Entry], by: Sort, down: bool) {
    v.sort_unstable_by(|a, b| {
        let name = || natural(&a.key, &b.key).then_with(|| a.name.cmp(&b.name));
        let o = match by {
            Sort::Name => name(),
            Sort::Time => a.time.cmp(&b.time),
            Sort::Size => a.size.cmp(&b.size),
        };
        b.dir.cmp(&a.dir).then(if down { o.reverse() } else { o }).then_with(name)
    });
}

fn entry(e: &std::fs::DirEntry) -> Entry {
    let name = e.file_name().to_string_lossy().into_owned();
    let meta = e.metadata().ok();
    let f = sys::flags(&name, meta.as_ref());
    let path = e.path();
    let dir = f.dir || e.file_type().is_ok_and(|t| t.is_symlink()) && path.is_dir();
    Entry {
        key: norm(&name),
        name,
        place: None,
        dir,
        hidden: f.hidden,
        cloud: f.cloud,
        size: if dir { 0 } else { meta.as_ref().map_or(0, |m| m.len()) },
        time: meta.and_then(|m| m.modified().ok()),
        path,
    }
}

fn say(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => "このフォルダーを見る権限がありません".into(),
        std::io::ErrorKind::NotFound => "フォルダーが見つかりません。移動か削除されたようです".into(),
        _ => format!("開けませんでした（{e}）"),
    }
}

pub type Wake = Arc<dyn Fn() + Send + Sync>;

pub fn list(dir: PathBuf, by: Sort, down: bool, gen: Gen, g: u64, tx: Sender<Msg>, wake: Wake) {
    std::thread::spawn(move || {
        let t = Instant::now();
        let result = std::fs::read_dir(&dir).map_err(|e| say(&e)).map(|it| {
            let mut v = vec![];
            for e in it.flatten() {
                if !gen.is(g) {
                    break;
                }
                v.push(entry(&e));
            }
            sort(&mut v, by, down);
            v
        });
        if gen.is(g) {
            let _ = tx.send(Msg::Listed { gen: g, dir, result, took: t.elapsed() });
            wake();
        }
    });
}

/// 見ているフォルダーの更新時刻を、ときどき確かめる。フォルダーをつかみっぱなしにしないので、
/// ほかのアプリの邪魔をしない。
pub fn watch(at: Arc<std::sync::Mutex<PathBuf>>, tx: Sender<Msg>, wake: Wake) {
    std::thread::spawn(move || {
        let mut was: Option<(PathBuf, Option<SystemTime>)> = None;
        loop {
            std::thread::sleep(Duration::from_millis(700));
            // 見せる側がもうないなら終わる（左右に並べるのをやめたとき）
            if Arc::strong_count(&at) == 1 {
                return;
            }
            let d = at.lock().map(|d| d.clone()).unwrap_or_default();
            let t = std::fs::metadata(&d).and_then(|m| m.modified()).ok();
            let now = Some((d.clone(), t));
            if was.as_ref().is_some_and(|w| w.0 == d) && was != now {
                if tx.send(Msg::Changed(d)).is_err() {
                    return;
                }
                wake();
            }
            was = now;
        }
    });
}

pub const MOST: usize = 5000;

/// 下の階層まで名前で探す。浅いところから順に見ていく。
pub fn search(root: PathBuf, words: String, hidden: bool, gen: Gen, g: u64, tx: Sender<Msg>, wake: Wake) {
    std::thread::spawn(move || {
        // 打っている途中の文字では探し始めない
        std::thread::sleep(Duration::from_millis(140));
        let words: Vec<String> = norm(&words).split_whitespace().map(Into::into).collect();
        let mut queue = std::collections::VecDeque::from([root.clone()]);
        let (mut batch, mut last, mut total) = (vec![], Instant::now(), 0);
        while let Some(d) = queue.pop_front() {
            let Ok(it) = std::fs::read_dir(&d) else { continue };
            for e in it.flatten() {
                if !gen.is(g) {
                    return;
                }
                let link = e.file_type().map_or(true, |t| t.is_symlink());
                let mut x = entry(&e);
                if x.hidden && !hidden {
                    continue;
                }
                // リンクの先へは進まない。同じ場所をぐるぐる回ることがある
                if x.dir && !link {
                    queue.push_back(x.path.clone());
                }
                if words.iter().all(|w| x.key.contains(w.as_str())) {
                    x.place = Some(d.strip_prefix(&root).map(|p| p.display().to_string()).unwrap_or_default());
                    batch.push(x);
                    total += 1;
                }
                if total >= MOST {
                    let _ = tx.send(Msg::Found { gen: g, items: batch, done: true, full: true });
                    return wake();
                }
            }
            if last.elapsed() > Duration::from_millis(60) && !batch.is_empty() {
                let _ = tx.send(Msg::Found { gen: g, items: std::mem::take(&mut batch), done: false, full: false });
                wake();
                last = Instant::now();
            }
        }
        let _ = tx.send(Msg::Found { gen: g, items: batch, done: true, full: false });
        wake();
    });
}

pub fn ext(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn preview(e: Entry, gen: Gen, g: u64, tx: Sender<Msg>, wake: Wake) {
    std::thread::spawn(move || {
        // 矢印キーを押し続けている間は、通り過ぎたファイルを開かない
        std::thread::sleep(Duration::from_millis(40));
        if !gen.is(g) {
            return;
        }
        let what = look(&e);
        if gen.is(g) {
            let _ = tx.send(Msg::Preview { gen: g, what });
            wake();
        }
    });
}

fn look(e: &Entry) -> Preview {
    if e.dir {
        return Preview::None("");
    }
    if e.cloud {
        return Preview::None("中身はクラウドにあります。開くとダウンロードされます");
    }
    if matches!(ext(&e.name).as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp") {
        return picture(&e.path).unwrap_or(Preview::None("この画像は表示できませんでした"));
    }
    text(&e.path)
}

fn picture(p: &Path) -> Option<Preview> {
    use image::ImageDecoder;
    let mut r = image::ImageReader::open(p).ok()?.with_guessed_format().ok()?;
    let mut l = image::Limits::default();
    l.max_image_width = Some(20000);
    l.max_image_height = Some(20000);
    r.limits(l);
    let mut d = r.into_decoder().ok()?;
    let turn = d.orientation().ok();
    let mut img = image::DynamicImage::from_decoder(d).ok()?;
    if let Some(t) = turn {
        img.apply_orientation(t);
    }
    let full = [img.width(), img.height()];
    if full[0].max(full[1]) > 1800 {
        img = img.thumbnail(1800, 1800);
    }
    let b = img.into_rgba8();
    Some(Preview::Image { size: [b.width() as usize, b.height() as usize], full, rgba: b.into_raw() })
}

fn text(p: &Path) -> Preview {
    use std::io::Read;
    let mut b = vec![];
    match std::fs::File::open(p) {
        Ok(f) => {
            if f.take(64 << 10).read_to_end(&mut b).is_err() {
                return Preview::None("読み込めませんでした");
            }
        }
        Err(_) => return Preview::None("読み込めませんでした"),
    }
    if b.is_empty() {
        return Preview::None("空のファイルです");
    }
    match decode(&b) {
        Some(s) => Preview::Text(s.lines().take(400).map(|l| l.chars().take(600).collect::<String>().replace('\t', "    ")).collect::<Vec<_>>().join("\n")),
        None => Preview::None("この種類の中身は表示できません"),
    }
}

pub fn decode(b: &[u8]) -> Option<String> {
    if let Some((e, _)) = encoding_rs::Encoding::for_bom(b) {
        return Some(e.decode(b).0.into_owned());
    }
    if b.contains(&0) || b.starts_with(b"%PDF") {
        return None;
    }
    match std::str::from_utf8(b) {
        Ok(s) => return Some(s.into()),
        // 64KBで切ったところが文字の途中だっただけ
        Err(e) if e.error_len().is_none() => return Some(String::from_utf8_lossy(&b[..e.valid_up_to()]).into_owned()),
        _ => {}
    }
    // 昔の日本語のテキスト
    let (s, _, bad) = encoding_rs::SHIFT_JIS.decode(b);
    let wrong = s.chars().filter(|c| *c == '\u{fffd}').count();
    (!bad || wrong <= 1).then(|| s.into_owned())
}

pub fn size(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let mut x = n as f64 / 1024.0;
    for u in ["KB", "MB", "GB"] {
        if x < 999.5 {
            return if x < 9.95 { format!("{x:.1} {u}") } else { format!("{x:.0} {u}") };
        }
        x /= 1024.0;
    }
    format!("{x:.2} TB")
}

pub fn commas(n: usize) -> String {
    let s = n.to_string();
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(',');
        }
        o.push(c);
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn order() {
        let mut v = vec!["frame10", "frame2", "frame002", "a", "frame1", "frame"];
        v.sort_by(|a, b| natural(a, b));
        assert_eq!(v, ["a", "frame", "frame1", "frame2", "frame002", "frame10"]);
    }
    #[test]
    fn same_words() {
        assert_eq!(norm("ＡＢＣ　げーむ"), norm("abc ゲーム"));
        assert_eq!(norm("か\u{3099}は\u{309a}"), norm("がぱ"));
    }
    #[test]
    fn old_text() {
        let (b, ..) = encoding_rs::SHIFT_JIS.encode("日本語のテキスト");
        assert_eq!(decode(&b).unwrap(), "日本語のテキスト");
        assert!(decode(&[0, 1, 2]).is_none());
        assert_eq!(decode(&"あい".as_bytes()[..5]).unwrap(), "あ");
    }
    #[test]
    fn sizes() {
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1536), "1.5 KB");
        assert_eq!(size(1024 * 1023), "1.0 MB");
        assert_eq!(commas(1234567), "1,234,567");
    }
}
