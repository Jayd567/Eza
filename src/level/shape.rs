//! Flat shapes on the ground: finding the room around a point, cutting an outline into
//! triangles, and the slab a floor or ceiling makes. Plain numbers in and out, so the editor and
//! games build exactly the same floors.
use super::P;
use std::collections::HashMap;

/// Twice the area inside an outline, positive when it goes round one way and negative the other.
pub fn signed_area(pts: &[P]) -> f64 {
    let n = pts.len();
    (0..n).map(|i| {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        a[0] * b[1] - b[0] * a[1]
    }).sum()
}

/// Whether `p` is inside an outline.
pub fn contains(pts: &[P], p: P) -> bool {
    let mut inside = false;
    let n = pts.len();
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    inside
}

/// The closed outlines the walls make, as corner ids, each going round the same way as the
/// others. `links` is each corner's neighbours along the walls; `at` is where each corner is.
/// Walls that stick out into a room with nothing on their far end are left out of its outline.
pub fn rooms(links: &HashMap<u64, Vec<u64>>, at: &dyn Fn(u64) -> Option<P>) -> Vec<Vec<u64>> {
    // each corner's neighbours, in order round it
    let mut round: HashMap<u64, Vec<u64>> = HashMap::new();
    for (v, ns) in links {
        let Some(p) = at(*v) else { continue };
        let mut ns: Vec<(f64, u64)> = ns.iter().filter_map(|n| at(*n).map(|q| ((q[1] - p[1]).atan2(q[0] - p[0]), *n))).collect();
        ns.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        ns.dedup_by_key(|x| x.1);
        round.insert(*v, ns.into_iter().map(|x| x.1).collect());
    }
    // walk every wall once each way, always taking the sharpest turn one way: each walk goes
    // round one room, or round the outside of a group of walls
    let mut used: std::collections::HashSet<(u64, u64)> = Default::default();
    let mut out = vec![];
    let mut starts: Vec<(u64, u64)> = round.iter().flat_map(|(v, ns)| ns.iter().map(move |n| (*v, *n))).collect();
    starts.sort_unstable();
    for start in starts {
        if used.contains(&start) {
            continue;
        }
        let mut cycle = vec![];
        let (mut from, mut to) = start;
        while used.insert((from, to)) {
            cycle.push(from);
            let Some(ns) = round.get(&to) else { break };
            let i = ns.iter().position(|n| *n == from).unwrap_or(0);
            let next = ns[(i + ns.len() - 1) % ns.len()];
            (from, to) = (to, next);
            if cycle.len() > links.len() * 2 + 2 {
                break;
            }
        }
        let cycle = without_spurs(cycle);
        if cycle.len() < 3 {
            continue;
        }
        let pts: Vec<P> = cycle.iter().filter_map(|v| at(*v)).collect();
        // the walk round a room goes one way, round the outside of the walls the other
        if pts.len() == cycle.len() && signed_area(&pts) > 1e-9 {
            out.push(cycle);
        }
    }
    out
}

/// Takes out walls that go somewhere and come straight back: a wall sticking into a room.
fn without_spurs(mut c: Vec<u64>) -> Vec<u64> {
    loop {
        let n = c.len();
        if n < 3 {
            return c;
        }
        let Some(i) = (0..n).find(|&i| c[(i + n - 1) % n] == c[(i + 1) % n]) else { return c };
        // drop the far end of the spur and one of the two copies of where it starts
        let next = (i + 1) % n;
        let (a, b) = if i > next { (i, next) } else { (next, i) };
        c.remove(a);
        c.remove(b);
    }
}

