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

#[cfg(test)]
mod tests {
    use super::*;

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
