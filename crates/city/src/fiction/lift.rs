//! 地下へ下りる建物のための縦穴、縦穴をふさぐ2枚の扉、案内レールと、それらの動きの時刻表。長さは m、時刻は秒。
//!
//! 扉は、開いている間は、縦穴の両脇の地面の下にある。閉めるときは、水平に寄ってから、地面の高さまで上がる。

use crate::soup::Soup;
use light_bim::doc::Pose;
use light_bim::geometry::BASE;
use glam::{DVec2, DVec3, dvec2, dvec3};

/// 扉の厚さと、開けるときに下げる高さ。下げた扉の上の面は、地面の床版より下になる。
const THICK: f64 = 2.0;
const SINK: f64 = 2.4;
/// 扉が上下する時間と、水平に動く時間
const RAISE: f64 = 0.9;
const SLIDE: f64 = 2.4;
/// 扉を開けるか閉めるのにかかる時間
pub const SWING: f64 = RAISE + SLIDE;
/// 縦穴の壁の厚さ
const WALL: f64 = 0.6;
/// 縁の縞の幅と、縞1本の長さ
const RIM: f64 = 0.8;
const STRIPE: f64 = 2.0;

/// 縦穴
#[derive(Clone, Copy, Debug)]
pub struct Shaft {
    pub at: DVec2,
    /// 扉が開く向き（長さ1）。反対の向きにも、もう1枚が開く。
    pub along: DVec2,
    /// 開口の大きさの半分。x が along の向き。
    pub half: DVec2,
    /// 閉じた扉の上の面の高さ
    pub top: f64,
}