/// An outline cut into triangles, as indices into it. Works for any shape that doesn't cross
/// itself, however it goes round. `None` if it can't be cut.
pub fn triangles(pts: &[P]) -> Option<Vec<[usize; 3]>> {
    if signed_area(pts).abs() < 1e-12 {
        return None;
    }
    let mut idx: Vec<usize> = (0..pts.len()).collect();
    // corners in a straight line aren't corners
    idx.dedup_by(|a, b| (pts[*a][0] - pts[*b][0]).hypot(pts[*a][1] - pts[*b][1]) < 1e-9);
    let cross = |a: P, b: P, c: P| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let mut i = 0;
    while idx.len() > 3 && i < idx.len() {
        let n = idx.len();
        let (a, b, c) = (pts[idx[(i + n - 1) % n]], pts[idx[i]], pts[idx[(i + 1) % n]]);
        if cross(a, b, c).abs() < 1e-12 {
            idx.remove(i);
            i = 0;
        } else {
            i += 1;
        }
    }
    if idx.len() < 3 {
        return None;
    }
    let turn = if signed_area(&idx.iter().map(|i| pts[*i]).collect::<Vec<_>>()) > 0.0 { 1.0 } else { -1.0 };
    let mut out = vec![];
    let mut guard = 0;
    while idx.len() > 3 {
        let n = idx.len();
        let mut cut = false;
        for i in 0..n {
            let (ia, ib, ic) = (idx[(i + n - 1) % n], idx[i], idx[(i + 1) % n]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            if cross(a, b, c) * turn <= 1e-12 {
                continue;
            }
            // an ear: no other corner inside it, or on its edge
            let inside = idx.iter().any(|&j| {
                let p = pts[j];
                if j == ia || j == ib || j == ic || p == a || p == b || p == c {
                    return false;
                }
                cross(a, b, p) * turn >= -1e-12 && cross(b, c, p) * turn >= -1e-12 && cross(c, a, p) * turn >= -1e-12
            });
            if !inside {
                out.push([ia, ib, ic]);
                idx.remove(i);
                cut = true;
                break;
            }
        }
        guard += 1;
        if !cut || guard > pts.len() * 2 {
            return None;
        }
    }
    out.push([idx[0], idx[1], idx[2]]);
    Some(out)
}

/// The pieces of a mesh, ready for any renderer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slab {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl Slab {
    /// A triangle facing `normal`, whichever way round its corners come.
    fn tri(&mut self, p: [[f64; 3]; 3], uv: [[f64; 2]; 3], normal: [f64; 3]) {
        let e1 = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
        let e2 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
        let face = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
        let order: [usize; 3] = if face[0] * normal[0] + face[1] * normal[1] + face[2] * normal[2] >= 0.0 { [0, 1, 2] } else { [0, 2, 1] };
        let base = self.positions.len() as u32;
        for k in order {
            self.positions.push(p[k].map(|x| x as f32));
            self.normals.push(normal.map(|x| x as f32));
            self.uvs.push(uv[k].map(|x| x as f32));
        }
        self.indices.extend([base, base + 1, base + 2]);
    }
}

/// A flat slab filling an outline, from `bottom` up by `thickness`. Textures repeat every `tile`
/// meters, or with `fit`, one copy covers its top.
pub fn slab(pts: &[P], bottom: f64, thickness: f64, tile: f64, fit: bool) -> Option<Slab> {
    let tris = triangles(pts)?;
    let top = bottom + thickness;
    let (lo, hi) = pts.iter().fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]));
    let flat_uv = |p: P| if fit { [(p[0] - lo[0]) / (hi[0] - lo[0]).max(1e-9), (p[1] - lo[1]) / (hi[1] - lo[1]).max(1e-9)] } else { [p[0] / tile, p[1] / tile] };
    let mut s = Slab::default();
    for t in &tris {
        let (a, b, c) = (pts[t[0]], pts[t[1]], pts[t[2]]);
        s.tri([[a[0], top, a[1]], [b[0], top, b[1]], [c[0], top, c[1]]], [flat_uv(a), flat_uv(b), flat_uv(c)], [0.0, 1.0, 0.0]);
        s.tri([[a[0], bottom, a[1]], [b[0], bottom, b[1]], [c[0], bottom, c[1]]], [flat_uv(a), flat_uv(b), flat_uv(c)], [0.0, -1.0, 0.0]);
    }
    // the edges, each facing away from the middle
    let turn = if signed_area(pts) > 0.0 { 1.0 } else { -1.0 };
    let mut along = 0.0;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        if len < 1e-9 {
            continue;
        }
        let out = [(b[1] - a[1]) / len * turn, 0.0, -(b[0] - a[0]) / len * turn];
        let (u0, u1) = if fit { (0.0, 1.0) } else { (along / tile, (along + len) / tile) };
        let (v0, v1) = if fit { (0.0, 1.0) } else { (bottom / tile, top / tile) };
        let (pa, pb, pc, pd) = ([a[0], bottom, a[1]], [b[0], bottom, b[1]], [b[0], top, b[1]], [a[0], top, a[1]]);
        s.tri([pa, pb, pc], [[u0, v0], [u1, v0], [u1, v1]], out);
        s.tri([pa, pc, pd], [[u0, v0], [u1, v1], [u0, v1]], out);
        along += len;
    }
    Some(s)
}

