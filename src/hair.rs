//! EZ Hair: hair as strands. Every strand is a short run of points, its root fixed to the head
//! and the rest free; the points of every strand are kept end to end in flat lists. A strand
//! has two shapes: the way it was styled (`rest`, in the head's own space), and where it is
//! right now (`pos`), which is moved each step by gravity and wind, kept the same length, drawn
//! back toward its style, and pushed out of the head. The strands here are the ones that are
//! moved; every one of them leads dozens of fine hairs, which the graphics card draws round it
//! (`packed` is what it's given to draw them from).
use crate::clay::{falloff, Clay, V};

/// How many points a strand has, its root among them.
pub const POINTS: usize = 8;
pub const MAX_STRANDS: usize = 20_000;
pub const MIN_LENGTH: f32 = 0.02;
pub const MAX_LENGTH: f32 = 3.0;
/// How hard things fall. Heads here are big, so it's more than the world's, to move the same.
const GRAVITY: f32 = 30.0;
pub const STEP: f32 = 1.0 / 60.0;
/// How far off the head hair is kept, and how much further the outermost layers of it are:
/// strands lie over one another, which is what gives a head of hair its body.
const SKIN: f32 = 0.012;
const BODY: f32 = 0.16;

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
fn mix(a: V, b: V, t: f32) -> V {
    add(a, mul(sub(b, a), t))
}
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A number from 0 up to 1 that's always the same for the same two numbers in.
fn chance(seed: u32, k: u32) -> f32 {
    let mut x = seed ^ k.wrapping_mul(0x9E37_79B9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / 16_777_216.0
}

/// The kinds of hair. Coily hair is its own kind: its strands are coils to begin with, that
/// lock together into thicker coils further from the head.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Straight,
    Wavy,
    Curly,
    Coily,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Straight, Kind::Wavy, Kind::Curly, Kind::Coily];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Straight => "Straight",
            Kind::Wavy => "Wavy",
            Kind::Curly => "Curly",
            Kind::Coily => "Coily",
        }
    }

    /// How well this kind of hair holds its shape, to begin with.
    pub fn hold(self) -> f32 {
        match self {
            Kind::Straight => 0.25,
            Kind::Wavy => 0.3,
            Kind::Curly => 0.5,
            Kind::Coily => 0.85,
        }
    }
}

/// What a head of hair is like: everything the hair tool's panel sets.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub kind: Kind,
    /// how long newly grown strands are, in meters
    pub length: f32,
    /// 0 to 1: how close together strands grow
    pub density: f32,
    /// how thick each hair is, in meters
    pub width: f32,
    /// 0 to 1: how firmly hair goes back to the way it was styled
    pub hold: f32,
    /// 0 to 1: how much pigment the hair has, from none (white) to so much it's black
    pub melanin: f32,
    /// 0 to 1: how much of that pigment is the red kind (pheomelanin) rather than the brown-black
    /// kind (eumelanin)
    pub redness: f32,
    /// a dye's color, sRGB 0 to 1: white is no dye
    pub dye: [f32; 3],
    /// 0 to 1: how oily the hair is, most of all near the scalp, where the oil comes from
    pub oiliness: f32,
    /// 0 to 1: how worn the hair's scales are, most of all toward its ends
    pub damage: f32,
    /// coily hair only, 0 to 1: tighter coils are narrower
    pub tightness: f32,
    /// coily hair only, 0 to 1: how many hairs skip out of their coil
    pub frizz: f32,
}

impl Default for Style {
    fn default() -> Style {
        Style { kind: Kind::Wavy, length: 1.1, density: 0.8, width: 0.002, hold: Kind::Wavy.hold(), melanin: 0.94, redness: 0.25, dye: [1.0; 3], oiliness: 0.25, damage: 0.2, tightness: 0.6, frizz: 0.3 }
    }
}

/// Hair colors to start from: a name, then melanin, redness and dye.
pub const PRESETS: [(&str, f32, f32, [f32; 3]); 13] = [
    ("Black", 0.98, 0.1, [1.0; 3]),
    ("Dark Brown", 0.94, 0.25, [1.0; 3]),
    ("Brown", 0.82, 0.3, [1.0; 3]),
    ("Auburn", 0.7, 0.7, [1.0; 3]),
    ("Red", 0.55, 0.95, [1.0; 3]),
    ("Strawberry Blonde", 0.35, 0.75, [1.0; 3]),
    ("Blonde", 0.3, 0.35, [1.0; 3]),
    ("Platinum", 0.1, 0.2, [1.0; 3]),
    ("Grey", 0.15, 0.0, [0.8, 0.8, 0.82]),
    ("White", 0.0, 0.0, [1.0; 3]),
    ("Blue", 0.1, 0.1, [0.15, 0.35, 0.9]),
    ("Pink", 0.1, 0.5, [0.95, 0.45, 0.7]),
    ("Green", 0.1, 0.1, [0.2, 0.75, 0.4]),
];

/// How strongly each kind of melanin soaks up red, green and blue light.
const EUMELANIN: [f32; 3] = [0.506, 0.841, 1.653];
const PHEOMELANIN: [f32; 3] = [0.343, 0.733, 1.924];

impl Style {
    /// How strongly the inside of a hair soaks up red, green and blue light going through it:
    /// EumelaninColor * Melanin + PheomelaninColor * MelaninRedness, and the dye on top.
    pub fn absorption(&self) -> [f32; 3] {
        let amount = -(1.0 - self.melanin.clamp(0.0, 0.995)).ln();
        let (eu, pheo) = (amount * (1.0 - self.redness.clamp(0.0, 1.0)), amount * self.redness.clamp(0.0, 1.0));
        // a dye soaks up what a hair of its color would: one whose density (the square root of
        // how strongly it soaks light up) makes it that color, exp(-3 density)
        // (the dye's color is sRGB, as it's picked; the light it lets through isn't)
        let linear = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        std::array::from_fn(|i| eu * EUMELANIN[i] + pheo * PHEOMELANIN[i] + (linear(self.dye[i].clamp(0.0, 1.0)).max(1e-3).ln() / 3.0).powi(2))
    }

