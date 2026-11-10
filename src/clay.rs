//! Clay: a model sculpted with brushes. It's a skin of triangles that grows new ones wherever
//! it's stretched, so pulling a ball out into a spike never runs out of surface to shape.
//!
//! Every brush works the same way as the terrain brush: all of its strength in the middle,
//! falling away smoothly to none at its edge. Mirrors and turning copies repeat each touch round
//! the model's middle, and a mask holds still whatever it's painted over.
use std::collections::HashMap;

pub type V = [f32; 3];
/// A turn or a mirror about the model's middle, as three rows.
pub type Turn = [V; 3];

const SAME: Turn = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
/// The most triangles a model can grow to.
pub const MAX_TRIANGLES: usize = 1_500_000;
/// What a model file starts with.
const MAGIC: &[u8] = b"EZAMODEL1\n";

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: V, s: f32) -> V {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn len(a: V) -> f32 {
    dot(a, a).sqrt()
}
fn unit(a: V) -> V {
    let l = len(a);
    if l > 1e-12 { mul(a, 1.0 / l) } else { [0.0, 1.0, 0.0] }
}
pub fn turned(t: &Turn, v: V) -> V {
    [dot(t[0], v), dot(t[1], v), dot(t[2], v)]
}
fn times(a: &Turn, b: &Turn) -> Turn {
    let col = |j: usize| [b[0][j], b[1][j], b[2][j]];
    [0, 1, 2].map(|i| [dot(a[i], col(0)), dot(a[i], col(1)), dot(a[i], col(2))])
}

/// How much of a brush's strength lands `r` of the way from its middle to its edge.
pub fn falloff(r: f32) -> f32 {
    if r >= 1.0 { 0.0 } else { 0.5 * (1.0 + (std::f32::consts::PI * r).cos()) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    /// drags the clay under the brush along with the pointer
    Move,
    /// builds clay up while held
    Clay,
    Smooth,
    /// cuts a sharp crease, pinching the clay in toward it
    Crease,
    Flatten,
    /// paints what the other brushes leave alone
    Mask,
}

impl Tool {
    pub const ALL: [Tool; 6] = [Tool::Move, Tool::Clay, Tool::Smooth, Tool::Crease, Tool::Flatten, Tool::Mask];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Move => "Move",
            Tool::Clay => "Clay",
            Tool::Smooth => "Smooth",
            Tool::Crease => "Crease",
            Tool::Flatten => "Flatten",
            Tool::Mask => "Mask",
        }
    }
}

/// A brush: how many meters across, how strong from 0 to 1, and how long a triangle's side can
/// get, in meters, before it's split in two.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Brush {
    pub tool: Tool,
    pub size: f32,
    pub strength: f32,
    pub detail: f32,
}

impl Default for Brush {
    fn default() -> Brush {
        Brush { tool: Tool::Clay, size: 0.3, strength: 0.5, detail: 0.04 }
    }
}

/// Where each touch is repeated: mirrored left to right, top to bottom, and in copies turned
/// evenly round the upright axis (1 is no copies).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Symmetry {
    pub x: bool,
    pub y: bool,
    pub radial: u32,
}

impl Default for Symmetry {
    fn default() -> Symmetry {
        Symmetry { x: false, y: false, radial: 1 }
    }
}

impl Symmetry {
    /// Every place a touch lands, the touch itself first.
    pub fn copies(&self) -> Vec<Turn> {
        let mut out = vec![SAME];
        if self.x {
            let flip: Turn = [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            out.extend(out.clone().iter().map(|t| times(&flip, t)));
        }
        if self.y {
            let flip: Turn = [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]];
            out.extend(out.clone().iter().map(|t| times(&flip, t)));
        }
        let first = out.clone();
        for k in 1..self.radial.max(1) {
            let a = k as f32 / self.radial as f32 * std::f32::consts::TAU;
            let (s, c) = a.sin_cos();
            let spin: Turn = [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]];
            out.extend(first.iter().map(|t| times(&spin, t)));
        }
        out
    }
}