impl Shaft {
    /// 開口を more だけ広げた輪郭（反時計回り）
    pub fn ring(&self, more: f64) -> Vec<DVec2> {
        let h = self.half + more;
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| self.at + self.along * h.x * x + self.along.perp() * h.y * y).to_vec()
    }

    fn block(&self, out: &mut Soup, lo: DVec3, hi: DVec3) {
        out.block(self.at.extend(self.top), self.along, lo, hi, BASE);
    }

    /// 高さ bottom までの、縦穴の壁。扉の開く側は、扉の通る高さを空ける。
    pub fn walls(&self, out: &mut Soup, bottom: f64) {
        let (h, low) = (self.half, bottom - self.top);
        for s in [-1.0, 1.0] {
            let (a, b) = (s * h.x, s * (h.x + WALL));
            self.block(out, dvec3(a.min(b), -h.y - WALL, low), dvec3(a.max(b), h.y + WALL, -SINK - THICK - 0.2));
            let (a, b) = (s * h.y, s * (h.y + WALL));
            self.block(out, dvec3(-h.x, a.min(b), low), dvec3(h.x, a.max(b), -0.1));
        }
    }

    /// 開口の縁の、黄色と黒の縞
    pub fn rim(&self, yellow: &mut Soup, black: &mut Soup) {
        let h = self.half + RIM;
        for (along, long, side) in [(true, h.x, h.y), (false, h.y - RIM, h.x)] {
            let n = (long * 2.0 / STRIPE).round().max(1.0) as usize;
            let step = long * 2.0 / n as f64;
            for s in [-1.0, 1.0] {
                for i in 0..n {
                    let (a, b) = (-long + i as f64 * step, -long + (i + 1) as f64 * step);
                    let (c, d) = if s > 0.0 { (side - RIM, side) } else { (-side, RIM - side) };
                    let (lo, hi) = if along { (dvec3(a, c, 0.0), dvec3(b, d, 0.05)) } else { (dvec3(c, a, 0.0), dvec3(d, b, 0.05)) };
                    self.block(if i % 2 == 0 { &mut *yellow } else { &mut *black }, lo, hi);
                }
            }
        }
    }

    /// 高さ from から to までの、四隅の案内レールと、every ごとの枠
    pub fn rails(&self, out: &mut Soup, from: f64, to: f64, every: f64) {
        // 案内レールと枠の、断面の1辺（m）
        const W: f64 = 1.4;
        let h = self.half;
        let (from, to) = (from - self.top, to - self.top);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let c = dvec2(h.x + W / 2.0, h.y + W / 2.0) * dvec2(x, y);
            self.block(out, (c - W / 2.0).extend(to), (c + W / 2.0).extend(from));
        }
        let n = ((from - to) / every).ceil().max(1.0) as usize;
        for i in 1..=n {
            let z = from + (to - from) * i as f64 / n as f64;
            for s in [-1.0, 1.0] {
                let (a, b) = (s * h.y, s * (h.y + W));
                self.block(out, dvec3(-h.x, a.min(b), z), dvec3(h.x, a.max(b), z + W));
                let (a, b) = (s * h.x, s * (h.x + W));
                self.block(out, dvec3(a.min(b), -h.y, z), dvec3(a.max(b), h.y, z + W));
            }
        }
    }

    /// 開いた扉の、閉じた位置からのずれ。side は 1 か -1 で、どちらの扉か。
    fn open(&self, side: f64) -> DVec3 {
        (self.along * side * (self.half.x + WALL)).extend(-SINK)
    }

    /// side の扉の立体と、合わせ目に沿った帯と番号。closed なら閉じた位置、そうでなければ開いた位置に作る。
    pub fn door(&self, side: f64, closed: bool, number: &str) -> (Soup, Soup) {
        let h = self.half - 0.1;
        let span = |a: f64, b: f64| ((side * a).min(side * b), (side * a).max(side * b));
        let (mut plate, mut mark) = (Soup::default(), Soup::default());
        let (x0, x1) = span(0.02, h.x);
        self.block(&mut plate, dvec3(x0, -h.y, -THICK), dvec3(x1, h.y, -0.04));
        // 地下から見える裏の面と、裏の補強の梁
        let under = [(x0, -h.y), (x0, h.y), (x1, h.y), (x1, -h.y)].map(|(x, y)| (self.at + self.along * x + self.along.perp() * y).extend(self.top - THICK));
        plate.face(&[under.to_vec()], BASE);
        // 表の板は、目地をあけて並べる
        let n = (h.y * 2.0 / 6.0).round().max(1.0);
        for i in 0..n as usize {
            let y = |k: f64| -h.y + h.y * 2.0 * k / n;
            let (a, b) = span(1.4, h.x - 0.1);
            self.block(&mut plate, dvec3(a, y(i as f64) + 0.12, -0.04), dvec3(b, y(i as f64 + 1.0) - 0.12, 0.0));
        }
        let (a, b) = span(0.1, 1.2);
        self.block(&mut mark, dvec3(a, -h.y, -0.04), dvec3(b, h.y, 0.0));
        let u = -self.along.perp() * side;
        let size = (h.x * 0.5).min(h.y * 0.8);
        let wide = size * (0.72 * number.len() as f64 - 0.22);
        let mid = self.at + self.along * side * h.x * 0.55;
        digits(&mut mark, (mid - u * wide / 2.0 - u.perp() * size / 2.0).extend(self.top), u, size, number);
        if !closed {
            let by = self.open(side);
            [&mut plate, &mut mark].into_iter().flat_map(|m| &mut m.pos).for_each(|p| *p += by);
        }
        (plate, mark)
    }

    /// 扉の動き。closed は時刻 0 に閉じているか、turns は開閉を始める時刻（交互に開けるか閉める）、end は再生の終わり。
    pub fn swing(&self, side: f64, closed: bool, turns: &[f64], end: f64) -> Vec<Pose> {
        let open = self.open(side);
        let down = dvec3(0.0, 0.0, open.z);
        let base = if closed { DVec3::ZERO } else { open };
        let mut shut = closed;
        let mut list = vec![(0.0, base)];
        for t in turns {
            list.extend(if shut { [(*t, DVec3::ZERO), (t + RAISE, down), (t + SWING, open)] } else { [(*t, open), (t + SLIDE, down), (t + SWING, DVec3::ZERO)] });
            shut = !shut;
        }
        list.push((end, if shut { DVec3::ZERO } else { open }));
        list.into_iter().map(|(at, p)| Pose { at, shift: ((p - base) * 1000.0).round().to_array() }).collect()
    }
}

/// 建物が動く時刻
#[derive(Clone, Copy, Debug)]
pub struct Trip {
    /// 動き始める時刻と、片道にかかる時間
    pub leave: f64,
    pub run: f64,
    /// 元の位置へ戻り始める時刻
    pub back: f64,
}

impl Trip {
    /// 高さ by だけ動いて、元の位置へ戻る
    pub fn poses(&self, by: f64, end: f64) -> Vec<Pose> {
        let list = [(0.0, 0.0), (self.leave, 0.0), (self.leave + self.run, by), (self.back, by), (self.back + self.run, 0.0), (end, 0.0)];
        list.into_iter().map(|(at, z)| Pose { at, shift: [0.0, 0.0, (z * 1000.0).round()] }).collect()
    }
    /// 下り終わってから閉め、上がる前に開けるときの、扉の動き始める時刻
    pub fn after(&self) -> [f64; 2] {
        [self.leave + self.run + 0.2, self.back - SWING - 0.2]
    }
    /// 上がる前に開け、下り終わってから閉めるときの、扉の動き始める時刻
    pub fn around(&self) -> [f64; 2] {
        [self.leave - SWING - 0.2, self.back + self.run + 0.2]
    }
}

