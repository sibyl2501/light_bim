//! 平面上の線分と円弧。長さの単位は mm。

use glam::DVec2;
use std::f64::consts::PI;

/// 2点を結ぶ線分か円弧
#[derive(Clone, Copy, Debug)]
pub struct Path {
    pub a: DVec2,
    pub b: DVec2,
    /// 円弧の中心角。正なら a から b へ反時計回り。0 なら直線。
    pub theta: f64,
}

impl Path {
    /// bulge は中心角の1/4の正接。移動・回転・拡大をしても変わらない。
    pub fn new(a: DVec2, b: DVec2, bulge: f64) -> Self {
        let theta = if bulge == 0.0 { 0.0 } else { 4.0 * bulge.atan() };
        Path { a, b, theta: if theta.abs() < 1e-4 { 0.0 } else { theta } }
    }

    /// 両端を結ぶ直線の長さ
    pub fn chord(&self) -> f64 {
        self.a.distance(self.b)
    }

    /// 円弧の半径。反時計回りなら正、時計回りなら負。
    fn radius(&self) -> f64 {
        self.chord() / 2.0 / (self.theta / 2.0).sin()
    }

    /// 円弧の中心
    pub fn center(&self) -> Option<DVec2> {
        let left = (self.b - self.a).normalize_or_zero().perp();
        (self.theta != 0.0).then(|| (self.a + self.b) / 2.0 + left * self.radius() * (self.theta / 2.0).cos())
    }

    /// 線に沿った長さ
    pub fn len(&self) -> f64 {
        if self.theta == 0.0 { self.chord() } else { (self.radius() * self.theta).abs() }
    }

    /// 始点から s だけ進んだ位置
    pub fn point(&self, s: f64) -> DVec2 {
        let t = s / self.len().max(1e-9);
        match self.center() {
            None => self.a + (self.b - self.a) * t,
            Some(c) => c + DVec2::from_angle(self.theta * t).rotate(self.a - c),
        }
    }

    /// 始点から s だけ進んだ位置での進行方向
    pub fn tangent(&self, s: f64) -> DVec2 {
        let d = (self.b - self.a).normalize_or_zero();
        let t = s / self.len().max(1e-9);
        DVec2::from_angle(self.theta * (t - 0.5)).rotate(d)
    }

    /// 点 p に最も近い線上の位置：(離れ, 始点からの長さ)
    pub fn nearest(&self, p: DVec2) -> (f64, f64) {
        let len = self.len();
        let s = match self.center() {
            None => (p - self.a).dot((self.b - self.a).normalize_or_zero()),
            Some(c) => {
                let turn = (self.a - c).angle_to(p - c) * self.theta.signum();
                let turn = turn.rem_euclid(2.0 * PI);
                let all = self.theta.abs();
                // 円弧の外側では、近い方の端に寄せる
                let turn = if turn <= all { turn } else if turn - all < 2.0 * PI - turn { all } else { 0.0 };
                turn / all * len
            }
        }
        .clamp(0.0, len);
        (self.point(s).distance(p), s)
    }

    /// 折れ線で近似するときの分割数。円弧とのずれを3mm以下、折れ角を5度以下にする。
    /// 中央（アーチの頂部）が必ず分割点になるように、偶数にする。
    pub fn segments(&self) -> usize {
        if self.theta == 0.0 {
            return 1;
        }
        let r = self.radius().abs();
        let step = (2.0 * (1.0 - (3.0 / r).min(0.5)).acos()).min(5f64.to_radians());
        ((self.theta.abs() / step / 2.0).ceil() as usize * 2).clamp(2, 120)
    }

    /// 折れ線で近似した点（両端を含む）
    pub fn points(&self) -> Vec<DVec2> {
        let n = self.segments();
        (0..=n).map(|i| self.point(self.len() * i as f64 / n as f64)).collect()
    }
}

/// a から b へ、点 p を通る円弧の bulge。3点が一直線に近ければ 0。
pub fn bulge_through(a: DVec2, b: DVec2, p: DVec2) -> f64 {
    let side = (b - a).perp_dot(p - a) / a.distance(b).max(1e-9);
    if side.abs() < 1.0 || p.distance(a) < 1.0 || p.distance(b) < 1.0 {
        return 0.0;
    }
    let angle = (a - p).angle_to(b - p).abs();
    // p が進行方向の右にあれば、反時計回りの円弧になる
    -side.signum() * ((PI - angle) / 2.0).tan().min(20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_passes_through_given_point_and_has_consistent_length() {
        let (a, b) = (DVec2::new(1000.0, 2000.0), DVec2::new(7000.0, 4000.0));
        for p in [DVec2::new(4000.0, 6000.0), DVec2::new(5000.0, 1000.0), DVec2::new(0.0, 9000.0), DVec2::new(3500.0, 2700.0)] {
            let path = Path::new(a, b, bulge_through(a, b, p));
            assert!(path.nearest(p).0 < 1e-6, "{p} を通らない: {}", path.nearest(p).0);
            assert!(path.point(0.0).distance(a) < 1e-6 && path.point(path.len()).distance(b) < 1e-6);
            // 細かく刻んだ折れ線の長さ、差分で求めた向きと一致すること
            let n = 20_000;
            let q: Vec<_> = (0..=n).map(|i| path.point(path.len() * i as f64 / n as f64)).collect();
            let sum: f64 = q.windows(2).map(|w| w[0].distance(w[1])).sum();
            assert!((sum - path.len()).abs() < 0.01);
            let d = (q[701] - q[700]).normalize();
            assert!(d.distance(path.tangent(path.len() * 700.5 / n as f64)) < 1e-6);
            let coarse = path.points();
            for w in coarse.windows(2) {
                assert!(path.nearest((w[0] + w[1]) / 2.0).0 < 3.1 || path.segments() == 120);
            }
        }
    }

    #[test]
    fn nearest_clamps_to_ends() {
        let half = Path::new(DVec2::ZERO, DVec2::new(2000.0, 0.0), 1.0);
        assert!((half.len() - 1000.0 * PI).abs() < 1e-6);
        assert!(half.point(half.len() / 2.0).distance(DVec2::new(1000.0, -1000.0)) < 1e-6, "正の bulge は右へ膨らむ");
        let (d, s) = half.nearest(DVec2::new(2100.0, 500.0));
        assert!((s - half.len()).abs() < 1e-6 && (d - (100f64 * 100.0 + 500.0 * 500.0).sqrt()).abs() < 1e-6);
    }
}
