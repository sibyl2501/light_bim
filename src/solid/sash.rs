//! 建具（窓とドア）の形。壁の開口に合わせて、枠、障子、ガラス、金物を直方体で組み立てる。
//! 長さは m。s は壁に沿った位置、y は芯から左への位置、z は壁の下端からの高さ。

use crate::geometry::{CHROME, DOOR, FRAME_MATS, GLASS_MATS};

/// 直方体を1つ加える処理：s の範囲、y の範囲、z の範囲、素材
// Rust の文法：type は、長い型に付ける別の名前。dyn FnMut は、実際の型を実行の時に決める呼び出し可能なもので、&mut を付けた参照として受け渡す。
type Put<'a> = &'a mut dyn FnMut([f32; 2], [f32; 2], [f32; 2], u8);

/// 組み立てている建具
struct Sash<'a> {
    put: Put<'a>,
    /// 開口の左右の端と下端
    s0: f32,
    s1: f32,
    z0: f32,
    /// 枠の見付けと、見込みの半分
    w: f32,
    y: f32,
    /// 枠の内側の範囲
    a: f32,
    b: f32,
    bottom: f32,
    top: f32,
    /// 枠とガラスの素材
    frame: u8,
    glass: u8,
}

/// 開口 h に建具を入れる。h は (左端, 下端, 右端, 上端, 種類と向き)。thick は壁の厚さ。
pub fn fill(h: &[f32], thick: f32, put: Put) {
    let (s0, z0, s1, z1) = (h[0], h[1], h[2], h[3]);
    // 番号は doc::Fill、向きと枠の色、ガラスの種類は doc::Opening::flip
    let (code, flip) = (h[4] as u32 % 16, h[4] as u32 / 16);
    let frame = FRAME_MATS[(flip >> 2 & 7).min(4) as usize];
    let glass = GLASS_MATS[(flip >> 5 & 3) as usize];
    let (w, y) = (0.05f32.min((s1 - s0) / 8.0), (thick / 2.0).min(0.06));
    // 枠。窓には下枠もある。
    let window = matches!(code, 1 | 3 | 4 | 9 | 10 | 12);
    for s in [s0, s1 - w] {
        put([s, s + w], [-y, y], [z0, z1], frame);
    }
    put([s0 + w, s1 - w], [-y, y], [z1 - w, z1], frame);
    if window {
        put([s0 + w, s1 - w], [-y, y], [z0, z0 + w], frame);
    }
    let mut p = Sash { put, s0, s1, z0, w, y, a: s0 + w, b: s1 - w, bottom: if window { z0 + w } else { z0 }, top: z1 - w, frame, glass };
    match code {
        1 => p.fixed(),
        3 => p.sliding(),
        9 => p.awning(),
        10 => p.hung(),
        11 => p.folding(),
        12 => p.louver(),
        4 => p.casement(),
        7 => p.glass_door(flip),
        8 => p.shutter(),
        _ => p.flush(code, flip),
    }
}

/// 取っ手の位置。hinge_end は、吊元が終点側か。
fn grip(hinge_end: bool, s: [f32; 2]) -> [f32; 2] {
    if hinge_end { [s[0] + 0.05, s[0] + 0.15] } else { [s[1] - 0.15, s[1] - 0.05] }
}

