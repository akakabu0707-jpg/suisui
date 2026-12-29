#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! すいすい：軽くて滑らかなファイラー。
mod claim;
mod conf;
mod files;
mod look;
mod many;
mod media;
mod menu;
mod ops;
mod pack;
mod select;
mod seq;
mod shell;
mod sys;
mod thumbs;
mod weigh;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontFamily, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};
use files::{Entry, Gen, Msg, Preview, Sort, Wake};
use look::{Colors, Spring};
use ops::{Job, Kind};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

const ROW: f32 = 34.0;
const SIDE: f32 = 208.0;
const TOP: f32 = 56.0;
const HEAD: f32 = 28.0;
const FOOT: f32 = 28.0;
const TABS: f32 = 40.0;

struct Spot {
    dir: PathBuf,
    pick: Option<PathBuf>,
    scroll: f32,
}

enum Shown {
    Wait,
    Image(egui::TextureHandle, Vec2, [u32; 2]),
    Text(Arc<egui::Galley>, f32, String),
    None(&'static str),
}

struct Toast {
    text: String,
    bad: bool,
    /// 「元に戻す」を付ける
    undo: bool,
    at: Instant,
}
struct Edit {
    path: PathBuf,
    text: String,
    fresh: bool,
}
/// 開いているタブ。今見ているタブの中身は App のほうにある
struct Tab {
    dir: PathBuf,
    back: Vec<Spot>,
    ahead: Vec<Spot>,
    spot: Option<Spot>,
}
/// 窓の中でのドラッグ
struct Drag {
    items: Vec<PathBuf>,
}

/// 左右に並べたとき、もう片方を取っておく。片方ずつ App と入れ替えて使う
macro_rules! halves {
    ($($f:ident: $t:ty),* $(,)?) => {
        struct Half { $($f: $t),* }
        impl App {
            fn flip(&mut self) {
                if let Some(o) = &mut self.other {
                    $(std::mem::swap(&mut self.$f, &mut o.$f);)*
                    self.side ^= 1;
                }
            }
        }
    };
}
halves! {
    marks: HashSet<PathBuf>, anchor: usize, edit: Option<Edit>, band: Option<(Pos2, HashSet<PathBuf>)>,
    next: Vec<PathBuf>, name_next: bool, quiet: bool, stale: bool, watched: Arc<std::sync::Mutex<PathBuf>>,
    tabs: Vec<Tab>, tab: usize, grid: bool, cols: usize, cell: Vec2, pill_x: Spring,
    dir: PathBuf, items: Vec<Entry>, view: Vec<u32>, pick: Option<usize>, pill: Spring, glow: Spring, scroll: Spring,
    enter: f32, way: f32, back: Vec<Spot>, ahead: Vec<Spot>, restore: Option<Spot>, by: Sort, down: bool, born: bool,
    list_gen: Gen, asked: Option<(u64, Instant)>, took: Duration, error: Option<String>,
    query: String, focus_query: bool, deep: bool, deep_gen: Gen, deep_now: Option<(u64, bool, bool)>, kept: Vec<Entry>, rows: Rect,
    weigh: Option<bool>, weigh_gen: Gen,
}

struct App {
    other: Option<Box<Half>>,
    /// 今 App に入っているのは左(0)か右(1)か。操作しているのはどちらか
    side: usize,
    active: usize,
    areas: [Rect; 2],
    side_roll: f32,
    want_split: bool,
    /// となりで開くもの。描き終わってから開く
    beside: Option<PathBuf>,
    /// つかんでいるピン留めと、つかんだ場所のずれ
    pin_drag: Option<(PathBuf, f32)>,
    /// 窓を透かせているか。だめなら、これまでどおり塗る
    glass: bool,
    /// この窓が、透かせる作りで開いたか
    opened: bool,
    glassed: Option<(bool, bool)>,
    frames: u32,
    /// 選んでいるもの。pick はその中の「今いる行」
    marks: HashSet<PathBuf>,
    anchor: usize,
    /// 切り取ったもの。貼り付けるまで薄く見せる
    cut: HashSet<PathBuf>,
    undo: Vec<ops::Done>,
    working: usize,
    /// zipの進み具合
    progs: Vec<Arc<pack::Prog>>,
    /// まとめて名前を変える窓
    many: Option<many::Many>,
    toast: Option<Toast>,
    edit: Option<Edit>,
    drag: Option<Drag>,
    /// 囲んで選ぶ。始めた場所と、始める前に選んでいたもの
    band: Option<(Pos2, HashSet<PathBuf>)>,
    /// ほかのアプリから落とされたもの。動かすか写すかを聞いている
    asking: Option<(Vec<PathBuf>, PathBuf)>,
    /// 落とせる場所
    zones: Vec<(Rect, PathBuf)>,
    /// 読み直したら選ぶもの
    next: Vec<PathBuf>,
    /// 作ったばかりのフォルダーの名前を、すぐ付けられるように
    name_next: bool,
    /// 場所を動かさずに静かに読み直しているところ
    quiet: bool,
    stale: bool,
    watched: Arc<std::sync::Mutex<PathBuf>>,
    window: isize,
    settings: bool,
    conf: conf::Conf,
    thumbs: thumbs::Thumbs,
    tabs: Vec<Tab>,
    tab: usize,
    /// 絵で並べているか。そのときの列の数と、1つ分の広さ
    grid: bool,
    cols: usize,
    cell: Vec2,
    pill_x: Spring,
    /// 絵の大きさを変えた時刻。落ち着いてから書き残す
    resized: Option<Instant>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    wake: Wake,
    dir: PathBuf,
    items: Vec<Entry>,
    /// 今見せている行。items の番号
    view: Vec<u32>,
    pick: Option<usize>,
    pill: Spring,
    glow: Spring,
    scroll: Spring,
    enter: f32,
    way: f32,
    back: Vec<Spot>,
    ahead: Vec<Spot>,
    /// 読み込みが終わったら、ここへ戻す
    restore: Option<Spot>,
    by: Sort,
    /// 日時の列に「ここに来た日」を出すか
    born: bool,
    down: bool,
    hidden: bool,
    list_gen: Gen,
    asked: Option<(u64, Instant)>,
    took: Duration,
    error: Option<String>,
    query: String,
    focus_query: bool,
    deep: bool,
    deep_gen: Gen,
    /// 下の階層まで探している間の結果。(番号, 終わったか, 上限に届いたか)
    deep_now: Option<(u64, bool, bool)>,
    kept: Vec<Entry>,
    /// 容量の大きい順に見ているか。調べ終わったら true
    weigh: Option<bool>,
    weigh_gen: Gen,
    known: weigh::Known,
    peek: bool,
    peek_t: Spring,
    peek_from: Rect,
    peek_gen: Gen,
    peek_now: u64,
    shown: Shown,
    /// 連番の再生
    /// PDFを、ホイールでどこまでめくりかけたか
    leaf: f32,
    media: Option<(media::Media, Option<egui::TextureHandle>, u64)>,
    play: Option<(seq::Play, Option<egui::TextureHandle>, [u32; 2])>,
    peek_scroll: Spring,
    places: Vec<(&'static str, PathBuf)>,
    drives: Vec<sys::Drive>,
    lively: bool,
    rows: Rect,
    title: String,
}

fn bold(s: f32) -> FontId {
    FontId::new(s, FontFamily::Name("bold".into()))
}
fn plain(s: f32) -> FontId {
    FontId::proportional(s)
}

fn fonts(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    let mut names = [vec![], vec![]];
    for (i, set) in sys::fonts().iter().enumerate() {
        for path in *set {
            let (file, index) = path.split_once('#').unwrap_or((path, "0"));
            // 日本語フォントは大きいので、全部は読み込まず、使う部分だけWindowsに出してもらう
            let Ok(file) = std::fs::File::open(file) else { continue };
            let Ok(map) = (unsafe { memmap2::Mmap::map(&file) }) else { continue };
            let map: &'static memmap2::Mmap = Box::leak(Box::new(map));
            let mut d = egui::FontData::from_static(map);
            d.index = index.parse().unwrap_or(0);
            f.font_data.insert(path.to_string(), Arc::new(d));
            names[i].push(path.to_string());
        }
    }
    let [normal, mut heavy] = names;
    let rest = f.families[&FontFamily::Proportional].clone();
    heavy.extend(normal.iter().cloned());
    heavy.extend(rest.iter().cloned());
    f.families.insert(FontFamily::Name("bold".into()), heavy);
    f.families.insert(FontFamily::Proportional, normal.iter().cloned().chain(rest).collect());
    f.families.get_mut(&FontFamily::Monospace).unwrap().extend(normal);
    ctx.set_fonts(f);
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        fonts(&cc.egui_ctx);
        cc.egui_ctx.set_theme(egui::ThemePreference::System);
        for (t, k) in [(egui::Theme::Dark, look::DARK), (egui::Theme::Light, look::LIGHT)] {
            let mut v = if t == egui::Theme::Dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            v.panel_fill = k.back;
            v.window_fill = k.raise;
            v.window_stroke = Stroke::new(1.0, k.line);
            v.override_text_color = Some(k.text);
            v.selection.bg_fill = k.pick;
            v.selection.stroke = Stroke::new(1.0, k.text);
            v.text_cursor.stroke = Stroke::new(2.0, k.main);
            // ボタンの色も、すいすいの色にそろえる
            for (w, c) in [(&mut v.widgets.inactive, k.hover), (&mut v.widgets.hovered, k.pick), (&mut v.widgets.active, k.pick), (&mut v.widgets.open, k.pick)] {
                (w.weak_bg_fill, w.bg_fill) = (c, c);
                w.corner_radius = egui::CornerRadius::same(8);
                w.bg_stroke = Stroke::NONE;
                w.fg_stroke = Stroke::new(1.0, k.text);
            }
            v.widgets.inactive.weak_bg_fill = if t == egui::Theme::Dark { k.line } else { k.hover };
            cc.egui_ctx.set_visuals_of(t, v);
        }
        cc.egui_ctx.all_styles_mut(|s| {
            s.text_styles.insert(egui::TextStyle::Button, plain(14.0));
            s.text_styles.insert(egui::TextStyle::Body, plain(14.0));
            s.spacing.button_padding = vec2(12.0, 6.0);
        });
        let (tx, rx) = channel();
        let ctx = cc.egui_ctx.clone();
        let wake: Wake = Arc::new(move || ctx.request_repaint());
        let home = dirs::home_dir().unwrap_or_else(|| "/".into());
        let mut places = vec![("ホーム", home.clone())];
        for (n, p) in [
            ("デスクトップ", dirs::desktop_dir()),
            ("ダウンロード", dirs::download_dir()),
            ("ドキュメント", dirs::document_dir()),
            ("ピクチャ", dirs::picture_dir()),
            ("ビデオ", dirs::video_dir()),
        ] {
            if let Some(p) = p.filter(|p| p.is_dir()) {
                places.push((n, p));
            }
        }
        // 渡された場所を開く。ファイルなら、その場所を開いて選んでおく
        let given = std::env::args_os().skip(1).map(PathBuf::from).filter(|p| p.exists()).find_map(|p| std::path::absolute(p).ok());
        let pick = given.clone().filter(|p| !p.is_dir());
        let start = match given {
            Some(p) if p.is_dir() => p,
            Some(p) => p.parent().map_or(home, Path::to_path_buf),
            None => home,
        };
        // つながっていないネットワークドライブは返事が遅いことがある
        let (t, w) = (tx.clone(), wake.clone());
        std::thread::spawn(move || {
            let _ = t.send(Msg::Drives(sys::drives()));
            w();
        });
        let window = {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            match cc.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
                _ => 0,
            }
        };
        let watched = Arc::new(std::sync::Mutex::new(start.clone()));
        files::watch(watched.clone(), tx.clone(), wake.clone());
        let mut a = App {
            other: None,
            side: 0,
            active: 0,
            areas: [Rect::NOTHING; 2],
            side_roll: 0.0,
            want_split: false,
            beside: None,
            pin_drag: None,
            glass: false,
            opened: false,
            glassed: None,
            frames: 0,
            marks: HashSet::new(),
            anchor: 0,
            cut: HashSet::new(),
            undo: vec![],
            working: 0,
            progs: vec![],
            many: None,
            toast: None,
            edit: None,
            drag: None,
            band: None,
            asking: None,
            zones: vec![],
            next: vec![],
            name_next: false,
            quiet: false,
            stale: false,
            watched,
            window,
            settings: false,
            conf: conf::Conf::load(),
            thumbs: thumbs::Thumbs::new(),
            tabs: vec![Tab { dir: start.clone(), back: vec![], ahead: vec![], spot: None }],
            tab: 0,
            grid: false,
            cols: 1,
            cell: vec2(1.0, ROW),
            pill_x: Spring::default(),
            resized: None,
            tx,
            rx,
            wake,
            dir: start.clone(),
            items: vec![],
            view: vec![],
            pick: None,
            pill: Spring::default(),
            glow: Spring::default(),
            scroll: Spring::default(),
            enter: 1.0,
            way: 0.0,
            back: vec![],
            ahead: vec![],
            restore: None,
            by: Sort::Name,
            born: false,
            down: false,
            hidden: false,
            list_gen: Gen::default(),
            asked: None,
            took: Duration::ZERO,
            error: None,
            query: String::new(),
            focus_query: false,
            deep: false,
            deep_gen: Gen::default(),
            deep_now: None,
            kept: vec![],
            peek: false,
            peek_t: Spring::default(),
            peek_from: Rect::ZERO,
            peek_gen: Gen::default(),
            peek_now: 0,
            shown: Shown::Wait,
            peek_scroll: Spring::default(),
            play: None,
            media: None,
            leaf: 0.0,
            weigh: None,
            weigh_gen: Gen::default(),
            known: Default::default(),
            places,
            drives: vec![],
            lively: sys::lively(),
            rows: Rect::ZERO,
            title: String::new(),
        };
        if let Some(d) = a.conf.dark {
            cc.egui_ctx.set_theme(if d { egui::Theme::Dark } else { egui::Theme::Light });
        }
        a.glass = a.conf.glass && look::clear(cc) && sys::glass(a.window, true, true, look::DARK.bar());
        a.opened = a.glass;
        a.grid = a.conf.grid(&start);
        a.next = pick.into_iter().collect();
        // 「--find 言葉」で開くと、下の階層まで探すところから始まる
        let mut args = std::env::args().skip_while(|a| a != "--find").skip(1);
        if let Some(q) = args.next() {
            (a.query, a.deep) = (q, true);
        }
        select::listen(a.window, a.watched.clone(), a.tx.clone(), a.wake.clone());
        a.ask(start);
        a
    }

    fn ask(&mut self, dir: PathBuf) {
        let g = self.list_gen.next();
        self.asked = Some((g, Instant::now()));
        let order = self.conf.order(&dir);
        files::list(dir, order, self.list_gen.clone(), g, self.tx.clone(), self.wake.clone());
    }
    fn here(&self) -> Spot {
        Spot { dir: self.dir.clone(), pick: self.picked().map(|e| e.path.clone()), scroll: self.scroll.to }
    }
    fn go(&mut self, dir: PathBuf) {
        if dir == self.dir && self.error.is_none() && self.query.is_empty() {
            return;
        }
        self.back.push(self.here());
        self.ahead.clear();
        self.way = if self.dir.starts_with(&dir) { -1.0 } else { 1.0 };
        // 上へ戻ったら、さっきまでいたフォルダーを選んでおく
        let from = self.dir.strip_prefix(&dir).ok().and_then(|r| r.components().next()).map(|c| dir.join(c));
        self.restore = Some(Spot { dir: dir.clone(), pick: from, scroll: 0.0 });
        self.ask(dir);
    }
    fn step(&mut self, ahead: bool) {
        let spot = if ahead { self.ahead.pop() } else { self.back.pop() };
        if let Some(s) = spot {
            let here = self.here();
            if ahead { self.back.push(here) } else { self.ahead.push(here) }
            self.way = if ahead { 1.0 } else { -1.0 };
            self.ask(s.dir.clone());
            self.restore = Some(s);
        }
    }
    fn up(&mut self) {
        if let Some(p) = self.dir.parent().map(Path::to_path_buf) {
            self.go(p);
        }
    }
    fn refresh(&mut self) {
        self.restore = Some(self.here());
        self.way = 0.0;
        self.ask(self.dir.clone());
    }
    /// ほかで変わったものを、見ている場所はそのままで取り込む
    fn catch_up(&mut self) {
        self.stale = false;
        if self.deep_now.is_some() {
            return;
        }
        self.quiet = true;
        self.refresh();
    }

