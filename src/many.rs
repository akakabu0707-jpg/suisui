//! まとめて名前を変えるときの、新しい名前の決め方。ファイルには触らない。
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    /// 同じ名前に番号を付ける
    Number,
    /// 文字を置き換える
    Swap,
    /// 前や後ろに足す
    Add,
}
#[derive(Clone)]
pub struct Many {
    pub items: Vec<(PathBuf, bool)>,
    pub way: Way,
    pub base: String,
    pub first: String,
    pub digits: usize,
    pub find: String,
    pub with: String,
    pub head: String,
    pub tail: String,
    pub fresh: bool,
}
/// 名前と拡張子に分ける。フォルダーには拡張子がない
fn split(name: &str, dir: bool) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && !dir => name.split_at(i),
        _ => (name, ""),
    }
}
pub fn name_of(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into_owned()
}
impl Many {
    pub fn new(items: Vec<(PathBuf, bool)>) -> Many {
        let base = items.first().map(|(p, d)| {
            let n = name_of(p);
            // 最後の番号だけを外す。「カット03_0001」なら「カット03_」
            let s = split(&n, *d).0;
            s.trim_end_matches(')').trim_end_matches(|c: char| c.is_ascii_digit()).trim_end_matches(|c: char| " _-(".contains(c)).to_string() + "_"
        }).unwrap_or_default();
        // もとの番号が「0001」のような形なら、けたをそろえる
        let was = items.first().map_or(0, |(p, d)| {
            let n = name_of(p);
            let s = split(&n, *d).0;
            let k = s.len() - s.trim_end_matches(|c: char| c.is_ascii_digit()).len();
            if (3..=8).contains(&k) { k } else { 0 }
        });
        let digits = items.len().to_string().len().max(2).max(was);
        Many { items, way: Way::Number, base, first: "1".into(), digits, find: String::new(), with: String::new(), head: String::new(), tail: String::new(), fresh: true }
    }
    /// (今の場所, 新しい名前)
    pub fn plan(&self) -> Vec<(PathBuf, String)> {
        let first: u64 = self.first.trim().parse().unwrap_or(1);
        self.items.iter().enumerate().map(|(i, (p, dir))| {
            let old = name_of(p);
            let (stem, ext) = split(&old, *dir);
            let new = match self.way {
                Way::Number => format!("{}{:0w$}", self.base, first.saturating_add(i as u64), w = self.digits),
                Way::Swap if self.find.is_empty() => stem.to_string(),
                Way::Swap => stem.replace(&self.find, &self.with),
                Way::Add => format!("{}{stem}{}", self.head, self.tail),
            };
            (p.clone(), new + ext)
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn new(v: &[&str]) -> Many {
        Many::new(v.iter().map(|n| (Path::new("/a").join(n), false)).collect())
    }
    fn names(m: &Many) -> Vec<String> {
        m.plan().into_iter().map(|p| p.1).collect()
    }
    #[test]
    fn ways() {
        let mut m = new(&["カット 3.png", "b.tar.gz", ".gitignore", "x"]);
        assert_eq!(m.base, "カット_");
        assert_eq!(names(&m), ["カット_01.png", "カット_02.gz", "カット_03", "カット_04"]);
        let n = new(&["カット03_0001.png"]);
        assert_eq!((n.base.as_str(), n.digits), ("カット03_", 4));
        m.first = "98".into();
        m.digits = 3;
        assert_eq!(names(&m)[..2], ["カット_098.png", "カット_099.gz"]);
        m.way = Way::Swap;
        assert_eq!(names(&m)[0], "カット 3.png");
        (m.find, m.with) = ("カット".into(), "shot".into());
        assert_eq!(names(&m)[..2], ["shot 3.png", "b.tar.gz"]);
        m.way = Way::Add;
        (m.head, m.tail) = ("A_".into(), "_v2".into());
        assert_eq!(names(&m)[0], "A_カット 3_v2.png");
        m.items[0].1 = true;
        assert_eq!(names(&m)[0], "A_カット 3.png_v2");
    }
}