/// One strip of what's left of a wall's face once shapes are cut out of it: from `x0` to `x1`
/// along the face (from its middle), solid from `bottom` up to `top`, each given at both ends of the
/// strip. Edges in between are straight, so a strip is a four-sided shape with upright sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub x0: f64,
    pub x1: f64,
    pub bottom: [f64; 2],
    pub top: [f64; 2],
}

/// The upright strips a face is cut into. Each one has the strips of solid wall in it, bottom up.
pub type Strips = Vec<(f64, f64, Vec<Span>)>;

/// What's left of a face `width` across (from `-width / 2` to `width / 2`) and `height` high
/// once `holes` are cut out of it. Holes are outlines on the face, in meters across from its
/// middle and up from its bottom; they may overlap each other or reach past the face's edges, and
/// one that crosses itself is in where it's crossed an odd number of times. The face is cut into
/// upright strips at every corner and crossing, so inside a strip no edges cross and what's left
/// is exact.
pub fn cut_face(width: f64, height: f64, holes: &[Vec<P>]) -> Strips {
    const EPS: f64 = 1e-7;
    let (left, right) = (-width / 2.0, width / 2.0);
    let edges: Vec<(P, P, usize)> = holes
        .iter()
        .enumerate()
        .flat_map(|(h, pts)| (0..pts.len()).map(move |i| (pts[i], pts[(i + 1) % pts.len()], h)))
        .filter(|(a, b, _)| (a[0] - b[0]).abs() > EPS || (a[1] - b[1]).abs() > EPS)
        .collect();
    let mut xs = vec![left, right];
    let mut keep = |x: f64| {
        if x > left && x < right {
            xs.push(x);
        }
    };
    for (a, b, _) in &edges {
        keep(a[0]);
        // where it crosses the bottom and top of the face
        for y in [0.0, height] {
            if (a[1] - y) * (b[1] - y) < 0.0 {
                keep(a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]));
            }
        }
    }
    // where edges cross each other
    for i in 0..edges.len() {
        for j in i + 1..edges.len() {
            let ((p, q, _), (r, s, _)) = (edges[i], edges[j]);
            let (d1, d2) = ([q[0] - p[0], q[1] - p[1]], [s[0] - r[0], s[1] - r[1]]);
            let den = d1[0] * d2[1] - d1[1] * d2[0];
            if den.abs() < 1e-12 {
                continue;
            }
            let t = ((r[0] - p[0]) * d2[1] - (r[1] - p[1]) * d2[0]) / den;
            let u = ((r[0] - p[0]) * d1[1] - (r[1] - p[1]) * d1[0]) / den;
            if t > 0.0 && t < 1.0 && u > 0.0 && u < 1.0 {
                keep(p[0] + d1[0] * t);
            }
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < EPS);
    let mut out = vec![];
    for w in xs.windows(2) {
        let (xa, xb) = (w[0], w[1]);
        let xm = (xa + xb) / 2.0;
        let at = |a: P, b: P, x: f64| a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0]);
        // each hole's edges through the strip, in order up it, pair up into the parts it covers
        let mut covered: Vec<([f64; 3], [f64; 3])> = vec![];
        for h in 0..holes.len() {
            let mut cross: Vec<[f64; 3]> = edges
                .iter()
                .filter(|(a, b, k)| *k == h && (a[0] - xm) * (b[0] - xm) < 0.0)
                .map(|(a, b, _)| [at(*a, *b, xa), at(*a, *b, xm), at(*a, *b, xb)].map(|y| y.clamp(0.0, height)))
                .collect();
            cross.sort_by(|p, q| p[1].total_cmp(&q[1]));
            covered.extend(cross.chunks_exact(2).map(|c| (c[0], c[1])));
        }
        covered.sort_by(|p, q| p.0[1].total_cmp(&q.0[1]));
        // holes that overlap are joined: edges don't cross inside a strip, so the highest top in
        // the middle is the highest all the way across
        let mut joined: Vec<([f64; 3], [f64; 3])> = vec![];
        for c in covered {
            match joined.last_mut() {
                Some(last) if c.0[1] <= last.1[1] + EPS => {
                    if c.1[1] > last.1[1] {
                        last.1 = c.1;
                    }
                }
                _ => joined.push(c),
            }
        }
        let mut spans = vec![];
        let mut floor = [0.0, 0.0, 0.0];
        for (lo, hi) in joined.iter().map(|c| (c.0, c.1)).chain([([height; 3], [height; 3])]) {
            if lo[1] - floor[1] > EPS {
                spans.push(Span { x0: xa, x1: xb, bottom: [floor[0], floor[2]], top: [lo[0], lo[2]] });
            }
            if hi[1] > floor[1] {
                floor = hi;
            }
        }
        out.push((xa, xb, spans));
    }
    out
}