    // ---- ファイル操作（実際に手を加えるのは ops.rs） ----
    fn targets(&self) -> Vec<PathBuf> {
        if self.marks.is_empty() {
            return vec![];
        }
        // 連番をまとめたものは、中の1枚ずつに直す
        self.view.iter().map(|i| &self.items[*i as usize]).filter(|e| self.marks.contains(&e.path)).flat_map(|e| match &e.seq {
            Some(s) => s.files.iter().map(|f| f.1.clone()).collect(),
            None => vec![e.path.clone()],
        }).collect()
    }
    fn say(&mut self, text: impl Into<String>, bad: bool) {
        self.toast = Some(Toast { text: text.into(), bad, undo: false, at: Instant::now() });
    }
    fn start(&mut self, job: Job) {
        let undo = matches!(job, Job::Undo(_));
        self.working += 1;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        ops::start(job, self.window, move |report| {
            let _ = tx.send(Msg::Did { undo, report });
            wake();
        });
    }
    /// zipの仕事。f は別のスレッドで動く
    fn pack(&mut self, what: String, f: impl FnOnce(&pack::Prog) -> ops::Report + Send + 'static) {
        let p = Arc::new(pack::Prog { what, ..Default::default() });
        self.progs.push(p.clone());
        self.working += 1;
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        ops::work(move || f(&p), move |report| {
            let _ = tx.send(Msg::Did { undo: false, report });
            wake();
        });
    }
    fn zip(&mut self) {
        let items = self.targets();
        if items.is_empty() {
            return;
        }
        // 探した結果など、場所がばらばらのときは、今いるフォルダーに作る
        let to = items[0].parent().filter(|d| items.iter().all(|p| p.parent() == Some(d))).map_or(self.dir.clone(), Path::to_path_buf);
        self.pack(if items.len() == 1 { format!("「{}」をzipに", many::name_of(&items[0])) } else { format!("{}個をzipに", items.len()) }, move |p| pack::zip(&items, &to, p));
    }
    fn unzip(&mut self) {
        for f in self.targets().into_iter().filter(|p| pack::can_open(&files::ext(&many::name_of(p)))).take(10) {
            self.pack(format!("「{}」を展開", many::name_of(&f)), move |p| pack::unzip(&f, p));
        }
    }
    /// ほかのアプリの項目を出す。何も選んでいなければ、フォルダーの何もないところの項目
    fn more(&mut self) {
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        menu::open(self.targets(), self.dir.clone(), move |s| {
            let _ = tx.send(Msg::Menu(s));
            wake();
        });
    }
    fn trash(&mut self) {
        let items = self.targets();
        if !items.is_empty() {
            self.start(Job::Trash { items });
        }
    }
    fn undo(&mut self) {
        if self.working > 0 {
            return self.say("今の作業が終わってから、元に戻せます", false);
        }
        match self.undo.pop() {
            Some(d) => self.start(Job::Undo(d)),
            None => self.say("元に戻すことはありません", false),
        }
    }
    fn copy(&mut self, cut: bool) {
        let items = self.targets();
        if items.is_empty() {
            return;
        }
        if shell::copy(&items, cut) {
            self.say(format!("{}個を{}", items.len(), if cut { "切り取りました。貼り付けると動きます" } else { "コピーしました" }), false);
            self.cut = if cut { items.into_iter().collect() } else { HashSet::new() };
        } else {
            self.say("ほかのアプリがクリップボードを使っているので、もう一度試してください", true);
        }
    }
    fn paste(&mut self) {
        if self.error.is_some() {
            return;
        }
        let Some((items, cut)) = shell::paste() else { return };
        let to = self.dir.clone();
        if cut {
            shell::forget();
            self.cut.clear();
            self.start(Job::Move { items, to });
        } else {
            self.start(Job::Copy { items, to });
        }
    }
    fn make(&mut self) {
        if self.error.is_none() {
            let name = ops::free_name(&self.dir, "新しいフォルダー");
            self.name_next = true;
            self.start(Job::Make { dir: self.dir.clone(), name });
        }
    }
    fn rename(&mut self) {
        if self.marks.len() > 1 || self.picked().is_some_and(|e| e.seq.is_some()) {
            let dirs: HashSet<&PathBuf> = self.items.iter().filter(|e| e.dir).map(|e| &e.path).collect();
            let items = self.targets().into_iter().map(|p| { let d = dirs.contains(&p); (p, d) }).collect();
            self.many = Some(many::Many::new(items));
            return;
        }
        if let Some(i) = self.pick {
            // 欄が全部見えるところまで送る
            let marks = std::mem::take(&mut self.marks);
            self.choose(i, true);
            self.marks = marks;
        }
        if let Some(e) = self.picked() {
            self.edit = Some(Edit { path: e.path.clone(), text: e.name.clone(), fresh: true });
        }
    }
    fn renamed(&mut self) {
        let Some(e) = self.edit.take() else { return };
        let old = e.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let name = e.text.trim_end().to_string();
        if name == old {
            return;
        }
        if let Some(w) = ops::bad_name(&name) {
            return self.say(w, true);
        }
        self.start(Job::Rename { item: e.path, name });
    }
    /// 落とす先が同じドライブなら動かす、違うドライブなら写す。エクスプローラーと同じ
    fn moves(&self, items: &[PathBuf], to: &Path, m: egui::Modifiers) -> bool {
        let drive = |p: &Path| p.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase());
        !m.ctrl && (m.shift || items.iter().all(|p| drive(p) == drive(to)))
    }
    fn did(&mut self, undo: bool, r: ops::Report) {
        self.working = self.working.saturating_sub(1);
        // 終わったものは、もう持ち主が自分だけ
        self.progs.retain(|p| Arc::strong_count(p) > 1);
        if r.quiet {
            self.say("やめました。途中までのものは片付けました", false);
        }
        if let Some(d) = r.done.filter(|_| !undo) {
            let n = d.pairs.len();
            let one = d.pairs[0].1.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let was = d.pairs[0].0.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let what = if n == 1 { format!("「{}」", if d.kind == Kind::Trash { &was } else { &one }) } else { format!("{n}個") };
            let mut text = match d.kind {
                Kind::Copy => format!("{what}を写しました"),
                Kind::Move => format!("{what}を動かしました"),
                Kind::Trash => format!("{what}をごみ箱に入れました"),
                Kind::Make => "フォルダーを作りました".into(),
                Kind::Pack => format!("{what}を作りました"),
                Kind::Unpack => format!("{what}に展開しました"),
                Kind::Rename if n > 1 => format!("{n}個の名前を変えました"),
                Kind::Rename if files::ext(&was) != files::ext(&one) => format!("名前を「{one}」にしました（拡張子が変わりました）"),
                Kind::Rename => format!("名前を「{one}」にしました"),
            };
            if r.mixed > 0 {
                text += &format!("（置き換えた{}個は戻せません）", r.mixed);
            }
            self.toast = Some(Toast { text, bad: false, undo: true, at: Instant::now() });
            self.undo.push(d);
            if self.undo.len() > 50 {
                self.undo.remove(0);
            }
        } else if undo && r.error.is_none() {
            self.say("元に戻しました", false);
        } else if r.mixed > 0 {
            self.say(format!("{}個を置き換えました（元には戻せません）", r.mixed), false);
        }
        if let Some(e) = r.error {
            self.name_next = false;
            self.say(e, true);
        }
        for _ in 0..1 + self.other.is_some() as usize {
            self.next = r.made.iter().filter(|p| p.parent() == Some(&self.dir)).cloned().collect();
            if self.deep_now.is_some() {
                self.query_changed();
            } else {
                self.catch_up();
            }
            self.flip();
        }
        if self.other.is_some() {
            // 2回入れ替えて、元に戻っている
            debug_assert_eq!(self.side, self.active);
        }
    }
    /// 今いる行を動かし、前の起点からそこまでを選ぶ
    fn extend(&mut self, i: usize, reveal: bool) {
        let a = self.anchor.min(self.view.len().saturating_sub(1));
        self.choose(i, reveal);
        self.anchor = a;
        let Some(b) = self.pick else { return };
        self.marks = self.view[a.min(b)..=a.max(b)].iter().map(|i| self.items[*i as usize].path.clone()).collect();
    }
    fn path_at(&self, i: usize) -> Option<PathBuf> {
        Some(self.items[*self.view.get(i)? as usize].path.clone())
    }

    fn picked(&self) -> Option<&Entry> {
        self.items.get(*self.view.get(self.pick?)? as usize)
    }

    /// 下の階層を探した結果を片付けて、フォルダーの中身に戻す。
    fn leave_deep(&mut self) {
        self.deep_gen.next();
        if self.deep_now.take().is_some() {
            self.items = std::mem::take(&mut self.kept);
        }
    }
    fn query_changed(&mut self) {
        self.leave_deep();
        self.scroll.jump(0.0);
        if self.deep && !self.query.trim().is_empty() {
            self.kept = std::mem::take(&mut self.items);
            let g = self.deep_gen.next();
            self.deep_now = Some((g, false, false));
            files::search(self.dir.clone(), self.query.clone(), self.hidden, self.deep_gen.clone(), g, self.tx.clone(), self.wake.clone());
        }
        self.filter(None);
        if !self.query.trim().is_empty() && !self.view.is_empty() {
            self.choose(0, true);
        }
    }
    fn filter(&mut self, keep: Option<PathBuf>) {
        let q = files::norm(&self.query);
        let words: Vec<&str> = if self.deep_now.is_some() { vec![] } else { q.split_whitespace().collect() };
        self.view = (0..self.items.len() as u32)
            .filter(|i| {
                let e = &self.items[*i as usize];
                (self.hidden || !e.hidden) && words.iter().all(|w| e.key.contains(w))
            })
            .collect();
        self.pick = keep.and_then(|p| self.view.iter().position(|i| self.items[*i as usize].path == p));
        if !self.marks.is_empty() {
            let here = std::mem::take(&mut self.marks);
            self.marks = self.view.iter().map(|i| &self.items[*i as usize].path).filter(|p| here.contains(*p)).cloned().collect();
        }
        self.glow.to = if self.pick.is_some() { 1.0 } else { 0.0 };
        if let Some(i) = self.pick {
            let at = self.cell_at(i);
            self.pill_x.jump(at.x);
            self.pill.jump(at.y);
        }
    }
    /// i 番目の左上。中身の中での場所
    fn cell_at(&self, i: usize) -> Vec2 {
        vec2((i % self.cols) as f32 * self.cell.x, (i / self.cols) as f32 * self.cell.y)
    }
    /// 中身の中での場所にあるもの
    fn hit(&self, c: Pos2) -> Option<usize> {
        let (x, y) = ((c.x / self.cell.x).floor(), (c.y / self.cell.y).floor());
        if x < 0.0 || y < 0.0 || x as usize >= self.cols {
            return None;
        }
        // 絵で並べているときは、すき間は何もないところとして扱う
        let gap = self.grid && !Rect::from_min_size(pos2(x * self.cell.x, y * self.cell.y), self.cell).shrink(4.0).contains(c);
        Some(y as usize * self.cols + x as usize).filter(|i| *i < self.view.len() && !gap)
    }
    /// 並べ方が変わったら、見ていたところが見えるように合わせ直す
    fn fit(&mut self, r: Rect) {
        let w = r.width() - 24.0;
        let (cols, cell) = if self.grid {
            let n = (w / (self.conf.tile + 20.0)).floor().max(1.0);
            (n as usize, vec2((w / n).floor(), (self.conf.tile * 0.78).round() + 58.0))
        } else {
            (1, vec2(w, ROW))
        };
        if (cols, cell.y) != (self.cols, self.cell.y) {
            let first = ((self.scroll.to / self.cell.y).floor() as usize) * self.cols;
            let look = self.pick.filter(|i| (0.0..r.height()).contains(&(self.cell_at(*i).y - self.scroll.to))).unwrap_or(first);
            let off = self.cell_at(look).y - self.scroll.to;
            (self.cols, self.cell) = (cols, cell);
            self.scroll.jump((self.cell_at(look).y - off).max(0.0));
            if let Some(i) = self.pick {
                let at = self.cell_at(i);
                self.pill_x.jump(at.x);
                self.pill.jump(at.y);
            }
        }
        self.cell = cell;
    }
    fn set_grid(&mut self, on: bool) {
        if on && self.weigh.is_some() {
            self.weigh();
        }
        self.grid = on;
        self.conf.grid.insert(self.dir.clone(), on);
        self.conf.save();
        self.enter = 0.0;
        self.way = 0.0;
    }

    // ---- 左右に並べる ----
    /// 右に、同じ場所をもう1つ開く。もう並んでいれば、操作していないほうを閉じる
    fn split(&mut self, ctx: &egui::Context) {
        self.peek = false;
        self.peek_t.to = 0.0;
        if self.other.take().is_some() {
            (self.side, self.active) = (0, 0);
            self.areas = [Rect::NOTHING; 2];
            return;
        }
        self.pair(self.dir.clone(), ctx);
    }
    /// となりで開く。まだ並んでいなければ、並べてから
    fn open_beside(&mut self, dir: PathBuf, ctx: &egui::Context) {
        self.peek = false;
        self.peek_t.to = 0.0;
        if self.other.is_none() {
            return self.pair(dir, ctx);
        }
        self.flip();
        self.active = self.side;
        self.edit = None;
        self.go(dir);
    }
    fn pair(&mut self, dir: PathBuf, ctx: &egui::Context) {
        let watched = Arc::new(std::sync::Mutex::new(self.dir.clone()));
        files::watch(watched.clone(), self.tx.clone(), self.wake.clone());
        self.other = Some(Box::new(Half {
            marks: HashSet::new(), anchor: 0, edit: None, band: None, next: vec![], name_next: false, quiet: false, stale: false, watched,
            tabs: vec![Tab { dir: self.dir.clone(), back: vec![], ahead: vec![], spot: None }], tab: 0,
            grid: self.conf.grid(&dir), cols: 1, cell: vec2(1.0, ROW), pill_x: Spring::default(),
            dir: self.dir.clone(), items: vec![], view: vec![], pick: None, pill: Spring::default(), glow: Spring::default(), scroll: Spring::default(),
            enter: 0.0, way: 0.0, back: vec![], ahead: vec![], restore: None, by: self.by, down: self.down, born: self.born,
            list_gen: Gen::default(), asked: None, took: Duration::ZERO, error: None,
            query: String::new(), focus_query: false, deep: false, deep_gen: Gen::default(), deep_now: None, kept: vec![], rows: Rect::ZERO,
            weigh: None, weigh_gen: Gen::default(),
        }));
        (self.side, self.active) = (0, 0);
        self.flip();
        self.active = 1;
        self.ask(dir);
        // 狭い窓のままだと見づらいので、画面に入るなら広げる
        let (now, most) = ctx.input(|i| (i.viewport().inner_rect.map(|r| r.size()), i.viewport().monitor_size));
        if let (Some(n), Some(m)) = (now, most) {
            if n.x < 1240.0 && m.x > 1340.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(vec2(1280.0, n.y)));
            }
        }
    }
    fn hop(&mut self) {
        if self.other.is_some() && self.edit.is_none() {
            self.peek = false;
            self.peek_t.to = 0.0;
            self.flip();
            self.active = self.side;
        }
    }

    // ---- タブ ----
    fn keep_tab(&mut self) {
        let spot = Some(self.here());
        let (back, ahead) = (std::mem::take(&mut self.back), std::mem::take(&mut self.ahead));
        self.tabs[self.tab] = Tab { dir: self.dir.clone(), back, ahead, spot };
    }
    fn show_tab(&mut self, i: usize) {
        self.tab = i.min(self.tabs.len() - 1);
        let t = &mut self.tabs[self.tab];
        (self.back, self.ahead, self.restore) = (std::mem::take(&mut t.back), std::mem::take(&mut t.ahead), t.spot.take());
        let dir = t.dir.clone();
        self.way = 0.0;
        self.quiet = false;
        self.edit = None;
        self.peek = false;
        self.peek_t.to = 0.0;
        self.query.clear();
        self.leave_deep();
        self.ask(dir);
    }
    fn switch(&mut self, i: usize) {
        if i != self.tab && i < self.tabs.len() {
            self.keep_tab();
            self.show_tab(i);
        }
    }
    /// 今のタブの右どなりに開く。`stay` なら、見ているタブはそのまま
    fn new_tab(&mut self, dir: PathBuf, stay: bool) {
        if self.tabs.len() >= 30 {
            return self.say("タブは30個までです", true);
        }
        self.tabs.insert(self.tab + 1, Tab { dir, back: vec![], ahead: vec![], spot: None });
        if !stay {
            self.switch(self.tab + 1);
        }
    }
    fn close_tab(&mut self, i: usize, ctx: &egui::Context) {
        if self.tabs.len() == 1 {
            return ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.tabs.remove(i);
        if i == self.tab {
            self.show_tab(i);
        } else if i < self.tab {
            self.tab -= 1;
        }
    }
    /// 今のフォルダーの中の、フォルダーの大きさを調べ始める
    fn weigh_now(&mut self) {
        self.weigh = Some(false);
        {
            // もう分かっているものは、すぐ出す
            let known = self.known.lock().unwrap();
            self.items.iter_mut().filter(|e| e.dir).for_each(|e| e.size = known.get(&e.path).copied().unwrap_or(0));
        }
        self.items.sort_by(|a, b| b.size.cmp(&a.size));
        let dirs = self.items.iter().filter(|e| e.dir).map(|e| e.path.clone()).collect();
        weigh::start(dirs, self.known.clone(), self.weigh_gen.clone(), self.tx.clone(), self.wake.clone());
    }
    fn weigh(&mut self) {
        if self.weigh.take().is_some() {
            self.weigh_gen.next();
            self.items.iter_mut().filter(|e| e.dir).for_each(|e| e.size = 0);
        } else {
            self.query.clear();
            self.query_changed();
            self.grid = false;
            self.fit(self.rows);
            self.known.lock().unwrap().clear();
            self.weigh_now();
            self.scroll.to = 0.0;
        }
        self.resort();
    }
    /// 並べ方を、このフォルダーのものとして覚える
    fn keep_order(&mut self) {
        self.conf.order.insert(self.dir.clone(), (self.by, self.down, self.born));
        self.conf.save();
        self.resort();
    }
    fn resort(&mut self) {
        let keep = self.picked().map(|e| e.path.clone());
        if self.weigh.is_some() {
            self.items.sort_by(|a, b| b.size.cmp(&a.size));
            return self.filter(keep);
        }
        files::sort(&mut self.items, self.by, self.down, self.born);
        files::sort(&mut self.kept, self.by, self.down, self.born);
        self.filter(keep);
    }

    fn choose(&mut self, i: usize, reveal: bool) {
        if self.view.is_empty() {
            return;
        }
        let i = i.min(self.view.len() - 1);
        let Vec2 { x, y } = self.cell_at(i);
        let high = self.cell.y;
        if self.pick.is_none() {
            self.pill_x.jump(x);
            self.pill.jump(y);
        }
        // 遠くへ飛ぶときは、近くから滑り込ませる
        if (self.pill.x - y).abs() > 900.0 {
            self.pill.x = y - 300.0 * (y - self.pill.x).signum();
        }
        self.pill.to = y;
        self.pill_x.to = x;
        self.glow.to = 1.0;
        let new = self.pick != Some(i);
        self.pick = Some(i);
        self.anchor = i;
        self.marks = self.path_at(i).into_iter().collect();
        if reveal {
            let h = self.rows.height().max(high + ROW);
            if y < self.scroll.to + ROW * 0.5 {
                self.scroll.to = (y - ROW * 0.5).max(0.0);
            } else if y + high + ROW * 0.5 > self.scroll.to + h {
                self.scroll.to = y + high + ROW * 0.5 - h;
            }
        }
        if new && self.peek {
            self.load_peek();
        }
    }
    fn load_peek(&mut self) {
        if let Some(e) = self.picked().cloned() {
            self.peek_now = self.peek_gen.next();
            self.shown = Shown::Wait;
            self.peek_scroll.jump(0.0);
            self.play = e.seq.clone().filter(|_| !e.cloud).map(|s| (seq::Play::new(s, self.wake.clone()), None, [0; 2]));
            self.media = media::kind(&files::ext(&e.name)).filter(|_| !e.dir && !e.cloud).map(|k| (media::Media::new(e.path.clone(), k, self.wake.clone()), None, 0));
            if self.play.is_some() || self.media.is_some() {
                return;
            }
            files::preview(e, self.peek_gen.clone(), self.peek_now, self.tx.clone(), self.wake.clone());
        }
    }
    fn toggle_peek(&mut self) {
        if self.peek {
            self.peek = false;
            self.peek_t.to = 0.0;
        } else if let Some(i) = self.pick {
            self.peek = true;
            self.peek_t.to = 1.0;
            let at = self.cell_at(i);
            self.peek_from = Rect::from_min_size(self.rows.min + vec2(10.0, 6.0 - self.scroll.x) + at, self.cell);
            self.load_peek();
        }
    }
    fn open(&mut self) {
        // 連番は、開くかわりに再生する
        if self.marks.len() == 1 && self.picked().is_some_and(|e| e.seq.is_some()) {
            return self.toggle_peek();
        }
        let all = self.targets();
        if all.len() > 1 {
            // まとめて開くのは、うっかりしやすいので控えめに
            if all.len() > 15 {
                return self.say("一度に開けるのは15個までです", true);
            }
            all.iter().filter(|p| !p.is_dir()).for_each(|p| sys::open(p));
            return;
        }
        let Some(e) = self.picked().cloned() else { return };
        if e.dir {
            self.peek = false;
            self.peek_t.to = 0.0;
            self.go(e.path);
        } else {
            sys::open(&e.path);
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            // もう片方が頼んだものなら、そちらに渡す
            let away = self.other.as_ref().is_some_and(|o| match &m {
                Msg::Listed { gen, .. } => o.list_gen.is(*gen),
                Msg::Found { gen, .. } => o.deep_gen.is(*gen),
                Msg::Weight { gen, .. } => o.weigh_gen.is(*gen),
                _ => false,
            });
            if away {
                self.flip();
            }
            self.take(m, ctx);
            if away {
                self.flip();
            }
        }
    }
    fn take(&mut self, m: Msg, ctx: &egui::Context) {
        {
            match m {
                Msg::Drives(d) => self.drives = d,
                Msg::Changed(d) => {
                    self.stale |= d == self.dir;
                    if let Some(o) = &mut self.other {
                        o.stale |= d == o.dir;
                    }
                }
                Msg::Did { undo, report } => self.did(undo, report),
                Msg::Select(p, only) => {
                    if only {
                        self.next.clear();
                    }
                    self.next.push(p.clone());
                    if self.asked.is_none() {
                        if p.parent() != Some(&self.dir) || !self.query.is_empty() {
                            self.query.clear();
                            self.back.push(self.here());
                        }
                        self.ask(p.parent().unwrap_or(&p).to_path_buf());
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                Msg::Menu(s) => match s.as_str() {
                    "delete" => self.trash(),
                    "rename" => self.rename(),
                    "cut" => self.copy(true),
                    "copy" => self.copy(false),
                    "done" => {}
                    "" => self.say("ほかのアプリの項目が、途中で止まりました。すいすいは無事です", true),
                    e => self.say(format!("できませんでした（{}）", e.trim_start_matches("error ")), true),
                },
                Msg::Thumb { path, time, px, pic } => self.thumbs.put(ctx, path, time, px, pic),
                Msg::Listed { gen, dir, result, took } if self.list_gen.is(gen) => {
                    self.asked = None;
                    self.took = took;
                    let moved = dir != self.dir;
                    let quiet = std::mem::take(&mut self.quiet) && !moved;
                    // 並べ方は、フォルダーごとに決まっている
                    (self.by, self.down, self.born) = self.conf.order(&dir);
                    if moved {
                        self.edit = None;
                        self.marks.clear();
                        self.grid = self.conf.grid(&dir) && self.weigh.is_none();
                        self.fit(self.rows);
                        if let Ok(mut w) = self.watched.lock() {
                            *w = dir.clone();
                        }
                    }
                    self.dir = dir;
                    self.deep_gen.next();
                    self.deep_now = None;
                    self.kept.clear();
                    if moved || self.way != 0.0 {
                        self.query.clear();
                        self.enter = 0.0;
                    }
                    match result {
                        Ok(v) => {
                            self.items = if self.conf.flat.contains(&self.dir) { v } else { seq::group(v) };
                            self.error = None;
                        }
                        Err(e) => {
                            self.items.clear();
                            self.error = Some(e);
                        }
                    }
                    // 読み込んでいる間に並べ方が変わっていても合うように
                    files::sort(&mut self.items, self.by, self.down, self.born);
                    if self.weigh.is_some() {
                        self.weigh_now();
                    }
                    let spot = self.restore.take();
                    self.pick = None;
                    let (at, v) = (self.scroll.x, self.scroll.v);
                    self.filter(spot.as_ref().and_then(|s| s.pick.clone()));
                    self.scroll.jump(spot.map_or(0.0, |s| s.scroll));
                    if quiet {
                        // 見ている場所も、選んでいるものも変えない
                        (self.scroll.x, self.scroll.v) = (at, v);
                    } else if let Some(i) = self.pick {
                        self.choose(i, true);
                        self.scroll.jump(self.scroll.to);
                    }
                    let next = std::mem::take(&mut self.next);
                    let got: Vec<usize> = (0..self.view.len()).filter(|i| next.contains(&self.items[self.view[*i] as usize].path)).collect();
                    if let Some(i) = got.first() {
                        self.choose(*i, true);
                        self.marks = got.iter().filter_map(|i| self.path_at(*i)).collect();
                        if std::mem::take(&mut self.name_next) {
                            self.rename();
                        }
                    }
                    if !self.query.trim().is_empty() && self.deep {
                        self.query_changed();
                    }
                }
                Msg::Found { gen, items, done, full } if self.deep_gen.is(gen) && self.deep_now.is_some() => {
                    self.deep_now = Some((gen, done, full));
                    let keep = self.picked().map(|e| e.path.clone());
                    self.items.extend(items);
                    if done {
                        files::sort(&mut self.items, self.by, self.down, self.born);
                    }
                    // まだ動かしていなければ、いつも一番上を選んでおく
                    let first = matches!(self.pick, None | Some(0));
                    self.filter(keep);
                    if (first || self.pick.is_none()) && !self.view.is_empty() {
                        self.choose(0, false);
                    }
                }
                Msg::Weight { gen, sizes, done } if self.weigh_gen.is(gen) && self.weigh.is_some() => {
                    self.weigh = Some(done);
                    if !sizes.is_empty() {
                        let m: std::collections::HashMap<_, _> = sizes.into_iter().collect();
                        self.items.iter_mut().filter(|e| e.dir).for_each(|e| if let Some(n) = m.get(&e.path) { e.size = *n });
                        self.resort();
                    }
                }
                Msg::Preview { gen, what } if gen == self.peek_now => {
                    self.shown = match what {
                        Preview::Image { size, full, rgba } => {
                            let img = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
                            Shown::Image(ctx.load_texture("peek", img, egui::TextureOptions::LINEAR), vec2(size[0] as f32, size[1] as f32), full)
                        }
                        Preview::Text(s) => Shown::Text(ctx.fonts_mut(|f| f.layout_no_wrap(String::new(), plain(14.0), Color32::PLACEHOLDER)), 0.0, s),
                        Preview::None(s) => Shown::None(s),
                    }
                }
                _ => {}
            }
        }
    }

    fn keys(&mut self, ctx: &egui::Context, typing: bool) {
        let page = (((self.rows.height() / self.cell.y) as usize).max(2) - 1) * self.cols;
        let mut acts: Vec<(Key, egui::Modifiers)> = vec![];
        let mut typed = String::new();
        let (mut copy, mut cut, mut shift_del, mut paste) = (false, false, false, false);
        ctx.input(|i| {
            for e in &i.events {
                match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => acts.push((*key, *modifiers)),
                    egui::Event::Text(t) if !typing => typed.push_str(t),
                    egui::Event::Copy if !typing => copy = true,
                    // Shift+Deleteも「切り取り」として届く
                    egui::Event::Cut if !typing => if i.modifiers.shift { shift_del = true } else { cut = true },
                    egui::Event::Paste(_) | egui::Event::PasteImage(_) if !typing => paste = true,
                    egui::Event::PointerButton { button: egui::PointerButton::Extra1, pressed: true, .. } => acts.push((Key::ArrowLeft, egui::Modifiers::ALT)),
                    egui::Event::PointerButton { button: egui::PointerButton::Extra2, pressed: true, .. } => acts.push((Key::ArrowRight, egui::Modifiers::ALT)),
                    _ => {}
                }
            }
        });
        paste |= shell::paste_key() && !typing;
        if !self.peek {
            if copy || cut {
                self.copy(cut);
            }
            if shift_del {
                self.trash();
            }
            if paste {
                self.paste();
            }
        }
        for (k, m) in acts {
            let at = self.pick;
            let free = !typing && !self.peek;
            match k {
                Key::ArrowLeft if m.alt => self.step(false),
                Key::ArrowRight if m.alt => self.step(true),
                Key::ArrowUp if m.alt => self.up(),
                Key::ArrowDown | Key::ArrowUp | Key::PageDown | Key::PageUp | Key::Home | Key::End if !typing || !matches!(k, Key::Home | Key::End) => {
                    let to = match k {
                        // 最後の段の下に何もなければ、動かない
                        Key::ArrowDown => at.map_or(0, |i| if i + self.cols < self.view.len() || i / self.cols + 1 < self.view.len().div_ceil(self.cols) { i + self.cols } else { i }),
                        Key::ArrowUp => at.map_or(0, |i| if i >= self.cols { i - self.cols } else { i }),
                        Key::PageDown => at.unwrap_or(0) + page,
                        Key::PageUp => at.unwrap_or(0).saturating_sub(page),
                        Key::Home => 0,
                        _ => usize::MAX,
                    };
                    if m.shift && free { self.extend(to, true) } else { self.choose(to, true) }
                }
                Key::ArrowLeft | Key::ArrowRight if self.peek && self.play.is_some() => {
                    if let Some((p, ..)) = &mut self.play {
                        p.on = false;
                        let n = p.seq.files.len();
                        p.seek((p.at as usize + if k == Key::ArrowRight { 1 } else { n - 1 }) % n);
                    }
                }
                Key::ArrowLeft | Key::ArrowRight if self.peek && self.media.is_some() => {
                    if let Some((m, ..)) = &self.media {
                        // 5秒ずつ。PDFは1ページずつ
                        let d = if m.kind == media::Kind::Pdf { 1.0 } else { 5.0 };
                        m.go(media::Do::Seek((m.now().at + if k == Key::ArrowRight { d } else { -d }).max(0.0)));
                    }
                }
                Key::ArrowLeft | Key::ArrowRight if self.grid && !typing && !m.command => {
                    let to = at.map_or(0, |i| if k == Key::ArrowRight { i + 1 } else { i.saturating_sub(1) });
                    if m.shift && free { self.extend(to, true) } else { self.choose(to, true) }
                }
                Key::Num3 if m.command => self.split(ctx),
                Key::F6 => self.hop(),
                Key::T if m.command && !self.peek => self.new_tab(self.dir.clone(), false),
                Key::W if m.command => self.close_tab(self.tab, ctx),
                Key::Tab if m.ctrl => {
                    let n = self.tabs.len();
                    self.switch((self.tab + if m.shift { n - 1 } else { 1 }) % n);
                }
                Key::Num1 if m.command && free => self.set_grid(false),
                Key::Num2 if m.command && free => self.set_grid(true),
                Key::A if m.command && free => {
                    self.marks = self.view.iter().map(|i| self.items[*i as usize].path.clone()).collect();
                }
                Key::Delete if free && !m.any() => self.trash(),
                Key::F2 if free => self.rename(),
                Key::Z if m.command && free => self.undo(),
                Key::N if m.command && m.shift && free => self.make(),
                Key::Enter if !typing => match self.picked() {
                    Some(e) if m.command && e.dir && self.marks.len() < 2 => self.beside = Some(e.path.clone()),
                    _ => self.open(),
                },
                Key::Backspace if !typing => self.step(false),
                Key::Space if !typing => self.toggle_peek(),
                Key::F5 => {
                    self.known.lock().unwrap().clear();
                    self.thumbs.clear();
                    self.refresh();
                }
                Key::F if m.command => self.focus_query = true,
                Key::H if m.command => {
                    self.hidden = !self.hidden;
                    let keep = self.picked().map(|e| e.path.clone());
                    self.filter(keep);
                }
                Key::Escape => {
                    if self.asking.take().is_some() {
                    } else if self.drag.take().is_some() || self.band.take().is_some() {
                    } else if self.peek {
                        self.toggle_peek();
                    } else if !self.query.is_empty() {
                        self.query.clear();
                        self.query_changed();
                    }
                }
                _ => {}
            }
        }
        // どこも押さずに文字を打ち始めたら、そのまま絞り込む
        if !typed.trim().is_empty() && !self.peek {
            self.query.push_str(&typed);
            self.focus_query = true;
            self.query_changed();
        }
    }

    fn icon_button(&self, ui: &mut egui::Ui, at: Pos2, name: &str, on: bool, k: &Colors, draw: &[&[(f32, f32)]]) -> bool {
        let r = Rect::from_center_size(at, vec2(34.0, 34.0));
        let resp = ui.interact(r, ui.scope_id().with(name), if on { Sense::click() } else { Sense::hover() });
        let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered() && on, 0.12);
        ui.painter().rect_filled(r, 10.0, k.raise.gamma_multiply(h));
        let col = if on { k.text } else { k.soft.gamma_multiply(0.45) };
        // 押すと少し沈む
        let s = if resp.is_pointer_button_down_on() { 0.86 } else { 1.0 };
        for d in draw {
            look::stroke(ui.painter(), at, d, s, col);
        }
        resp.on_hover_text(name).clicked()
    }

    fn side(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors) {
        let p = ui.painter().clone();
        let at = pos2(r.left() + 20.0, r.top() + 28.0);
        // 波の印
        for (n, a) in [(0.0, 1.0), (7.0, 0.5)] {
            let pts = (0..=16).map(|i| at + vec2(i as f32 * 1.35, n - 3.5 + (i as f32 / 16.0 * std::f32::consts::TAU * 1.5).sin() * 2.6)).collect();
            p.add(egui::Shape::line(pts, Stroke::new(2.2, k.main.gamma_multiply(a))));
        }
        p.text(at + vec2(32.0, 0.0), Align2::LEFT_CENTER, "すいすい", bold(17.0), k.text);
        // 入りきらないときは、ホイールで送れる
        let area = Rect::from_min_max(pos2(r.left(), r.top() + TOP), pos2(r.right(), r.bottom() - 78.0));
        if ui.rect_contains_pointer(area) {
            self.side_roll -= ui.input(|i| i.smooth_scroll_delta().y);
        }
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("places"));
        inner.set_clip_rect(area);
        let ui0 = ui;
        let ui = &mut inner;
        let begin = area.top() + 8.0 - self.side_roll;
        let mut y = begin;
        let mut go = None;
        let mut tab = None;
        let mut zones = vec![];
        let mut row = |ui: &mut egui::Ui, y: f32, h: f32, name: &str, path: &Path, on: bool, grab: Option<bool>| {
            let rr = Rect::from_min_size(pos2(r.left() + 10.0, y), vec2(r.width() - 20.0, h));
            let resp = ui.interact(rr, ui.scope_id().with(("side", grab.is_some(), path)), if grab.is_some() { Sense::click_and_drag() } else { Sense::click() });
            if grab == Some(true) {
                // つかんでいる間は、少し浮かせる
                ui.painter().add(egui::Shadow { offset: [0, 3], blur: 12, spread: 0, color: Color32::from_black_alpha(90) }.as_shape(rr, 9.0));
                ui.painter().rect(rr, 9.0, k.raise, Stroke::new(1.0, k.main), egui::StrokeKind::Inside);
            }
            let a = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
            let b = ui.ctx().animate_bool_with_time(resp.id.with("on"), on, 0.16);
            ui.painter().rect_filled(rr, 9.0, k.raise.gamma_multiply((a * 0.6 + b).min(1.0)));
            let mut job = egui::text::LayoutJob::simple_singleline(name.into(), if on { bold(14.0) } else { plain(14.0) }, k.text);
            job.wrap = egui::text::TextWrapping::truncate_at_width(rr.width() - 24.0);
            let g = ui.painter().layout_job(job);
            ui.painter().galley(pos2(rr.left() + 14.0, y + 17.0 - g.size().y / 2.0), g, k.text);
            if resp.clicked() {
                go = Some(path.to_path_buf());
            }
            if resp.middle_clicked() {
                tab = Some(path.to_path_buf());
            }
            zones.push((rr.intersect(area), path.to_path_buf()));
            resp
        };
        for (n, d) in &self.places {
            row(ui, y, 34.0, n, d, *d == self.dir, None);
            y += 36.0;
        }
        let mut pin = None;
        if !self.conf.pins.is_empty() {
            y += 14.0;
            ui.painter().text(pos2(r.left() + 24.0, y + 8.0), Align2::LEFT_CENTER, "ピン留め", plain(11.5), k.soft);
            y += 22.0;
            let n = self.conf.pins.len();
            let top = y;
            let (at, down) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down()));
            // つかんだものを、いる場所の順番に入れる。ほかはばねのように、よける
            let mut held = None;
            if let (Some((path, off)), Some(at)) = (&self.pin_drag, at) {
                if let Some(i) = self.conf.pins.iter().position(|p| p == path) {
                    let yy = (at.y - off).clamp(top - 8.0, top + (n - 1) as f32 * 36.0 + 8.0);
                    let to = (((yy - top) / 36.0).round().max(0.0) as usize).min(n - 1);
                    if to != i {
                        let p = self.conf.pins.remove(i);
                        self.conf.pins.insert(to, p);
                    }
                    held = Some((to, yy));
                }
            }
            if self.pin_drag.is_some() && !down {
                self.pin_drag = None;
                self.conf.save();
                held = None;
            }
            let mut order: Vec<usize> = (0..n).collect();
            // つかんでいるものは、いちばん手前に描く
            order.sort_by_key(|i| held.is_some_and(|h| h.0 == *i));
            for i in order {
                let d = &self.conf.pins[i];
                let name = d.file_name().map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into_owned());
                let mine = held.filter(|h| h.0 == i).map(|h| h.1);
                let id = ui.scope_id().with(("pin y", d));
                let rest = i as f32 * 36.0;
                let yy = match mine {
                    Some(yy) => {
                        ui.ctx().animate_value_with_time(id, yy - top, 0.0);
                        yy
                    }
                    None => top + ui.ctx().animate_value_with_time(id, rest, if self.lively { 0.14 } else { 0.0 }),
                };
                let resp = row(ui, yy, 34.0, &name, d, *d == self.dir, Some(mine.is_some()));
                if resp.drag_started_by(egui::PointerButton::Primary) && n > 1 {
                    let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(resp.rect.min);
                    self.pin_drag = Some((d.clone(), from.y - yy));
                }
                let resp = if self.pin_drag.is_none() { resp.on_hover_text(d.display().to_string()) } else { resp };
                resp.context_menu(|ui| {
                    ui.set_min_width(170.0);
                    for (act, s, on) in [(0, "上へ", i > 0), (1, "下へ", i + 1 < n), (2, "ピン留めを外す", true)] {
                        if ui.add_enabled(on, egui::Button::new(s)).clicked() {
                            pin = Some((i, act));
                            ui.close();
                        }
                    }
                });
            }
            y += n as f32 * 36.0;
        }
        y += 20.0;
        for d in &self.drives {
            row(ui, y, if d.used.is_some() { 46.0 } else { 34.0 }, &d.name, &d.path, d.path == self.dir, None);
            if let Some((used, all)) = d.used {
                let bar = Rect::from_min_size(pos2(r.left() + 24.0, y + 31.0), vec2(r.width() - 48.0, 4.0));
                let f = used as f32 / all as f32;
                ui.painter().rect_filled(bar, 2.0, k.line);
                ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * f, 4.0)), 2.0, if f > 0.9 { k.folder } else { k.main });
                let resp = ui.interact(bar.expand2(vec2(8.0, 6.0)), ui.scope_id().with(("bar", &d.path)), Sense::hover());
                resp.on_hover_text(format!("空き {} / {}", files::size(all - used), files::size(all)));
                y += 12.0;
            }
            y += 38.0;
        }
        self.side_roll = self.side_roll.clamp(0.0, (y - begin - area.height() + 12.0).max(0.0));
        if let Some((i, act)) = pin {
            match act {
                0 => self.conf.pins.swap(i, i - 1),
                1 => self.conf.pins.swap(i, i + 1),
                _ => drop(self.conf.pins.remove(i)),
            }
            self.conf.save();
        }
        let ui = ui0;
        self.zones.extend(zones);
        if let Some(d) = tab {
            self.new_tab(d, true);
        }
        // いちばん下に、版とアップデート
        let low = Rect::from_min_size(pos2(r.left() + 10.0, r.bottom() - 40.0), vec2(r.width() - 20.0, 30.0));
        let set = low.translate(vec2(0.0, -32.0));
        {
            let resp = ui.interact(set, ui.scope_id().with("settings"), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(set, 9.0, k.raise);
            }
            ui.painter().text(pos2(set.left() + 14.0, set.center().y), Align2::LEFT_CENTER, "設定", plain(13.5), if resp.hovered() { k.text } else { k.soft });
            if resp.clicked() {
                self.settings = true;
            }
        }
        {
            let up = shell::updater();
            let resp = ui.interact(low, ui.scope_id().with("update"), if up.is_some() { Sense::click() } else { Sense::hover() });
            let on = up.is_some() && resp.hovered();
            if on {
                ui.painter().rect_filled(low, 9.0, k.raise);
            }
            ui.painter().text(pos2(low.left() + 14.0, low.center().y), Align2::LEFT_CENTER, if on { "アップデートする" } else { concat!("すいすい ", env!("CARGO_PKG_VERSION")) }, plain(12.5), if on { k.text } else { k.soft });
            if let (true, Some(u)) = (resp.clicked(), up) {
                sys::open(&u);
            }
        }
        if let Some(d) = go {
            if ui.input(|i| i.modifiers.command) {
                self.beside = Some(d);
                ui.ctx().request_repaint();
            } else {
                self.go(d);
            }
        }
    }

    fn top(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors) {
        let y = r.center().y;
        // 左右に並べたときなど、狭いときは減らす
        let slim = r.width() < 640.0;
        let mut x = r.left() + 28.0;
        if self.icon_button(ui, pos2(x, y), "戻る（Backspace）", !self.back.is_empty(), k, &[&[(2.5, -5.5), (-3.0, 0.0), (2.5, 5.5)]]) {
            self.step(false);
        }
        if !slim {
            x += 36.0;
            if self.icon_button(ui, pos2(x, y), "進む（Alt+→）", !self.ahead.is_empty(), k, &[&[(-2.5, -5.5), (3.0, 0.0), (-2.5, 5.5)]]) {
                self.step(true);
            }
        }
        x += 36.0;
        if self.icon_button(ui, pos2(x, y), "1つ上へ（Alt+↑）", self.dir.parent().is_some(), k, &[&[(-5.0, -0.5), (0.0, -5.5), (5.0, -0.5)], &[(0.0, -5.0), (0.0, 6.0)]]) {
            self.up();
        }
        if !slim {
            x += 36.0;
            if self.icon_button(ui, pos2(x, y), "新しいタブ（Ctrl+T）", true, k, &[&[(-5.0, 0.0), (5.0, 0.0)], &[(0.0, -5.0), (0.0, 5.0)]]) {
                self.new_tab(self.dir.clone(), false);
            }
        }
        // 右端から順に。色と左右は、右側だけに置く
        let mut e = r.right() - 28.0;
        if self.other.is_none() || self.side == 1 {
            let dark = ui.visuals().dark_mode;
            let sun: &[&[(f32, f32)]] = &[&[(0.0, -4.0), (3.5, -2.0), (3.5, 2.0), (0.0, 4.0), (-3.5, 2.0), (-3.5, -2.0), (0.0, -4.0)], &[(0.0, -7.5), (0.0, -6.0)], &[(0.0, 7.5), (0.0, 6.0)], &[(-7.5, 0.0), (-6.0, 0.0)], &[(7.5, 0.0), (6.0, 0.0)]];
            let moon: &[&[(f32, f32)]] = &[&[(1.5, -6.0), (-2.8, -4.6), (-5.0, -0.8), (-4.0, 3.4), (-0.4, 5.8), (3.6, 5.0), (5.8, 2.2), (2.4, 2.4), (-0.2, 0.2), (-0.4, -3.2), (1.5, -6.0)]];
            if self.icon_button(ui, pos2(e, y), if dark { "明るい色にする" } else { "暗い色にする" }, true, k, if dark { sun } else { moon }) {
                let t = if dark { egui::Theme::Light } else { egui::Theme::Dark };
                ui.ctx().set_theme(t);
                self.conf.dark = Some(!dark);
                self.conf.save();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark { egui::SystemTheme::Light } else { egui::SystemTheme::Dark }));
            }
            e -= 36.0;
            let two: &[&[(f32, f32)]] = &[&[(-6.5, -5.5), (6.5, -5.5), (6.5, 5.5), (-6.5, 5.5), (-6.5, -5.5)], &[(0.0, -5.5), (0.0, 5.5)]];
            let one: &[&[(f32, f32)]] = &[&[(-6.5, -5.5), (6.5, -5.5), (6.5, 5.5), (-6.5, 5.5), (-6.5, -5.5)]];
            if self.icon_button(ui, pos2(e, y), if self.other.is_some() { "1つに戻す（Ctrl+3）" } else { "左右に並べる（Ctrl+3）" }, true, k, if self.other.is_some() { one } else { two }) {
                self.want_split = true;
            }
            e -= 36.0;
        }
        let grid: &[&[(f32, f32)]] = &[&[(-5.5, -5.5), (-1.5, -5.5), (-1.5, -1.5), (-5.5, -1.5), (-5.5, -5.5)], &[(1.5, -5.5), (5.5, -5.5), (5.5, -1.5), (1.5, -1.5), (1.5, -5.5)], &[(-5.5, 1.5), (-1.5, 1.5), (-1.5, 5.5), (-5.5, 5.5), (-5.5, 1.5)], &[(1.5, 1.5), (5.5, 1.5), (5.5, 5.5), (1.5, 5.5), (1.5, 1.5)]];
        let lines: &[&[(f32, f32)]] = &[&[(-6.0, -4.5), (6.0, -4.5)], &[(-6.0, 0.0), (6.0, 0.0)], &[(-6.0, 4.5), (6.0, 4.5)]];
        if self.icon_button(ui, pos2(e, y), if self.grid { "一覧で見る（Ctrl+1）" } else { "絵で見る（Ctrl+2）" }, true, k, if self.grid { lines } else { grid }) {
            self.set_grid(!self.grid);
        }
        e -= 24.0;

        // 検索
        let w = if slim { (r.width() * 0.3).clamp(110.0, 200.0) } else { (r.width() * 0.32).clamp(190.0, 340.0) };
        let s = Rect::from_min_size(pos2(e - w, y - 17.0), vec2(w, 34.0));
        let id = egui::Id::unique(("query", self.side));
        let has = ui.memory(|m| m.has_focus(id));
        ui.painter().rect_filled(s, 10.0, k.raise);
        ui.painter().rect_stroke(s, 10.0, Stroke::new(if has { 1.6 } else { 1.0 }, if has { k.main } else { k.line }), egui::StrokeKind::Inside);
        let g = pos2(s.left() + 17.0, y - 1.0);
        ui.painter().circle_stroke(g, 4.6, Stroke::new(1.6, k.soft));
        look::stroke(ui.painter(), g, &[(3.4, 3.4), (6.6, 6.6)], 1.0, k.soft);
        let chip = Rect::from_min_max(pos2(s.right() - if w < 180.0 { 34.0 } else { 70.0 }, s.top() + 5.0), s.max - vec2(5.0, 5.0));
        let field = Rect::from_min_max(pos2(s.left() + 32.0, s.top() + 1.0), pos2(chip.left() - 4.0, s.bottom() - 1.0));
        let edit = egui::TextEdit::singleline(&mut self.query)
            .id(id)
            .font(plain(14.0))
            .hint_text("名前で探す")
            .frame(egui::Frame::NONE)
            .align(Align2::LEFT_CENTER)
            .desired_width(field.width());
        let resp = ui.put(field, edit);
        if std::mem::take(&mut self.focus_query) {
            resp.request_focus();
            // 打ち始めの1文字のあとにカーソルを置く
            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                let end = egui::text::CCursor::new(self.query.chars().count());
                st.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                st.store(ui.ctx(), id);
            }
        }
        if resp.changed() {
            self.query_changed();
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            // 場所を貼り付けてEnterを押したら、そこへ行く
            let p = PathBuf::from(self.query.trim().trim_matches('"'));
            if p.is_absolute() && p.is_dir() {
                self.query.clear();
                self.query_changed();
                self.go(p);
            }
        }
        let c = ui.interact(chip, ui.scope_id().with("deep"), Sense::click()).on_hover_text("オンにすると、下の階層のフォルダーの中まで探します");
        let t = ui.ctx().animate_bool_with_time(c.id, self.deep, 0.16);
        ui.painter().rect_filled(chip, 7.0, k.hover.lerp_to_gamma(k.main, t));
        ui.painter().text(chip.center(), Align2::CENTER_CENTER, if w < 180.0 { "下" } else { "下の階層" }, plain(12.5), k.soft.lerp_to_gamma(k.back, t));
        if c.clicked() {
            self.deep = !self.deep;
            self.query_changed();
        }

        // 今いる場所。入りきらないときは手前から省く
        let area = Rect::from_min_max(pos2(x + 28.0, r.top()), pos2(s.left() - 12.0, r.bottom()));
        let mut parts: Vec<(String, PathBuf)> = self.dir.ancestors().map(|a| (a.file_name().map_or_else(|| a.display().to_string(), |n| n.to_string_lossy().into_owned()), a.to_path_buf())).collect();
        parts.reverse();
        let p = ui.painter().with_clip_rect(area);
        let last = parts.len() - 1;
        let laid: Vec<_> = parts.iter().enumerate().map(|(i, (n, d))| (p.layout_no_wrap(n.clone(), if i == last { bold(15.0) } else { plain(14.0) }, if i == last { k.text } else { k.soft }), d)).collect();
        let mut from = 0;
        while from < last && laid[from..].iter().map(|(g, _)| g.size().x + 26.0).sum::<f32>() > area.width() {
            from += 1;
        }
        let mut x = area.left();
        let mut go = None;
        for (i, (g, d)) in laid.into_iter().enumerate().skip(from) {
            let rr = Rect::from_min_size(pos2(x, y - 14.0), vec2(g.size().x + 12.0, 28.0));
            let resp = ui.interact(rr.intersect(area), ui.scope_id().with(("crumb", i)), Sense::click());
            if resp.hovered() && i != last {
                p.rect_filled(rr, 7.0, k.hover);
            }
            let gh = g.size().y;
            x += g.size().x + 12.0;
            p.galley(pos2(rr.left() + 6.0, y - gh / 2.0), g, k.text);
            if i != last {
                self.zones.push((rr.intersect(area), d.clone()));
                look::stroke(&p, pos2(x + 6.0, y), &[(-1.5, -3.5), (2.0, 0.0), (-1.5, 3.5)], 1.0, k.soft);
                if resp.clicked() {
                    go = Some(d.clone());
                }
            }
            x += 14.0;
        }
        if let Some(d) = go {
            if ui.input(|i| i.modifiers.command) {
                self.beside = Some(d);
                ui.ctx().request_repaint();
            } else {
                self.go(d);
            }
        }
    }

    /// 日付を出す余裕がないか
    fn slim(r: Rect) -> bool {
        r.width() < 560.0
    }
    fn columns(r: Rect) -> (f32, f32) {
        // 日付の左端と、大きさの右端
        (r.right() - if Self::slim(r) { 92.0 } else { 250.0 }, r.right() - 26.0)
    }
    fn head(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors) {
        let (date, size) = Self::columns(r);
        let y = r.center().y;
        for (s, name, rr, al) in [
            (Sort::Name, "名前", Rect::from_min_max(pos2(r.left() + 52.0, r.top()), pos2(date - 10.0, r.bottom())), Align2::LEFT_CENTER),
            (Sort::Time, if !self.born { "更新日時" } else if conf::downloads(&self.dir) { "ダウンロード日時" } else { "追加日時" }, Rect::from_min_max(pos2(date, r.top()), pos2(date + 130.0, r.bottom())), Align2::LEFT_CENTER),
            (Sort::Size, "大きさ", Rect::from_min_max(pos2(date + 135.0, r.top()), pos2(size, r.bottom())), Align2::RIGHT_CENTER),
        ] {
            let rr = if Self::slim(r) && s == Sort::Size { Rect::from_min_max(pos2(date, r.top()), pos2(size, r.bottom())) } else { rr };
            if Self::slim(r) && s == Sort::Time {
                continue;
            }
            let resp = ui.interact(rr, ui.scope_id().with(("head", name)), Sense::click());
            let on = self.by == s;
            let col = if on || resp.hovered() { k.text } else { k.soft };
            let at = if al == Align2::LEFT_CENTER { pos2(rr.left(), y) } else { pos2(rr.right(), y) };
            let t = ui.painter().text(at, al, name, plain(12.5), col);
            if on {
                let d = if self.down { 1.0 } else { -1.0 };
                let x = if al == Align2::LEFT_CENTER { t.right() + 10.0 } else { t.left() - 10.0 };
                look::stroke(ui.painter(), pos2(x, y), &[(-3.0, -1.5 * d), (0.0, 1.5 * d), (3.0, -1.5 * d)], 1.0, k.main);
            }
            if resp.clicked() {
                // 日付と大きさは、新しい・大きい順のほうがよく使う
                if self.weigh.is_some() {
                    self.weigh();
                }
                self.down = if on { !self.down } else { s != Sort::Name };
                self.by = s;
                self.keep_order();
            }
            if s == Sort::Time {
                // 右クリックで、どちらの日時を見るかを選べる
                let mut pick = None;
                resp.context_menu(|ui| {
                    ui.set_min_width(190.0);
                    for (b, t) in [(false, "更新した日時"), (true, if conf::downloads(&self.dir) { "ダウンロードした日時" } else { "ここに追加した日時" })] {
                        if ui.selectable_label(self.born == b, t).clicked() {
                            pick = Some(b);
                            ui.close();
                        }
                    }
                });
                if let Some(b) = pick {
                    if self.weigh.is_some() {
                        self.weigh();
                    }
                    (self.by, self.down, self.born) = (Sort::Time, true, b);
                    self.keep_order();
                }
            }
        }
        ui.painter().hline(r.left() + 16.0..=r.right() - 16.0, r.bottom(), Stroke::new(1.0, k.line));
    }

    fn list(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors, dt: f32) -> bool {
        self.rows = r;
        self.fit(r);
        if self.other.is_some() && self.error.is_none() {
            // となりから、何もないところに落としても入る
            self.zones.push((r, self.dir.clone()));
        }
        // 操作していないほうは、選んでいるものを控えめに見せる
        let chosen = if self.side == self.active { k.pick } else { k.raise };
        let all = self.view.len().div_ceil(self.cols) as f32 * self.cell.y + 16.0;
        let most = (all - r.height()).max(0.0);
        let mut busy = false;
        let over = ui.rect_contains_pointer(r) && !self.peek;
        let mut zoom = 0.0;
        if over {
            ui.input(|i| {
                for e in &i.events {
                    if let egui::Event::MouseWheel { unit, delta, modifiers, .. } = e {
                        if modifiers.command {
                            // Ctrl+ホイールで、絵の大きさを変える
                            if self.grid {
                                zoom += delta.y * if *unit == egui::MouseWheelUnit::Point { 0.4 } else { 9.0 };
                            }
                            continue;
                        }
                        match unit {
                            // トラックパッドは指にぴったり付いていく
                            egui::MouseWheelUnit::Point => {
                                self.scroll.to = (self.scroll.to - delta.y).clamp(0.0, most);
                                self.scroll.x = (self.scroll.x - delta.y).clamp(0.0, most);
                            }
                            egui::MouseWheelUnit::Line => self.scroll.to -= delta.y * ROW * 1.15,
                            egui::MouseWheelUnit::Page => self.scroll.to -= delta.y * r.height() * 0.9,
                        }
                    }
                }
            });
        }
        if zoom != 0.0 {
            self.conf.tile = (self.conf.tile + zoom).clamp(88.0, 288.0);
            self.resized = Some(Instant::now());
        }
        self.scroll.to = self.scroll.to.clamp(0.0, most);
        // 何千行も先へ動くときは、途中を省く
        let far = r.height() * 2.5;
        if (self.scroll.to - self.scroll.x).abs() > far {
            self.scroll.x = self.scroll.to - far * (self.scroll.to - self.scroll.x).signum();
        }
        if self.lively {
            busy |= self.scroll.step(dt, 22.0, 0.25);
            busy |= self.pill.step(dt, 34.0, 0.2) | self.pill_x.step(dt, 34.0, 0.2);
            busy |= self.glow.step(dt, 30.0, 0.01);
            if self.enter < 1.0 {
                self.enter = (self.enter + dt / 0.34).min(1.0);
                busy = true;
            }
        } else {
            self.scroll.jump(self.scroll.to);
            self.pill.jump(self.pill.to);
            self.pill_x.jump(self.pill_x.to);
            self.glow.jump(self.glow.to);
            self.enter = 1.0;
        }

        let resp = ui.interact(r, ui.scope_id().with("rows"), Sense::click_and_drag());
        let under = |p: Pos2| r.contains(p).then(|| self.hit(pos2(p.x - r.left() - 10.0, p.y - r.top() + self.scroll.x - 6.0))).flatten();
        let hover = resp.hover_pos().filter(|_| !self.peek).and_then(under);
        let clicked = resp.interact_pointer_pos().and_then(under);
        let p = ui.painter().with_clip_rect(r);
        let top = r.top() + 6.0 - self.scroll.x;
        let (cell, cols, grid) = (self.cell, self.cols, self.grid);
        // i 番目の行（絵のときは1ます）。塗るときの形
        let line = |i: usize| {
            let q = Rect::from_min_size(pos2(r.left() + 10.0 + (i % cols) as f32 * cell.x, top + (i / cols) as f32 * cell.y), cell);
            if grid { q.shrink(4.0) } else { q.shrink2(vec2(0.0, 1.0)) }
        };
        let mods = ui.input(|i| i.modifiers);
        if let Some(i) = hover.filter(|_| self.drag.is_none() && self.band.is_none()) {
            p.rect_filled(line(i), 9.0, k.hover);
        }
        if self.pick.is_some() {
            // 速く動くほど少し伸びる
            let long = if grid { 0.0 } else { (self.pill.v.abs() * 0.006).min(14.0) };
            let pr = line(0).translate(vec2(self.pill_x.x, self.pill.x)).expand2(vec2(0.0, long / 2.0));
            p.rect_filled(pr, 9.0, chosen.gamma_multiply(self.glow.x.clamp(0.0, 1.0)));
        }
        let (date, size) = Self::columns(r);
        let now = SystemTime::now();
        let first = ((self.scroll.x - 6.0) / cell.y).floor().max(0.0) as usize * cols;
        let count = ((r.height() / cell.y) as usize + 2) * cols;
        // まとめて選んでいる行。となり同士はつなげて見せる
        if self.marks.len() > 1 || self.pick.is_none() {
            let on = |i: usize| i < self.view.len() && self.marks.contains(&self.items[self.view[i] as usize].path);
            let mut i = first;
            while i < self.view.len().min(first + count) {
                if !on(i) {
                    i += 1;
                    continue;
                }
                let from = i;
                i += 1;
                while !grid && i < self.view.len().min(first + count) && on(i) {
                    i += 1;
                }
                p.rect_filled(line(from).union(line(i - 1)), 9.0, chosen.gamma_multiply(0.72));
            }
        }
        let heavy = self.items.iter().map(|e| e.size).max().unwrap_or(1).max(1);
        let mut done = None;
        for (n, i) in (first..self.view.len().min(first + count)).enumerate() {
            let e = &self.items[self.view[i] as usize];
            // 上の行から順に、少しずつ遅れて入ってくる
            let t = ((self.enter * 1.5 - n.min(16) as f32 * 0.03).clamp(0.0, 1.0) - 1.0).powi(3) + 1.0;
            let dx = (1.0 - t) * 26.0 * self.way;
            let a = t * if e.hidden || self.cut.contains(&e.path) { 0.5 } else { 1.0 };
            let mut q = p.clone();
            q.multiply_opacity(a);
            if grid {
                let c = line(i);
                if e.dir {
                    self.zones.push((c.intersect(r), e.path.clone()));
                }
                let px = ((self.conf.tile * ui.ctx().pixels_per_point() / 64.0).ceil() as u32 * 64).min(512);
                let tex = if e.dir { None } else { self.thumbs.get(e, px) };
                let c = c.translate(vec2(dx, 0.0));
                let pic = Rect::from_min_size(c.min + vec2(8.0, 8.0), vec2(c.width() - 16.0, c.height() - 56.0));
                Self::tile(&q, e, pic, tex, k);
                if let Some(s) = &e.seq {
                    // 枚数の札。抜けがあれば色を変える
                    let g = q.layout_no_wrap(format!("{}枚", files::commas(s.files.len())), bold(12.0), Color32::WHITE);
                    let b = Rect::from_min_size(pos2(pic.right() - g.size().x - 20.0, pic.top() + 6.0), g.size() + vec2(14.0, 6.0));
                    q.rect_filled(b, 8.0, if s.gaps.is_empty() { Color32::from_black_alpha(170) } else { Color32::from_rgb(0xb0, 0x6a, 0x10) });
                    q.galley(b.min + vec2(7.0, 3.0), g, Color32::WHITE);
                }
                let name = Rect::from_min_max(pos2(c.left() + 6.0, pic.bottom() + 6.0), pos2(c.right() - 6.0, c.bottom() - 2.0));
                if let Some(ed) = self.edit.as_mut().filter(|x| x.path == e.path) {
                    done = Self::name_field(ui, ed, Rect::from_min_size(name.min, vec2(name.width(), 28.0)), k);
                    continue;
                }
                let mut job = egui::text::LayoutJob::simple(e.name.clone(), plain(13.0), k.text, name.width());
                job.halign = egui::Align::Center;
                job.wrap.max_rows = 2;
                job.wrap.break_anywhere = true;
                let g = q.layout_job(job);
                q.with_clip_rect(name.intersect(r)).galley(name.center_top(), g, k.text);
                continue;
            }
            let y = top + i as f32 * ROW + ROW / 2.0;
            if self.weigh.is_some() && e.size > 0 {
                // いちばん大きいものを端までとした、割合の帯
                let l = line(i);
                q.rect_filled(Rect::from_min_size(l.min, vec2((l.width() * (e.size as f64 / heavy as f64) as f32).max(3.0), l.height())), 9.0, k.main.gamma_multiply(0.13));
            }
            let ic = pos2(r.left() + 34.0 + dx, y);
            if e.dir {
                look::folder(&q, ic, 20.0, k);
                self.zones.push((line(i).intersect(r), e.path.clone()));
            } else {
                look::sheet(&q, ic, 20.0, &files::ext(&e.name), k);
            }
            if let Some(ed) = self.edit.as_mut().filter(|x| x.path == e.path) {
                done = Self::name_field(ui, ed, Rect::from_min_max(pos2(r.left() + 46.0, y - 14.0), pos2(date - 14.0, y + 14.0)), k);
                continue;
            }
            let name = Rect::from_min_max(pos2(r.left(), r.top()), pos2(date - 14.0, r.bottom()));
            let mut job = egui::text::LayoutJob::simple_singleline(e.name.clone(), plain(14.5), k.text);
            if let Some(pl) = e.place.as_ref().filter(|p| !p.is_empty()) {
                job.append(pl, 12.0, egui::TextFormat { font_id: plain(12.5), color: k.soft, valign: egui::Align::Center, ..Default::default() });
            }
            if let Some(s) = &e.seq {
                let f = |c| egui::TextFormat { font_id: plain(12.5), color: c, valign: egui::Align::Center, ..Default::default() };
                job.append(&format!("{}枚", files::commas(s.files.len())), 12.0, f(k.soft));
                if !s.gaps.is_empty() {
                    job.append(&format!("{}枚抜け", files::commas(s.lost() as usize)), 10.0, f(k.folder));
                }
            }
            job.wrap = egui::text::TextWrapping::truncate_at_width((date - 14.0 - r.left() - 52.0).max(20.0));
            let g = q.layout_job(job);
            q.with_clip_rect(name.intersect(r)).galley(pos2(r.left() + 52.0 + dx, y - g.size().y / 2.0), g, k.text);
            if let Some(t) = if self.born { e.born } else { e.time }.filter(|_| !Self::slim(r)) {
                q.text(pos2(date + dx, y), Align2::LEFT_CENTER, sys::when(t, now), plain(13.0), k.soft);
            }
            if !e.dir || self.weigh.is_some() {
                q.text(pos2(size + dx, y), Align2::RIGHT_CENTER, files::size(e.size), plain(13.0), k.soft);
            }
        }
        self.thumbs.flush(&self.tx, &self.wake);
        if self.resized.is_some_and(|t| t.elapsed() > Duration::from_millis(600)) {
            self.resized = None;
            self.conf.save();
        } else if self.resized.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(650));
        }
        if self.view.is_empty() && self.asked.is_none() {
            let searching = self.deep_now.is_some_and(|d| !d.1);
            let (a, b) = match &self.error {
                Some(e) => (e.as_str(), "F5でもう一度試せます"),
                None if searching => ("探しています…", ""),
                None if !self.query.trim().is_empty() => ("見つかりませんでした", if self.deep { "別の言葉で試してください" } else { "「下の階層」を押すと、フォルダーの中まで探します" }),
                None => ("このフォルダーは空です", ""),
            };
            p.text(r.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, a, bold(16.0), k.text);
            p.text(r.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, b, plain(13.0), k.soft);
        }

        match done {
            Some(true) => self.renamed(),
            Some(false) => self.edit = None,
            None => {}
        }
        if resp.clicked() || resp.secondary_clicked() {
            match clicked {
                // 選んだものの上での右クリックは、選び直さない
                Some(i) if resp.secondary_clicked() && self.path_at(i).is_some_and(|p| self.marks.contains(&p)) => {}
                Some(i) if resp.clicked() && mods.shift => self.extend(i, false),
                Some(i) if resp.clicked() && mods.command => {
                    let mut was = std::mem::take(&mut self.marks);
                    self.choose(i, false);
                    if let Some(p) = self.path_at(i) {
                        if !was.remove(&p) {
                            was.insert(p);
                        }
                    }
                    if was.is_empty() {
                        self.pick = None;
                        self.glow.to = 0.0;
                    }
                    self.marks = was;
                }
                Some(i) => self.choose(i, false),
                None => {
                    self.pick = None;
                    self.marks.clear();
                    self.glow.to = 0.0;
                }
            }
            let side = self.side;
            ui.memory_mut(|m| m.surrender_focus(egui::Id::unique(("query", side))));
        }
        if let Some(p) = resp.middle_clicked().then_some(clicked).flatten().and_then(|i| self.path_at(i)).filter(|p| p.is_dir()) {
            self.new_tab(p, true);
        }
        busy |= self.dragging(ui, &resp, r, date, most, k);
        if let (true, Some(i)) = (resp.double_clicked(), clicked) {
            if mods.command {
                // Ctrlを押しながらなら、フォルダーをとなりで開く
                self.choose(i, false);
                match self.picked().filter(|e| e.dir).map(|e| e.path.clone()) {
                    Some(p) => {
                        self.beside = Some(p);
                        ui.ctx().request_repaint();
                    }
                    None => self.open(),
                }
            } else {
                self.open();
            }
        }
        let mut act = 0;
        let many = self.marks.len();
        let can = self.error.is_none();
        let folder = many == 1 && self.picked().is_some_and(|e| e.dir);
        let seq = many == 1 && self.picked().is_some_and(|e| e.seq.is_some());
        let packed = self.targets().iter().take(200).any(|p| pack::can_open(&files::ext(&many::name_of(p))));
        let flat = self.conf.flat.contains(&self.dir);
        let group = self.items.iter().any(|e| e.seq.is_some());
        let two = self.other.is_some();
        let pinned = self.targets().first().is_some_and(|p| self.conf.pins.contains(p));
        // Shiftを押しながらの右クリックは、ほかのアプリの項目をすぐ出す
        if resp.secondary_clicked() && mods.shift && can {
            act = 22;
        }
        let menu = if mods.shift { egui::Popup::context_menu(&resp).open_memory(None) } else { egui::Popup::context_menu(&resp) };
        menu.show(|ui| {
            ui.set_min_width(230.0);
            ui.spacing_mut().interact_size.y = 28.0;
            let mut row = |ui: &mut egui::Ui, n: i32, s: &str, key: &str, on: bool| {
                if ui.add_enabled(on, egui::Button::new(s).shortcut_text(key)).clicked() {
                    act = n;
                    ui.close();
                }
            };
            if many > 0 {
                row(ui, 1, if seq { "再生する" } else { "開く" }, "Enter", true);
                if !seq {
                    row(ui, 2, "中をのぞく", "スペース", many == 1);
                }
                if many == 1 && !folder && !seq {
                    row(ui, 19, "プログラムから開く", "", true);
                }
                if folder {
                    row(ui, 14, "新しいタブで開く", "中ボタン", true);
                    row(ui, 18, "となりで開く", "Ctrl+Enter", true);
                }
                ui.separator();
                row(ui, 5, "切り取り", "Ctrl+X", true);
                row(ui, 6, "コピー", "Ctrl+C", true);
            }
            row(ui, 7, "貼り付け", "Ctrl+V", can);
            ui.separator();
            if many > 0 {
                row(ui, 8, if many > 1 || seq { "まとめて名前を変える" } else { "名前を変える" }, "F2", true);
                row(ui, 20, "zipにまとめる", "", can);
                if packed {
                    row(ui, 21, "ここに展開", "", can);
                }
                row(ui, 9, if many > 1 || seq { "まとめてごみ箱へ" } else { "ごみ箱へ" }, "Delete", true);
                ui.separator();
            }
            row(ui, 10, "新しいフォルダー", "Ctrl+Shift+N", can);
            row(ui, 11, "元に戻す", "Ctrl+Z", !self.undo.is_empty());
            ui.separator();
            if many > 0 && two {
                row(ui, 15, "となりへ動かす", "", can);
                row(ui, 16, "となりへ写す", "", can);
                ui.separator();
            }
            if many > 0 {
                if folder {
                    row(ui, 17, if pinned { "左のピン留めを外す" } else { "左にピン留め" }, "", true);
                }
                row(ui, 3, "エクスプローラーで表示", "", true);
                row(ui, 4, "場所（パス）をコピー", "", true);
                row(ui, 12, "プロパティ", "", many == 1);
            } else {
                row(ui, 13, "読み直す", "F5", true);
            }
            if flat {
                row(ui, 23, "連番をまとめて表示", "", true);
            } else if group {
                row(ui, 23, "連番を1枚ずつ表示", "", true);
            }
            row(ui, 24, if self.weigh.is_some() { "いつもの並びに戻す" } else { "容量の大きい順に見る" }, "", can);
            ui.separator();
            row(ui, 22, if many > 0 { "ほかのアプリの項目…" } else { "新規作成など、Windowsの項目…" }, "Shift+右クリック", can);
        });
        let path = self.targets().first().cloned();
        match (act, path) {
            (1, _) => self.open(),
            (2, _) => self.toggle_peek(),
            (3, Some(p)) => sys::reveal(&p),
            (4, _) => ui.ctx().copy_text(self.targets().iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n")),
            (5, _) => self.copy(true),
            (6, _) => self.copy(false),
            (7, _) => self.paste(),
            (8, _) => self.rename(),
            (9, _) => self.trash(),
            (10, _) => self.make(),
            (11, _) => self.undo(),
            (12, Some(p)) => shell::properties(&p, self.window),
            (13, _) => self.refresh(),
            (14, Some(p)) => self.new_tab(p, true),
            (19, Some(p)) => sys::open_with(&p),
            (20, _) => self.zip(),
            (21, _) => self.unzip(),
            (22, _) => self.more(),
            (24, _) => self.weigh(),
            (23, _) => {
                if flat {
                    self.conf.flat.retain(|d| *d != self.dir);
                } else {
                    self.conf.flat.push(self.dir.clone());
                }
                self.conf.save();
                self.refresh();
            }
            (18, Some(p)) => {
                self.beside = Some(p);
                ui.ctx().request_repaint();
            }
            (15 | 16, Some(_)) => {
                let items = self.targets();
                if let Some(to) = self.other.as_ref().map(|o| o.dir.clone()) {
                    self.start(if act == 15 { Job::Move { items, to } } else { Job::Copy { items, to } });
                }
            }
            (17, Some(p)) => {
                if pinned {
                    self.conf.pins.retain(|x| *x != p);
                } else {
                    self.conf.pins.push(p);
                    self.say("左にピン留めしました。つかんで並べ替えられます。外すときは右クリック", false);
                }
                self.conf.save();
            }
            _ => {}
        }

        // スクロールバー
        if most > 0.0 {
            let track = Rect::from_min_max(pos2(r.right() - 12.0, r.top() + 4.0), pos2(r.right() - 2.0, r.bottom() - 4.0));
            let h = (track.height() * r.height() / all).max(36.0);
            let bar = ui.interact(track, ui.scope_id().with("bar"), Sense::click_and_drag());
            if let (true, Some(m)) = (bar.is_pointer_button_down_on(), bar.interact_pointer_pos()) {
                self.scroll.to = ((m.y - track.top() - h / 2.0) / (track.height() - h) * most).clamp(0.0, most);
                self.scroll.jump(self.scroll.to);
            }
            let a = ui.ctx().animate_bool_with_time(bar.id, bar.hovered() || bar.dragged(), 0.12);
            let y = track.top() + (track.height() - h) * (self.scroll.x / most).clamp(0.0, 1.0);
            let w = 4.0 + 4.0 * a;
            ui.painter().rect_filled(Rect::from_min_size(pos2(track.right() - w - 1.0, y), vec2(w, h)), w / 2.0, k.soft.gamma_multiply(0.45 + 0.3 * a));
        }
        busy
    }

    /// 絵で並べるときの1つ分
    fn tile(p: &egui::Painter, e: &Entry, r: Rect, tex: Option<egui::TextureHandle>, k: &Colors) {
        let small = (r.height() * 0.62).min(96.0);
        let ext = files::ext(&e.name);
        let Some(t) = tex else {
            return if e.dir { look::folder(p, r.center(), small * 1.15, k) } else { look::sheet(p, r.center(), small, &ext, k) };
        };
        let s = t.resolution_vec2();
        let icon = matches!(ext.as_str(), "exe" | "lnk" | "msi" | "url" | "ico");
        let room = if icon { vec2(small, small) } else { r.size() };
        let q = Rect::from_center_size(r.center(), s * (room.x / s.x).min(room.y / s.y));
        let round = if icon { 0.0 } else { 7.0 };
        p.add(egui::epaint::RectShape::filled(q, round, Color32::WHITE).with_texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
        if matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "m4v") {
            let c = q.right_bottom() - vec2(17.0, 17.0);
            p.circle_filled(c, 11.0, Color32::from_black_alpha(150));
            p.add(egui::Shape::convex_polygon(vec![c + vec2(-3.2, -5.0), c + vec2(5.2, 0.0), c + vec2(-3.2, 5.0)], Color32::WHITE, Stroke::NONE));
        }
    }

    fn strip(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors) {
        let n = self.tabs.len();
        let w = ((r.width() - 16.0) / n as f32).min(220.0);
        let (mut go, mut close) = (None, None);
        for i in 0..n {
            let on = i == self.tab;
            let dir = if on { self.dir.clone() } else { self.tabs[i].dir.clone() };
            let t = Rect::from_min_size(pos2(r.left() + 8.0 + i as f32 * w, r.top() + 6.0), vec2(w - 4.0, r.height() - 6.0));
            let resp = ui.interact(t, ui.scope_id().with(("tab", i)), Sense::click()).on_hover_text(dir.display().to_string());
            let a = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
            let t = t.with_max_y(t.bottom() - 2.0);
            ui.painter().rect_filled(t, 9.0, if on { k.raise } else { k.raise.gamma_multiply(0.35 + 0.5 * a) });
            let name = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
            let mut job = egui::text::LayoutJob::simple_singleline(name, if on { bold(13.0) } else { plain(13.0) }, if on { k.text } else { k.soft });
            job.wrap = egui::text::TextWrapping::truncate_at_width((t.width() - 44.0).max(10.0));
            let g = ui.painter().layout_job(job);
            ui.painter().galley(pos2(t.left() + 14.0, t.center().y - g.size().y / 2.0), g, k.text);
            let x = Rect::from_center_size(pos2(t.right() - 17.0, t.center().y), vec2(22.0, 22.0));
            if (on || resp.hovered()) && t.width() > 70.0 {
                let c = ui.interact(x, ui.scope_id().with(("tab x", i)), Sense::click());
                if c.hovered() {
                    ui.painter().rect_filled(x, 7.0, k.pick);
                }
                for d in [[(-3.5, -3.5), (3.5, 3.5)], [(-3.5, 3.5), (3.5, -3.5)]] {
                    look::stroke(ui.painter(), x.center(), &d, 1.0, if c.hovered() { k.text } else { k.soft });
                }
                if c.clicked() {
                    close = Some(i);
                }
            }
            if resp.clicked() {
                go = Some(i);
            }
            if resp.middle_clicked() {
                close = Some(i);
            }
            if !on {
                self.zones.push((t, dir));
            }
        }
        if let Some(i) = close {
            self.close_tab(i, ui.ctx());
        } else if let Some(i) = go {
            self.switch(i);
        }
    }

    /// 名前を打つ欄。終わったら Some(決めたか)
    fn name_field(ui: &mut egui::Ui, e: &mut Edit, r: Rect, k: &Colors) -> Option<bool> {
        let id = egui::Id::unique("rename");
        ui.painter().rect_filled(r, 7.0, k.raise);
        ui.painter().rect_stroke(r, 7.0, Stroke::new(1.6, k.main), egui::StrokeKind::Inside);
        let edit = egui::TextEdit::singleline(&mut e.text).id(id).font(plain(14.5)).frame(egui::Frame::NONE).align(Align2::LEFT_CENTER).desired_width(r.width() - 14.0);
        let resp = ui.put(r.shrink2(vec2(6.0, 1.0)), edit);
        if std::mem::take(&mut e.fresh) {
            resp.request_focus();
            // 拡張子の手前までを選んでおく
            let n = e.text.chars().count();
            let stem = if e.path.is_dir() { n } else { Path::new(&e.text).file_stem().map_or(n, |s| s.to_string_lossy().chars().count()) };
            if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id).or_else(|| Some(Default::default())) {
                st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(stem))));
                st.store(ui.ctx(), id);
            }
            return None;
        }
        resp.lost_focus().then(|| !ui.input(|i| i.key_pressed(Key::Escape)))
    }

    /// 行をつかんで動かす、囲んで選ぶ
    fn dragging(&mut self, ui: &mut egui::Ui, resp: &egui::Response, r: Rect, date: f32, most: f32, k: &Colors) -> bool {
        let ctx = ui.ctx().clone();
        // 中身の中での場所。送っても、始めた場所がずれない
        let inside = |p: Pos2, scroll: f32| pos2(p.x - r.left() - 10.0, p.y - r.top() + scroll - 6.0);
        if resp.drag_started_by(egui::PointerButton::Primary) && !self.peek && self.edit.is_none() {
            if let Some(from) = ctx.input(|i| i.pointer.press_origin()) {
                let c = inside(from, self.scroll.x);
                let hit = self.hit(c);
                let marked = hit.and_then(|i| self.path_at(i)).is_some_and(|p| self.marks.contains(&p));
                match hit {
                    Some(i) if marked || self.grid || from.x < date - 14.0 => {
                        if !marked {
                            self.choose(i, false);
                        }
                        self.drag = Some(Drag { items: self.targets() });
                    }
                    _ => {
                        let keep = if ctx.input(|i| i.modifiers.command) { self.marks.clone() } else { HashSet::new() };
                        self.pick = None;
                        self.glow.to = 0.0;
                        self.band = Some((c, keep));
                    }
                }
            }
        }
        let Some(at) = ctx.input(|i| i.pointer.latest_pos()) else { return false };
        let mut busy = false;
        if let Some((from, keep)) = self.band.clone() {
            // 端まで行ったら送る
            let push = (at.y - r.bottom()).max(0.0) - (r.top() - at.y).max(0.0);
            if push != 0.0 {
                self.scroll.to = (self.scroll.to + push.clamp(-40.0, 40.0) * 0.4).clamp(0.0, most);
                self.scroll.jump(self.scroll.to);
                busy = true;
            }
            let to = inside(at, self.scroll.x);
            let area = Rect::from_two_pos(from, to);
            let (a, b) = ((area.top() / self.cell.y).floor().max(0.0) as usize, (area.bottom() / self.cell.y).ceil().max(0.0) as usize);
            self.marks = keep;
            for i in a * self.cols..(b * self.cols).min(self.view.len()) {
                if !self.grid || Rect::from_min_size(self.cell_at(i).to_pos2(), self.cell).shrink(8.0).intersects(area) {
                    self.marks.extend(self.path_at(i));
                }
            }
            let out = |p: Pos2| pos2(p.x + r.left() + 10.0, p.y + r.top() - self.scroll.x + 6.0);
            let q = Rect::from_two_pos(out(from), out(to));
            ui.painter().with_clip_rect(r).rect(q, 5.0, k.main.gamma_multiply(0.14), Stroke::new(1.0, k.main), egui::StrokeKind::Inside);
            if !ctx.input(|i| i.pointer.primary_down()) {
                self.band = None;
                self.pick = (0..self.view.len()).find(|i| self.path_at(*i).is_some_and(|p| self.marks.contains(&p)));
                if let Some(i) = self.pick {
                    self.anchor = i;
                    let at = self.cell_at(i);
                    self.pill_x.jump(at.x);
                    self.pill.jump(at.y);
                    self.glow.to = 1.0;
                }
            }
        }
        busy
    }

    /// 落とせる場所。つかんでいるもの自身や、今あるフォルダーには落とせない
    fn landing(&self, at: Pos2, items: &[PathBuf]) -> Option<(Rect, PathBuf)> {
        self.zones.iter().rev().find(|(r, _)| r.contains(at)).filter(|(_, d)| !items.iter().any(|p| d.starts_with(p) || p.parent() == Some(d))).cloned()
    }
    /// つかんでいる間の絵と、離したとき。ほかのアプリから来たものも受ける
    fn drops(&mut self, ui: &mut egui::Ui, full: Rect, k: &Colors) -> bool {
        let ctx = ui.ctx().clone();
        let front = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("carry")));
        let glow = |z: Rect| {
            front.rect(z, 9.0, k.main.gamma_multiply(0.16), Stroke::new(2.0, k.main), egui::StrokeKind::Inside);
        };
        let name = |d: &Path| d.file_name().map_or_else(|| d.display().to_string(), |n| n.to_string_lossy().into_owned());
        let mut busy = false;
        if self.drag.is_some() {
            let (at, down, mods) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.modifiers));
            let items = self.drag.as_ref().map(|d| d.items.clone()).unwrap_or_default();
            if let Some(at) = at {
                let land = self.landing(at, &items);
                if !down {
                    self.drag = None;
                    if let Some((_, to)) = land {
                        let mv = self.moves(&items, &to, mods);
                        self.start(if mv { Job::Move { items, to } } else { Job::Copy { items, to } });
                    }
                } else if !full.contains(at) {
                    // 窓の外へ出たら、ほかのアプリに渡せる形に切り替える
                    self.drag = None;
                    shell::drag(items, self.window);
                } else {
                    let what = if items.len() == 1 { name(&items[0]) } else { format!("{}個", items.len()) };
                    let text = match &land {
                        Some((z, d)) => {
                            glow(*z);
                            format!("{what} を「{}」へ{}", name(d), if self.moves(&items, d, mods) { "動かす" } else { "写す" })
                        }
                        None => what,
                    };
                    let g = front.layout_no_wrap(text, bold(13.5), k.text);
                    let b = Rect::from_min_size(at + vec2(16.0, 14.0), g.size() + vec2(24.0, 14.0));
                    let b = b.translate(vec2((full.right() - 8.0 - b.right()).min(0.0), (full.bottom() - 8.0 - b.bottom()).min(0.0)));
                    front.add(egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(90) }.as_shape(b, 10.0));
                    front.rect(b, 10.0, k.raise, Stroke::new(1.0, if land.is_some() { k.main } else { k.line }), egui::StrokeKind::Inside);
                    front.galley(b.min + vec2(12.0, 7.0), g, k.text);
                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                    busy = true;
                }
            } else if !down {
                self.drag = None;
            }
        }
        // ほかのアプリから
        let (over, dropped) = ctx.input(|i| (!i.raw.hovered_files.is_empty(), i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.is_absolute()).collect::<Vec<_>>()));
        if over || !dropped.is_empty() {
            let at = shell::cursor(self.window).map(|p| pos2(p.0, p.1) / ctx.pixels_per_point());
            let land = at.and_then(|a| self.zones.iter().rev().find(|(r, _)| r.contains(a)).cloned()).unwrap_or((self.rows, self.dir.clone()));
            if dropped.is_empty() {
                glow(land.0);
                busy = true;
            } else if self.error.is_none() && !dropped.iter().all(|p| p.parent() == Some(&land.1) || land.1.starts_with(p)) {
                self.asking = Some((dropped, land.1));
            }
        }
        if let Some((items, to)) = self.asking.clone() {
            let mut act = 0;
            let m = Self::modal("asking", k).show(&ctx, |ui| {
                ui.set_width(380.0);
                ui.add_space(6.0);
                ui.label(egui::RichText::new(if items.len() == 1 { format!("「{}」を", name(&items[0])) } else { format!("{}個を", items.len()) }).font(bold(15.0)));
                ui.label(egui::RichText::new(format!("「{}」にどうしますか？", name(&to))).color(k.soft));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    for (n, s) in [(1, "写す"), (2, "動かす"), (3, "やめる")] {
                        if ui.add(egui::Button::new(s).min_size(vec2(92.0, 32.0))).clicked() {
                            act = n;
                        }
                    }
                });
                ui.add_space(4.0);
            });
            if m.should_close() {
                act = 3;
            }
            if act > 0 {
                self.asking = None;
            }
            match act {
                1 => self.start(Job::Copy { items, to }),
                2 => self.start(Job::Move { items, to }),
                _ => {}
            }
        }
        busy
    }

    fn modal(id: &'static str, k: &Colors) -> egui::Modal {
        egui::Modal::new(egui::Id::unique(id)).frame(egui::Frame::new().fill(k.raise).stroke(Stroke::new(1.0, k.line)).corner_radius(16.0).inner_margin(24.0).shadow(egui::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(100) }))
    }
    fn options(&mut self, ctx: &egui::Context, k: &Colors) {
        if !self.settings {
            return;
        }
        let m = Self::modal("options", k).show(ctx, |ui| {
            ui.set_width(430.0);
            ui.label(egui::RichText::new("設定").font(bold(18.0)));
            ui.add_space(16.0);
            for (w, name, about) in [
                (None, "左と上を、ガラスのように透かす", if self.opened { "後ろの窓や背景が、ぼけて透けます。Windowsの「透明効果」がオフだと透けません" } else { "次に開いた窓から変わります。Windowsの「透明効果」がオフだと透けません" }),
                (Some(claim::What::Keys), "Windowsキー+Eで、すいすいを開く", "エクスプローラーの代わりに開きます"),
                (Some(claim::What::Folders), "ほかのアプリの「フォルダーを開く」も、すいすいで", "デスクトップのフォルダーも含みます。ブラウザーなどの「ファイルの場所を表示」も、ファイルを選んだ状態で開きます。一部のアプリでは、エクスプローラーのままのことがあります"),
            ] {
                let on = w.map_or(self.conf.glass, claim::on);
                let text = |s: &str, f: FontId, c: Color32, w: f32| ui.painter().layout(s.into(), f, c, w);
                let (g, h) = (text(name, plain(14.5), k.text, 350.0), text(about, plain(12.5), k.soft, 350.0));
                let (r, resp) = ui.allocate_exact_size(vec2(430.0, g.size().y + h.size().y + 6.0), Sense::click());
                let t = ui.ctx().animate_bool_with_time(resp.id, on, 0.16);
                let p = ui.painter();
                let sw = Rect::from_min_size(pos2(r.right() - 46.0, r.top()), vec2(44.0, 24.0));
                p.rect_filled(sw, 12.0, k.line.lerp_to_gamma(k.main, t));
                p.circle_filled(pos2(sw.left() + 12.0 + 20.0 * t, sw.center().y), 9.0, if resp.hovered() { Color32::WHITE } else { Color32::from_gray(238) });
                let y = g.size().y + 6.0;
                p.galley(r.min, g, k.text);
                p.galley(r.min + vec2(0.0, y), h, k.soft);
                if let (true, None) = (resp.clicked(), w) {
                    self.conf.glass = !on;
                    self.conf.save();
                    self.glass = !on && self.opened;
                }
                if let (true, Some(w)) = (resp.clicked(), w) {
                    let ok = claim::set(w, !on);
                    let text = if !ok { "変えられませんでした。元のままです" } else if on { "エクスプローラーに戻しました" } else { "すいすいで開くようにしました" };
                    self.toast = Some(Toast { text: text.into(), bad: !ok, undo: false, at: Instant::now() });
                }
                ui.add_space(18.0);
            }
            ui.label(egui::RichText::new("下の2つは、オフにすればすぐ元に戻ります。すいすいが落ちたときも、自動で元に戻します。").font(plain(12.5)).color(k.soft));
            ui.add_space(14.0);
            ui.add(egui::Button::new("閉じる").min_size(vec2(92.0, 32.0))).clicked()
        });
        if m.inner || m.should_close() {
            self.settings = false;
        }
    }

    /// zipの進み具合と、やめるボタン
    fn progress(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors) {
        use std::sync::atomic::Ordering::SeqCst;
        for (i, p) in self.progs.iter().take(4).enumerate() {
            let b = Rect::from_min_size(pos2(r.right() - 336.0, r.bottom() - FOOT - 74.0 - i as f32 * 74.0), vec2(320.0, 64.0));
            let resp = ui.interact(b, ui.scope_id().with(("prog", i)), Sense::click());
            let q = ui.painter();
            q.add(egui::Shadow { offset: [0, 5], blur: 18, spread: 0, color: Color32::from_black_alpha(80) }.as_shape(b, 12.0));
            q.rect(b, 12.0, k.raise, Stroke::new(1.0, k.line), egui::StrokeKind::Inside);
            let mut job = egui::text::LayoutJob::simple_singleline(p.what.clone(), plain(13.0), k.text);
            job.wrap = egui::text::TextWrapping::truncate_at_width(212.0);
            let g = q.layout_job(job);
            q.galley(b.min + vec2(16.0, 12.0), g, k.text);
            let (done, all) = (p.done.load(SeqCst), p.all.load(SeqCst));
            let bar = Rect::from_min_size(b.min + vec2(16.0, 42.0), vec2(212.0, 5.0));
            q.rect_filled(bar, 2.5, k.line);
            if all > 0 {
                q.rect_filled(bar.with_max_x(bar.left() + 212.0 * (done as f32 / all as f32).clamp(0.02, 1.0)), 2.5, k.main);
            } else {
                let x = (ui.input(|i| i.time) as f32 * 0.8).fract() * 160.0;
                q.rect_filled(Rect::from_min_size(bar.min + vec2(x, 0.0), vec2(52.0, 5.0)), 2.5, k.main);
            }
            let z = Rect::from_min_size(pos2(b.right() - 78.0, b.top() + 17.0), vec2(64.0, 30.0));
            let stop = ui.interact(z, resp.id.with("stop"), Sense::click());
            q.rect_filled(z, 8.0, if stop.hovered() { k.pick } else { k.hover });
            q.text(z.center(), Align2::CENTER_CENTER, if p.stop.load(SeqCst) { "…" } else { "やめる" }, plain(12.5), k.text);
            if stop.clicked() {
                p.stop.store(true, SeqCst);
            }
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
    }
    /// まとめて名前を変える
    fn many_box(&mut self, ctx: &egui::Context, k: &Colors) {
        use many::Way;
        let Some(m) = &mut self.many else { return };
        let plan = m.plan();
        let same = plan.iter().all(|(p, n)| many::name_of(p) == *n);
        let bad = ops::many_bad(&plan);
        let mut act = 0;
        let w = Self::modal("many", k).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.label(egui::RichText::new(format!("{}個の名前をまとめて変える", m.items.len())).font(bold(18.0)));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                for (way, s) in [(Way::Number, "番号を付ける"), (Way::Swap, "文字を置き換える"), (Way::Add, "前後に足す")] {
                    let on = m.way == way;
                    let b = egui::Button::new(egui::RichText::new(s).color(if on { k.back } else { k.text })).fill(if on { k.main } else { k.hover }).min_size(vec2(130.0, 32.0));
                    if ui.add(b).clicked() && !on {
                        m.way = way;
                        m.fresh = true;
                    }
                }
            });
            ui.add_space(12.0);
            let fresh = std::mem::take(&mut m.fresh);
            let field = |ui: &mut egui::Ui, name: &str, s: &mut String, w: f32, first: bool| {
                ui.label(egui::RichText::new(name).font(plain(13.0)).color(k.soft));
                let r = ui.add(egui::TextEdit::singleline(s).font(plain(14.0)).desired_width(w).margin(vec2(8.0, 6.0)).background_color(k.back));
                if first && fresh {
                    r.request_focus();
                }
            };
            ui.spacing_mut().interact_size.y = 32.0;
            ui.horizontal(|ui| match m.way {
                Way::Number => {
                    field(ui, "名前", &mut m.base, 210.0, true);
                    field(ui, "はじめの番号", &mut m.first, 52.0, false);
                    ui.label(egui::RichText::new("けた").font(plain(13.0)).color(k.soft));
                    for (s, d) in [("−", -1i32), ("＋", 1)] {
                        if ui.add(egui::Button::new(s).min_size(vec2(28.0, 28.0))).clicked() {
                            m.digits = (m.digits as i32 + d).clamp(1, 8) as usize;
                        }
                    }
                }
                Way::Swap => {
                    field(ui, "探す", &mut m.find, 180.0, true);
                    field(ui, "→ 置き換える", &mut m.with, 180.0, false);
                }
                Way::Add => {
                    field(ui, "前に", &mut m.head, 180.0, true);
                    field(ui, "後ろに", &mut m.tail, 180.0, false);
                }
            });
            ui.add_space(12.0);
            // 変わったあとの名前を、先に全部見せる
            egui::Frame::new().fill(k.back).corner_radius(10.0).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(540.0);
                egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show_rows(ui, 24.0, plan.len(), |ui, rows| {
                    for i in rows {
                        let (p, n) = &plan[i];
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                        let old = many::name_of(p);
                        for (s, x, c) in [(&old, 4.0, k.soft), (n, 280.0, if bad.as_ref().is_some_and(|b| b.0 == i) { k.folder } else if old == *n { k.soft } else { k.text })] {
                            let mut job = egui::text::LayoutJob::simple_singleline(s.clone(), plain(13.0), c);
                            job.wrap = egui::text::TextWrapping::truncate_at_width(240.0);
                            let g = ui.painter().layout_job(job);
                            ui.painter().galley(pos2(r.left() + x, r.center().y - g.size().y / 2.0), g, c);
                        }
                        look::stroke(ui.painter(), pos2(r.left() + 262.0, r.center().y), &[(-1.5, -3.5), (2.0, 0.0), (-1.5, 3.5)], 1.0, k.soft);
                    }
                });
            });
            ui.add_space(10.0);
            let (s, c) = match &bad {
                Some(b) => (b.1.as_str(), k.folder),
                None if same => ("変わるところがありません", k.soft),
                None => ("拡張子はそのままです。Ctrl+Zで、まとめて元に戻せます", k.soft),
            };
            ui.label(egui::RichText::new(s).font(plain(12.5)).color(c));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let ok = bad.is_none() && !same;
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                if ui.add_enabled(ok, egui::Button::new("変える").min_size(vec2(108.0, 32.0))).clicked() || ok && enter {
                    act = 1;
                }
                if ui.add(egui::Button::new("やめる").min_size(vec2(92.0, 32.0))).clicked() {
                    act = 2;
                }
            });
        });
        if act == 1 {
            self.start(Job::Many { items: plan });
        }
        if act > 0 || w.should_close() {
            self.many = None;
        }
    }
    /// 下に出る短い知らせ
    fn toast(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors) {
        let Some(t) = &self.toast else { return };
        let (age, long) = (t.at.elapsed().as_secs_f32(), if t.bad || t.undo { 7.0 } else { 3.5 });
        if age > long {
            self.toast = None;
            return;
        }
        let a = if self.lively { (age / 0.16).min(1.0).min((long - age) / 0.25) } else { 1.0 }.clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - a).powi(3);
        let p = ui.painter().clone();
        let mut job = egui::text::LayoutJob::simple_singleline(t.text.clone(), plain(13.5), k.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - 200.0).max(160.0));
        let g = p.layout_job(job);
        let undo = t.undo && !self.undo.is_empty();
        let w = g.size().x + 36.0 + if undo { 92.0 } else { 0.0 };
        let b = Rect::from_center_size(pos2(r.center().x, r.bottom() - FOOT - 30.0 + (1.0 - e) * 14.0), vec2(w, 40.0));
        let hit = ui.interact(b, ui.scope_id().with("toast"), Sense::click());
        let mut p = p;
        p.multiply_opacity(e);
        p.add(egui::Shadow { offset: [0, 5], blur: 18, spread: 0, color: Color32::from_black_alpha(80) }.as_shape(b, 12.0));
        p.rect(b, 12.0, k.raise, Stroke::new(1.0, if t.bad { k.folder } else { k.line }), egui::StrokeKind::Inside);
        p.galley(pos2(b.left() + 18.0, b.center().y - g.size().y / 2.0), g, k.text);
        let mut back = false;
        if undo {
            let z = Rect::from_min_max(pos2(b.right() - 92.0, b.top() + 5.0), b.max - vec2(5.0, 5.0));
            let resp = ui.interact(z, ui.scope_id().with("toast undo"), Sense::click());
            p.rect_filled(z, 8.0, if resp.hovered() { k.pick } else { k.hover });
            p.text(z.center(), Align2::CENTER_CENTER, "元に戻す", bold(12.5), k.main);
            back = resp.clicked();
        }
        let wait = if a < 1.0 { 0.0 } else { long - 0.25 - age };
        ui.ctx().request_repaint_after(Duration::from_secs_f32(wait.max(0.0)));
        if back {
            self.toast = None;
            self.undo();
        } else if hit.clicked() {
            self.toast = None;
        }
    }

    fn foot(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors) {
        let n = files::commas(self.view.len());
        let left = match self.deep_now {
            Some((_, false, _)) => format!("探しています… {n} 件"),
            Some((_, _, true)) => format!("{n} 件（多すぎるので、ここまでにしました）"),
            Some(_) => format!("{n} 件見つかりました"),
            None if !self.query.trim().is_empty() => format!("{n} 件"),
            None if self.weigh.is_some() => format!("{}合計 {}　右クリックで、いつもの並びに戻せます", if self.weigh == Some(false) { "容量を調べています…　" } else { "" }, files::size(self.items.iter().map(|e| e.size).sum())),
            None => format!("{n} 項目を{}で表示", if self.took.as_millis() < 1 { "1ミリ秒未満".into() } else { format!("{}ミリ秒", self.took.as_millis()) }),
        };
        let left = if self.marks.len() > 1 {
            let (mut size, mut dirs) = (0, 0);
            for e in self.view.iter().map(|i| &self.items[*i as usize]).filter(|e| self.marks.contains(&e.path)) {
                size += e.size;
                dirs += e.dir as usize;
            }
            format!("{} 個を選択中　{}{}", files::commas(self.marks.len()), files::size(size), if dirs > 0 { "（フォルダーの中身は含みません）" } else { "" })
        } else {
            left
        };
        let left = if self.working > 0 { format!("作業中…　{left}") } else { left };
        let y = r.center().y - 1.0;
        ui.painter().text(pos2(r.left() + 20.0, y), Align2::LEFT_CENTER, left, plain(12.5), k.soft);
        if r.width() > 760.0 {
            ui.painter().text(pos2(r.right() - 20.0, y), Align2::RIGHT_CENTER, "スペース：のぞく　F2：名前　Delete：ごみ箱　Ctrl+Z：元に戻す", plain(12.5), k.soft);
        }
        if self.asked.is_some_and(|(_, t)| t.elapsed() > Duration::from_millis(150)) {
            let x = (ui.input(|i| i.time) as f32 * 0.9).fract();
            let w = r.width() * 0.25;
            let l = Rect::from_min_size(pos2(r.left() + (r.width() + w) * x - w, r.top()), vec2(w, 2.0));
            ui.painter().with_clip_rect(r).rect_filled(l, 1.0, k.main);
        }
    }

    /// 動画、音声、PDF。戻り値は右上に出す説明
    fn watching(&mut self, ui: &mut egui::Ui, p: &egui::Painter, r: Rect, k: &Colors, e: &Entry) -> String {
        use media::{Do, Kind};
        let Some((m, tex, turn)) = &mut self.media else { return String::new() };
        let n = m.now();
        let size = files::size(e.size);
        if let Some(s) = n.error {
            let c = r.center() - vec2(0.0, 22.0);
            look::sheet(p, c, 72.0, &files::ext(&e.name), k);
            p.text(c + vec2(0.0, 64.0), Align2::CENTER_CENTER, s, plain(13.5), k.soft);
            return size;
        }
        if let (Some(f), true) = (&n.frame, *turn != n.turn) {
            let img = egui::ColorImage::from_rgba_unmultiplied(f.size, &f.rgba);
            match tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => *tex = Some(ui.ctx().load_texture("media", img, egui::TextureOptions::LINEAR)),
            }
            *turn = n.turn;
        }
        let pdf = m.kind == Kind::Pdf;
        let pic = r.with_max_y(r.bottom() - 58.0);
        let hit = ui.interact(pic, ui.scope_id().with("media"), Sense::click());
        match (&tex, m.kind) {
            (Some(t), _) => {
                let s = t.resolution_vec2();
                let z = (pic.width() / s.x).min(pic.height() / s.y).min(1.0);
                p.image(t.id(), Rect::from_center_size(pic.center(), s * z), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            (None, Kind::Sound) => {
                look::sheet(p, pic.center(), 72.0, &files::ext(&e.name), k);
            }
            _ => {
                p.text(pic.center(), Align2::CENTER_CENTER, "開いています…", plain(13.5), k.soft);
            }
        }
        let y = r.bottom() - 29.0;
        let button = |ui: &mut egui::Ui, x: f32, id: &str| {
            let b = Rect::from_center_size(pos2(x, y), vec2(36.0, 36.0));
            let h = ui.interact(b, ui.scope_id().with(id), Sense::click());
            p.circle_filled(b.center(), 17.0, if h.hovered() { k.pick } else { k.hover });
            h
        };
        if pdf {
            let mut go = 0.0;
            for (x, id, d) in [(r.center().x - 82.0, "前", -1.0f32), (r.center().x + 82.0, "次", 1.0)] {
                if button(ui, x, id).clicked() {
                    go = d as f64;
                }
                look::stroke(p, pos2(x, y), &[(-2.0 * d, -5.0), (3.0 * d, 0.0), (-2.0 * d, 5.0)], 1.0, k.text);
            }
            p.text(pos2(r.center().x, y), Align2::CENTER_CENTER, format!("{} / {}", n.at as u32 + 1, n.all as u32), plain(13.5), k.text);
            // ホイールでもめくれる
            let w = ui.input(|i| i.events.iter().map(|e| match e {
                egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => delta.y / 60.0,
                egui::Event::MouseWheel { delta, .. } => delta.y,
                _ => 0.0,
            }).sum::<f32>());
            self.leaf += w;
            if self.leaf.abs() >= 1.0 {
                go = -self.leaf.signum() as f64;
                self.leaf = 0.0;
            }
            if go != 0.0 {
                m.go(Do::Seek((n.at + go).clamp(0.0, (n.all - 1.0).max(0.0))));
            }
            return size;
        }
        let bh = button(ui, r.left() + 34.0, "play b");
        let c = bh.rect.center();
        if n.on {
            for x in [-3.5, 3.5] {
                p.rect_filled(Rect::from_center_size(c + vec2(x, 0.0), vec2(3.6, 12.0)), 1.0, k.text);
            }
        } else {
            p.add(egui::Shape::convex_polygon(vec![c + vec2(-4.0, -7.0), c + vec2(8.0, 0.0), c + vec2(-4.0, 7.0)], k.text, Stroke::NONE));
        }
        if bh.clicked() || hit.clicked() {
            m.go(Do::Play(!n.on));
        }
        let clock = |s: f64| if s >= 3600.0 { format!("{}:{:02}:{:02}", s as u64 / 3600, s as u64 / 60 % 60, s as u64 % 60) } else { format!("{}:{:02}", s as u64 / 60, s as u64 % 60) };
        let g = p.layout_no_wrap(format!("{} / {}", clock(n.at), clock(n.all)), plain(12.5), k.soft);
        let x = r.right() - 20.0 - g.size().x;
        p.galley(pos2(x, y - g.size().y / 2.0), g, k.soft);
        let bar = Rect::from_min_max(pos2(r.left() + 66.0, y - 12.0), pos2(x - 18.0, y + 12.0));
        let line = Rect::from_center_size(bar.center(), vec2(bar.width(), 5.0));
        let bar = ui.interact(bar, ui.scope_id().with("media bar"), Sense::click_and_drag());
        let mut part = if n.all > 0.0 { (n.at / n.all) as f32 } else { 0.0 }.clamp(0.0, 1.0);
        if let (true, Some(q)) = (bar.is_pointer_button_down_on(), bar.interact_pointer_pos()) {
            part = ((q.x - line.left()) / line.width()).clamp(0.0, 1.0);
            // 動かしている間は、動いたときだけ頼む
            if ui.input(|i| i.pointer.any_pressed() || i.pointer.delta().x != 0.0) {
                m.go(Do::Seek(part as f64 * n.all));
            }
        }
        p.rect_filled(line, 2.5, k.line);
        let now = line.left() + line.width() * part;
        p.rect_filled(line.with_max_x(now), 2.5, k.main);
        p.circle_filled(pos2(now, y), if bar.hovered() || bar.dragged() { 7.5 } else { 6.0 }, k.text);
        match &n.frame {
            Some(f) => format!("{} × {}　{size}", f.full[0], f.full[1]),
            None => size,
        }
    }
    /// 連番の再生。戻り値は右上に出す説明
    fn playing(&mut self, ui: &mut egui::Ui, p: &egui::Painter, r: Rect, k: &Colors, dt: f32, busy: &mut bool) -> String {
        let fps = self.conf.fps;
        let mut set = None;
        let Some((play, tex, full)) = &mut self.play else { return String::new() };
        let (i, frame, ready) = play.step(dt, fps);
        if let (Some(f), true) = (&frame, play.shown != Some(i)) {
            let img = egui::ColorImage::from_rgba_unmultiplied(f.size, &f.rgba);
            match tex {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => *tex = Some(ui.ctx().load_texture("play", img, egui::TextureOptions::LINEAR)),
            }
            *full = f.full;
            play.shown = Some(i);
        }
        *busy |= play.on || !ready;
        let seq = play.seq.clone();
        let n = seq.files.len();
        let pic = r.with_max_y(r.bottom() - 58.0);
        let hit = ui.interact(pic, ui.scope_id().with("play"), Sense::click());
        if hit.clicked() {
            play.on = !play.on;
        }
        if let Some(t) = tex.as_ref().filter(|_| !(ready && frame.is_none())) {
            let s = t.resolution_vec2();
            let z = (pic.width() / s.x).min(pic.height() / s.y).min(1.0);
            p.image(t.id(), Rect::from_center_size(pic.center(), s * z), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        } else if ready {
            p.text(pic.center(), Align2::CENTER_CENTER, "このコマは表示できませんでした", plain(13.5), k.soft);
        }
        // 下の操作
        let y = r.bottom() - 29.0;
        let b = Rect::from_center_size(pos2(r.left() + 34.0, y), vec2(36.0, 36.0));
        let bh = ui.interact(b, ui.scope_id().with("play b"), Sense::click());
        p.circle_filled(b.center(), 17.0, if bh.hovered() { k.pick } else { k.hover });
        if play.on {
            for x in [-3.5, 3.5] {
                p.rect_filled(Rect::from_center_size(b.center() + vec2(x, 0.0), vec2(3.6, 12.0)), 1.0, k.text);
            }
        } else {
            p.add(egui::Shape::convex_polygon(vec![b.center() + vec2(-4.0, -7.0), b.center() + vec2(8.0, 0.0), b.center() + vec2(-4.0, 7.0)], k.text, Stroke::NONE));
        }
        if bh.clicked() {
            play.on = !play.on;
        }
        let mut x = r.right() - 16.0;
        for f in [60.0, 30.0, 24.0, 12.0] {
            let z = Rect::from_min_size(pos2(x - 34.0, y - 14.0), vec2(32.0, 28.0));
            let h = ui.interact(z, ui.scope_id().with(("fps", f as i32)), Sense::click()).on_hover_text(format!("1秒に{f}コマ"));
            p.rect_filled(z, 7.0, if fps == f { k.pick } else if h.hovered() { k.hover } else { Color32::TRANSPARENT });
            p.text(z.center(), Align2::CENTER_CENTER, format!("{f}"), plain(12.5), if fps == f { k.text } else { k.soft });
            if h.clicked() {
                set = Some(f);
            }
            x -= 36.0;
        }
        let bar = Rect::from_min_max(pos2(r.left() + 66.0, y - 12.0), pos2(x - 14.0, y + 12.0));
        let line = Rect::from_center_size(bar.center(), vec2(bar.width(), 5.0));
        let bar = ui.interact(bar, ui.scope_id().with("play bar"), Sense::click_and_drag());
        if let (true, Some(m)) = (bar.is_pointer_button_down_on(), bar.interact_pointer_pos()) {
            play.on = false;
            play.seek((((m.x - line.left()) / line.width()).clamp(0.0, 1.0) * (n - 1) as f32).round() as usize);
        }
        p.rect_filled(line, 2.5, k.line);
        let (first, last) = (seq.files[0].0, seq.files[n - 1].0.max(seq.files[0].0 + 1));
        let place = |v: u64| line.left() + line.width() * (v - first) as f32 / (last - first) as f32;
        let now = place(seq.files[i].0);
        p.rect_filled(line.with_max_x(now), 2.5, k.main);
        // 抜けているところに印
        for g in seq.gaps.iter().take(300) {
            p.rect_filled(Rect::from_min_max(pos2(place(g.0) - 1.5, line.top() - 4.0), pos2(place(g.1) + 1.5, line.bottom() + 4.0)), 1.5, k.folder);
        }
        p.circle_filled(pos2(now, y), if bar.hovered() || bar.dragged() { 7.5 } else { 6.0 }, k.text);
        let slow = play.on && play.real > 0.5 && play.real < fps * 0.85;
        let mut s = format!("{} / {n}枚　{} × {}", i + 1, full[0], full[1]);
        if slow {
            s = format!("読み込みが追いつかず、約{:.0}コマ/秒　{s}", play.real);
        } else if !seq.gaps.is_empty() {
            s = format!("抜け：{}　{s}", seq.lost_text());
        }
        if let Some(f) = set {
            self.conf.fps = f;
            self.conf.save();
        }
        s
    }
    fn peek(&mut self, ui: &mut egui::Ui, full: Rect, k: &Colors, dt: f32) -> bool {
        let mut busy = false;
        if self.lively {
            busy |= self.peek_t.step(dt, 24.0, 0.002);
            busy |= self.peek_scroll.step(dt, 24.0, 0.25);
        } else {
            self.peek_t.jump(self.peek_t.to);
            self.peek_scroll.jump(self.peek_scroll.to);
        }
        let t = self.peek_t.x.clamp(0.0, 1.0);
        if t < 0.004 && !self.peek {
            // 見ていない画像をメモリに残さない
            self.shown = Shown::Wait;
            self.play = None;
            self.media = None;
            return busy;
        }
        let Some(e) = self.picked().cloned() else { return busy };
        // 後ろは押せなくする
        let shade = ui.interact(full, ui.scope_id().with("shade"), Sense::click());
        ui.painter().rect_filled(full, 0.0, Color32::from_black_alpha((t * 130.0) as u8));
        let most = full.size() * vec2(0.8, 0.86) - vec2(0.0, 52.0);
        let want = match &self.shown {
            _ if self.media.is_some() => {
                let (m, t, _) = self.media.as_ref().unwrap();
                match m.kind {
                    media::Kind::Sound => vec2(520.0, 200.0),
                    _ if m.now().error.is_some() => vec2(520.0, 240.0),
                    k => {
                        let s = t.as_ref().map_or(if k == media::Kind::Pdf { vec2(1060.0, 1500.0) } else { vec2(960.0, 540.0) }, |t| t.resolution_vec2());
                        (s * (most.x / s.x).min((most.y - 58.0) / s.y).min(1.0)).max(vec2(480.0, 120.0)) + vec2(0.0, 58.0)
                    }
                }
            }
            _ if self.play.is_some() => {
                let s = self.play.as_ref().and_then(|p| p.1.as_ref()).map_or(vec2(960.0, 540.0), |t| t.resolution_vec2());
                (s * (most.x / s.x).min((most.y - 58.0) / s.y).min(1.0)).max(vec2(560.0, 120.0)) + vec2(0.0, 58.0)
            }
            Shown::Image(_, s, _) => (*s * (most.x / s.x).min(most.y / s.y).min(1.0)).max(vec2(320.0, 120.0)),
            Shown::Text(..) => vec2(most.x.min(820.0), most.y),
            _ => vec2(420.0, 220.0),
        };
        let end = Rect::from_center_size(full.center(), want + vec2(0.0, 52.0));
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let (f, g) = (self.peek_from, end);
        let r = Rect::from_min_max(pos2(mix(f.left(), g.left()), mix(f.top(), g.top())), pos2(mix(f.right(), g.right()), mix(f.bottom(), g.bottom())));
        let mut p = ui.painter().with_clip_rect(r.expand(30.0).intersect(full));
        p.multiply_opacity((t * 3.0).min(1.0));
        p.add(egui::Shadow { offset: [0, 10], blur: 28, spread: 0, color: Color32::from_black_alpha(90) }.as_shape(r, 14.0));
        p.rect_filled(r, 14.0, k.raise);
        let mut p = p.with_clip_rect(r.intersect(full));
        p.multiply_opacity(((t - 0.35) / 0.65).clamp(0.0, 1.0));
        let inside = Rect::from_min_max(r.min + vec2(0.0, 52.0), r.max);
        let ext = files::ext(&e.name);
        let mut info = if e.dir { "フォルダー".to_string() } else { format!("{}　{}", look::kind(&ext).1, files::size(e.size)) };
        match &mut self.shown {
            _ if self.play.is_some() => info = self.playing(ui, &p, inside, k, dt, &mut busy),
            _ if self.media.is_some() => info = self.watching(ui, &p, inside, k, &e),
            Shown::Image(tex, s, px) => {
                info = format!("{} × {}　{}", px[0], px[1], files::size(e.size));
                let z = (inside.width() / s.x).min(inside.height() / s.y).min(1.0);
                p.image(tex.id(), Rect::from_center_size(inside.center(), *s * z), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            }
            Shown::Text(g, w, s) => {
                let width = end.width() - 48.0;
                if *w != width {
                    *g = p.layout(s.clone(), FontId::monospace(13.5), Color32::PLACEHOLDER, width);
                    *w = width;
                }
                let most = (g.size().y + 40.0 - inside.height()).max(0.0);
                let d = ui.input(|i| i.events.iter().map(|e| match e {
                    egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, .. } => delta.y,
                    egui::Event::MouseWheel { delta, .. } => delta.y * 46.0,
                    _ => 0.0,
                }).sum::<f32>());
                self.peek_scroll.to = (self.peek_scroll.to - d).clamp(0.0, most);
                p.with_clip_rect(inside.intersect(full)).galley(inside.min + vec2(24.0, 12.0 - self.peek_scroll.x), g.clone(), k.text);
            }
            other => {
                let c = inside.center() - vec2(0.0, 22.0);
                if e.dir { look::folder(&p, c, 72.0, k) } else { look::sheet(&p, c, 72.0, &ext, k) }
                if let Shown::None(s) = other {
                    p.text(c + vec2(0.0, 64.0), Align2::CENTER_CENTER, s, plain(13.5), k.soft);
                }
            }
        }
        let info = p.layout_no_wrap(info, plain(12.5), k.soft);
        let ix = r.right() - 20.0 - info.size().x;
        p.galley(pos2(ix, r.top() + 26.0 - info.size().y / 2.0), info, k.soft);
        let mut job = egui::text::LayoutJob::simple_singleline(e.name.clone(), bold(15.0), k.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width((ix - r.left() - 40.0).max(20.0));
        let g = p.layout_job(job);
        p.galley(pos2(r.left() + 20.0, r.top() + 26.0 - g.size().y / 2.0), g, k.text);
        p.hline(r.x_range(), r.top() + 52.0, Stroke::new(1.0, k.line));
        let out = self.play.is_none() && self.media.is_none() || shade.interact_pointer_pos().is_some_and(|p| !end.contains(p));
        if shade.clicked() && out && self.peek {
            self.toggle_peek();
        }
        busy
    }
}

impl App {
    /// 左か右の片方。1つだけのときは全部
    fn half(&mut self, ui: &mut egui::Ui, mut main: Rect, k: &Colors, dt: f32) -> bool {
        let side = self.side;
        ui.push_id(("half", side), |ui| {
            if self.tabs.len() > 1 {
                self.strip(ui, Rect::from_min_size(main.min, vec2(main.width(), TABS)), k);
                main.min.y += TABS;
            }
            let foot = Rect::from_min_max(pos2(main.left(), main.bottom() - FOOT), main.max);
            // 一覧は読みやすいように、透けない1枚を上に置く
            let sheet = Rect::from_min_max(pos2(main.left(), main.top() + TOP), main.max);
            let round = egui::CornerRadius { nw: if side == 0 { 12 } else { 0 }, ..Default::default() };
            ui.painter().rect_filled(sheet, round, k.back);
            let rim = sheet.expand2(vec2(0.0, 0.0)).with_max_x(sheet.right() + 4.0).with_max_y(sheet.bottom() + 4.0);
            ui.painter().with_clip_rect(sheet).rect_stroke(rim, round, Stroke::new(1.0, k.line.gamma_multiply(0.7)), egui::StrokeKind::Inside);
            let head = Rect::from_min_size(pos2(main.left(), main.top() + TOP), vec2(main.width(), HEAD));
            self.top(ui, Rect::from_min_size(main.min, vec2(main.width(), TOP)), k);
            self.head(ui, head, k);
            let busy = self.list(ui, Rect::from_min_max(head.left_bottom(), foot.right_top()), k, dt);
            self.foot(ui, foot, k);
            busy
        }).inner
    }
}

impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let k = if ui.visuals().dark_mode { look::DARK } else { look::LIGHT };
        let dt = ctx.input(|i| i.stable_dt).min(1.0 / 30.0);
        self.receive(&ctx);
        let typing = ctx.egui_wants_keyboard_input();
        let menu = egui::Popup::is_any_open(&ctx);
        // 押したほうを、操作するほうにする
        if self.other.is_some() && !menu && !self.settings && self.many.is_none() && !self.peek && self.asking.is_none() {
            let press = ctx.input(|i| i.pointer.any_pressed().then(|| i.pointer.interact_pos()).flatten());
            if press.is_some_and(|p| self.areas[self.side ^ 1].contains(p)) {
                self.flip();
                self.active = self.side;
            }
        }
        if !menu && self.edit.is_none() && !self.settings && self.many.is_none() {
            self.keys(&ctx, typing);
        }
        for _ in 0..2 {
            // 名前を打っているときや、つかんでいるときは、読み直しを待つ
            if self.stale && self.edit.is_none() && self.drag.is_none() && self.band.is_none() && self.asked.is_none() && !menu {
                self.catch_up();
            }
            self.flip();
        }
        if std::mem::take(&mut self.want_split) {
            self.split(&ctx);
        }
        if let Some(d) = self.beside.take() {
            self.open_beside(d, &ctx);
        }
        self.zones.clear();
        let full = ui.max_rect();
        let main = Rect::from_min_max(pos2(full.left() + SIDE, full.top()), full.max);
        // 左と上は1枚のガラス。透かせないPCでは、同じ形のまま色で塗る
        let dark = ui.visuals().dark_mode;
        if self.glassed != Some((self.glass, dark)) {
            sys::glass(self.window, self.glass, dark, if self.glass { k.bar() } else { [k.side.r(), k.side.g(), k.side.b()] });
            self.glassed = Some((self.glass, dark));
        }
        ui.painter().rect_filled(full, 0.0, if self.glass { k.side.gamma_multiply(if dark { 0.64 } else { 0.55 }) } else { k.side });
        self.frames += 1;
        if self.frames == 5 {
            conf::fine();
        } else if self.frames < 5 {
            ctx.request_repaint();
        }
        self.side(ui, Rect::from_min_max(full.min, pos2(main.left(), full.bottom())), &k);
        let mut busy = false;
        let mut waiting = false;
        if self.other.is_some() {
            let mid = main.center().x.round();
            self.areas = [Rect::from_min_max(main.min, pos2(mid, main.bottom())), Rect::from_min_max(pos2(mid + 1.0, main.top()), main.max)];
            for _ in 0..2 {
                let r = self.areas[self.side];
                busy |= self.half(ui, r, &k, dt);
                waiting |= self.asked.is_some();
                self.flip();
            }
            ui.painter().vline(mid, main.y_range(), Stroke::new(1.0, k.line.gamma_multiply(0.7)));
            // 操作しているほうの上に、細い線
            let a = self.areas[self.active];
            ui.painter().rect_filled(Rect::from_min_size(a.min, vec2(a.width(), 2.0)), 0.0, k.main);
        } else {
            busy |= self.half(ui, main, &k, dt);
            waiting = self.asked.is_some();
        }
        self.toast(ui, main, &k);
        busy |= self.drops(ui, full, &k);
        self.options(&ctx, &k);
        self.many_box(&ctx, &k);
        self.progress(ui, main, &k);
        busy |= self.peek(ui, full, &k, dt);
        if busy {
            ctx.request_repaint();
        } else if waiting {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        let title = format!("{} - すいすい", self.dir.file_name().map_or_else(|| self.dir.display().to_string(), |n| n.to_string_lossy().into_owned()));
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

fn main() {
    let has = |s: &str| std::env::args().any(|a| a == s);
    // ほかのアプリの右クリック項目を出すだけの、小さなプロセス
    if has("--menu") {
        let mut n = std::env::args().skip(2).filter_map(|a| a.parse().ok());
        return menu::child(n.next().unwrap_or(0), n.next().unwrap_or(0));
    }
    if has("--give-back") {
        claim::give_back();
        return;
    }
    if has("--take") {
        claim::set(claim::What::Keys, true);
        claim::set(claim::What::Folders, true);
        return;
    }
    if has("--updated") {
        std::thread::spawn(|| {
            shell::shortcut();
            claim::renew();
        });
    }
    // すいすいが動かないのにフォルダーを引き受けたままだと困るので、何かあったらエクスプローラーに返す
    let back = || if claim::give_back() { "\n\nフォルダーは、エクスプローラーで開くように戻しました。" } else { "" };
    std::panic::set_hook(Box::new(move |i| sys::alert(&format!("問題が起きたので終了します。進んでいた作業があれば、途中で止まっているかもしれません。{}\n\n{i}", back()))));
    let icon = image::load_from_memory(include_bytes!("../res/icon.png")).ok().map(|i| {
        let i = i.into_rgba8();
        egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
    });
    let mut v = egui::ViewportBuilder::default().with_inner_size([1080.0, 700.0]).with_min_inner_size([760.0, 420.0]).with_title("すいすい").with_transparent(conf::try_glass());
    if let Some(i) = icon {
        v = v.with_icon(i);
    }
    let o = eframe::NativeOptions { viewport: v, centered: true, ..Default::default() };
    if let Err(e) = eframe::run_native("suisui", o, Box::new(|cc| Ok(Box::new(App::new(cc))))) {
        sys::alert(&format!("画面を用意できませんでした。グラフィックドライバーが古いのかもしれません。{}\n\n{e}", back()));
        // 透かすせいかもしれないので、次は透かさずに開く
        conf::no_glass();
    }
    select::stop();
    // 窓を閉じても、コピーなどが途中なら最後まで終わらせる（進み具合の窓はWindowsが出している）
    while ops::busy() {
        std::thread::sleep(Duration::from_millis(100));
    }
}
