//! 色、動き、アイコン。
use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect, Stroke};

#[derive(Clone, Copy)]
pub struct Colors {
    pub side: Color32,
    pub back: Color32,
    pub raise: Color32,
    pub line: Color32,
    pub text: Color32,
    pub soft: Color32,
    pub hover: Color32,
    pub pick: Color32,
    pub main: Color32,
    pub folder: Color32,
    pub folder_back: Color32,
    pub sheet: Color32,
}
impl Colors {
    /// ガラスのときのタイトルバー。ぼけた景色がまざった色に近づける
    pub fn bar(&self) -> [u8; 3] {
        let m = if self.side.r() < 128 { 0x2c } else { 0xf6 };
        [self.side.r(), self.side.g(), self.side.b()].map(|v| (v as f32 * 0.62 + m as f32 * 0.38) as u8)
    }
}
const fn c(x: u32) -> Color32 {
    Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8)
}
pub const DARK: Colors = Colors {
    side: c(0x0e1b22),
    back: c(0x13242d),
    raise: c(0x1c323d),
    line: c(0x24404d),
    text: c(0xe8f1f2),
    soft: c(0x8fabb5),
    hover: c(0x1a303b),
    pick: c(0x1f4a5a),
    main: c(0x4cc9d9),
    folder: c(0xffc857),
    folder_back: c(0xd99a2b),
    sheet: c(0x35525f),
};
pub const LIGHT: Colors = Colors {
    side: c(0xdcebee),
    back: c(0xf4fafb),
    raise: c(0xffffff),
    line: c(0xc9dde2),
    text: c(0x12303b),
    soft: c(0x54727d),
    hover: c(0xe6f2f4),
    pick: c(0xbfe6ec),
    main: c(0x007f94),
    folder: c(0xf7b733),
    folder_back: c(0xd18f17),
    sheet: c(0xffffff),
};

/// 画面のほうに、透け具合を持つ場所があるか
pub fn clear(cc: &eframe::CreationContext) -> bool {
    use eframe::glow::HasContext;
    let Some(gl) = &cc.gl else { return false };
    let bits = unsafe {
        let a = gl.get_framebuffer_attachment_parameter_i32(0x8D40, 0x0402, 0x8215); // GL_BACK_LEFT, ALPHA_SIZE
        let b = gl.get_parameter_i32(0x0D55); // GL_ALPHA_BITS
        for _ in 0..8 {
            gl.get_error();
        }
        a.max(b)
    };
    bits >= 8
}

/// 行き過ぎずに止まるばね。途中で行き先が変わっても、速さを保ったまま向きを変える。
#[derive(Clone, Copy, Default)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub to: f32,
}
impl Spring {
    pub fn at(x: f32) -> Self {
        Spring { x, v: 0.0, to: x }
    }
    pub fn jump(&mut self, x: f32) {
        *self = Spring::at(x);
    }
    /// まだ動いているなら true
    pub fn step(&mut self, dt: f32, stiff: f32, eps: f32) -> bool {
        let d = self.x - self.to;
        if d.abs() < eps && self.v.abs() < eps * 20.0 {
            self.x = self.to;
            self.v = 0.0;
            return false;
        }
        let e = (-stiff * dt).exp();
        let t = (self.v + stiff * d) * dt;
        self.v = (self.v - stiff * t) * e;
        self.x = self.to + (d + t) * e;
        true
    }
}

pub fn folder(p: &egui::Painter, at: Pos2, s: f32, k: &Colors) {
    let r = Rect::from_center_size(at, vec2(s, s * 0.8));
    let round = s * 0.12;
    p.rect_filled(Rect::from_min_size(r.min, vec2(s * 0.5, s * 0.4)), round, k.folder_back);
    p.rect_filled(Rect::from_min_max(r.min + vec2(0.0, s * 0.1), r.max), round, k.folder_back);
    p.rect_filled(Rect::from_min_max(r.min + vec2(0.0, s * 0.22), r.max), round, k.folder);
}