    /// The preset these colors are, if they're one.
    pub fn preset(&self) -> Option<usize> {
        PRESETS.iter().position(|(_, m, r, d)| (self.melanin - m).abs() < 1e-3 && (self.redness - r).abs() < 1e-3 && (0..3).all(|i| (self.dye[i] - d[i]).abs() < 2e-3))
    }

    /// How far apart strands' roots are.
    pub fn spacing(&self) -> f32 {
        0.06 + (0.02 - 0.06) * self.density.clamp(0.0, 1.0)
    }

    /// How far a coil's hair is from the middle of the coil.
    pub fn coil_radius(&self) -> f32 {
        0.05 + (0.012 - 0.05) * self.tightness.clamp(0.0, 1.0)
    }
}

/// A rod with round ends that hair can't go into: its two ends and how thick it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Capsule {
    pub a: V,
    pub b: V,
    pub r: f32,
}

impl Capsule {
    fn push(&self, p: V, margin: f32) -> Option<V> {
        let ab = sub(self.b, self.a);
        let along = (dot(sub(p, self.a), ab) / dot(ab, ab).max(1e-12)).clamp(0.0, 1.0);
        let nearest = add(self.a, mul(ab, along));
        let out = sub(p, nearest);
        let d = len(out);
        (d < self.r + margin).then(|| add(nearest, mul(unit(out), self.r + margin)))
    }
}

const SHELL_ACROSS: usize = 48;
const SHELL_DOWN: usize = 24;

/// A sculpted head's outside, for keeping hair out of it: how far out the head reaches from
/// its middle, in every direction.
#[derive(Clone, PartialEq, Debug)]
pub struct Shell {
    pub middle: V,
    reach: Vec<f32>,
}

impl Shell {
    fn cell(dir: V) -> (f32, f32) {
        let across = (dir[2].atan2(dir[0]) / std::f32::consts::TAU + 0.5) * SHELL_ACROSS as f32;
        let down = (dir[1].clamp(-1.0, 1.0).acos() / std::f32::consts::PI) * SHELL_DOWN as f32;
        (across, down)
    }

    pub fn of(head: &Clay) -> Shell {
        let (lo, hi) = head.bounds();
        let middle = mul(add(lo, hi), 0.5);
        let mut reach = vec![-1.0f32; SHELL_ACROSS * SHELL_DOWN];
        for p in &head.pos {
            let out = sub(*p, middle);
            let far = len(out);
            if far < 1e-9 {
                continue;
            }
            let (a, d) = Shell::cell(mul(out, 1.0 / far));
            let i = (d as usize).min(SHELL_DOWN - 1) * SHELL_ACROSS + (a as usize) % SHELL_ACROSS;
            reach[i] = reach[i].max(far);
        }
        // directions no corner of the head lies in take after the ones beside them
        for _ in 0..SHELL_ACROSS {
            if reach.iter().all(|r| *r >= 0.0) {
                break;
            }
            let was = reach.clone();
            for d in 0..SHELL_DOWN {
                for a in 0..SHELL_ACROSS {
                    if was[d * SHELL_ACROSS + a] >= 0.0 {
                        continue;
                    }
                    let mut best = -1.0f32;
                    for (da, dd) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                        let (na, nd) = ((a as i64 + da).rem_euclid(SHELL_ACROSS as i64) as usize, d as i64 + dd);
                        if (0..SHELL_DOWN as i64).contains(&nd) {
                            best = best.max(was[nd as usize * SHELL_ACROSS + na]);
                        }
                    }
                    reach[d * SHELL_ACROSS + a] = best;
                }
            }
        }
        for r in &mut reach {
            *r = r.max(0.0);
        }
        Shell { middle, reach }
    }

    /// How far out the head reaches in a direction.
    pub fn out(&self, dir: V) -> f32 {
        let (a, d) = Shell::cell(dir);
        let (a, d) = (a - 0.5, (d - 0.5).clamp(0.0, (SHELL_DOWN - 1) as f32));
        let (a0, d0) = (a.floor(), d.floor());
        let (fa, fd) = (a - a0, d - d0);
        let at = |a: f32, d: f32| {
            let a = (a as i64).rem_euclid(SHELL_ACROSS as i64) as usize;
            let d = (d as usize).min(SHELL_DOWN - 1);
            self.reach[d * SHELL_ACROSS + a]
        };
        let top = at(a0, d0) + (at(a0 + 1.0, d0) - at(a0, d0)) * fa;
        let bottom = at(a0, d0 + 1.0) + (at(a0 + 1.0, d0 + 1.0) - at(a0, d0 + 1.0)) * fa;
        top + (bottom - top) * fd
    }

    fn push(&self, p: V, margin: f32) -> Option<V> {
        let out = sub(p, self.middle);
        let far = len(out);
        if far < 1e-9 {
            return None;
        }
        let dir = mul(out, 1.0 / far);
        let edge = self.out(dir) + margin;
        (far < edge).then(|| add(self.middle, mul(dir, edge)))
    }
}

/// Everything hair is kept out of: the capsules round a head, neck and shoulders, and a
/// sculpted head's shell.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Body {
    pub capsules: Vec<Capsule>,
    pub shell: Option<Shell>,
}

impl Body {
    /// Where a point inside the body is pushed out to.
    pub fn push(&self, p: V, margin: f32) -> Option<V> {
        let mut at = p;
        let mut pushed = false;
        for c in &self.capsules {
            if let Some(out) = c.push(at, margin) {
                (at, pushed) = (out, true);
            }
        }
        if let Some(out) = self.shell.as_ref().and_then(|s| s.push(at, margin)) {
            (at, pushed) = (out, true);
        }
        pushed.then_some(at)
    }
}