/// A model: its corners, its triangles (each three corners, counter-clockwise seen from outside)
/// and how masked each corner is, from 0 to 1.
#[derive(Clone, Debug)]
pub struct Clay {
    pub pos: Vec<V>,
    pub tris: Vec<[u32; 3]>,
    pub mask: Vec<f32>,
    /// which way the surface faces at each corner
    pub normals: Vec<V>,
    /// the triangles at each corner
    around: Vec<Vec<u32>>,
}

impl PartialEq for Clay {
    fn eq(&self, other: &Clay) -> bool {
        self.pos == other.pos && self.tris == other.tris && self.mask == other.mask
    }
}

/// Clay held by the Move brush: where everything was when it was grabbed, and how firmly each
/// copy of the brush holds each corner.
pub struct Grab {
    rest: Vec<V>,
    parts: Vec<(Turn, HashMap<u32, f32>)>,
}

impl Clay {
    fn built(pos: Vec<V>, tris: Vec<[u32; 3]>, mask: Vec<f32>) -> Clay {
        let mut around = vec![vec![]; pos.len()];
        for (i, t) in tris.iter().enumerate() {
            for v in t {
                around[*v as usize].push(i as u32);
            }
        }
        let mut c = Clay { normals: vec![[0.0, 1.0, 0.0]; pos.len()], pos, tris, mask, around };
        c.face(0..c.pos.len() as u32);
        c
    }

    /// A ball to start from, `radius` meters, its triangles halved `steps` times from a
    /// twenty-sided one.
    pub fn ball(radius: f32, steps: u32) -> Clay {
        let t = (1.0 + 5.0f32.sqrt()) / 2.0;
        let mut pos: Vec<V> = [
            [-1.0, t, 0.0], [1.0, t, 0.0], [-1.0, -t, 0.0], [1.0, -t, 0.0], [0.0, -1.0, t], [0.0, 1.0, t],
            [0.0, -1.0, -t], [0.0, 1.0, -t], [t, 0.0, -1.0], [t, 0.0, 1.0], [-t, 0.0, -1.0], [-t, 0.0, 1.0],
        ].iter().map(|p| unit(*p)).collect();
        let mut tris: Vec<[u32; 3]> = vec![
            [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
            [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
        ];
        for _ in 0..steps {
            let mut mids: HashMap<(u32, u32), u32> = HashMap::new();
            let mut mid = |a: u32, b: u32, pos: &mut Vec<V>| {
                *mids.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    pos.push(unit(add(pos[a as usize], pos[b as usize])));
                    pos.len() as u32 - 1
                })
            };
            let mut next = Vec::with_capacity(tris.len() * 4);
            for [a, b, c] in tris {
                let (ab, bc, ca) = (mid(a, b, &mut pos), mid(b, c, &mut pos), mid(c, a, &mut pos));
                next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
            }
            tris = next;
        }
        let pos: Vec<V> = pos.into_iter().map(|p| mul(p, radius)).collect();
        let mask = vec![0.0; pos.len()];
        Clay::built(pos, tris, mask)
    }

    /// Works out again which way the surface faces at these corners.
    fn face(&mut self, corners: impl IntoIterator<Item = u32>) {
        for v in corners {
            let mut n = [0.0; 3];
            for t in &self.around[v as usize] {
                let [a, b, c] = self.tris[*t as usize].map(|i| self.pos[i as usize]);
                // twice the triangle's area long, so big triangles count for more
                n = add(n, cross(sub(b, a), sub(c, a)));
            }
            self.normals[v as usize] = unit(n);
        }
    }

    /// The corners within `r` meters of a spot, each with how much of the brush lands on it.
    /// Masked corners get less, unless it's the mask being painted.
    fn reach(&self, at: V, r: f32, masked: bool) -> Vec<(u32, f32)> {
        let rr = r * r;
        let mut out = vec![];
        for (i, p) in self.pos.iter().enumerate() {
            let d = sub(*p, at);
            let dd = dot(d, d);
            if dd < rr {
                let w = falloff(dd.sqrt() / r) * if masked { 1.0 - self.mask[i] } else { 1.0 };
                if w > 0.0 {
                    out.push((i as u32, w));
                }
            }
        }
        out
    }

