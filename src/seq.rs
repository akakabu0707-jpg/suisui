//! 連番の画像（レンダリング結果など）を1つにまとめて見せるための、見分け方と再生。
use crate::files::{Entry, Wake};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

pub struct Seq {
    /// (番号, 場所)。番号の順
    pub files: Vec<(u64, PathBuf)>,
    /// 抜けている番号。(はじめ, 終わり)
    pub gaps: Vec<(u64, u64)>,
    wide: usize,
}
impl Seq {
    pub fn lost(&self) -> u64 {
        self.gaps.iter().map(|g| g.1 - g.0 + 1).sum()
    }
    /// 抜けている番号を、短く書く
    pub fn lost_text(&self) -> String {
        let one = |g: &(u64, u64)| if g.0 == g.1 { format!("{:0w$}", g.0, w = self.wide) } else { format!("{:0w$}〜{:0w$}", g.0, g.1, w = self.wide) };
        let s = self.gaps.iter().take(4).map(one).collect::<Vec<_>>().join("、");
        if self.gaps.len() > 4 { format!("{s} など{}枚", self.lost()) } else { s }
    }
}
/// 写真（jpg）は、撮った順の番号が付いているだけなので、まとめない
pub fn kind(ext: &str) -> bool {
    matches!(ext, "png" | "exr" | "tif" | "tiff" | "tga" | "bmp" | "webp" | "dpx" | "hdr")
}
/// (番号の前, 番号, 番号の後ろ)
fn cut(name: &str) -> Option<(&str, &str, &str)> {
    let dot = name.rfind('.')?;
    let b = name.as_bytes();
    let end = (0..dot).rev().find(|i| b[*i].is_ascii_digit())? + 1;
    let from = (0..end).rev().find(|i| !b[*i].is_ascii_digit()).map_or(0, |i| i + 1);
    (end - from >= 3 && end - from <= 9).then(|| (&name[..from], &name[from..end], &name[end..]))
}
/// 同じ名前で番号だけが違う画像が、5枚以上つづいていたら1つにする
pub fn group(items: Vec<Entry>) -> Vec<Entry> {
    let mut sets: HashMap<(String, usize, String), Vec<(u64, usize)>> = HashMap::new();
    for (i, e) in items.iter().enumerate() {
        if e.dir || !kind(&crate::files::ext(&e.name)) {
            continue;
        }
        if let Some((a, n, b)) = cut(&e.name) {
            if let Ok(v) = n.parse() {
                sets.entry((a.to_lowercase(), n.len(), b.to_lowercase())).or_default().push((v, i));
            }
        }
    }
    let mut gone = HashSet::new();
    let mut made = vec![];
    for ((_, wide, _), mut v) in sets {
        v.sort();
        let (first, last) = (v[0].0, v[v.len() - 1].0);
        // ばらばらの番号は、連番ではない
        if v.len() < 5 || (v.len() as u64) * 2 < last - first + 1 {
            continue;
        }
        let gaps = v.windows(2).filter(|w| w[1].0 > w[0].0 + 1).map(|w| (w[0].0 + 1, w[1].0 - 1)).collect();
        let one = &items[v[0].1];
        let Some((a, _, b)) = cut(&one.name) else { continue };
        let name = format!("{a}[{first:0wide$}-{last:0wide$}]{b}");
        made.push(Entry {
            key: crate::files::norm(&name),
            name,
            path: one.path.clone(),
            place: None,
            dir: false,
            hidden: one.hidden,
            cloud: v.iter().any(|(_, i)| items[*i].cloud),
            size: v.iter().map(|(_, i)| items[*i].size).sum(),
            time: v.iter().filter_map(|(_, i)| items[*i].time).max(),
            born: v.iter().filter_map(|(_, i)| items[*i].born).max(),
            seq: Some(Arc::new(Seq { files: v.iter().map(|(n, i)| (*n, items[*i].path.clone())).collect(), gaps, wide })),
        });
        gone.extend(v.iter().map(|x| x.1));
    }
    if made.is_empty() {
        return items;
    }
    items.into_iter().enumerate().filter(|(i, _)| !gone.contains(i)).map(|x| x.1).chain(made).collect()
}