/// A line of sight a brush works along: where it starts, the way it goes, how wide the brush
/// is round it, and how far along it the brush reaches (so hair behind the head is left alone).
#[derive(Clone, Copy, Debug)]
pub struct Sight {
    pub from: V,
    pub dir: V,
    pub radius: f32,
    pub reach: f32,
}

impl Sight {
    /// How much of the brush a point gets: 1 in its middle, 0 outside it.
    fn weight(&self, p: V) -> f32 {
        let to = sub(p, self.from);
        let along = dot(to, self.dir);
        if along < 0.0 || along > self.reach {
            return 0.0;
        }
        let off = len(sub(to, mul(self.dir, along)));
        if off >= self.radius { 0.0 } else { falloff(off / self.radius) }
    }

    /// The same brush on the other side of the head.
    pub fn mirrored(&self) -> Sight {
        Sight { from: [-self.from[0], self.from[1], self.from[2]], dir: [-self.dir[0], self.dir[1], self.dir[2]], ..*self }
    }
}

/// A head of hair.
#[derive(Clone, Debug)]
pub struct Hair {
    pub style: Style,
    /// the model it grows on, by name; none is the head that comes with the tool
    pub head: String,
    /// every strand's styled shape, `POINTS` to a strand, in the head's own space
    pub rest: Vec<V>,
    /// the way the head faces at each strand's root
    pub normal: Vec<V>,
    /// a number of each strand's own, that its ribbons are scattered by
    pub seed: Vec<u32>,
    /// where every point is now, and was a step ago
    pub pos: Vec<V>,
    prev: Vec<V>,
    /// how many steps nothing has moved for
    still: u32,
    /// how far the point that moved most went in the last step
    pub stir: f32,
    planted: u32,
}

impl PartialEq for Hair {
    fn eq(&self, other: &Hair) -> bool {
        self.style == other.style && self.head == other.head && self.rest == other.rest && self.seed == other.seed
    }
}

/// The corner of a model nearest a spot, and the way the model faces there.
pub fn facing(head: &Clay, at: V) -> V {
    let mut best = (f32::MAX, [0.0, 1.0, 0.0]);
    for (p, n) in head.pos.iter().zip(&head.normals) {
        let d = sub(*p, at);
        let far = dot(d, d);
        if far < best.0 {
            best = (far, *n);
        }
    }
    unit(best.1)
}

impl Hair {
    pub fn new(style: Style, head: String) -> Hair {
        Hair { style, head, rest: vec![], normal: vec![], seed: vec![], pos: vec![], prev: vec![], still: 0, stir: 0.0, planted: 0 }
    }

    pub fn strands(&self) -> usize {
        self.seed.len()
    }

    fn length_of(&self, s: usize) -> f32 {
        let p = &self.rest[s * POINTS..(s + 1) * POINTS];
        p.windows(2).map(|w| len(sub(w[1], w[0]))).sum()
    }

    /// Hair that's moved since the last step, or might yet.
    pub fn moving(&self) -> bool {
        self.still < 40
    }

    pub fn wake(&mut self) {
        self.still = 0;
    }

    fn rooted(&self, at: V, within: f32) -> bool {
        self.rest.chunks(POINTS).any(|s| {
            let d = sub(s[0], at);
            dot(d, d) < within * within
        })
    }

    /// One new strand: rooted at a spot on the head, and styled to lead off one way.
    pub fn plant(&mut self, root: V, normal: V, toward: V) -> bool {
        if self.strands() >= MAX_STRANDS {
            return false;
        }
        let toward = unit(toward);
        let piece = self.style.length / (POINTS - 1) as f32;
        for i in 0..POINTS {
            let p = add(root, mul(toward, piece * i as f32));
            self.rest.push(p);
            self.pos.push(p);
            self.prev.push(p);
        }
        self.normal.push(unit(normal));
        self.planted = self.planted.wrapping_add(1);
        self.seed.push(self.planted.wrapping_mul(0x9E37_79B9) ^ root[0].to_bits() ^ root[2].to_bits().rotate_left(13));
        self.still = 0;
        true
    }

    /// The hair brush: grows strands on the head under the brush, wherever there's room for
    /// one. `at` is where the brush touches the head and `size` how far across it is. How many
    /// strands it grew.
    pub fn grow(&mut self, head: &Clay, at: V, size: f32) -> usize {
        let n = facing(head, at);
        let side = unit(cross(n, if n[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }));
        let up = cross(side, n);
        let room = self.style.spacing();
        let tries = ((size / room).powi(2) as usize).clamp(6, 24);
        let mut grown = 0;
        for k in 0..tries {
            self.planted = self.planted.wrapping_add(1);
            let (turn, out) = (chance(self.planted, 1) * std::f32::consts::TAU, chance(self.planted, 2).sqrt() * size / 2.0);
            // the middle of the brush first, so a single touch always grows a strand
            let out = if k == 0 { 0.0 } else { out };
            let above = add(add(at, mul(n, size.max(0.1))), add(mul(side, turn.cos() * out), mul(up, turn.sin() * out)));
            let Some((root, _)) = head.hit(above, mul(n, -1.0)) else { continue };
            if self.rooted(root, room) {
                continue;
            }
            let way = facing(head, root);
            if self.plant(root, way, way) {
                grown += 1;
            }
        }
        grown
    }

    /// Grows hair all over a head, wherever `lead` gives a way for a strand to lead off.
    pub fn cover(&mut self, head: &Clay, lead: impl Fn(V, V) -> Option<V>) {
        let room = self.style.spacing();
        for (p, n) in head.pos.iter().zip(&head.normals) {
            let n = unit(*n);
            if let Some(toward) = lead(*p, n) {
                if !self.rooted(*p, room) {
                    self.plant(*p, n, toward);
                }
            }
        }
    }

