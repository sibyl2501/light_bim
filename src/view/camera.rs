use glam::{Mat4, Vec2, Vec3, Vec4};

/// 視点。yaw は水平の向き（+x から左回り）、pitch は仰角で、どちらもラジアン。
/// view_proj で行列に直し、CameraUniform に入れてシェーダーへ送る。描く範囲の判定（frustum）と、クリックした部材の判定にも使う。
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub eye: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// 0 なら透視投影。正なら平行投影で、画面の縦半分に当たる長さ（m）。
    pub ortho: f32,
    /// 撮像面を上へずらす量。視線の長さを1としたときの値で、あおりに使う（`upright`）。
    pub shift: f32,
    /// 縦の画角の半分の正接。3Dでは OPEN で、レンダリングの構図を決めるときだけ、レンズに合わせて変える。
    pub open: f32,
}

/// 縦の画角（ラジアン。約57度）
pub const FOV_Y: f32 = 1.0;
/// 3Dの `Camera::open`。tan(FOV_Y / 2) の値で、tan は定数の計算に使えないので、数で書く。
pub const OPEN: f32 = 0.546_302_5;
/// 描く範囲の、いちばん手前までの距離（m）
pub const NEAR: f32 = 0.05;
/// 平行投影で見える奥行き（m）
const ORTHO_DEPTH: f32 = 1000.0;

impl Camera {
    pub fn look(eye: Vec3, target: Vec3) -> Self {
        let d = (target - eye).normalize();
        Camera { eye, yaw: d.y.atan2(d.x), pitch: d.z.asin(), ortho: 0.0, shift: 0.0, open: OPEN }
    }

    /// 真上から見た平面。北（+y）が画面の上になる。
    pub fn plan(center: Vec2, z: f32, half_height: f32) -> Self {
        use std::f32::consts::FRAC_PI_2;
        Camera { eye: center.extend(z + 100.0), yaw: FRAC_PI_2, pitch: -FRAC_PI_2, ortho: half_height, shift: 0.0, open: OPEN }
    }

    /// 縦の線を平行にそろえた視点（建築写真のあおり）。視線を水平にし、撮像面を上下にずらして、画面の中央に同じ所を写す。
    /// 真上や真下に近い向きでは、像が伸びすぎるので行わない。
    pub fn upright(self) -> Self {
        if self.ortho > 0.0 || self.pitch.cos() <= 0.5 { self } else { Camera { pitch: 0.0, shift: self.pitch.tan(), ..self } }
    }

    /// 視線、右、上の3方向
    pub fn axes(&self) -> (Vec3, Vec3, Vec3) {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let dir = Vec3::new(cy * cp, sy * cp, sp);
        let right = Vec3::new(sy, -cy, 0.0);
        (dir, right, right.cross(dir))
    }

