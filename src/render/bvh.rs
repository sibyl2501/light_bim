//! 光線と形状の交差を速く求めるための階層。同じ形状は1つだけ保存し、部材ごとに向きと位置を変えて使う。

use glam::Vec3;

#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Node {
    pub min: [f32; 3],
    /// 葉なら最初の要素、枝なら左の子（右の子はその次）
    pub first: u32,
    pub max: [f32; 3],
    /// 葉の要素の数。枝なら 0。
    pub count: u32,
}

/// 直方体の並びから階層を作る。戻り値は (節, 並べ替えた後の要素の番号)。
pub fn build(boxes: &[(Vec3, Vec3)], leaf: usize) -> (Vec<Node>, Vec<u32>) {
    let mut order: Vec<u32> = (0..boxes.len() as u32).collect();
    let mut nodes = vec![Node { min: [0.0; 3], first: 0, max: [0.0; 3], count: 0 }];
    if boxes.is_empty() {
        // 光線が決して当たらない節
        nodes[0] = Node { min: [f32::MAX; 3], first: 0, max: [f32::MIN; 3], count: 0 };
        return (nodes, order);
    }
    let mut stack = vec![(0usize, 0usize, boxes.len())];
    while let Some((node, start, end)) = stack.pop() {
        let items = &mut order[start..end];
        // 要素全体の範囲と、中心の範囲。中心は、割り算を省くために2倍の値（a + b）で扱う。
        let (mut lo, mut hi, mut clo, mut chi) = (Vec3::MAX, Vec3::MIN, Vec3::MAX, Vec3::MIN);
        for i in items.iter() {
            let (a, b) = boxes[*i as usize];
            lo = lo.min(a);
            hi = hi.max(b);
            clo = clo.min(a + b);
            chi = chi.max(a + b);
        }
        (nodes[node].min, nodes[node].max) = (lo.into(), hi.into());
        let n = items.len();
        let split = if n > leaf { split(items, boxes, clo, chi) } else { None };
        match split {
            Some(k) => {
                let left = nodes.len();
                nodes[node].first = left as u32;
                nodes.extend([Node { min: [0.0; 3], first: 0, max: [0.0; 3], count: 0 }; 2]);
                stack.push((left, start, start + k));
                stack.push((left + 1, start + k, end));
            }
            None => (nodes[node].first, nodes[node].count) = (start as u32, n as u32),
        }
    }
    (nodes, order)
}

/// 表面積による見積もり（SAH）で、最もよい分け方を選んで並べ替える
fn split(items: &mut [u32], boxes: &[(Vec3, Vec3)], lo: Vec3, hi: Vec3) -> Option<usize> {
    // 分ける位置の候補は、範囲を12等分した所に絞る。area は表面積の半分で、大小の比較だけに使う。
    const BINS: usize = 12;
    let size = hi - lo;
    let area = |a: Vec3, b: Vec3| {
        let d = (b - a).max(Vec3::ZERO);
        d.x * d.y + d.y * d.z + d.z * d.x
    };
    let mut best: Option<(f32, usize, usize)> = None;
    for axis in 0..3 {
        if size[axis] < 1e-6 {
            continue;
        }
        let bin = |i: u32| {
            let (a, b) = boxes[i as usize];
            (((a + b)[axis] - lo[axis]) / size[axis] * BINS as f32).min(BINS as f32 - 1.0) as usize
        };
        // 中心の位置で、要素を12の区間に振り分ける
        let mut bins = [(0usize, Vec3::MAX, Vec3::MIN); BINS];
        for i in items.iter() {
            let b = &mut bins[bin(*i)];
            let (p, q) = boxes[*i as usize];
            *b = (b.0 + 1, b.1.min(p), b.2.max(q));
        }
        // 区間の境目ごとに、右側へまとめた場合の数と表面積を、後ろから順に求めておく
        let mut right = [(0usize, 0f32); BINS];
        let (mut n, mut a, mut b) = (0, Vec3::MAX, Vec3::MIN);
        for k in (1..BINS).rev() {
            (n, a, b) = (n + bins[k].0, a.min(bins[k].1), b.max(bins[k].2));
            right[k] = (n, area(a, b));
        }
        let (mut n, mut a, mut b) = (0, Vec3::MAX, Vec3::MIN);
        for k in 1..BINS {
            (n, a, b) = (n + bins[k - 1].0, a.min(bins[k - 1].1), b.max(bins[k - 1].2));
            if n > 0 && right[k].0 > 0 {
                // 光線が当たる確率は表面積に比例するので、数×表面積の和が小さいほど調べる量が少ない
                let cost = n as f32 * area(a, b) + right[k].0 as f32 * right[k].1;
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, axis, k));
                }
            }
        }
    }
    let Some((_, axis, k)) = best else {
        // すべて同じ位置にあるので、数だけで半分に分ける
        return (items.len() > 1).then_some(items.len() / 2);
    };
    let key = |i: &u32| {
        let (a, b) = boxes[*i as usize];
        (((a + b)[axis] - lo[axis]) / size[axis] * BINS as f32).min(BINS as f32 - 1.0) as usize
    };
    // 区間 k より前の要素を、並びの前に集める
    let mut at = 0;
    for i in 0..items.len() {
        if key(&items[i]) < k {
            items.swap(i, at);
            at += 1;
        }
    }
    Some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_is_in_exactly_one_leaf_inside_its_bounds() {
        let mut x = 12345u32;
        let mut r = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 8) as f32 / 16_777_216.0
        };
        let mut boxes: Vec<_> = (0..3000).map(|_| {
            let c = Vec3::new(r(), r(), r()) * 100.0;
            (c, c + Vec3::new(r(), r(), r()))
        }).collect();
        boxes.extend(vec![(Vec3::ONE, Vec3::splat(2.0)); 40]);
        let (nodes, order) = build(&boxes, 4);
        let mut seen = vec![0; boxes.len()];
        let mut stack = vec![(0usize, 0usize)];
        let mut deepest = 0;
        while let Some((n, depth)) = stack.pop() {
            deepest = deepest.max(depth);
            let node = nodes[n];
            if node.count == 0 {
                stack.extend([(node.first as usize, depth + 1), (node.first as usize + 1, depth + 1)]);
                continue;
            }
            for i in &order[node.first as usize..(node.first + node.count) as usize] {
                seen[*i as usize] += 1;
                let (a, b) = boxes[*i as usize];
                assert!(a.cmpge(node.min.into()).all() && b.cmple(node.max.into()).all());
            }
        }
        assert!(seen.iter().all(|s| *s == 1));
        assert!(deepest < 32, "深さ {deepest}");
    }
}