    /// Takes out every strand rooted under the brush. How many went.
    pub fn shave(&mut self, at: V, size: f32) -> usize {
        let r = size / 2.0;
        let gone: Vec<bool> = self.rest.chunks(POINTS).map(|s| len(sub(s[0], at)) < r).collect();
        let count = gone.iter().filter(|g| **g).count();
        if count == 0 {
            return 0;
        }
        let keep_points = |list: &mut Vec<V>| {
            let mut i = 0;
            list.retain(|_| {
                i += 1;
                !gone[(i - 1) / POINTS]
            });
        };
        keep_points(&mut self.rest);
        keep_points(&mut self.pos);
        keep_points(&mut self.prev);
        let mut i = 0;
        self.normal.retain(|_| {
            i += 1;
            !gone[i - 1]
        });
        let mut i = 0;
        self.seed.retain(|_| {
            i += 1;
            !gone[i - 1]
        });
        self.still = 0;
        count
    }

    /// Puts a strand's styled shape right after it's been moved: every piece its own length
    /// again, working out from the root, and none of it inside the body.
    fn tidy(&mut self, s: usize, lengths: &[f32], body: &Body) {
        let at = s * POINTS;
        for i in 1..POINTS {
            let from = self.rest[at + i - 1];
            let way = sub(self.rest[at + i], from);
            let way = if len(way) > 1e-9 { unit(way) } else { self.normal[s] };
            let mut p = add(from, mul(way, lengths[i - 1]));
            if let Some(out) = body.push(p, SKIN) {
                // back to its length from where it was pushed to
                p = add(from, mul(unit(sub(out, from)), lengths[i - 1]));
            }
            self.rest[at + i] = p;
        }
    }

    fn lengths(&self, s: usize) -> [f32; POINTS - 1] {
        let mut out = [0.0; POINTS - 1];
        for i in 1..POINTS {
            out[i - 1] = len(sub(self.rest[s * POINTS + i], self.rest[s * POINTS + i - 1]));
        }
        out
    }

    /// The comb: drags the hair under it along with it, and leaves it styled the way it was
    /// dragged. `by` is how far the comb moved, `offset` where the head is. How many strands it
    /// touched.
    pub fn comb(&mut self, sight: &Sight, by: V, body: &Body, offset: V) -> usize {
        let mut touched = 0;
        for s in 0..self.strands() {
            let at = s * POINTS;
            let lengths = self.lengths(s);
            let mut any = false;
            for i in 1..POINTS {
                let w = sight.weight(self.pos[at + i]);
                if w <= 0.0 {
                    continue;
                }
                any = true;
                let moved = add(self.pos[at + i], mul(by, w));
                self.pos[at + i] = moved;
                self.prev[at + i] = add(self.prev[at + i], mul(by, w));
                self.rest[at + i] = mix(self.rest[at + i], sub(moved, offset), w);
            }
            if any {
                self.tidy(s, &lengths, body);
                touched += 1;
            }
        }
        if touched > 0 {
            self.still = 0;
        }
        touched
    }

    /// Straightens the hair under the brush: `amount` of the way to a straight line from each
    /// strand's root to its tip.
    pub fn straighten(&mut self, sight: &Sight, amount: f32, body: &Body) -> usize {
        let mut touched = 0;
        for s in 0..self.strands() {
            let at = s * POINTS;
            let w = (1..POINTS).map(|i| sight.weight(self.pos[at + i])).fold(0.0, f32::max);
            if w <= 0.0 {
                continue;
            }
            let lengths = self.lengths(s);
            let way = unit(sub(self.rest[at + POINTS - 1], self.rest[at]));
            let mut along = 0.0;
            for i in 1..POINTS {
                along += lengths[i - 1];
                let straight = add(self.rest[at], mul(way, along));
                self.rest[at + i] = mix(self.rest[at + i], straight, (amount * w).min(1.0));
            }
            self.tidy(s, &lengths, body);
            touched += 1;
        }
        if touched > 0 {
            self.still = 0;
        }
        touched
    }

    /// Makes one strand a new length, keeping the line it lies along: a shorter one stops
    /// early, a longer one carries on the way its tip was going.
    fn resize(&mut self, s: usize, to: f32) {
        let to = to.clamp(MIN_LENGTH, MAX_LENGTH);
        let at = s * POINTS;
        for list in [&mut self.rest, &mut self.pos, &mut self.prev] {
            let old: [V; POINTS] = std::array::from_fn(|i| list[at + i]);
            for j in 1..POINTS {
                let mut want = to * j as f32 / (POINTS - 1) as f32;
                let mut put = None;
                for i in 1..POINTS {
                    let piece = len(sub(old[i], old[i - 1]));
                    if want <= piece || i == POINTS - 1 {
                        let way = if piece > 1e-9 { mul(sub(old[i], old[i - 1]), 1.0 / piece) } else { [0.0, -1.0, 0.0] };
                        put = Some(add(old[i - 1], mul(way, want)));
                        break;
                    }
                    want -= piece;
                }
                list[at + j] = put.unwrap_or(old[j]);
            }
        }
    }

    /// The scissors: cuts every strand that passes under the brush off where it does. Or, the
    /// other way, lets the strands under the brush grow for `seconds`. How many it changed.
    pub fn cut(&mut self, sight: &Sight, longer: bool, seconds: f32) -> usize {
        let mut touched = 0;
        for s in 0..self.strands() {
            let at = s * POINTS;
            let Some(first) = (1..POINTS).find(|i| sight.weight(self.pos[at + i]) > 0.0) else { continue };
            let now = self.length_of(s);
            let to = if longer { now * (1.0 + 1.5 * seconds) } else { now * (first as f32 - 0.5) / (POINTS - 1) as f32 };
            if (to.clamp(MIN_LENGTH, MAX_LENGTH) - now).abs() > 1e-6 {
                self.resize(s, to);
                touched += 1;
            }
        }
        if touched > 0 {
            self.still = 0;
        }
        touched
    }