    /// 視点を原点とする座標から画面への変換。遠くでも深度の精度が落ちないように、
    /// 手前を1、遠方を0とする逆向きの深度を使う。
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let (d, r, u) = self.axes();
        let view = Mat4::from_cols(
            Vec4::new(r.x, u.x, -d.x, 0.0),
            Vec4::new(r.y, u.y, -d.y, 0.0),
            Vec4::new(r.z, u.z, -d.z, 0.0),
            Vec4::W,
        );
        let proj = if self.ortho > 0.0 {
            // ortho は、画面の縦の半分に写る長さ（m）。s を掛けると、画面の端が ±1 になる。
            let s = 1.0 / self.ortho;
            Mat4::from_cols(
                Vec4::new(s / aspect, 0.0, 0.0, 0.0),
                Vec4::new(0.0, s, 0.0, 0.0),
                Vec4::new(0.0, 0.0, 1.0 / ORTHO_DEPTH, 0.0),
                Vec4::new(0.0, 0.0, 1.0, 1.0),
            )
        } else {
            // 透視投影。f が大きいほど（画角が狭いほど）大きく写る。遠方の限界は設けない。
            // shift は画面を上下にずらす量で、縦の線を平行に保ったまま、見える範囲を上下に動かす（あおり）。
            let f = 1.0 / self.open;
            Mat4::from_cols(
                Vec4::new(f / aspect, 0.0, 0.0, 0.0),
                Vec4::new(0.0, f, 0.0, 0.0),
                Vec4::new(0.0, f * self.shift, 0.0, -1.0),
                Vec4::new(0.0, 0.0, NEAR, 0.0),
            )
        };
        proj * view
    }

    /// 視野を囲む平面。視点を原点として n・p + d >= 0 が内側。
    pub fn frustum(&self, aspect: f32) -> [(Vec3, f32); 5] {
        let (d, r, u) = self.axes();
        if self.ortho > 0.0 {
            let (h, w) = (self.ortho, self.ortho * aspect);
            return [(d, 0.0), (-r, w), (r, w), (-u, h), (u, h)];
        }
        // v は縦の画角の半分の正接、h は横の画角の半分。順に、手前、右、左、上、下の平面。
        let v = self.open;
        let h = (v * aspect).atan();
        [
            (d, 0.0),
            (d * h.sin() - r * h.cos(), 0.0),
            (d * h.sin() + r * h.cos(), 0.0),
            ((d * (v + self.shift) - u).normalize(), 0.0),
            ((d * (v - self.shift) + u).normalize(), 0.0),
        ]
    }

    /// 画面上の点（左下が -1,-1、右上が 1,1）を通る光線
    pub fn ray(&self, ndc: Vec2, aspect: f32) -> (Vec3, Vec3) {
        let (d, r, u) = self.axes();
        if self.ortho > 0.0 {
            let o = self.eye + r * (ndc.x * self.ortho * aspect) + u * (ndc.y * self.ortho);
            return (o, d);
        }
        let t = self.open;
        (self.eye, (d + r * (ndc.x * t * aspect) + u * (ndc.y * t + self.shift)).normalize())
    }

    /// 画面上の位置と奥行き。視点より後ろなら None。
    pub fn project(&self, p: Vec3, aspect: f32) -> Option<(Vec2, f32)> {
        let c = self.view_proj(aspect) * (p - self.eye).extend(1.0);
        let depth = (p - self.eye).dot(self.axes().0);
        (depth > NEAR).then(|| (Vec2::new(c.x, c.y) / c.w, depth))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// あおりをかけても、画面の中央に写る所は変わらず、縦の線は画面でも縦になる
    #[test]
    fn upright_keeps_the_center_and_vertical_lines() {
        for pitch in [-0.77f32, -0.3, 0.5] {
            let cam = Camera { eye: Vec3::new(3.0, 1.0, 40.0), yaw: 0.7, pitch, ortho: 0.0, shift: 0.0, open: OPEN };
            let up = cam.upright();
            let at = |p: Vec3| up.project(p, 1.6).unwrap().0;
            assert!(at(cam.eye + cam.axes().0 * 30.0).length() < 1e-4);
            let foot = cam.eye + up.axes().0 * 30.0 + up.axes().1 * 9.0 - Vec3::Z * 12.0;
            assert!((at(foot).x - at(foot + Vec3::Z * 20.0).x).abs() < 1e-5);
        }
        let steep = Camera { eye: Vec3::ZERO, yaw: 0.0, pitch: -1.2, ortho: 0.0, shift: 0.0, open: OPEN };
        assert_eq!(steep.upright(), steep);
    }

    #[test]
    fn frustum_ray_and_projection_agree() {
        for (ortho, shift) in [(0.0, 0.0), (6.0, 0.0), (0.0, -0.8), (0.0, 0.6)] {
            let cam = Camera { eye: Vec3::new(3.0, 1.0, 2.0), yaw: 0.7, pitch: -0.4, ortho, shift, open: OPEN };
            let planes = cam.frustum(1.6);
            let mut inside = 0;
            for i in 0..8000 {
                let g = |k: i32| (i / k % 20) as f32 - 9.7;
                let p = Vec3::new(g(1), g(20), g(400));
                let screen = cam.project(cam.eye + p, 1.6);
                let on_screen = screen.is_some_and(|s| s.0.abs().max_element() < 1.0);
                let visible = p.dot(cam.axes().0) > NEAR && planes.iter().all(|(n, d)| n.dot(p) + d > 0.0);
                assert_eq!(on_screen, visible, "{p}");
                if let Some((s, _)) = screen.filter(|_| on_screen) {
                    let (o, d) = cam.ray(s, 1.6);
                    let off = (cam.eye + p - o).cross(d).length();
                    assert!(off < 1e-3, "光線が元の点を通らない: {off}");
                    inside += 1;
                }
            }
            assert!(inside > 100);
        }
    }
}
