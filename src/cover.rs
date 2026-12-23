//! 屋根の下面の高さ。壁の上端を屋根に合わせるときに使う。長さは mm。

use crate::derive::inside;
use crate::doc::{Body, Data, Element, Role};
use crate::path::Path;
use crate::region::Ring;
use glam::{DVec2, DVec3};

/// 屋根1枚の下面
pub enum Cover {
    Plane { at: DVec3, slope: DVec2, outline: Ring, holes: Vec<Ring> },
    Vault { a: DVec3, b: DVec3, width: f64, profile: Path },
}

impl Cover {
    pub fn new(e: &Element, data: &Data) -> Option<Cover> {
        let t = data.types.get(&e.ty).filter(|t| t.role == Role::Roof)?;
        let thick = t.section.size().0;
        match &e.body {
            Body::Slab { at, outline, holes, slope } => {
                let slope = DVec2::from(*slope);
                let v = thick * (1.0 + slope.length_squared()).sqrt();
                Some(Cover::Plane { at: data.at(at) - DVec3::Z * v, slope, outline: outline.clone(), holes: holes.clone() })
            }
            Body::Shell { a, b, width, arch } => {
                let (a, b) = (data.at(a), data.at(b));
                let len = a.truncate().distance(b.truncate());
                (len > 1.0).then(|| Cover::Vault { a, b, width: *width, profile: Path::new(DVec2::ZERO, DVec2::new(len, 0.0), -arch) })
            }
            _ => None,
        }
    }

    fn outline(&self) -> Ring {
        match self {
            Cover::Plane { outline, .. } => outline.clone(),
            Cover::Vault { a, b, width, .. } => {
                let (a, b) = (a.truncate(), b.truncate());
                let n = (b - a).normalize_or_zero().perp() * (width / 2.0);
                [a - n, b - n, b + n, a + n].map(Into::into).to_vec()
            }
        }
    }

    pub fn bounds(&self) -> (DVec2, DVec2) {
        self.outline().iter().fold((DVec2::MAX, DVec2::MIN), |(l, h), p| (l.min((*p).into()), h.max((*p).into())))
    }

    pub fn over(&self, p: DVec2) -> bool {
        let holes = match self {
            Cover::Plane { holes, .. } => &holes[..],
            _ => &[],
        };
        inside(p, &self.outline()) && !holes.iter().any(|h| inside(p, h))
    }

    /// 点 p での下面の高さ。範囲の外では、面を延ばした高さ。
    pub fn z(&self, p: DVec2) -> f64 {
        match self {
            Cover::Plane { at, slope, .. } => at.z + slope.dot(p - at.truncate()),
            Cover::Vault { a, b, profile, .. } => {
                let len = profile.chord();
                let x = (p - a.truncate()).dot((b - a).truncate() / len).clamp(0.0, len);
                let rise = profile.center().map_or(0.0, |c| {
                    let r = c.length();
                    let h = (r * r - (x - c.x).powi(2)).max(0.0).sqrt();
                    // 頂点が上にあれば、円弧の上側を使う
                    if profile.point(profile.len() / 2.0).y > c.y { c.y + h } else { c.y - h }
                });
                a.z + (b.z - a.z) * x / len + rise
            }
        }
    }

    /// 点 p を通る向き d の直線の上で、高さの変わり方が折れる位置
    pub fn breaks(&self, p: DVec2, d: DVec2, out: &mut Vec<f64>) {
        let mut cross = |r: &Ring| {
            for i in 0..r.len() {
                let (a, b) = (DVec2::from(r[i]), DVec2::from(r[(i + 1) % r.len()]));
                let (sa, sb) = (d.perp_dot(a - p), d.perp_dot(b - p));
                if (sa > 0.0) != (sb > 0.0) {
                    out.push((a.lerp(b, sa / (sa - sb)) - p).dot(d));
                }
            }
        };
        cross(&self.outline());
        match self {
            Cover::Plane { holes, .. } => holes.iter().for_each(cross),
            Cover::Vault { a, b, profile, .. } => {
                let u = (b - a).truncate().normalize_or_zero();
                let k = d.dot(u);
                if k.abs() > 1e-6 {
                    let n = profile.segments();
                    let from = (p - a.truncate()).dot(u);
                    out.extend((1..n).map(|i| (profile.point(profile.len() * i as f64 / n as f64).x - from) / k));
                }
            }
        }
    }
}