    /// A new length for all the hair: every strand grows or shrinks by the same share, so
    /// what was cut shorter stays shorter.
    pub fn set_length(&mut self, to: f32) {
        let to = to.clamp(MIN_LENGTH, MAX_LENGTH);
        let by = to / self.style.length.max(1e-6);
        for s in 0..self.strands() {
            let now = self.length_of(s);
            self.resize(s, now * by);
        }
        self.style.length = to;
        self.still = 0;
    }

    /// Puts every point back where its style has it, with the head at `offset`.
    pub fn reset(&mut self, offset: V) {
        self.pos = self.rest.iter().map(|p| add(*p, offset)).collect();
        self.prev = self.pos.clone();
        self.still = 0;
    }

    /// One sixtieth of a second of the hair moving, with the head at `offset`, wind blowing
    /// along x at `wind` (0 to 1), `time` seconds in.
    pub fn step(&mut self, body: &Body, offset: V, wind: f32, time: f32) {
        let hold = 0.05 * self.style.hold.clamp(0.0, 1.0).powi(3);
        let mut most = 0.0f32;
        for s in 0..self.strands() {
            let at = s * POINTS;
            let lengths = self.lengths(s);
            let root = add(self.rest[at], offset);
            self.pos[at] = root;
            self.prev[at] = root;
            let gust = wind * 40.0 * (0.65 + 0.35 * (time * 2.3 + chance(self.seed[s], 9) * 6.0).sin());
            let pull = [gust * STEP * STEP, -GRAVITY * STEP * STEP, 0.0];
            // which layer of the hair this strand lies in, from against the head to outermost
            let layer = chance(self.seed[s], 30);
            let off = |i: usize| SKIN + BODY * layer * (i as f32 / 3.0).min(1.0);
            let was: [V; POINTS] = std::array::from_fn(|i| self.pos[at + i]);
            let mut touching = [false; POINTS];
            for i in 1..POINTS {
                let p = self.pos[at + i];
                let speed = mul(sub(p, self.prev[at + i]), 0.95);
                self.prev[at + i] = p;
                self.pos[at + i] = add(add(p, speed), pull);
            }
            for _ in 0..4 {
                if hold > 0.0 {
                    for i in 1..POINTS {
                        let home = add(self.rest[at + i], offset);
                        self.pos[at + i] = mix(self.pos[at + i], home, hold);
                    }
                }
                for i in 1..POINTS {
                    let (a, b) = (self.pos[at + i - 1], self.pos[at + i]);
                    let apart = sub(b, a);
                    let far = len(apart);
                    if far < 1e-9 {
                        continue;
                    }
                    let fix = mul(apart, (far - lengths[i - 1]) / far);
                    if i == 1 {
                        self.pos[at + i] = sub(b, fix);
                    } else {
                        self.pos[at + i - 1] = add(a, mul(fix, 0.5));
                        self.pos[at + i] = sub(b, mul(fix, 0.5));
                    }
                }
                for i in 1..POINTS {
                    if let Some(out) = body.push(sub(self.pos[at + i], offset), off(i)) {
                        let out = add(out, offset);
                        touching[i] = true;
                        self.pos[at + i] = out;
                    }
                }
            }
            // hair doesn't stretch: every piece its own length exactly, out from the root, and
            // then whatever that put in the head back out of it
            for i in 1..POINTS {
                let from = self.pos[at + i - 1];
                let way = sub(self.pos[at + i], from);
                if len(way) > 1e-9 {
                    self.pos[at + i] = add(from, mul(unit(way), lengths[i - 1]));
                }
                if let Some(out) = body.push(sub(self.pos[at + i], offset), off(i)) {
                    let out = add(out, offset);
                    touching[i] = true;
                    self.pos[at + i] = out;
                }
            }
            // what's lying on the body drags on it: it only creeps, so it comes to rest there
            for i in 1..POINTS {
                if touching[i] {
                    self.prev[at + i] = mix(was[i], self.pos[at + i], 0.85);
                }
            }
            for i in 1..POINTS {
                most = most.max(len(sub(self.pos[at + i], was[i])));
            }
        }
        self.stir = most;
        self.still = if most < 1e-3 && wind <= 0.0 { self.still.saturating_add(1) } else { 0 };
    }

    /// Makes the way the hair is lying now the way it's styled.
    pub fn pose_to_rest(&mut self) {
        self.rest = self.pos.clone();
        self.prev = self.pos.clone();
    }

    /// What the graphics card draws the hair from: ten sets of four numbers a strand. Its
    /// eight points; then the way the head faces at its root, and its length; then its own
    /// number, and which layer it lies in.
    pub fn packed(&self) -> Vec<[f32; 4]> {
        let mut out = Vec::with_capacity(self.strands() * (POINTS + 2));
        for s in 0..self.strands() {
            for p in &self.pos[s * POINTS..(s + 1) * POINTS] {
                out.push([p[0], p[1], p[2], 0.0]);
            }
            let n = self.normal[s];
            out.push([n[0], n[1], n[2], self.length_of(s)]);
            out.push([(self.seed[s] & 0xFF_FFFF) as f32, chance(self.seed[s], 30), 0.0, 0.0]);
        }
        out
    }

    /// Lets the hair fall until it's hanging still, or `steps` have gone by.
    pub fn settle(&mut self, body: &Body, steps: u32) {
        self.still = 0;
        for _ in 0..steps {
            if !self.moving() {
                break;
            }
            self.step(body, [0.0; 3], 0.0, 0.0);
        }
    }

