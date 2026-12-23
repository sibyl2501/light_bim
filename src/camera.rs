use glam::{Mat4, Vec3, Vec4};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub eye: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

pub const FOV_Y: f32 = 1.0;
pub const NEAR: f32 = 0.05;

impl Camera {
    pub fn look(eye: Vec3, target: Vec3) -> Self {
        let d = (target - eye).normalize();
        Camera { eye, yaw: d.y.atan2(d.x), pitch: d.z.asin() }
    }

    /// 視線、右、上の3方向
    pub fn axes(&self) -> (Vec3, Vec3, Vec3) {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let dir = Vec3::new(cy * cp, sy * cp, sp);
        let right = Vec3::new(sy, -cy, 0.0);
        (dir, right, right.cross(dir))
    }

    /// 視点を原点とする座標から画面への変換。遠くでも深度の精度が落ちないよう、
    /// 手前を1、無限遠を0とする逆向きの深度を使う。
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let (d, r, u) = self.axes();
        let f = 1.0 / (FOV_Y / 2.0).tan();
        let view = Mat4::from_cols(
            Vec4::new(r.x, u.x, -d.x, 0.0),
            Vec4::new(r.y, u.y, -d.y, 0.0),
            Vec4::new(r.z, u.z, -d.z, 0.0),
            Vec4::W,
        );
        let proj = Mat4::from_cols(
            Vec4::new(f / aspect, 0.0, 0.0, 0.0),
            Vec4::new(0.0, f, 0.0, 0.0),
            Vec4::new(0.0, 0.0, 0.0, -1.0),
            Vec4::new(0.0, 0.0, NEAR, 0.0),
        );
        proj * view
    }

    /// 視点を原点とする視野の5平面の内向き法線（遠方の面はない）
    pub fn frustum(&self, aspect: f32) -> [Vec3; 5] {
        let (d, r, u) = self.axes();
        let v = FOV_Y / 2.0;
        let h = (v.tan() * aspect).atan();
        [
            d,
            d * h.sin() - r * h.cos(),
            d * h.sin() + r * h.cos(),
            d * v.sin() - u * v.cos(),
            d * v.sin() + u * v.cos(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frustum_agrees_with_projection() {
        let cam = Camera { eye: Vec3::ZERO, yaw: 0.7, pitch: -0.4 };
        let (vp, planes) = (cam.view_proj(1.6), cam.frustum(1.6));
        let mut inside = 0;
        for i in 0..8000 {
            let g = |k: i32| (i / k % 20) as f32 - 9.7;
            let p = Vec3::new(g(1), g(20), g(400));
            let c = vp * p.extend(1.0);
            let on_screen = c.w > NEAR && c.x.abs() < c.w && c.y.abs() < c.w;
            let visible = planes.iter().all(|n| n.dot(p) > 0.0);
            assert_eq!(on_screen, visible, "{p}");
            inside += visible as u32;
        }
        assert!(inside > 100);
    }
}