/// The parts of 1D stretches `a` that aren't in `b`: both lists of (from, to), each in order.
fn left_over(a: &[(f64, f64)], b: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out = vec![];
    for &(lo, hi) in a {
        let mut from = lo;
        for &(c, d) in b.iter().filter(|(c, d)| *d > lo && *c < hi) {
            if c > from {
                out.push((from, c));
            }
            from = from.max(d);
        }
        if hi > from {
            out.push((from, hi));
        }
    }
    out.into_iter().filter(|(a, b)| b - a > 1e-7).collect()
}

/// A wall's box with its face cut into `strips`, as a mesh around the box's own middle: `size` is
/// the box's length, height and thickness. Every edge of a cut has a face of its own through the
/// wall. `uv` gives a corner's texture place from where it is on the box (each way from -0.5 to
/// 0.5, as on a unit cube) and which way its face points.
pub fn cut_box(size: [f64; 3], strips: &Strips, uv: &dyn Fn([f32; 3], [f32; 3]) -> [f32; 2]) -> Slab {
    let (h, t) = (size[1], size[2] / 2.0);
    let mut s = Slab::default();
    let quad = |s: &mut Slab, p: [[f64; 3]; 4], n: [f64; 3]| {
        let at = |p: [f64; 3]| [p[0], p[1] - h / 2.0, p[2]];
        let p = p.map(at);
        let unit = |p: [f64; 3]| [(p[0] / size[0].max(1e-9)) as f32, (p[1] / h.max(1e-9)) as f32, (p[2] / size[2].max(1e-9)) as f32];
        let nf = n.map(|x| x as f32);
        let uvs = p.map(|p| uv(unit(p), nf).map(|x| x as f64));
        let area = |a: [f64; 3], b: [f64; 3], c: [f64; 3]| {
            let (e1, e2) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
            let c = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
            (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt()
        };
        if area(p[0], p[1], p[2]) > 1e-12 {
            s.tri([p[0], p[1], p[2]], [uvs[0], uvs[1], uvs[2]], n);
        }
        if area(p[0], p[2], p[3]) > 1e-12 {
            s.tri([p[0], p[2], p[3]], [uvs[0], uvs[2], uvs[3]], n);
        }
    };
    for (_, _, spans) in strips {
        for sp in spans {
            let (b, tp) = (sp.bottom, sp.top);
            // both faces
            for side in [t, -t] {
                quad(&mut s, [[sp.x0, b[0], side], [sp.x1, b[1], side], [sp.x1, tp[1], side], [sp.x0, tp[0], side]], [0.0, 0.0, side.signum()]);
            }
            // under and over it: the wall's own bottom and top, or the edge of a cut
            for (ys, down) in [(b, true), (tp, false)] {
                let (dx, dy) = (sp.x1 - sp.x0, ys[1] - ys[0]);
                let len = dx.hypot(dy).max(1e-12);
                let n = if down { [dy / len, -dx / len, 0.0] } else { [-dy / len, dx / len, 0.0] };
                quad(&mut s, [[sp.x0, ys[0], -t], [sp.x1, ys[1], -t], [sp.x1, ys[1], t], [sp.x0, ys[0], t]], n);
            }
        }
    }
    // upright edges, where one strip has wall and the next hasn't
    let ends = |spans: &[Span], right: bool| -> Vec<(f64, f64)> { spans.iter().map(|sp| if right { (sp.bottom[1], sp.top[1]) } else { (sp.bottom[0], sp.top[0]) }).collect() };
    for i in 0..=strips.len() {
        let (before, x) = match i.checked_sub(1).map(|j| &strips[j]) {
            Some(st) => (ends(&st.2, true), st.1),
            None => (vec![], strips.first().map_or(0.0, |st| st.0)),
        };
        let after = strips.get(i).map_or(vec![], |st| ends(&st.2, false));
        for (dir, open) in [(1.0, left_over(&before, &after)), (-1.0, left_over(&after, &before))] {
            for (y0, y1) in open {
                quad(&mut s, [[x, y0, -t], [x, y1, -t], [x, y1, t], [x, y0, t]], [dir, 0.0, 0.0]);
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The volume a closed mesh holds, from its triangles.
    fn volume(s: &Slab) -> f64 {
        s.indices
            .chunks(3)
            .map(|t| {
                let [a, b, c] = [0, 1, 2].map(|k| s.positions[t[k] as usize].map(|x| x as f64));
                (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])) / 6.0
            })
            .sum()
    }

    fn solid_area(strips: &Strips) -> f64 {
        strips.iter().flat_map(|s| &s.2).map(|sp| (sp.x1 - sp.x0) * ((sp.top[0] - sp.bottom[0]) + (sp.top[1] - sp.bottom[1])) / 2.0).sum()
    }

    #[test]
    fn a_face_with_no_holes_is_one_strip() {
        let strips = cut_face(4.0, 3.0, &[]);
        assert_eq!(strips, vec![(-2.0, 2.0, vec![Span { x0: -2.0, x1: 2.0, bottom: [0.0, 0.0], top: [3.0, 3.0] }])]);
        let s = cut_box([4.0, 3.0, 0.2], &strips, &|_, _| [0.0, 0.0]);
        assert!((volume(&s) - 4.0 * 3.0 * 0.2).abs() < 1e-6, "{}", volume(&s));
        assert_eq!(s.indices.len(), 12 * 3);
    }

    #[test]
    fn holes_of_any_shape_leave_the_right_wall() {
        // a diamond, a square overlapping it, and a triangle hanging off the top
        let diamond = vec![[0.0, 0.5], [1.0, 1.5], [0.0, 2.5], [-1.0, 1.5]];
        let square = vec![[0.5, 1.0], [1.5, 1.0], [1.5, 2.0], [0.5, 2.0]];
        let off_top = vec![[-1.8, 2.5], [-1.2, 2.5], [-1.5, 3.5]];
        let strips = cut_face(4.0, 3.0, &[diamond.clone(), square, off_top]);
        // the diamond is 2, the square 1 less the eighth it shares with the diamond... worked out
        // by sampling instead
        let mut inside = 0;
        let n = 400;
        for i in 0..n {
            for j in 0..n {
                let p = [-2.0 + 4.0 * (i as f64 + 0.5) / n as f64, 3.0 * (j as f64 + 0.5) / n as f64];
                let holed = contains(&diamond, p) || (0.5..1.5).contains(&p[0]) && (1.0..2.0).contains(&p[1]) || contains(&[[-1.8, 2.5], [-1.2, 2.5], [-1.5, 3.5]], p);
                if !holed {
                    inside += 1;
                }
            }
        }
        let sampled = 12.0 * inside as f64 / (n * n) as f64;
        assert!((solid_area(&strips) - sampled).abs() < 0.02, "{} {}", solid_area(&strips), sampled);
        let s = cut_box([4.0, 3.0, 0.2], &strips, &|_, _| [0.0, 0.0]);
        // closed all round: what it holds is the face left times the thickness
        assert!((volume(&s) - solid_area(&strips) * 0.2).abs() < 1e-6, "{} {}", volume(&s), solid_area(&strips) * 0.2);
        // and every face points out of the wall
        for t in s.indices.chunks(3) {
            let p = [0, 1, 2].map(|k| s.positions[t[k] as usize].map(|x| x as f64));
            let (e1, e2) = ([p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]], [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]]);
            let face = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
            let n = s.normals[t[0] as usize].map(|x| x as f64);
            assert!(face[0] * n[0] + face[1] * n[1] + face[2] * n[2] > 0.0);
        }
    }

    #[test]
    fn a_hole_right_through_from_bottom_to_top_splits_the_wall() {
        let strips = cut_face(4.0, 3.0, &[vec![[-0.5, -1.0], [0.5, -1.0], [0.5, 4.0], [-0.5, 4.0]]]);
        assert!((solid_area(&strips) - 9.0).abs() < 1e-9);
        let s = cut_box([4.0, 3.0, 0.2], &strips, &|_, _| [0.0, 0.0]);
        assert!((volume(&s) - 9.0 * 0.2).abs() < 1e-6);
        // two boxes' worth of faces
        assert_eq!(s.indices.len(), 2 * 12 * 3);
    }

    #[test]
    fn concave_outlines_are_cut_into_the_right_triangles() {
        // an L, both ways round, with a corner in a straight line on one side
        let l = vec![[0.0, 0.0], [2.0, 0.0], [4.0, 0.0], [4.0, 2.0], [2.0, 2.0], [2.0, 4.0], [0.0, 4.0]];
        for pts in [l.clone(), l.iter().rev().copied().collect()] {
            let t = triangles(&pts).unwrap();
            let area: f64 = t.iter().map(|t| signed_area(&[pts[t[0]], pts[t[1]], pts[t[2]]]).abs()).sum();
            assert!((area - 2.0 * 12.0).abs() < 1e-9, "{}", area);
        }
        assert!(triangles(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]).is_none());
        assert!(contains(&l, [1.0, 3.0]) && !contains(&l, [3.0, 3.0]));
    }

    #[test]
    fn slabs_face_outwards() {
        let s = slab(&[[0.0, 0.0], [0.0, 2.0], [3.0, 2.0], [3.0, 0.0]], 1.0, 0.5, 1.0, false).unwrap();
        // every triangle's corners go round its own normal the right way
        for t in s.indices.chunks(3) {
            let p = [0, 1, 2].map(|k| s.positions[t[k] as usize]);
            let (e1, e2) = ([p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]], [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]]);
            let face = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
            let n = s.normals[t[0] as usize];
            assert!(face[0] * n[0] + face[1] * n[1] + face[2] * n[2] > 0.0);
            // and the normal points away from the middle
            let mid = [(p[0][0] + p[1][0] + p[2][0]) / 3.0 - 1.5, (p[0][1] + p[1][1] + p[2][1]) / 3.0 - 1.25, (p[0][2] + p[1][2] + p[2][2]) / 3.0 - 1.0];
            assert!(mid[0] * n[0] + mid[1] * n[1] + mid[2] * n[2] > 0.0);
        }
        // 2 triangles top, 2 bottom, 2 for each of 4 sides
        assert_eq!(s.indices.len(), 12 * 3);
    }

    #[test]
    fn rooms_are_found_and_spurs_left_out() {
        // two rooms side by side sharing a wall, and a wall sticking into the left one
        let at: HashMap<u64, P> = [(1, [0.0, 0.0]), (2, [4.0, 0.0]), (3, [8.0, 0.0]), (4, [8.0, 4.0]), (5, [4.0, 4.0]), (6, [0.0, 4.0]), (7, [2.0, 2.0])].into();
        let walls = [(1, 2), (2, 3), (3, 4), (4, 5), (5, 6), (6, 1), (2, 5), (1, 7)];
        let mut links: HashMap<u64, Vec<u64>> = HashMap::new();
        for (a, b) in walls {
            links.entry(a).or_default().push(b);
            links.entry(b).or_default().push(a);
        }
        let found = rooms(&links, &|v| at.get(&v).copied());
        assert_eq!(found.len(), 2, "{:?}", found);
        let mut sets: Vec<Vec<u64>> = found.iter().map(|r| {
            let mut r = r.clone();
            r.sort();
            r
        }).collect();
        sets.sort();
        assert_eq!(sets, vec![vec![1, 2, 5, 6], vec![2, 3, 4, 5]]);
    }
}