    /// The hair as bytes for a file: its style, the head it's on, and every strand's styled
    /// shape.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = b"EZAHAIR2\n".to_vec();
        let st = &self.style;
        out.push(st.kind as u8);
        for x in [st.length, st.density, st.width, st.hold, st.melanin, st.redness, st.dye[0], st.dye[1], st.dye[2], st.tightness, st.frizz, st.oiliness, st.damage] {
            out.extend_from_slice(&x.to_le_bytes());
        }
        out.extend_from_slice(&(self.head.len() as u32).to_le_bytes());
        out.extend_from_slice(self.head.as_bytes());
        out.extend_from_slice(&(self.strands() as u32).to_le_bytes());
        out.extend_from_slice(&(POINTS as u32).to_le_bytes());
        for p in self.rest.iter().chain(&self.normal) {
            for x in p {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        for s in &self.seed {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Hair, String> {
        // hair from before it had melanin was one plain color
        let (rest, old) = match (bytes.strip_prefix(b"EZAHAIR2\n"), bytes.strip_prefix(b"EZAHAIR1\n")) {
            (Some(rest), _) => (rest, false),
            (None, Some(rest)) => (rest, true),
            (None, None) => return Err("this isn't a hair file".to_string()),
        };
        let mut at = 0usize;
        let mut take = |n: usize| -> Result<&[u8], String> {
            let piece = rest.get(at..at + n).ok_or("the hair file is cut short")?;
            at += n;
            Ok(piece)
        };
        let kind = *Kind::ALL.get(take(1)?[0] as usize).ok_or("the hair file has a kind of hair this doesn't know")?;
        let mut numbers = [0.0f32; 13];
        for x in numbers.iter_mut().take(if old { 9 } else { 13 }) {
            *x = f32::from_le_bytes(take(4)?.try_into().unwrap());
            if !x.is_finite() {
                return Err("the hair file has a number that isn't one".to_string());
            }
        }
        let unit = |x: f32| x.clamp(0.0, 1.0);
        let [length, density, width, hold, a, b, c, d, e, f, g, h, i] = numbers;
        let mut style = Style {
            kind,
            length: length.clamp(MIN_LENGTH, MAX_LENGTH),
            density: unit(density),
            width: width.clamp(0.0002, 0.2),
            hold: unit(hold),
            ..Style::default()
        };
        if old {
            // the preset nearest the color it was
            const WAS: [[f32; 3]; 12] = [[0.05, 0.045, 0.045], [0.2, 0.12, 0.08], [0.36, 0.22, 0.13], [0.45, 0.18, 0.1], [0.62, 0.22, 0.1], [0.8, 0.62, 0.36], [0.88, 0.84, 0.74], [0.5, 0.5, 0.52], [0.92, 0.92, 0.92], [0.12, 0.3, 0.75], [0.85, 0.35, 0.6], [0.15, 0.55, 0.3]];
            const NOW: [usize; 12] = [0, 1, 2, 3, 4, 6, 7, 8, 9, 10, 11, 12];
            let far = |w: &[f32; 3]| (0..3).map(|k| (w[k] - [a, b, c][k]).powi(2)).sum::<f32>();
            let near = (0..WAS.len()).min_by(|x, y| far(&WAS[*x]).total_cmp(&far(&WAS[*y]))).unwrap_or(1);
            let (_, m, r, dye) = PRESETS[NOW[near]];
            (style.melanin, style.redness, style.dye, style.tightness, style.frizz) = (m, r, dye, unit(d), unit(e));
        } else {
            (style.melanin, style.redness, style.dye) = (unit(a), unit(b), [unit(c), unit(d), unit(e)]);
            (style.tightness, style.frizz, style.oiliness, style.damage) = (unit(f), unit(g), unit(h), unit(i));
        }
        let name = u32::from_le_bytes(take(4)?.try_into().unwrap()) as usize;
        if name > 255 {
            return Err("the hair file's head has too long a name".to_string());
        }
        let head = String::from_utf8(take(name)?.to_vec()).map_err(|_| "the hair file's head has a name that can't be read")?;
        let strands = u32::from_le_bytes(take(4)?.try_into().unwrap()) as usize;
        let points = u32::from_le_bytes(take(4)?.try_into().unwrap()) as usize;
        if strands > MAX_STRANDS || points != POINTS {
            return Err("the hair file has more hair than this can hold".to_string());
        }
        let mut list = |n: usize| -> Result<Vec<V>, String> {
            let mut out = Vec::with_capacity(n);
            for _ in 0..n {
                let mut p = [0.0f32; 3];
                for x in &mut p {
                    *x = f32::from_le_bytes(take(4)?.try_into().unwrap());
                    if !x.is_finite() {
                        return Err("the hair file has a number that isn't one".to_string());
                    }
                }
                out.push(p);
            }
            Ok(out)
        };
        let shape = list(strands * POINTS)?;
        let normal = list(strands)?;
        let mut seed = Vec::with_capacity(strands);
        for _ in 0..strands {
            seed.push(u32::from_le_bytes(take(4)?.try_into().unwrap()));
        }
        let mut hair = Hair::new(style, head);
        hair.pos = shape.clone();
        hair.prev = shape.clone();
        hair.rest = shape;
        hair.normal = normal;
        hair.seed = seed;
        hair.planted = strands as u32;
        Ok(hair)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn melanin_darkens_and_reddens_hair_and_dye_tints_it() {
        let of = |name: &str| {
            let (_, melanin, redness, dye) = PRESETS.iter().copied().find(|p| p.0 == name).unwrap();
            Style { melanin, redness, dye, ..Style::default() }.absorption()
        };
        let (black, blonde, red, white, blue) = (of("Black"), of("Blonde"), of("Red"), of("White"), of("Blue"));
        assert!((0..3).all(|i| black[i] > blonde[i] * 4.0));
        // red hair lets red through more than anything else, and more than brown-black does
        assert!(red[0] < red[1] && red[1] < red[2]);
        assert!(red[0] / red[2] < blonde[0] / blonde[2]);
        assert!(white.iter().all(|x| x.abs() < 1e-4));
        assert!(blue[2] < blue[0]);
        assert_eq!(Style::default().preset().map(|i| PRESETS[i].0), Some("Dark Brown"));
    }

    fn ball() -> (Clay, Body) {
        (Clay::ball(0.5, 3), Body { capsules: vec![Capsule { a: [0.0; 3], b: [0.0; 3], r: 0.5 }], shell: None })
    }

    fn plain() -> Style {
        Style { kind: Kind::Straight, length: 0.45, density: 0.5, width: 0.02, hold: 0.3, ..Style::default() }
    }

    fn upper(_: V, n: V) -> Option<V> {
        (n[1] > 0.2).then_some(n)
    }

    fn stretch(h: &Hair) -> f32 {
        let mut worst = 0.0f32;
        for s in 0..h.strands() {
            let want = h.length_of(s);
            let got: f32 = h.pos[s * POINTS..(s + 1) * POINTS].windows(2).map(|w| len(sub(w[1], w[0]))).sum();
            worst = worst.max((got / want - 1.0).abs());
        }
        worst
    }

    #[test]
    fn hair_grows_where_theres_room_and_shaves_off() {
        let (head, _) = ball();
        let mut h = Hair::new(plain(), String::new());
        let top = [0.0, 0.5, 0.0];
        let grown = h.grow(&head, top, 0.4);
        assert!(grown >= 3, "{}", grown);
        // every root on the head, no two closer than the spacing
        for s in 0..h.strands() {
            assert!((len(h.rest[s * POINTS]) - 0.5).abs() < 0.03);
            for o in 0..s {
                assert!(len(sub(h.rest[s * POINTS], h.rest[o * POINTS])) >= h.style.spacing() - 1e-4);
            }
        }
        // held there, it soon runs out of room
        for _ in 0..40 {
            h.grow(&head, top, 0.4);
        }
        let full = h.strands();
        assert_eq!(h.grow(&head, top, 0.4), 0);
        // thicker hair fits more in
        h.style.density = 1.0;
        for _ in 0..40 {
            h.grow(&head, top, 0.4);
        }
        assert!(h.strands() > full);
        let all = h.strands();
        assert_eq!(h.shave(top, 0.6), all, "all of it goes");
        assert_eq!(h.strands(), 0);
        assert!(h.rest.is_empty() && h.pos.is_empty() && h.normal.is_empty());
    }

    #[test]
    fn hair_falls_keeps_its_length_and_stays_out_of_the_head() {
        let (head, body) = ball();
        let mut h = Hair::new(plain(), String::new());
        h.cover(&head, upper);
        assert!(h.strands() > 20, "{}", h.strands());
        let tips_before: f32 = (0..h.strands()).map(|s| h.pos[s * POINTS + POINTS - 1][1]).sum();
        h.settle(&body, 600);
        let tips_after: f32 = (0..h.strands()).map(|s| h.pos[s * POINTS + POINTS - 1][1]).sum();
        assert!(tips_after < tips_before - 0.1 * h.strands() as f32, "it hangs down");
        assert!(stretch(&h) < 0.05, "stretched {}", stretch(&h));
        assert!(h.pos.iter().all(|p| len(*p) > 0.499), "none of it is in the head");
        let mut probe = h.clone();
        probe.step(&body, [0.0; 3], 0.0, 0.0);
        let most = probe.pos.iter().zip(&probe.prev).map(|(a, b)| len(sub(*a, *b))).fold(0.0, f32::max);
        assert!(!h.moving(), "it comes to rest: {}", most);
        // roots never leave the head
        for s in 0..h.strands() {
            assert_eq!(h.pos[s * POINTS], h.rest[s * POINTS]);
        }
    }

    #[test]
    fn firmer_hair_sags_less() {
        let (head, body) = ball();
        let drop = |hold: f32| {
            let mut h = Hair::new(Style { hold, ..plain() }, String::new());
            h.cover(&head, upper);
            h.settle(&body, 600);
            (0..h.strands()).map(|s| h.rest[s * POINTS + POINTS - 1][1] - h.pos[s * POINTS + POINTS - 1][1]).sum::<f32>() / h.strands() as f32
        };
        let (limp, firm) = (drop(0.2), drop(0.9));
        assert!(firm < limp * 0.4, "{} {}", firm, limp);
    }

    #[test]
    fn the_comb_drags_hair_and_leaves_it_styled() {
        let (head, body) = ball();
        let mut h = Hair::new(Style { hold: 0.9, ..plain() }, String::new());
        h.cover(&head, upper);
        h.settle(&body, 300);
        let sight = Sight { from: [0.0, 0.7, 5.0], dir: [0.0, 0.0, -1.0], radius: 0.4, reach: 5.2 };
        let tip = |h: &Hair| (0..h.strands()).map(|s| h.rest[s * POINTS + POINTS - 1][0]).sum::<f32>();
        let (before, lengths): (f32, Vec<f32>) = (tip(&h), (0..h.strands()).map(|s| h.length_of(s)).collect());
        let mut touched = 0;
        for _ in 0..10 {
            touched = h.comb(&sight, [0.03, 0.0, 0.0], &body, [0.0; 3]);
        }
        assert!(touched > 0);
        assert!(tip(&h) > before + 0.1, "its style went with the comb");
        for s in 0..h.strands() {
            assert!((h.length_of(s) - lengths[s]).abs() < 1e-3, "no strand changed length");
        }
        // and it stays that way once it's let go
        h.settle(&body, 600);
        let hanging: f32 = (0..h.strands()).map(|s| h.pos[s * POINTS + POINTS - 1][0]).sum();
        assert!(hanging > before + 0.05);
        // the far side of the head is out of the comb's reach
        let near = Sight { reach: 4.5, ..sight };
        let mut other = h.clone();
        assert_eq!(other.comb(&Sight { from: [0.0, -3.0, 5.0], ..near }, [0.1, 0.0, 0.0], &body, [0.0; 3]), 0);
        // straightening takes the bends back out
        let bent = |h: &Hair| (0..h.strands()).map(|s| {
            let p = &h.rest[s * POINTS..(s + 1) * POINTS];
            h.length_of(s) - len(sub(p[POINTS - 1], p[0]))
        }).sum::<f32>();
        let was = bent(&h);
        for _ in 0..20 {
            h.straighten(&sight, 0.5, &Body::default());
        }
        assert!(bent(&h) < was, "{} {}", bent(&h), was);
    }

    #[test]
    fn scissors_cut_and_length_scales() {
        let (head, body) = ball();
        let mut h = Hair::new(plain(), String::new());
        h.cover(&head, upper);
        h.settle(&body, 300);
        let total = |h: &Hair| (0..h.strands()).map(|s| h.length_of(s)).sum::<f32>();
        let was = total(&h);
        // across below the head, where it hangs
        let sight = Sight { from: [0.3, 0.1, 5.0], dir: [0.0, 0.0, -1.0], radius: 0.25, reach: 6.0 };
        assert!(h.cut(&sight, false, 0.0) > 0);
        let cut = total(&h);
        assert!(cut < was - 0.05);
        assert!(stretch(&h) < 0.08);
        assert!(h.cut(&Sight { radius: 2.0, ..sight }, true, 0.2) > 0);
        assert!(total(&h) > cut);
        let now = total(&h);
        h.set_length(h.style.length * 2.0);
        assert!((total(&h) / now - 2.0).abs() < 0.01);
        assert!((h.style.length - 0.9).abs() < 1e-6);
        assert!(h.rest.iter().all(|p| p.iter().all(|x| x.is_finite())));
    }

    #[test]
    fn wind_blows_hair_along_and_the_head_carries_it() {
        let (head, body) = ball();
        let mut h = Hair::new(plain(), String::new());
        h.cover(&head, upper);
        h.settle(&body, 300);
        let x = |h: &Hair| h.pos.iter().map(|p| p[0]).sum::<f32>() / h.pos.len() as f32;
        let calm = x(&h);
        for i in 0..120 {
            h.step(&body, [0.0; 3], 1.0, i as f32 / 60.0);
        }
        assert!(x(&h) > calm + 0.02, "{} {}", x(&h), calm);
        assert!(h.moving());
        // the head moved a meter: the hair goes with it and stays off it
        for _ in 0..240 {
            h.step(&body, [1.0, 0.0, 0.0], 0.0, 0.0);
        }
        assert!((x(&h) - 1.0 - calm).abs() < 0.1, "{}", x(&h));
        assert!(h.pos.iter().all(|p| len(sub(*p, [1.0, 0.0, 0.0])) > 0.499));
    }

    #[test]
    fn a_sculpted_heads_shell_keeps_hair_out() {
        let head = Clay::ball(0.5, 3);
        let shell = Shell::of(&head);
        for dir in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], unit([0.3, -0.5, 0.8])] {
            assert!((shell.out(dir) - 0.5).abs() < 0.02, "{:?} {}", dir, shell.out(dir));
        }
        let body = Body { capsules: vec![], shell: Some(shell) };
        let out = body.push([0.1, 0.2, 0.0], 0.01).expect("inside");
        assert!((len(out) - 0.51).abs() < 0.02);
        assert_eq!(body.push([0.0, 0.7, 0.0], 0.01), None);
        // a capsule: the rod between its ends counts too
        let rod = Capsule { a: [-1.0, 0.0, 0.0], b: [1.0, 0.0, 0.0], r: 0.2 };
        assert_eq!(rod.push([0.5, 0.1, 0.0], 0.0), Some([0.5, 0.2, 0.0]));
        assert_eq!(rod.push([1.5, 0.0, 0.0], 0.0), None);
    }

    #[test]
    fn hair_is_read_back_the_same() {
        let (head, _) = ball();
        let mut h = Hair::new(Style { kind: Kind::Coily, frizz: 0.7, ..plain() }, "Model 1".to_string());
        h.cover(&head, upper);
        let back = Hair::from_bytes(&h.to_bytes()).expect("reads back");
        assert!(back == h);
        assert_eq!(back.normal, h.normal);
        assert_eq!(back.pos, back.rest);
        // what's drawn from: ten fours a strand, the points first
        let packed = h.packed();
        assert_eq!(packed.len(), h.strands() * 10);
        assert_eq!(&packed[10][..3], &h.pos[POINTS][..]);
        assert!((packed[8][3] - h.style.length).abs() < 1e-4);
        h.pos[3] = [9.0, 9.0, 9.0];
        h.pose_to_rest();
        assert_eq!(h.rest[3], [9.0, 9.0, 9.0]);
        assert!(Hair::from_bytes(b"EZAMODEL1\n").is_err());
        // hair from before melanin: its color, as the preset nearest it
        let mut old = b"EZAHAIR1\n".to_vec();
        old.push(Kind::Curly as u8);
        for x in [0.8f32, 0.5, 0.002, 0.4, 0.62, 0.22, 0.1, 0.6, 0.3] {
            old.extend_from_slice(&x.to_le_bytes());
        }
        old.extend_from_slice(&0u32.to_le_bytes());
        old.extend_from_slice(&0u32.to_le_bytes());
        old.extend_from_slice(&(POINTS as u32).to_le_bytes());
        let was = Hair::from_bytes(&old).expect("old hair reads");
        assert_eq!(was.style.preset().map(|i| PRESETS[i].0), Some("Red"));
        assert_eq!((was.style.kind, was.style.length), (Kind::Curly, 0.8));
        let bytes = h.to_bytes();
        assert!(Hair::from_bytes(&bytes[..bytes.len() - 3]).is_err());
    }
}