    /// Where a line of sight first meets the model: the spot, and how far along the line.
    pub fn hit(&self, from: V, dir: V) -> Option<(V, f32)> {
        let dir = unit(dir);
        let mut best: Option<f32> = None;
        for t in &self.tris {
            let [a, b, c] = t.map(|i| self.pos[i as usize]);
            let (e1, e2) = (sub(b, a), sub(c, a));
            let p = cross(dir, e2);
            let det = dot(e1, p);
            if det.abs() < 1e-12 {
                continue;
            }
            let inv = 1.0 / det;
            let s = sub(from, a);
            let u = dot(s, p) * inv;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = cross(s, e1);
            let v = dot(dir, q) * inv;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let along = dot(e2, q) * inv;
            if along > 1e-6 && best.is_none_or(|b| along < b) {
                best = Some(along);
            }
        }
        best.map(|t| (add(from, mul(dir, t)), t))
    }

    /// One touch of a brush held for `seconds` at a spot on the model, repeated wherever the
    /// symmetry says. `other_way` digs where the brush would build, and rubs the mask out.
    pub fn dab(&mut self, b: &Brush, sym: &Symmetry, at: V, seconds: f32, other_way: bool) {
        let r = b.size / 2.0;
        let sign = if other_way { -1.0 } else { 1.0 };
        // how far the middle of the brush moves the clay this touch
        let step = b.strength * b.size * seconds;
        // how much of the way smoothing and flattening go
        let ease = |w: f32| (w * b.strength * seconds * 12.0).min(1.0);
        for turn in sym.copies() {
            let c = turned(&turn, at);
            let set = self.reach(c, r, b.tool != Tool::Mask);
            if set.is_empty() {
                continue;
            }
            let facing = unit(set.iter().fold([0.0; 3], |n, (v, w)| add(n, mul(self.normals[*v as usize], *w))));
            match b.tool {
                // dragged, not held
                Tool::Move => {}
                Tool::Clay => {
                    for (v, w) in &set {
                        self.pos[*v as usize] = add(self.pos[*v as usize], mul(facing, step * w * sign));
                    }
                }
                Tool::Smooth => {
                    let to: Vec<V> = set.iter().map(|(v, _)| self.middle_of_neighbours(*v)).collect();
                    for ((v, w), to) in set.iter().zip(to) {
                        let p = self.pos[*v as usize];
                        self.pos[*v as usize] = add(p, mul(sub(to, p), ease(*w)));
                    }
                }
                Tool::Crease => {
                    for (v, w) in &set {
                        let p = self.pos[*v as usize];
                        // in along the middle, sharply, and the clay beside it drawn toward it
                        let off = sub(p, c);
                        let across = sub(off, mul(facing, dot(off, facing)));
                        let pinch = (w * b.strength * seconds * 3.0).min(0.5);
                        self.pos[*v as usize] = sub(sub(p, mul(facing, step * w * w * sign)), mul(across, pinch));
                    }
                }
                Tool::Flatten => {
                    let total: f32 = set.iter().map(|(_, w)| w).sum();
                    let middle = mul(set.iter().fold([0.0; 3], |m, (v, w)| add(m, mul(self.pos[*v as usize], *w))), 1.0 / total);
                    for (v, w) in &set {
                        let p = self.pos[*v as usize];
                        let above = dot(sub(p, middle), facing);
                        self.pos[*v as usize] = sub(p, mul(facing, above * ease(*w)));
                    }
                }
                Tool::Mask => {
                    for (v, w) in &set {
                        let m = &mut self.mask[*v as usize];
                        *m = (*m + sign * w * b.strength * seconds * 8.0).clamp(0.0, 1.0);
                    }
                    continue;
                }
            }
            let touched: Vec<u32> = set.iter().map(|(v, _)| *v).collect();
            self.settle(&touched, b.detail);
        }
    }

    /// The middle of the corners joined to a corner.
    fn middle_of_neighbours(&self, v: u32) -> V {
        let (mut sum, mut n) = ([0.0; 3], 0.0);
        for t in &self.around[v as usize] {
            for i in self.tris[*t as usize] {
                if i != v {
                    sum = add(sum, self.pos[i as usize]);
                    n += 1.0;
                }
            }
        }
        if n > 0.0 { mul(sum, 1.0 / n) } else { self.pos[v as usize] }
    }

