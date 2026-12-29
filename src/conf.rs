//! 覚えておく設定。フォルダーごとの見せ方、絵の大きさ、色。
use std::collections::HashMap;
use crate::files::Sort;
use std::path::{Path, PathBuf};

pub struct Conf {
    /// 絵で並べるかどうかを、自分で決めたフォルダー
    pub grid: HashMap<PathBuf, bool>,
    /// 並べ方を自分で決めたフォルダー。(何の順、逆順か、日時に「ここに来た日」を使うか)
    pub order: HashMap<PathBuf, (Sort, bool, bool)>,
    /// 左に留めたフォルダー
    pub pins: Vec<PathBuf>,
    /// 連番を1枚ずつ見せるフォルダー
    pub flat: Vec<PathBuf>,
    /// 連番を再生する速さ
    pub fps: f32,
    pub tile: f32,
    pub dark: Option<bool>,
    /// 左と上を透かす
    pub glass: bool,
}
pub fn downloads(d: &Path) -> bool {
    dirs::download_dir().is_some_and(|p| p == d)
}
fn file() -> Option<PathBuf> {
    Some(dirs::data_local_dir()?.join("Suisui").join("settings.txt"))
}
fn mark() -> Option<PathBuf> {
    Some(file()?.with_file_name("glass-try"))
}
/// 透かして開いてよいか。前に、開く途中でそのまま落ちていたら、もう透かさない
pub fn try_glass() -> bool {
    if !Conf::load().glass {
        return false;
    }
    let Some(m) = mark() else { return true };
    if let Ok(t) = std::fs::metadata(&m).and_then(|m| m.modified()) {
        // すぐ前の印は、同時に開いているほかの窓のもの
        if t.elapsed().map_or(true, |t| t.as_secs() > 10) {
            no_glass();
            return false;
        }
    }
    let _ = std::fs::create_dir_all(m.parent().unwrap_or(Path::new(".")));
    let _ = std::fs::write(&m, "");
    true
}
/// ちゃんと開けた
pub fn fine() {
    let _ = mark().map(std::fs::remove_file);
}
pub fn no_glass() {
    let mut c = Conf::load();
    c.glass = false;
    c.save();
    fine();
}
impl Conf {
    pub fn load() -> Conf {
        Conf::read(&file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default())
    }
    fn read(s: &str) -> Conf {
        let mut c = Conf { grid: HashMap::new(), order: HashMap::new(), pins: vec![], flat: vec![], fps: 24.0, tile: 148.0, dark: None, glass: true };
        for l in s.lines() {
            match l.split_once('=') {
                Some(("grid", p)) => drop(c.grid.insert(p.into(), true)),
                Some(("list", p)) => drop(c.grid.insert(p.into(), false)),
                Some(("sort", v)) => {
                    // 「td+」のあとに場所。n/t/s、逆順ならd、来た日ならb
                    if let Some((o, p)) = v.split_once('+') {
                        let by = if o.starts_with('t') { Sort::Time } else if o.starts_with('s') { Sort::Size } else { Sort::Name };
                        c.order.insert(p.into(), (by, o.contains('d'), o.contains('b')));
                    }
                }
                Some(("flat", p)) => c.flat.push(p.into()),
                Some(("fps", v)) => c.fps = v.parse().ok().filter(|v: &f32| v.is_finite()).unwrap_or(24.0).clamp(1.0, 120.0),
                Some(("pin", p)) => c.pins.push(p.into()),
                Some(("tile", v)) => c.tile = v.parse().ok().filter(|v: &f32| v.is_finite()).unwrap_or(148.0).clamp(88.0, 288.0),
                Some(("glass", v)) => c.glass = v == "1",
                Some(("dark", v)) => c.dark = Some(v == "1"),
                _ => {}
            }
        }
        c
    }
    fn text(&self) -> String {
        let mut s = format!("tile={}\n", self.tile);
        if let Some(d) = self.dark {
            s += &format!("dark={}\n", d as u8);
        }
        if !self.glass {
            s += "glass=0\n";
        }
        s += &format!("fps={}\n", self.fps);
        self.flat.iter().for_each(|p| s += &format!("flat={}\n", p.display()));
        self.pins.iter().for_each(|p| s += &format!("pin={}\n", p.display()));
        let mut o: Vec<_> = self.order.iter().collect();
        o.sort_by_key(|x| x.0);
        for (p, (by, down, born)) in o {
            let by = match by { Sort::Name => "n", Sort::Time => "t", Sort::Size => "s" };
            s += &format!("sort={by}{}{}+{}\n", if *down { "d" } else { "" }, if *born { "b" } else { "" }, p.display());
        }
        let mut v: Vec<_> = self.grid.iter().collect();
        v.sort();
        v.iter().for_each(|(p, g)| s += &format!("{}={}\n", if **g { "grid" } else { "list" }, p.display()));
        s
    }
    pub fn save(&mut self) {
        // なくなったフォルダーのことは忘れる
        if self.grid.len() > 500 {
            self.grid.retain(|p, _| p.is_dir());
        }
        if self.order.len() > 500 {
            self.order.retain(|p, _| p.is_dir());
        }
        let Some(f) = file() else { return };
        let _ = std::fs::create_dir_all(f.parent().unwrap_or(Path::new(".")));
        let new = f.with_extension("new");
        if std::fs::write(&new, self.text()).is_ok() {
            let _ = std::fs::rename(new, f);
        }
    }
    /// 決めていなければ名前の順。ダウンロードだけは、新しくダウンロードした順
    pub fn order(&self, d: &Path) -> (Sort, bool, bool) {
        self.order.get(d).copied().unwrap_or(if downloads(d) { (Sort::Time, true, true) } else { (Sort::Name, false, false) })
    }
    /// 決めていなければ、写真とビデオの中だけ絵で並べる
    pub fn grid(&self, d: &Path) -> bool {
        self.grid.get(d).copied().unwrap_or_else(|| [dirs::picture_dir(), dirs::video_dir()].into_iter().flatten().any(|p| d.starts_with(p)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let mut c = Conf::read("tile=999\ndark=1\ngrid=/a=b/素材\nlist=/c\npin=/z\npin=/a\nごみ\ntile");
        assert_eq!((c.tile, c.dark), (288.0, Some(true)));
        c.tile = 120.0;
        assert_eq!(Conf::read(&c.text()).pins, [Path::new("/z"), Path::new("/a")]);
        c.order.insert("/x+y=z".into(), (Sort::Time, true, true));
        assert_eq!(Conf::read(&c.text()).order(Path::new("/x+y=z")), (Sort::Time, true, true));
        assert_eq!(c.order(Path::new("/c")), (Sort::Name, false, false));
        assert!(Conf::read(&c.text()).glass);
        c.glass = false;
        assert!(!Conf::read(&c.text()).glass);
        let d = Conf::read(&c.text());
        assert_eq!((d.tile, d.dark, d.grid(Path::new("/a=b/素材")), d.grid(Path::new("/c"))), (120.0, Some(true), true, false));
    }
}
