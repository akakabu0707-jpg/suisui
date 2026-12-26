#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! すいすい：軽くて滑らかな、見る・探す・開くだけのファイラー。
mod files;
mod look;
mod sys;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontFamily, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2};
use files::{Entry, Gen, Msg, Preview, Sort, Wake};
use look::{Colors, Spring};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

const ROW: f32 = 34.0;
const SIDE: f32 = 208.0;
const TOP: f32 = 56.0;
const HEAD: f32 = 28.0;
const FOOT: f32 = 28.0;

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

struct App {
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
    peek: bool,
    peek_t: Spring,
    peek_from: Rect,
    peek_gen: Gen,
    peek_now: u64,
    shown: Shown,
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
        let start = std::env::args_os().nth(1).map(PathBuf::from).filter(|p| p.is_dir()).and_then(|p| std::path::absolute(p).ok()).unwrap_or(home);
        // つながっていないネットワークドライブは返事が遅いことがある
        let (t, w) = (tx.clone(), wake.clone());
        std::thread::spawn(move || {
            let _ = t.send(Msg::Drives(sys::drives()));
            w();
        });
        let mut a = App {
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
            places,
            drives: vec![],
            lively: sys::lively(),
            rows: Rect::ZERO,
            title: String::new(),
        };
        a.ask(start);
        a
    }

    fn ask(&mut self, dir: PathBuf) {
        let g = self.list_gen.next();
        self.asked = Some((g, Instant::now()));
        files::list(dir, self.by, self.down, self.list_gen.clone(), g, self.tx.clone(), self.wake.clone());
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
        self.glow.to = if self.pick.is_some() { 1.0 } else { 0.0 };
        if let Some(i) = self.pick {
            self.pill.jump(i as f32 * ROW);
        }
    }
    fn resort(&mut self) {
        let keep = self.picked().map(|e| e.path.clone());
        files::sort(&mut self.items, self.by, self.down);
        files::sort(&mut self.kept, self.by, self.down);
        self.filter(keep);
    }

    fn choose(&mut self, i: usize, reveal: bool) {
        if self.view.is_empty() {
            return;
        }
        let i = i.min(self.view.len() - 1);
        let y = i as f32 * ROW;
        if self.pick.is_none() {
            self.pill.jump(y);
        }
        // 遠くへ飛ぶときは、近くから滑り込ませる
        if (self.pill.x - y).abs() > 900.0 {
            self.pill.x = y - 300.0 * (y - self.pill.x).signum();
        }
        self.pill.to = y;
        self.glow.to = 1.0;
        let new = self.pick != Some(i);
        self.pick = Some(i);
        if reveal {
            let h = self.rows.height().max(ROW * 3.0);
            if y < self.scroll.to + ROW * 0.5 {
                self.scroll.to = (y - ROW * 0.5).max(0.0);
            } else if y + ROW * 1.5 > self.scroll.to + h {
                self.scroll.to = y + ROW * 1.5 - h;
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
            let y = self.rows.top() + i as f32 * ROW - self.scroll.x;
            self.peek_from = Rect::from_min_size(pos2(self.rows.left() + 8.0, y), vec2(self.rows.width() - 16.0, ROW));
            self.load_peek();
        }
    }
    fn open(&mut self) {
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
            match m {
                Msg::Drives(d) => self.drives = d,
                Msg::Listed { gen, dir, result, took } if self.list_gen.is(gen) => {
                    self.asked = None;
                    self.took = took;
                    let moved = dir != self.dir;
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
                            self.items = v;
                            self.error = None;
                        }
                        Err(e) => {
                            self.items.clear();
                            self.error = Some(e);
                        }
                    }
                    // 読み込んでいる間に並べ方が変わっていても合うように
                    files::sort(&mut self.items, self.by, self.down);
                    let spot = self.restore.take();
                    self.pick = None;
                    self.filter(spot.as_ref().and_then(|s| s.pick.clone()));
                    self.scroll.jump(spot.map_or(0.0, |s| s.scroll));
                    if let Some(i) = self.pick {
                        self.choose(i, true);
                        self.scroll.jump(self.scroll.to);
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
                        files::sort(&mut self.items, self.by, self.down);
                    }
                    // まだ動かしていなければ、いつも一番上を選んでおく
                    let first = matches!(self.pick, None | Some(0));
                    self.filter(keep);
                    if (first || self.pick.is_none()) && !self.view.is_empty() {
                        self.choose(0, false);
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
        let page = ((self.rows.height() / ROW) as usize).max(2) - 1;
        let mut acts: Vec<(Key, egui::Modifiers)> = vec![];
        let mut typed = String::new();
        ctx.input(|i| {
            for e in &i.events {
                match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => acts.push((*key, *modifiers)),
                    egui::Event::Text(t) if !typing => typed.push_str(t),
                    egui::Event::PointerButton { button: egui::PointerButton::Extra1, pressed: true, .. } => acts.push((Key::ArrowLeft, egui::Modifiers::ALT)),
                    egui::Event::PointerButton { button: egui::PointerButton::Extra2, pressed: true, .. } => acts.push((Key::ArrowRight, egui::Modifiers::ALT)),
                    _ => {}
                }
            }
        });
        for (k, m) in acts {
            let at = self.pick;
            match k {
                Key::ArrowLeft if m.alt => self.step(false),
                Key::ArrowRight if m.alt => self.step(true),
                Key::ArrowUp if m.alt => self.up(),
                Key::ArrowDown => self.choose(at.map_or(0, |i| i + 1), true),
                Key::ArrowUp => self.choose(at.map_or(0, |i| i.saturating_sub(1)), true),
                Key::PageDown => self.choose(at.unwrap_or(0) + page, true),
                Key::PageUp => self.choose(at.unwrap_or(0).saturating_sub(page), true),
                Key::Home if !typing => self.choose(0, true),
                Key::End if !typing => self.choose(usize::MAX, true),
                Key::Enter if !typing => self.open(),
                Key::Backspace if !typing => self.step(false),
                Key::Space if !typing => self.toggle_peek(),
                Key::F5 => self.refresh(),
                Key::F if m.command => self.focus_query = true,
                Key::H if m.command => {
                    self.hidden = !self.hidden;
                    let keep = self.picked().map(|e| e.path.clone());
                    self.filter(keep);
                }
                Key::Escape => {
                    if self.peek {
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
        ui.painter().rect_filled(r, 0.0, k.side);
        let p = ui.painter().clone();
        let at = pos2(r.left() + 20.0, r.top() + 28.0);
        // 波の印
        for (n, a) in [(0.0, 1.0), (7.0, 0.5)] {
            let pts = (0..=16).map(|i| at + vec2(i as f32 * 1.35, n - 3.5 + (i as f32 / 16.0 * std::f32::consts::TAU * 1.5).sin() * 2.6)).collect();
            p.add(egui::Shape::line(pts, Stroke::new(2.2, k.main.gamma_multiply(a))));
        }
        p.text(at + vec2(32.0, 0.0), Align2::LEFT_CENTER, "すいすい", bold(17.0), k.text);
        let mut y = r.top() + TOP + 8.0;
        let mut go = None;
        let mut row = |ui: &mut egui::Ui, y: f32, h: f32, name: &str, path: &Path, on: bool| {
            let rr = Rect::from_min_size(pos2(r.left() + 10.0, y), vec2(r.width() - 20.0, h));
            let resp = ui.interact(rr, ui.scope_id().with(("side", path)), Sense::click());
            let a = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
            let b = ui.ctx().animate_bool_with_time(resp.id.with("on"), on, 0.16);
            ui.painter().rect_filled(rr, 9.0, k.raise.gamma_multiply((a * 0.6 + b).min(1.0)));
            ui.painter().with_clip_rect(rr).text(pos2(rr.left() + 14.0, y + 17.0), Align2::LEFT_CENTER, name, if on { bold(14.0) } else { plain(14.0) }, k.text);
            if resp.clicked() {
                go = Some(path.to_path_buf());
            }
        };
        for (n, d) in &self.places {
            row(ui, y, 34.0, n, d, *d == self.dir);
            y += 36.0;
        }
        y += 20.0;
        for d in &self.drives {
            row(ui, y, if d.used.is_some() { 46.0 } else { 34.0 }, &d.name, &d.path, d.path == self.dir);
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
        if let Some(d) = go {
            self.go(d);
        }
    }

    fn top(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors) {
        let y = r.center().y;
        let x = r.left() + 28.0;
        if self.icon_button(ui, pos2(x, y), "戻る（Backspace）", !self.back.is_empty(), k, &[&[(2.5, -5.5), (-3.0, 0.0), (2.5, 5.5)]]) {
            self.step(false);
        }
        if self.icon_button(ui, pos2(x + 36.0, y), "進む（Alt+→）", !self.ahead.is_empty(), k, &[&[(-2.5, -5.5), (3.0, 0.0), (-2.5, 5.5)]]) {
            self.step(true);
        }
        if self.icon_button(ui, pos2(x + 72.0, y), "1つ上へ（Alt+↑）", self.dir.parent().is_some(), k, &[&[(-5.0, -0.5), (0.0, -5.5), (5.0, -0.5)], &[(0.0, -5.0), (0.0, 6.0)]]) {
            self.up();
        }
        let dark = ui.visuals().dark_mode;
        let sun: &[&[(f32, f32)]] = &[&[(0.0, -4.0), (3.5, -2.0), (3.5, 2.0), (0.0, 4.0), (-3.5, 2.0), (-3.5, -2.0), (0.0, -4.0)], &[(0.0, -7.5), (0.0, -6.0)], &[(0.0, 7.5), (0.0, 6.0)], &[(-7.5, 0.0), (-6.0, 0.0)], &[(7.5, 0.0), (6.0, 0.0)]];
        let moon: &[&[(f32, f32)]] = &[&[(1.5, -6.0), (-2.8, -4.6), (-5.0, -0.8), (-4.0, 3.4), (-0.4, 5.8), (3.6, 5.0), (5.8, 2.2), (2.4, 2.4), (-0.2, 0.2), (-0.4, -3.2), (1.5, -6.0)]];
        if self.icon_button(ui, pos2(r.right() - 28.0, y), if dark { "明るい色にする" } else { "暗い色にする" }, true, k, if dark { sun } else { moon }) {
            let t = if dark { egui::Theme::Light } else { egui::Theme::Dark };
            ui.ctx().set_theme(t);
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark { egui::SystemTheme::Light } else { egui::SystemTheme::Dark }));
        }

        // 検索
        let w = (r.width() * 0.34).clamp(190.0, 340.0);
        let s = Rect::from_min_size(pos2(r.right() - 52.0 - w, y - 17.0), vec2(w, 34.0));
        let id = egui::Id::unique("query");
        let has = ui.memory(|m| m.has_focus(id));
        ui.painter().rect_filled(s, 10.0, k.raise);
        ui.painter().rect_stroke(s, 10.0, Stroke::new(if has { 1.6 } else { 1.0 }, if has { k.main } else { k.line }), egui::StrokeKind::Inside);
        let g = pos2(s.left() + 17.0, y - 1.0);
        ui.painter().circle_stroke(g, 4.6, Stroke::new(1.6, k.soft));
        look::stroke(ui.painter(), g, &[(3.4, 3.4), (6.6, 6.6)], 1.0, k.soft);
        let chip = Rect::from_min_max(pos2(s.right() - 70.0, s.top() + 5.0), s.max - vec2(5.0, 5.0));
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
        ui.painter().text(chip.center(), Align2::CENTER_CENTER, "下の階層", plain(12.5), k.soft.lerp_to_gamma(k.back, t));
        if c.clicked() {
            self.deep = !self.deep;
            self.query_changed();
        }

        // 今いる場所。入りきらないときは手前から省く
        let area = Rect::from_min_max(pos2(x + 100.0, r.top()), pos2(s.left() - 12.0, r.bottom()));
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
                look::stroke(&p, pos2(x + 6.0, y), &[(-1.5, -3.5), (2.0, 0.0), (-1.5, 3.5)], 1.0, k.soft);
                if resp.clicked() {
                    go = Some(d.clone());
                }
            }
            x += 14.0;
        }
        if let Some(d) = go {
            self.go(d);
        }
    }

    fn columns(r: Rect) -> (f32, f32) {
        // 日付の左端と、大きさの右端
        (r.right() - 250.0, r.right() - 26.0)
    }
    fn head(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors) {
        let (date, size) = Self::columns(r);
        let y = r.center().y;
        for (s, name, rr, al) in [
            (Sort::Name, "名前", Rect::from_min_max(pos2(r.left() + 52.0, r.top()), pos2(date - 10.0, r.bottom())), Align2::LEFT_CENTER),
            (Sort::Time, "更新日時", Rect::from_min_max(pos2(date, r.top()), pos2(date + 130.0, r.bottom())), Align2::LEFT_CENTER),
            (Sort::Size, "大きさ", Rect::from_min_max(pos2(date + 135.0, r.top()), pos2(size, r.bottom())), Align2::RIGHT_CENTER),
        ] {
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
                self.down = if on { !self.down } else { s != Sort::Name };
                self.by = s;
                self.resort();
            }
        }
        ui.painter().hline(r.left() + 16.0..=r.right() - 16.0, r.bottom(), Stroke::new(1.0, k.line));
    }

    fn list(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors, dt: f32) -> bool {
        self.rows = r;
        let all = self.view.len() as f32 * ROW + 16.0;
        let most = (all - r.height()).max(0.0);
        let mut busy = false;
        let over = ui.rect_contains_pointer(r) && !self.peek;
        if over {
            ui.input(|i| {
                for e in &i.events {
                    if let egui::Event::MouseWheel { unit, delta, modifiers, .. } = e {
                        if modifiers.command {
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
        self.scroll.to = self.scroll.to.clamp(0.0, most);
        // 何千行も先へ動くときは、途中を省く
        let far = r.height() * 2.5;
        if (self.scroll.to - self.scroll.x).abs() > far {
            self.scroll.x = self.scroll.to - far * (self.scroll.to - self.scroll.x).signum();
        }
        if self.lively {
            busy |= self.scroll.step(dt, 22.0, 0.25);
            busy |= self.pill.step(dt, 34.0, 0.2);
            busy |= self.glow.step(dt, 30.0, 0.01);
            if self.enter < 1.0 {
                self.enter = (self.enter + dt / 0.34).min(1.0);
                busy = true;
            }
        } else {
            self.scroll.jump(self.scroll.to);
            self.pill.jump(self.pill.to);
            self.glow.jump(self.glow.to);
            self.enter = 1.0;
        }

        let resp = ui.interact(r, ui.scope_id().with("rows"), Sense::click());
        let under = |p: Pos2| r.contains(p).then(|| ((p.y - r.top() + self.scroll.x - 6.0) / ROW).floor()).filter(|i| *i >= 0.0 && (*i as usize) < self.view.len()).map(|i| i as usize);
        let hover = resp.hover_pos().filter(|_| !self.peek).and_then(under);
        let clicked = resp.interact_pointer_pos().and_then(under);
        let p = ui.painter().with_clip_rect(r);
        let top = r.top() + 6.0 - self.scroll.x;
        let line = |y: f32| Rect::from_min_size(pos2(r.left() + 10.0, y), vec2(r.width() - 24.0, ROW));
        if let Some(i) = hover {
            p.rect_filled(line(top + i as f32 * ROW).shrink2(vec2(0.0, 1.0)), 9.0, k.hover);
        }
        if self.pick.is_some() {
            // 速く動くほど少し伸びる
            let long = (self.pill.v.abs() * 0.006).min(14.0);
            let pr = line(top + self.pill.x).shrink2(vec2(0.0, 1.0)).expand2(vec2(0.0, long / 2.0));
            p.rect_filled(pr, 9.0, k.pick.gamma_multiply(self.glow.x.clamp(0.0, 1.0)));
        }
        let (date, size) = Self::columns(r);
        let now = SystemTime::now();
        let first = ((self.scroll.x - 6.0) / ROW).floor().max(0.0) as usize;
        let count = (r.height() / ROW) as usize + 2;
        for (n, i) in (first..self.view.len().min(first + count)).enumerate() {
            let e = &self.items[self.view[i] as usize];
            // 上の行から順に、少しずつ遅れて入ってくる
            let t = ((self.enter * 1.5 - n.min(16) as f32 * 0.03).clamp(0.0, 1.0) - 1.0).powi(3) + 1.0;
            let dx = (1.0 - t) * 26.0 * self.way;
            let a = t * if e.hidden { 0.55 } else { 1.0 };
            let y = top + i as f32 * ROW + ROW / 2.0;
            let mut q = p.clone();
            q.multiply_opacity(a);
            let ic = pos2(r.left() + 34.0 + dx, y);
            if e.dir {
                look::folder(&q, ic, 20.0, k);
            } else {
                look::sheet(&q, ic, 20.0, &files::ext(&e.name), k);
            }
            let name = Rect::from_min_max(pos2(r.left(), r.top()), pos2(date - 14.0, r.bottom()));
            let mut job = egui::text::LayoutJob::simple_singleline(e.name.clone(), plain(14.5), k.text);
            if let Some(pl) = e.place.as_ref().filter(|p| !p.is_empty()) {
                job.append(pl, 12.0, egui::TextFormat { font_id: plain(12.5), color: k.soft, valign: egui::Align::Center, ..Default::default() });
            }
            job.wrap = egui::text::TextWrapping::truncate_at_width((date - 14.0 - r.left() - 52.0).max(20.0));
            let g = q.layout_job(job);
            q.with_clip_rect(name.intersect(r)).galley(pos2(r.left() + 52.0 + dx, y - g.size().y / 2.0), g, k.text);
            if let Some(t) = e.time {
                q.text(pos2(date + dx, y), Align2::LEFT_CENTER, sys::when(t, now), plain(13.0), k.soft);
            }
            if !e.dir {
                q.text(pos2(size + dx, y), Align2::RIGHT_CENTER, files::size(e.size), plain(13.0), k.soft);
            }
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

        if resp.clicked() || resp.secondary_clicked() {
            match clicked {
                Some(i) => self.choose(i, false),
                None => {
                    self.pick = None;
                    self.glow.to = 0.0;
                }
            }
            ui.memory_mut(|m| m.surrender_focus(egui::Id::unique("query")));
        }
        if resp.double_clicked() && clicked.is_some() {
            self.open();
        }
        let mut act = 0;
        if self.pick.is_some() {
            resp.context_menu(|ui| {
                ui.set_min_width(210.0);
                ui.spacing_mut().interact_size.y = 30.0;
                for (n, s) in [(1, "開く"), (2, "中をのぞく（スペース）"), (3, "エクスプローラーで表示"), (4, "場所（パス）をコピー")] {
                    if ui.button(s).clicked() {
                        act = n;
                        ui.close();
                    }
                }
            });
        }
        let path = self.picked().map(|e| e.path.clone());
        match (act, path) {
            (1, _) => self.open(),
            (2, _) => self.toggle_peek(),
            (3, Some(p)) => sys::reveal(&p),
            (4, Some(p)) => ui.ctx().copy_text(p.display().to_string()),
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

    fn foot(&mut self, ui: &mut egui::Ui, r: Rect, k: &Colors) {
        let n = files::commas(self.view.len());
        let left = match self.deep_now {
            Some((_, false, _)) => format!("探しています… {n} 件"),
            Some((_, _, true)) => format!("{n} 件（多すぎるので、ここまでにしました）"),
            Some(_) => format!("{n} 件見つかりました"),
            None if !self.query.trim().is_empty() => format!("{n} 件"),
            None => format!("{n} 項目を{}で表示", if self.took.as_millis() < 1 { "1ミリ秒未満".into() } else { format!("{}ミリ秒", self.took.as_millis()) }),
        };
        let y = r.center().y - 1.0;
        ui.painter().text(pos2(r.left() + 20.0, y), Align2::LEFT_CENTER, left, plain(12.5), k.soft);
        if r.width() > 560.0 {
            ui.painter().text(pos2(r.right() - 20.0, y), Align2::RIGHT_CENTER, "スペース：のぞく　Enter：開く　文字を打つ：探す", plain(12.5), k.soft);
        }
        if self.asked.is_some_and(|(_, t)| t.elapsed() > Duration::from_millis(150)) {
            let x = (ui.input(|i| i.time) as f32 * 0.9).fract();
            let w = r.width() * 0.25;
            let l = Rect::from_min_size(pos2(r.left() + (r.width() + w) * x - w, r.top()), vec2(w, 2.0));
            ui.painter().with_clip_rect(r).rect_filled(l, 1.0, k.main);
        }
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
            return busy;
        }
        let Some(e) = self.picked().cloned() else { return busy };
        // 後ろは押せなくする
        let shade = ui.interact(full, ui.scope_id().with("shade"), Sense::click());
        ui.painter().rect_filled(full, 0.0, Color32::from_black_alpha((t * 130.0) as u8));
        let most = full.size() * vec2(0.8, 0.86) - vec2(0.0, 52.0);
        let want = match &self.shown {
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
        if shade.clicked() && self.peek {
            self.toggle_peek();
        }
        busy
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let k = if ui.visuals().dark_mode { look::DARK } else { look::LIGHT };
        let dt = ctx.input(|i| i.stable_dt).min(1.0 / 30.0);
        self.receive(&ctx);
        let typing = ctx.egui_wants_keyboard_input();
        let menu = egui::Popup::is_any_open(&ctx);
        if !menu {
            self.keys(&ctx, typing);
        }
        let full = ui.max_rect();
        let main = Rect::from_min_max(pos2(full.left() + SIDE, full.top()), full.max);
        ui.painter().rect_filled(main, 0.0, k.back);
        let foot = Rect::from_min_max(pos2(main.left(), main.bottom() - FOOT), main.max);
        let head = Rect::from_min_size(pos2(main.left(), main.top() + TOP), vec2(main.width(), HEAD));
        self.side(ui, Rect::from_min_max(full.min, pos2(main.left(), full.bottom())), &k);
        self.top(ui, Rect::from_min_size(main.min, vec2(main.width(), TOP)), &k);
        self.head(ui, head, &k);
        let mut busy = self.list(ui, Rect::from_min_max(head.left_bottom(), foot.right_top()), &k, dt);
        self.foot(ui, foot, &k);
        busy |= self.peek(ui, full, &k, dt);
        if busy {
            ctx.request_repaint();
        } else if self.asked.is_some() {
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
    std::panic::set_hook(Box::new(|i| sys::alert(&format!("問題が起きたので終了します。ファイルには何もしていません。\n\n{i}"))));
    let icon = image::load_from_memory(include_bytes!("../res/icon.png")).ok().map(|i| {
        let i = i.into_rgba8();
        egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
    });
    let mut v = egui::ViewportBuilder::default().with_inner_size([1080.0, 700.0]).with_min_inner_size([760.0, 420.0]).with_title("すいすい");
    if let Some(i) = icon {
        v = v.with_icon(i);
    }
    let o = eframe::NativeOptions { viewport: v, centered: true, ..Default::default() };
    if let Err(e) = eframe::run_native("suisui", o, Box::new(|cc| Ok(Box::new(App::new(cc))))) {
        sys::alert(&format!("画面を用意できませんでした。グラフィックドライバーが古いのかもしれません。\n\n{e}"));
    }
}