    /// After corners have moved: splits the triangles that got stretched, and works out the way
    /// the surface faces round there again. Says which corners are new, each with the two it
    /// was put between.
    fn settle(&mut self, moved: &[u32], detail: f32) -> Vec<(u32, u32, u32)> {
        let made = self.refine(moved, detail);
        let mut redo: Vec<u32> = moved.iter().copied().chain(made.iter().map(|m| m.0)).collect();
        // the corners joined to them lean a new way too
        let mut ring = vec![];
        for v in &redo {
            for t in &self.around[*v as usize] {
                ring.extend(self.tris[*t as usize]);
            }
        }
        redo.extend(ring);
        redo.sort_unstable();
        redo.dedup();
        self.face(redo);
        made
    }

    /// Splits every side longer than `detail` among the triangles at these corners, and the
    /// ones that makes, until none is.
    fn refine(&mut self, corners: &[u32], detail: f32) -> Vec<(u32, u32, u32)> {
        let limit = detail.max(1e-3).powi(2);
        let mut work: Vec<u32> = corners.iter().flat_map(|v| self.around[*v as usize].iter().copied()).collect();
        work.sort_unstable();
        work.dedup();
        let mut made = vec![];
        while let Some(t) = work.pop() {
            if self.tris.len() >= MAX_TRIANGLES {
                break;
            }
            let tri = self.tris[t as usize];
            let side = |i: usize| {
                let d = sub(self.pos[tri[i] as usize], self.pos[tri[(i + 1) % 3] as usize]);
                dot(d, d)
            };
            let longest = (0..3).max_by(|a, b| side(*a).total_cmp(&side(*b))).unwrap_or(0);
            if side(longest) <= limit {
                continue;
            }
            let (a, b) = (tri[longest], tri[(longest + 1) % 3]);
            let m = self.pos.len() as u32;
            self.pos.push(mul(add(self.pos[a as usize], self.pos[b as usize]), 0.5));
            self.mask.push((self.mask[a as usize] + self.mask[b as usize]) / 2.0);
            self.normals.push(unit(add(self.normals[a as usize], self.normals[b as usize])));
            self.around.push(vec![]);
            // each triangle on that side becomes two, turned the same way round
            let shared: Vec<u32> = self.around[a as usize].iter().copied().filter(|t| self.tris[*t as usize].contains(&b)).collect();
            for t in shared {
                let old = self.tris[t as usize];
                let other = old.into_iter().find(|v| *v != a && *v != b).unwrap_or(a);
                let new = self.tris.len() as u32;
                self.tris[t as usize] = old.map(|v| if v == b { m } else { v });
                self.tris.push(old.map(|v| if v == a { m } else { v }));
                self.around[b as usize].retain(|x| *x != t);
                self.around[b as usize].push(new);
                self.around[other as usize].push(new);
                self.around[m as usize].extend([t, new]);
                work.extend([t, new]);
            }
            made.push((m, a, b));
        }
        made
    }

    /// Takes hold of the clay under the Move brush, and under its copies.
    pub fn grab(&self, b: &Brush, sym: &Symmetry, at: V) -> Grab {
        let parts = sym.copies().into_iter().map(|turn| {
            let held = self.reach(turned(&turn, at), b.size / 2.0, true).into_iter().collect();
            (turn, held)
        }).collect();
        Grab { rest: self.pos.clone(), parts }
    }

    /// Drags held clay `by` meters from where it was grabbed, each copy its own way. Where two
    /// copies hold the same clay, as on a mirror's line, it goes the way they agree on.
    pub fn pull(&mut self, g: &mut Grab, by: V, detail: f32) {
        let mut moves: HashMap<u32, (V, f32)> = HashMap::new();
        for (turn, held) in &g.parts {
            let d = turned(turn, by);
            for (v, w) in held {
                let m = moves.entry(*v).or_insert(([0.0; 3], 0.0));
                *m = (add(m.0, mul(d, *w)), m.1 + w);
            }
        }
        let mut moved = Vec::with_capacity(moves.len());
        for (v, (d, total)) in moves {
            self.pos[v as usize] = add(g.rest[v as usize], mul(d, 1.0 / total.max(1.0)));
            moved.push(v);
        }
        moved.sort_unstable();
        // new clay between two held corners is held too, as firmly as they are between them
        for (m, a, b) in self.settle(&moved, detail) {
            let rest = mul(add(g.rest[a as usize], g.rest[b as usize]), 0.5);
            g.rest.push(rest);
            for (_, held) in &mut g.parts {
                let w = (held.get(&a).copied().unwrap_or(0.0) + held.get(&b).copied().unwrap_or(0.0)) / 2.0;
                if w > 0.0 {
                    held.insert(m, w);
                }
            }
        }
    }