/// 上から見て読める、板でできた数字。at は左下の点、u は文字の並ぶ向き、size は文字の高さ。
pub fn digits(out: &mut Soup, at: DVec3, u: DVec2, size: f64, text: &str) {
    // 上、右上、右下、下、左下、左上、中央の順の、7本の線を引くかどうか
    const LINES: [u8; 10] = [0b0111111, 0b0000110, 0b1011011, 0b1001111, 0b1100110, 0b1101101, 0b1111101, 0b0000111, 0b1111111, 0b1101111];
    let (w, h, t) = (size * 0.5, size, size * 0.13);
    for (k, c) in text.chars().enumerate().filter_map(|(k, c)| Some((k, c.to_digit(10)?))) {
        let x = k as f64 * size * 0.72;
        let boxes = [(0.0, h - t, w, h), (w - t, h / 2.0, w, h), (w - t, 0.0, w, h / 2.0), (0.0, 0.0, w, t), (0.0, 0.0, t, h / 2.0), (0.0, h / 2.0, t, h), (0.0, (h - t) / 2.0, w, (h + t) / 2.0)];
        for (i, (x0, y0, x1, y1)) in boxes.into_iter().enumerate().filter(|b| LINES[c as usize] >> b.0 & 1 == 1) {
            // 重なる所がちらつかないように、線ごとに高さを少し変える
            out.block(at, u, dvec3(x + x0, y0, 0.0), dvec3(x + x1, y1, 0.02 + i as f64 * 0.002), BASE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use light_bim::doc::Motion;

    fn shaft() -> Shaft {
        Shaft { at: dvec2(10.0, 20.0), along: DVec2::Y, half: dvec2(15.0, 8.0), top: 0.15 }
    }

    fn at(poses: &[Pose], t: f64) -> DVec3 {
        Motion { name: String::new(), members: vec![], poses: poses.to_vec() }.shift(t) / 1000.0
    }

    /// 扉の点の範囲。time の分だけ動かした後の値。
    fn reach(m: &Soup, by: DVec3) -> (DVec3, DVec3) {
        m.pos.iter().fold((DVec3::MAX, DVec3::MIN), |(l, h), p| (l.min(*p + by), h.max(*p + by)))
    }

    #[test]
    fn doors_cover_the_shaft_and_leave_it_free() {
        let s = shaft();
        for closed in [false, true] {
            let turns = [10.0, 30.0];
            let mut covered = 0.0;
            for side in [-1.0, 1.0] {
                let poses = s.swing(side, closed, &turns, 60.0);
                assert!(poses.windows(2).all(|p| p[0].at < p[1].at) && poses[0].shift == [0.0; 3]);
                let (plate, _) = s.door(side, closed, "07");
                for (t, shut) in [(0.0, closed), (20.0, !closed), (50.0, closed)] {
                    let (lo, hi) = reach(&plate, at(&poses, t));
                    if shut {
                        assert!((hi.z - s.top).abs() < 1e-3, "{hi}");
                        covered += (hi - lo).truncate().element_product();
                    } else {
                        // 開いた扉は、開口の外の、地面より下にある
                        let (a, b) = ((lo.y - s.at.y) * side, (hi.y - s.at.y) * side);
                        assert!(a.min(b) >= s.half.x && hi.z < s.top - 2.0, "{lo} {hi}");
                    }
                }
            }
            let times = if closed { 2.0 } else { 1.0 };
            assert!((covered / times - 30.0 * 16.0).abs() < 12.0, "{covered}");
        }
    }

    #[test]
    fn trips_wait_for_the_doors() {
        let t = Trip { leave: 5.0, run: 8.0, back: 40.0 };
        let p = t.poses(-90.0, 60.0);
        assert_eq!((at(&p, 5.0).z, at(&p, 13.0).z, at(&p, 40.0).z, at(&p, 48.0).z), (0.0, -90.0, -90.0, 0.0));
        let [shut, open] = t.after();
        assert!(shut > 13.0 && open + SWING < 40.0);
        let [open, shut] = t.around();
        assert!(open + SWING < 5.0 && shut > 48.0);
    }

    #[test]
    fn walls_and_rails_stay_outside_the_opening() {
        let s = shaft();
        let mut m = Soup::default();
        s.walls(&mut m, -40.0);
        s.rails(&mut m, -40.0, -200.0, 40.0);
        s.rim(&mut m, &mut Soup::default());
        let inner = |p: &DVec3| ((p.x - 10.0).abs() < 8.0 - 1e-6) && ((p.y - 20.0).abs() < 15.0 - 1e-6);
        assert!(!m.pos.iter().any(inner));
        assert_eq!(s.ring(0.0)[2], dvec2(10.0 - 8.0, 20.0 + 15.0));
    }

    #[test]
    fn digits_are_built_from_strokes() {
        let mut m = Soup::default();
        digits(&mut m, DVec3::ZERO, DVec2::X, 10.0, "18");
        // 1 は2本、8 は7本。1本は5つの面からなる。
        assert_eq!(m.idx.len(), 9 * 5 * 6);
    }
}