impl Sash<'_> {
    fn put(&mut self, s: [f32; 2], y: [f32; 2], z: [f32; 2], mat: u8) {
        (self.put)(s, y, z, mat);
    }

    /// 框の付いたガラス戸1枚。e は框の幅、kick は下の框に足す高さ。
    fn sash(&mut self, s: [f32; 2], y: f32, e: f32, kick: f32) {
        // Rust の文法：構造体を分解し、必要な項目だけを変数に写す。.. は残りの項目を無視する印。
        // f32 や u8 は代入すると複製されるので、写した後は self を借りていない。そのため、続けて self.put(…) のように self を書き換える処理を呼べる。
        let &mut Sash { bottom, top, frame, glass, .. } = self;
        // t は框の厚さの半分。ガラスは厚さ 8mm で、框の中央に入れる。
        let t = 0.016;
        self.put([s[0], s[0] + e], [y - t, y + t], [bottom, top], frame);
        self.put([s[1] - e, s[1]], [y - t, y + t], [bottom, top], frame);
        self.put([s[0] + e, s[1] - e], [y - t, y + t], [bottom, bottom + e + kick], frame);
        self.put([s[0] + e, s[1] - e], [y - t, y + t], [top - e, top], frame);
        self.put([s[0] + e, s[1] - e], [y - 0.004, y + 0.004], [bottom + e + kick, top - e], glass);
    }

    /// はめ殺し窓：広ければ、方立で割る
    fn fixed(&mut self) {
        let &mut Sash { a, b, bottom, top, s0, s1, y, w, frame, glass, .. } = self;
        let panes = ((s1 - s0) / 1.0).round().max(1.0);
        for i in 1..panes as i32 {
            let s = s0 + (s1 - s0) * i as f32 / panes;
            self.put([s - w / 2.0, s + w / 2.0], [-y * 0.7, y * 0.7], [bottom, top], frame);
        }
        self.put([a, b], [-0.004, 0.004], [bottom, top], glass);
    }

    /// 引違い窓
    fn sliding(&mut self) {
        let &mut Sash { a, b, .. } = self;
        let mid = (a + b) / 2.0;
        // 2枚の障子を、前後に 18mm ずつずらし、中央で 4cm 重ねる
        self.sash([a, mid + 0.02], 0.018, 0.035, 0.0);
        self.sash([mid - 0.02, b], -0.018, 0.035, 0.0);
    }

    /// すべり出し窓：上を軸に、下端を少し外へ押し出した姿
    fn awning(&mut self) {
        let &mut Sash { a, b, bottom, .. } = self;
        let n = ((b - a) / 0.9).round().max(1.0);
        for i in 0..n as i32 {
            let s = [a + (b - a) * i as f32 / n + 0.002, a + (b - a) * (i + 1) as f32 / n - 0.002];
            self.sash(s, -0.012, 0.045, 0.0);
            let m = (s[0] + s[1]) / 2.0;
            self.put([m - 0.05, m + 0.05], [0.012, 0.04], [bottom + 0.01, bottom + 0.025], CHROME);
        }
    }

    /// 上げ下げ窓：上の障子を外、下の障子を内に置く
    fn hung(&mut self) {
        let &mut Sash { a, b, bottom, top, frame, glass, .. } = self;
        let half = (bottom + top) / 2.0;
        let mut pane = |y: f32, z0: f32, z1: f32| {
            let (t, e) = (0.014, 0.035);
            self.put([a, a + e], [y - t, y + t], [z0, z1], frame);
            self.put([b - e, b], [y - t, y + t], [z0, z1], frame);
            self.put([a + e, b - e], [y - t, y + t], [z0, z0 + e], frame);
            self.put([a + e, b - e], [y - t, y + t], [z1 - e, z1], frame);
            self.put([a + e, b - e], [y - 0.004, y + 0.004], [z0 + e, z1 - e], glass);
        };
        pane(-0.018, half - 0.02, top);
        pane(0.018, bottom, half + 0.02);
    }

    /// 折れ戸：2枚ずつ蝶番でつないだガラス戸
    fn folding(&mut self) {
        let &mut Sash { a, b, top, z0, .. } = self;
        let n = (((b - a) / 0.75 / 2.0).round().max(1.0) * 2.0) as i32;
        for i in 0..n {
            let s = [a + (b - a) * i as f32 / n as f32 + 0.002, a + (b - a) * (i + 1) as f32 / n as f32 - 0.002];
            self.sash(s, 0.0, 0.05, 0.05);
            if i % 2 == 0 {
                self.put([s[1] - 0.012, s[1] + 0.014], [-0.03, -0.017], [z0 + 0.3, z0 + 0.42], CHROME);
                self.put([s[1] - 0.012, s[1] + 0.014], [-0.03, -0.017], [top - 0.42, top - 0.3], CHROME);
            } else {
                self.put([s[0] + 0.03, s[0] + 0.05], [-0.05, 0.05], [z0 + 0.85, z0 + 1.1], CHROME);
            }
        }
    }

    /// ガラリ：重なり合う羽根
    fn louver(&mut self) {
        let &mut Sash { a, b, bottom, top, frame, .. } = self;
        // 羽根の間隔は 6cm 以下。1枚を、段違いの2つの直方体で表す。
        let rows = ((top - bottom) / 0.06).ceil().max(1.0);
        for i in 0..rows as i32 {
            let z = bottom + (top - bottom) * i as f32 / rows;
            self.put([a, b], [-0.03, 0.0], [z, z + 0.012], frame);
            self.put([a, b], [-0.008, 0.03], [z + 0.012, z + 0.024], frame);
        }
    }

    /// 開き窓。広ければ両開きにする。
    fn casement(&mut self) {
        let &mut Sash { a, b, .. } = self;
        let mid = (a + b) / 2.0;
        if b - a > 0.8 {
            self.sash([a, mid - 0.002], 0.0, 0.045, 0.0);
            self.sash([mid + 0.002, b], 0.0, 0.045, 0.0);
        } else {
            self.sash([a, b], 0.0, 0.045, 0.0);
        }
    }

    /// 框の付いたガラスのドア
    fn glass_door(&mut self, flip: u32) {
        let &mut Sash { a, b, z0, .. } = self;
        let mid = (a + b) / 2.0;
        let leaves = if b - a > 1.2 { vec![[a, mid - 0.002], [mid + 0.002, b]] } else { vec![[a, b]] };
        for (i, s) in leaves.into_iter().enumerate() {
            self.sash(s, 0.0, 0.06, 0.08);
            let g = grip(flip & 1 == 1 || i == 1, s);
            self.put([g[0], g[0] + 0.02], [-0.06, 0.06], [z0 + 0.8, z0 + 1.2], CHROME);
        }
    }

    /// シャッター：横に細長い板を並べる
    fn shutter(&mut self) {
        let &mut Sash { a, b, top, z0, frame, .. } = self;
        // 1段は 9cm 以下。段の高さの 86% を板にして、残りを段の境の溝に見せる。
        let rows = ((top - z0) / 0.09).ceil().max(1.0);
        for i in 0..rows as i32 {
            let (p, q) = (z0 + (top - z0) * i as f32 / rows, z0 + (top - z0) * (i as f32 + 0.86) / rows);
            self.put([a, b], [-0.012, 0.012], [p, q], CHROME);
        }
        self.put([a, b], [-0.004, 0.004], [z0, top], frame);
    }

    /// 板のドアと引き戸。code は 5 が両開き、6 が引き戸。
    fn flush(&mut self, code: u32, flip: u32) {
        let &mut Sash { a, b, top, z0, .. } = self;
        let mid = (a + b) / 2.0;
        let leaves = if code == 5 { vec![[a, mid - 0.002], [mid + 0.002, b]] } else { vec![[a, b]] };
        for (i, s) in leaves.into_iter().enumerate() {
            self.put(s, [-0.02, 0.02], [z0 + 0.004, top], DOOR);
            let g = grip(flip & 1 == 1 || i == 1, s);
            if code == 6 {
                // 引き戸は、表と裏に縦の引手を付ける
                self.put([g[0] + 0.02, g[0] + 0.045], [-0.035, 0.035], [z0 + 0.8, z0 + 1.15], CHROME);
            } else {
                self.put(g, [-0.07, 0.07], [z0 + 0.98, z0 + 1.0], CHROME);
            }
        }
    }
}