    pub fn clear_mask(&mut self) {
        self.mask.iter_mut().for_each(|m| *m = 0.0);
    }

    pub fn invert_mask(&mut self) {
        self.mask.iter_mut().for_each(|m| *m = 1.0 - *m);
    }

    /// The smallest box round the model: its low and high corners.
    pub fn bounds(&self) -> (V, V) {
        self.pos.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(lo, hi), p| ([0, 1, 2].map(|i| lo[i].min(p[i])), [0, 1, 2].map(|i| hi[i].max(p[i]))))
    }

    /// The model as a file's bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(MAGIC.len() + 8 + self.pos.len() * 13 + self.tris.len() * 12);
        out.extend(MAGIC);
        out.extend((self.pos.len() as u32).to_le_bytes());
        out.extend((self.tris.len() as u32).to_le_bytes());
        for p in &self.pos {
            p.iter().for_each(|x| out.extend(x.to_le_bytes()));
        }
        for t in &self.tris {
            t.iter().for_each(|i| out.extend(i.to_le_bytes()));
        }
        out.extend(self.mask.iter().map(|m| (m.clamp(0.0, 1.0) * 255.0).round() as u8));
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Clay, String> {
        let damaged = || "the model is damaged".to_string();
        let body = bytes.strip_prefix(MAGIC).ok_or("this isn't an Eza model")?;
        let word = |at: usize| body.get(at..at + 4).map(|b| [b[0], b[1], b[2], b[3]]).ok_or_else(damaged);
        let (corners, triangles) = (u32::from_le_bytes(word(0)?) as usize, u32::from_le_bytes(word(4)?) as usize);
        if triangles > MAX_TRIANGLES * 2 || body.len() != 8 + corners * 13 + triangles * 12 {
            return Err(damaged());
        }
        let mut at = 8;
        let mut pos = Vec::with_capacity(corners);
        for _ in 0..corners {
            let p = [f32::from_le_bytes(word(at)?), f32::from_le_bytes(word(at + 4)?), f32::from_le_bytes(word(at + 8)?)];
            if p.iter().any(|x| !x.is_finite()) {
                return Err(damaged());
            }
            pos.push(p);
            at += 12;
        }
        let mut tris = Vec::with_capacity(triangles);
        for _ in 0..triangles {
            let t = [u32::from_le_bytes(word(at)?), u32::from_le_bytes(word(at + 4)?), u32::from_le_bytes(word(at + 8)?)];
            if t.iter().any(|i| *i as usize >= corners) {
                return Err(damaged());
            }
            tris.push(t);
            at += 12;
        }
        let mask = body[at..].iter().map(|m| *m as f32 / 255.0).collect();
        Ok(Clay::built(pos, tris, mask))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every side of every triangle is shared with exactly one other, going the other way.
    fn sealed(c: &Clay) -> bool {
        let mut sides: HashMap<(u32, u32), i32> = HashMap::new();
        for [a, b, d] in &c.tris {
            for (p, q) in [(*a, *b), (*b, *d), (*d, *a)] {
                *sides.entry((p, q)).or_default() += 1;
            }
        }
        sides.iter().all(|((p, q), n)| *n == 1 && sides.get(&(*q, *p)) == Some(&1))
    }

    fn longest_side(c: &Clay) -> f32 {
        c.tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).map(|(a, b)| len(sub(c.pos[a as usize], c.pos[b as usize]))).fold(0.0, f32::max)
    }

    fn top(c: &Clay) -> f32 {
        c.pos.iter().map(|p| p[1]).fold(f32::MIN, f32::max)
    }

    #[test]
    fn a_ball_is_sealed_and_round() {
        let c = Clay::ball(0.5, 3);
        assert_eq!(c.tris.len(), 20 * 64);
        assert!(sealed(&c));
        assert!(c.pos.iter().all(|p| (len(*p) - 0.5).abs() < 1e-5));
        // facing outward everywhere
        assert!(c.pos.iter().zip(&c.normals).all(|(p, n)| dot(unit(*p), *n) > 0.99));
        let (at, far) = c.hit([0.0, 0.0, 3.0], [0.0, 0.0, -1.0]).unwrap();
        assert!((at[2] - 0.5).abs() < 0.01 && (far - 2.5).abs() < 0.01);
        assert!(c.hit([0.0, 2.0, 3.0], [0.0, 0.0, -1.0]).is_none());
    }

    #[test]
    fn clay_builds_up_under_the_brush_and_digs_the_other_way() {
        let mut c = Clay::ball(0.5, 4);
        let b = Brush::default();
        c.dab(&b, &Symmetry::default(), [0.0, 0.5, 0.0], 1.0, false);
        // half strength, 0.3 m across, one second: 0.15 m up in the middle
        assert!((top(&c) - 0.65).abs() < 0.01, "{}", top(&c));
        // the far side is left alone
        assert!(c.pos.iter().map(|p| p[1]).fold(f32::MAX, f32::min) > -0.501);
        assert!(sealed(&c));
        let mut c = Clay::ball(0.5, 4);
        c.dab(&b, &Symmetry::default(), [0.0, 0.5, 0.0], 1.0, true);
        assert!(c.hit([0.0, 2.0, 0.0], [0.0, -1.0, 0.0]).unwrap().0[1] < 0.4);
    }

    #[test]
    fn a_touch_is_repeated_by_mirrors_and_turning_copies() {
        let side = |c: &Clay, x: f32| c.hit([x * 3.0, 0.0, 0.0], [-x, 0.0, 0.0]).unwrap().0[0].abs();
        let mut c = Clay::ball(0.5, 4);
        c.dab(&Brush::default(), &Symmetry { x: true, ..Symmetry::default() }, [0.5, 0.0, 0.0], 1.0, false);
        assert!(side(&c, 1.0) > 0.6 && (side(&c, 1.0) - side(&c, -1.0)).abs() < 1e-3);
        // without the mirror, only the side touched
        let mut c = Clay::ball(0.5, 4);
        c.dab(&Brush::default(), &Symmetry::default(), [0.5, 0.0, 0.0], 1.0, false);
        assert!(side(&c, 1.0) > 0.6 && side(&c, -1.0) < 0.51);
        // four copies round the upright axis reach front and back as well
        let mut c = Clay::ball(0.5, 4);
        c.dab(&Brush::default(), &Symmetry { radial: 4, ..Symmetry::default() }, [0.5, 0.0, 0.0], 1.0, false);
        let front = c.hit([0.0, 0.0, 3.0], [0.0, 0.0, -1.0]).unwrap().0[2];
        assert!(side(&c, -1.0) > 0.6 && front > 0.6);
        assert_eq!(Symmetry { x: true, y: true, radial: 3 }.copies().len(), 12);
    }

    #[test]
    fn pulling_clay_out_makes_more_of_it() {
        let mut c = Clay::ball(0.5, 5);
        let b = Brush { tool: Tool::Move, ..Brush::default() };
        let before = c.tris.len();
        let peak = c.pos.iter().copied().max_by(|p, q| p[1].total_cmp(&q[1])).unwrap();
        let mut g = c.grab(&b, &Symmetry::default(), peak);
        // dragged out a little at a time, the way a pointer does
        for i in 1..=20 {
            c.pull(&mut g, [0.0, i as f32 * 0.05, 0.0], b.detail);
        }
        assert!((top(&c) - (peak[1] + 1.0)).abs() < 1e-4, "{}", top(&c));
        assert!(c.tris.len() > before + 1000, "{} from {}", c.tris.len(), before);
        // no side on the spike is left longer than the brush allows, and it has no holes
        assert!(longest_side(&c) <= b.detail.max(0.045) + 1e-4, "{}", longest_side(&c));
        assert!(sealed(&c));
        assert_eq!(c.pos.len(), c.mask.len());
        // dragged back, the clay goes back where it was
        c.pull(&mut g, [0.0; 3], b.detail);
        assert!((top(&c) - peak[1]).abs() < 1e-3);
    }

    #[test]
    fn a_mirrored_pull_stays_on_the_mirrors_line() {
        let mut c = Clay::ball(0.5, 4);
        let b = Brush { tool: Tool::Move, ..Brush::default() };
        let sym = Symmetry { x: true, ..Symmetry::default() };
        let mut g = c.grab(&b, &sym, [0.0, 0.5, 0.0]);
        c.pull(&mut g, [0.3, 0.3, 0.0], b.detail);
        // the top went up, and not off to one side
        let peak = c.pos.iter().copied().max_by(|p, q| p[1].total_cmp(&q[1])).unwrap();
        assert!(peak[1] > 0.7 && peak[0].abs() < 1e-4, "{:?}", peak);
    }

    #[test]
    fn masked_clay_stays_put() {
        let mut c = Clay::ball(0.5, 4);
        let mask = Brush { tool: Tool::Mask, strength: 1.0, ..Brush::default() };
        c.dab(&mask, &Symmetry::default(), [0.0, 0.5, 0.0], 1.0, false);
        c.dab(&Brush::default(), &Symmetry::default(), [0.0, 0.5, 0.0], 1.0, false);
        assert!(top(&c) < 0.51, "{}", top(&c));
        // rubbed out, or cleared, it moves again
        c.dab(&mask, &Symmetry::default(), [0.0, 0.5, 0.0], 1.0, true);
        c.dab(&Brush::default(), &Symmetry::default(), [0.0, 0.5, 0.0], 1.0, false);
        assert!(top(&c) > 0.6);
        c.clear_mask();
        assert!(c.mask.iter().all(|m| *m == 0.0));
        c.invert_mask();
        assert!(c.mask.iter().all(|m| *m == 1.0));
    }

    #[test]
    fn smoothing_flattening_and_creasing() {
        let bump = || {
            let mut c = Clay::ball(0.5, 4);
            c.dab(&Brush { size: 0.15, ..Brush::default() }, &Symmetry::default(), [0.0, 0.5, 0.0], 2.0, false);
            c
        };
        let (mut smooth, mut flat) = (bump(), bump());
        let was = top(&smooth);
        smooth.dab(&Brush { tool: Tool::Smooth, ..Brush::default() }, &Symmetry::default(), [0.0, was, 0.0], 0.5, false);
        assert!(top(&smooth) < was - 0.01);
        flat.dab(&Brush { tool: Tool::Flatten, ..Brush::default() }, &Symmetry::default(), [0.0, was, 0.0], 2.0, false);
        assert!(top(&flat) < was - 0.01);
        // a crease goes in
        let mut c = Clay::ball(0.5, 4);
        c.dab(&Brush { tool: Tool::Crease, ..Brush::default() }, &Symmetry::default(), [0.0, 0.5, 0.0], 1.0, false);
        assert!(c.hit([0.0, 2.0, 0.0], [0.0, -1.0, 0.0]).unwrap().0[1] < 0.45);
        assert!(sealed(&c));
    }

    #[test]
    fn a_model_is_read_back_the_same() {
        let mut c = Clay::ball(0.5, 3);
        c.dab(&Brush::default(), &Symmetry::default(), [0.0, 0.5, 0.0], 1.0, false);
        c.dab(&Brush { tool: Tool::Mask, ..Brush::default() }, &Symmetry::default(), [0.5, 0.0, 0.0], 0.1, false);
        let back = Clay::from_bytes(&c.to_bytes()).unwrap();
        assert_eq!(back.pos, c.pos);
        assert_eq!(back.tris, c.tris);
        assert!(back.mask.iter().zip(&c.mask).all(|(a, b)| (a - b).abs() < 0.003));
        assert!(Clay::from_bytes(b"something else").is_err());
        let mut cut = c.to_bytes();
        cut.truncate(cut.len() - 5);
        assert!(Clay::from_bytes(&cut).is_err());
    }
}
