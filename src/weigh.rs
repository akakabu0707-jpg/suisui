//! フォルダーの大きさを調べる。読むだけで、何も変えない。
use crate::files::{Gen, Msg, Wake};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 一度調べたところ。中へ入ったときに、すぐ出せるように
pub type Known = Arc<Mutex<HashMap<PathBuf, u64>>>;

fn sum(d: &Path, go: &dyn Fn() -> bool, known: &Known, deep: usize) -> Option<u64> {
    if let Some(n) = known.lock().unwrap().get(d) {
        return Some(*n);
    }
    let mut all = 0;
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        if !go() {
            return None;
        }
        // ほかの場所への近道は、二重に数えないようにたどらない
        let Ok(t) = e.file_type() else { continue };
        if t.is_symlink() {
            continue;
        }
        if t.is_dir() {
            all += sum(&e.path(), go, known, deep + 1)?;
        } else if let Ok(m) = e.metadata() {
            // まだクラウドにあるものは、このPCの容量を使っていない
            if !crate::sys::flags("", Some(&m)).cloud {
                all += m.len();
            }
        }
    }
    if deep < 4 {
        known.lock().unwrap().insert(d.into(), all);
    }
    Some(all)
}
pub fn start(dirs: Vec<PathBuf>, known: Known, gen: Gen, tx: Sender<Msg>, wake: Wake) {
    let g = gen.next();
    let n = 3.min(dirs.len());
    if n == 0 {
        let _ = tx.send(Msg::Weight { gen: g, sizes: vec![], done: true });
        return;
    }
    let (dirs, at, left) = (Arc::new(dirs), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(n)));
    for _ in 0..n {
        let (dirs, at, left, known, gen, tx, wake) = (dirs.clone(), at.clone(), left.clone(), known.clone(), gen.clone(), tx.clone(), wake.clone());
        // 深いフォルダーでも足りるように、少し広めに取る
        let _ = std::thread::Builder::new().stack_size(16 << 20).spawn(move || {
            let mut sizes = vec![];
            let mut last = Instant::now();
            while let Some(d) = dirs.get(at.fetch_add(1, SeqCst)) {
                let Some(n) = sum(d, &|| gen.is(g), &known, 0) else { return };
                sizes.push((d.clone(), n));
                if last.elapsed() > Duration::from_millis(200) {
                    last = Instant::now();
                    let _ = tx.send(Msg::Weight { gen: g, sizes: std::mem::take(&mut sizes), done: false });
                    wake();
                }
            }
            let done = left.fetch_sub(1, SeqCst) == 1;
            let _ = tx.send(Msg::Weight { gen: g, sizes, done });
            wake();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adds_up() {
        let d = std::env::temp_dir().join(format!("suisui-weigh-{}", std::process::id()));
        std::fs::create_dir_all(d.join("大/中/小")).unwrap();
        std::fs::create_dir_all(d.join("空")).unwrap();
        for (f, n) in [("大/a", 1000), ("大/中/b", 200), ("大/中/小/c", 30)] {
            std::fs::write(d.join(f), vec![0u8; n]).unwrap();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let known = Known::default();
        start(vec![d.join("大"), d.join("空")], known.clone(), Gen::default(), tx, Arc::new(|| {}));
        let mut got = HashMap::new();
        while let Ok(Msg::Weight { sizes, done, .. }) = rx.recv() {
            got.extend(sizes);
            if done {
                break;
            }
        }
        assert_eq!((got[&d.join("大")], got[&d.join("空")]), (1230, 0));
        assert_eq!(known.lock().unwrap()[&d.join("大").join("中")], 230);
        let _ = std::fs::remove_dir_all(&d);
    }
}