// ---- 再生 ----
pub struct Frame {
    pub size: [usize; 2],
    pub full: [u32; 2],
    pub rgba: Vec<u8>,
}
#[derive(Default)]
struct Ring {
    at: usize,
    /// 読めなかったコマは None
    ready: BTreeMap<usize, Option<Arc<Frame>>>,
    busy: HashSet<usize>,
    stop: bool,
}
/// 先に読んでおく数。これより多くはメモリに持たない
const AHEAD: usize = 16;
pub struct Play {
    ring: Arc<(Mutex<Ring>, Condvar)>,
    pub seq: Arc<Seq>,
    /// 今のコマ。小数は、次のコマまでの進み
    pub at: f32,
    pub on: bool,
    /// 実際に出せている速さ
    pub real: f32,
    /// いま絵に出しているコマ
    pub shown: Option<usize>,
}
impl Drop for Play {
    fn drop(&mut self) {
        self.ring.0.lock().unwrap().stop = true;
        self.ring.1.notify_all();
    }
}
impl Play {
    pub fn new(seq: Arc<Seq>, wake: Wake) -> Play {
        let ring = Arc::new((Mutex::new(Ring::default()), Condvar::new()));
        let n = seq.files.len();
        for _ in 0..std::thread::available_parallelism().map_or(2, |c| c.get() / 2).clamp(2, 4) {
            let (ring, seq, wake) = (ring.clone(), seq.clone(), wake.clone());
            std::thread::spawn(move || loop {
                let mut r = ring.0.lock().unwrap();
                let i = loop {
                    if r.stop {
                        return;
                    }
                    let next = (0..AHEAD.min(n)).map(|k| (r.at + k) % n).find(|i| !r.ready.contains_key(i) && !r.busy.contains(i));
                    match next {
                        Some(i) => break i,
                        None => r = ring.1.wait(r).unwrap(),
                    }
                };
                r.busy.insert(i);
                drop(r);
                let f = load(&seq.files[i].1).map(Arc::new);
                let mut r = ring.0.lock().unwrap();
                r.busy.remove(&i);
                r.ready.insert(i, f);
                drop(r);
                wake();
            });
        }
        Play { ring, seq, at: 0.0, on: true, real: 0.0, shown: None }
    }
    pub fn seek(&mut self, i: usize) {
        self.at = i.min(self.seq.files.len() - 1) as f32;
    }
    /// 時間を進める。まだ読めていないコマは飛ばさずに待つ。(今のコマ, 絵, 読み終わったか)
    pub fn step(&mut self, dt: f32, fps: f32) -> (usize, Option<Arc<Frame>>, bool) {
        let n = self.seq.files.len();
        let mut r = self.ring.0.lock().unwrap();
        let was = self.at as usize;
        if self.on && r.ready.contains_key(&was) {
            let to = self.at + dt * fps;
            // 次のコマが読めているところまで
            let mut k = was;
            while k < to as usize && r.ready.contains_key(&((k + 1) % n)) {
                k += 1;
            }
            self.at = if k < to as usize { k as f32 + 0.99 } else { to };
            let went = (k - was) as f32 / dt.max(1e-3);
            self.real += (went - self.real) * (dt * 1.5).min(1.0);
            self.at %= n as f32;
        }
        let i = (self.at as usize).min(n - 1);
        if r.at != i {
            r.at = i;
            r.ready.retain(|k, _| (k + n - i) % n < AHEAD);
            self.ring.1.notify_all();
        }
        let f = r.ready.get(&i);
        (i, f.cloned().flatten(), f.is_some())
    }
}
/// 1枚を、見るのに足りる大きさで読む
fn load(p: &Path) -> Option<Frame> {
    let mut img = open(p)?;
    let full = [img.width(), img.height()];
    if full[0].max(full[1]) > 1280 {
        img = img.thumbnail(1280, 1280);
    }
    let b = img.into_rgba8();
    Some(Frame { size: [b.width() as usize, b.height() as usize], full, rgba: b.into_raw() })
}
/// 画像を開く。exrなど、明るさをそのまま持つ形は、画面用の明るさに直す
pub fn open(p: &Path) -> Option<image::DynamicImage> {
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
    if matches!(img, image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_)) {
        let mut f = img.into_rgba32f();
        for p in f.pixels_mut() {
            for c in &mut p.0[..3] {
                let v = c.clamp(0.0, 1.0);
                *c = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
            }
        }
        img = image::DynamicImage::ImageRgba32F(f);
    }
    Some(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn e(n: &str) -> Entry {
        Entry { name: n.into(), key: n.into(), path: n.into(), place: None, dir: false, hidden: false, cloud: false, size: 10, time: None, born: None, seq: None }
    }
    #[test]
    fn groups() {
        let mut v: Vec<Entry> = (1..=12).filter(|i| ![4, 7, 8].contains(i)).map(|i| e(&format!("カット03_{i:04}.png"))).collect();
        v.extend((1..=9).map(|i| e(&format!("IMG_{i:04}.jpg"))));
        v.extend((1..=9).map(|i| e(&format!("絵{i}.png"))));
        v.extend([1, 500, 900, 1200, 4000].map(|i| e(&format!("メモ{i:04}.png"))));
        v.extend((0..5).map(|i| e(&format!("{i:04}.exr"))));
        let g = group(v);
        let s: Vec<_> = g.iter().filter(|e| e.seq.is_some()).collect();
        assert_eq!(s.len(), 2);
        let a = s.iter().find(|e| e.name == "カット03_[0001-0012].png").unwrap();
        let q = a.seq.as_ref().unwrap();
        assert_eq!((a.size, q.files.len(), q.lost(), q.lost_text().as_str()), (90, 9, 3, "0004、0007〜0008"));
        assert_eq!(a.path, Path::new("カット03_0001.png"));
        assert!(s.iter().any(|e| e.name == "[0000-0004].exr"));
        assert_eq!(g.len(), 9 + 9 + 5 + 2);
        assert_eq!(cut("カット12.png"), None);
        assert_eq!(cut("a_0010_v2.png").map(|c| c.1), None);
    }
    #[test]
    fn plays_in_order() {
        let d = std::env::temp_dir().join(format!("suisui-seq-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let v: Vec<Entry> = (0..40u8).map(|i| {
            let p = d.join(format!("{i:04}.png"));
            image::RgbImage::from_pixel(64, 36, image::Rgb([i * 5, 0, 0])).save(&p).unwrap();
            let mut x = e(&format!("{i:04}.png"));
            x.path = p;
            x
        }).collect();
        // 1枚は壊れている
        std::fs::write(d.join("0005.png"), "こわれた").unwrap();
        let g = group(v);
        let mut p = Play::new(g[0].seq.clone().unwrap(), Arc::new(|| {}));
        let (mut seen, mut bad) = (vec![], 0);
        for _ in 0..4000 {
            let (i, f, ok) = p.step(0.004, 60.0);
            assert!(p.ring.0.lock().unwrap().ready.len() <= AHEAD + 4);
            if ok && seen.last() != Some(&i) {
                match f {
                    Some(f) => assert_eq!(f.rgba[0] as usize, i * 5),
                    None => bad += 1,
                }
                seen.push(i);
            }
            if seen.len() == 45 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(seen, (0..45).map(|i| i % 40).collect::<Vec<_>>());
        assert!(bad >= 1);
    }
}