/// ファイルの仲間分けと、その色。
pub fn kind(ext: &str) -> (Color32, &'static str) {
    match ext {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "psd" | "clip" | "kra" | "tga" | "exr" | "hdr" | "heic" | "ico" => (c(0x3fae7c), "画像"),
        "mp4" | "mov" | "avi" | "mkv" | "webm" => (c(0xd6568c), "動画"),
        "mp3" | "wav" | "ogg" | "flac" | "m4a" => (c(0x9a6be0), "音声"),
        "blend" | "blend1" | "fbx" | "obj" | "glb" | "gltf" | "stl" => (c(0xe8792b), "3D"),
        "exe" | "msi" | "bat" | "cmd" | "lnk" | "ps1" => (c(0x64808c), "プログラム"),
        "zip" | "7z" | "rar" | "gz" | "tar" | "tgz" | "xz" | "bz2" | "zst" => (c(0xe8803a), "圧縮"),
        "pdf" => (c(0xd8483e), "PDF"),
        "doc" | "docx" | "txt" | "md" | "rtf" => (c(0x3b82d6), "文書"),
        "xls" | "xlsx" | "csv" => (c(0x2f9e58), "表"),
        "ppt" | "pptx" | "key" => (c(0xd9632f), "スライド"),
        "rs" | "js" | "ts" | "py" | "cs" | "cpp" | "c" | "h" | "html" | "css" | "json" | "toml" | "gd" | "lua" | "java" => (c(0x2aa3b8), "コード"),
        _ => (c(0x7d959e), "ファイル"),
    }
}

/// 圧縮ファイル。書類やフォルダーと見まちがえないように、ファスナーの付いた箱にする
fn packed(p: &egui::Painter, at: Pos2, s: f32) {
    let r = Rect::from_center_size(at, vec2(s * 0.86, s * 0.9));
    let one = (s * 0.075).max(1.5);
    p.rect_filled(r, s * 0.14, c(0xe8803a));
    // ふたの部分を明るく
    p.rect_filled(r.with_max_y(r.top() + s * 0.24), egui::CornerRadius { nw: (s * 0.14) as u8, ne: (s * 0.14) as u8, sw: 0, se: 0 }, c(0xf6a764));
    // ファスナーの歯。左右交互に
    let n = 5;
    let step = r.height() * 0.56 / n as f32;
    for i in 0..n {
        let y = r.top() + (i as f32 + 0.5) * step;
        let x = at.x + if i % 2 == 0 { -one * 0.95 } else { one * 0.95 };
        p.rect_filled(Rect::from_center_size(pos2(x, y), vec2(one * 1.9, step * 0.62)), 0.0, Color32::WHITE);
    }
    // つまみ
    let t = Rect::from_center_size(pos2(at.x, r.top() + r.height() * 0.73), vec2(s * 0.24, s * 0.28));
    p.rect_filled(t, s * 0.06, Color32::WHITE);
    p.rect_filled(Rect::from_center_size(t.center() + vec2(0.0, s * 0.04), vec2(s * 0.09, s * 0.1)), s * 0.02, c(0xe8803a));
}
pub fn sheet(p: &egui::Painter, at: Pos2, s: f32, ext: &str, k: &Colors) {
    if crate::pack::can_open(ext) {
        return packed(p, at, s);
    }
    let r = Rect::from_center_size(at, vec2(s * 0.74, s * 0.94));
    let cut = s * 0.24;
    let pts = vec![r.left_top(), pos2(r.right() - cut, r.top()), pos2(r.right(), r.top() + cut), r.right_bottom(), r.left_bottom()];
    p.add(egui::Shape::convex_polygon(pts, k.sheet, Stroke::new((s * 0.045).max(1.0), kind(ext).0)));
    p.rect_filled(Rect::from_min_max(pos2(r.left(), r.bottom() - s * 0.3), r.max), 0.0, kind(ext).0);
}

pub fn stroke(p: &egui::Painter, at: Pos2, pts: &[(f32, f32)], s: f32, col: Color32) {
    p.add(egui::Shape::line(pts.iter().map(|(x, y)| at + vec2(*x, *y) * s).collect(), Stroke::new(1.7, col)));
}
