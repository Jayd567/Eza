//! Terrain: ground that rises and falls, sculpted with a brush. It's kept as heights on a grid a
//! meter apart, in square patches that come into being where the brush first touches, so a level
//! only carries ground where someone made some.
//!
//! A game gets each patch as a `terrain` object with its heights, which it draws and stands
//! things on. Walls and floors don't follow the ground: they stand where they always do.
use super::*;

/// How many grid squares along each side of a patch.
pub const PATCH: i64 = 16;
/// The meters between two neighbouring heights.
pub const SPACING: f64 = 1.0;
/// How far the ground can be raised or lowered, in meters either way.
pub const MAX_HEIGHT: f64 = 1000.0;
/// How many meters a texture on the ground covers before it repeats.
pub const TILE: f64 = 4.0;

/// A grid point, counted in grid squares from the level's middle.
pub type Point = (i64, i64);

/// A brush's outline.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Circle,
    Square,
    /// pointing north, the way the 2D view has up
    Triangle,
}

impl Shape {
    pub const ALL: [Shape; 3] = [Shape::Circle, Shape::Square, Shape::Triangle];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Circle => "Circle",
            Shape::Square => "Square",
            Shape::Triangle => "Triangle",
        }
    }

    /// How far out a spot is, `d` meters from the middle of a brush `size` meters across: 0 in
    /// the middle, 1 on the outline and more outside it. Lines of the same reach have the
    /// brush's shape, which is what gives a raised patch its shape.
    pub fn reach(self, d: [f64; 2], size: f64) -> f64 {
        let r = (size / 2.0).max(1e-6);
        match self {
            Shape::Circle => (d[0] * d[0] + d[1] * d[1]).sqrt() / r,
            Shape::Square => d[0].abs().max(d[1].abs()) / r,
            // as far as the farthest side goes past; a triangle's sides are half as far out as
            // its corners, so one size across fits in the same circle
            Shape::Triangle => TRIANGLE_SIDES.iter().map(|n| (n[0] * d[0] + n[1] * d[1]) / (r / 2.0)).fold(f64::MIN, f64::max),
        }
    }

    /// How much of the brush's strength lands `d` meters from its middle: all of it in the
    /// middle, falling away smoothly to none at the outline.
    pub fn weight(self, d: [f64; 2], size: f64) -> f64 {
        let r = self.reach(d, size);
        if r >= 1.0 { 0.0 } else { 0.5 * (1.0 + (std::f64::consts::PI * r).cos()) }
    }

    /// The brush's outline around its middle, for showing where it'll land.
    pub fn outline(self, size: f64) -> Vec<[f64; 2]> {
        let r = size / 2.0;
        match self {
            Shape::Circle => (0..48).map(|i| {
                let a = i as f64 / 48.0 * std::f64::consts::TAU;
                [a.cos() * r, a.sin() * r]
            }).collect(),
            Shape::Square => vec![[-r, -r], [r, -r], [r, r], [-r, r]],
            Shape::Triangle => [-90.0f64, 30.0, 150.0].iter().map(|a| [a.to_radians().cos() * r, a.to_radians().sin() * r]).collect(),
        }
    }
}

/// The triangle brush's sides, as the way each one faces: south, then north-west and north-east.
const TRIANGLE_SIDES: [[f64; 2]; 3] = [[0.0, 1.0], [-0.866_025_403_784_438_6, -0.5], [0.866_025_403_784_438_6, -0.5]];

/// What a brush does to the ground under it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Raise,
    Lower,
    /// evens out bumps
    Smooth,
    /// brings the ground to the height it was where the stroke started
    Flatten,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Raise, Mode::Lower, Mode::Smooth, Mode::Flatten];

    pub fn name(self) -> &'static str {
        match self {
            Mode::Raise => "Raise",
            Mode::Lower => "Lower",
            Mode::Smooth => "Smooth",
            Mode::Flatten => "Flatten",
        }
    }
}

/// A brush: its shape, how many meters across it is, and how fast it works, in meters a second
/// in its middle.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Brush {
    pub shape: Shape,
    pub size: f64,
    pub strength: f64,
    pub mode: Mode,
}

impl Default for Brush {
    fn default() -> Brush {
        Brush { shape: Shape::Circle, size: 8.0, strength: 2.0, mode: Mode::Raise }
    }
}

/// The level's ground: heights by patch, each patch `PATCH` by `PATCH` heights, row by row from
/// its north-west corner. A height belongs to the patch its grid point is in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Terrain {
    pub patches: BTreeMap<Point, Vec<f32>>,
}

/// The patch a grid point is in, and where in it.
fn patch_of(p: Point) -> (Point, usize) {
    let key = (p.0.div_euclid(PATCH), p.1.div_euclid(PATCH));
    let (i, j) = (p.0.rem_euclid(PATCH), p.1.rem_euclid(PATCH));
    (key, (j * PATCH + i) as usize)
}

impl Terrain {
    pub fn is_empty(&self) -> bool {
        self.patches.is_empty()
    }

    /// The height at a grid point; flat at the level's ground where there's no patch.
    pub fn point(&self, p: Point) -> f64 {
        let (key, i) = patch_of(p);
        self.patches.get(&key).map_or(0.0, |h| h[i] as f64)
    }

    /// Whether there's ground under a spot.
    pub fn covers(&self, at: P) -> bool {
        let p = ((at[0] / SPACING).floor() as i64, (at[1] / SPACING).floor() as i64);
        self.patches.contains_key(&patch_of(p).0)
    }

    /// How high the ground is at a spot, between the grid points round it, the same way it's
    /// drawn. `None` where there's no ground.
    pub fn height(&self, at: P) -> Option<f64> {
        if !self.covers(at) {
            return None;
        }
        let (x, z) = (at[0] / SPACING, at[1] / SPACING);
        let (i, j) = (x.floor() as i64, z.floor() as i64);
        Some(between([self.point((i, j)), self.point((i + 1, j)), self.point((i, j + 1)), self.point((i + 1, j + 1))], x - i as f64, z - j as f64))
    }

    /// The lowest and highest ground, for the 2D view's shades. `None` without any ground.
    pub fn range(&self) -> Option<(f64, f64)> {
        let mut all = self.patches.values().flatten().map(|h| *h as f64);
        let first = all.next()?;
        Some(all.fold((first, first), |(lo, hi), h| (lo.min(h), hi.max(h))))
    }

    /// Where a line of sight first meets the ground, if it does within `reach` meters.
    pub fn hit(&self, from: [f64; 3], dir: [f64; 3], reach: f64) -> Option<[f64; 3]> {
        if self.is_empty() {
            return None;
        }
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        if len < 1e-9 {
            return None;
        }
        let d = dir.map(|x| x / len);
        let at = |t: f64| [from[0] + d[0] * t, from[1] + d[1] * t, from[2] + d[2] * t];
        // above the ground by how much, or `None` off it
        let above = |t: f64| {
            let p = at(t);
            self.height([p[0], p[2]]).map(|h| p[1] - h)
        };
        // a line straight down meets the ground right under it
        if d[0].abs() < 1e-6 && d[2].abs() < 1e-6 {
            let h = self.height([from[0], from[2]])?;
            let t = (from[1] - h) / -d[1];
            return (t >= 0.0 && t <= reach).then(|| at(t));
        }
        let step = SPACING / 4.0;
        let (mut t, mut last) = (0.0, above(0.0));
        while t < reach {
            let next = t + step;
            let now = above(next);
            if let (Some(a), Some(b)) = (last, now) {
                if a >= 0.0 && b < 0.0 {
                    // closer in on where it crossed
                    let (mut lo, mut hi) = (t, next);
                    for _ in 0..20 {
                        let mid = (lo + hi) / 2.0;
                        if above(mid).is_some_and(|m| m >= 0.0) { lo = mid } else { hi = mid }
                    }
                    return Some(at((lo + hi) / 2.0));
                }
            }
            (t, last) = (next, now);
        }
        None
    }

    /// Works a brush on the ground for `seconds`, centred on a spot. `flat` is the height
    /// Flatten brings the ground to. Ground comes into being where the brush reaches past it.
    /// Says which patches changed.
    pub fn sculpt(&mut self, b: &Brush, at: P, seconds: f64, flat: f64) -> BTreeSet<Point> {
        let r = b.size / 2.0;
        let lo = (((at[0] - r) / SPACING).floor() as i64, ((at[1] - r) / SPACING).floor() as i64);
        let hi = (((at[0] + r) / SPACING).ceil() as i64, ((at[1] + r) / SPACING).ceil() as i64);
        // worked out from the ground as it was, so smoothing doesn't depend on which way it goes
        let mut changes = vec![];
        for j in lo.1..=hi.1 {
            for i in lo.0..=hi.0 {
                let w = b.shape.weight([i as f64 * SPACING - at[0], j as f64 * SPACING - at[1]], b.size);
                if w <= 0.0 {
                    continue;
                }
                let h = self.point((i, j));
                // how much of the way to where smoothing or flattening is headed: all of it,
                // held long enough in the middle
                let toward = |to: f64| h + (to - h) * (w * b.strength * seconds).min(1.0);
                let new = match b.mode {
                    Mode::Raise => h + w * b.strength * seconds,
                    Mode::Lower => h - w * b.strength * seconds,
                    Mode::Smooth => {
                        let around = [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)].map(|p| self.point(p));
                        toward(around.iter().sum::<f64>() / 4.0)
                    }
                    Mode::Flatten => toward(flat),
                };
                changes.push(((i, j), new.clamp(-MAX_HEIGHT, MAX_HEIGHT)));
            }
        }
        let mut touched = BTreeSet::new();
        for (p, h) in changes {
            let (key, i) = patch_of(p);
            let patch = self.patches.entry(key).or_insert_with(|| vec![0.0; (PATCH * PATCH) as usize]);
            if patch[i] != h as f32 {
                patch[i] = h as f32;
            }
            touched.insert(key);
        }
        touched
    }

    /// A patch with what's round its edges, to draw it or stand things on it.
    pub fn piece(&self, key: Point) -> Piece {
        let n = PATCH + 3;
        let first = (key.0 * PATCH - 1, key.1 * PATCH - 1);
        let mut heights = Vec::with_capacity((n * n) as usize);
        for j in 0..n {
            for i in 0..n {
                heights.push(self.point((first.0 + i, first.1 + j)) as f32);
            }
        }
        Piece { origin: [key.0 as f64 * PATCH as f64 * SPACING, key.1 as f64 * PATCH as f64 * SPACING], heights }
    }

    pub fn to_value(&self) -> Value {
        let mut o = Obj::new("dict");
        o.set("spacing", Value::Num(SPACING));
        o.set("patch", Value::Num(PATCH as f64));
        o.set("patches", Value::list(self.patches.iter().map(|(k, h)| {
            // in as few digits as read back the very same height
            let heights = h.iter().map(|x| Value::Num(x.to_string().parse().unwrap_or(0.0))).collect();
            Value::list(vec![Value::Num(k.0 as f64), Value::Num(k.1 as f64), Value::list(heights)])
        }).collect()));
        Value::obj(o)
    }

    pub fn from_value(v: &Value) -> Result<Terrain, String> {
        let damaged = || "the level's terrain is damaged".to_string();
        let Value::Obj(o) = v else { return Err(damaged()) };
        // made by a newer editor with a finer grid, which this one can't show
        let same = |k: &str, want: f64| matches!(o.get(k), Some(Value::Num(x)) if (*x - want).abs() < 1e-9);
        if !same("spacing", SPACING) || !same("patch", PATCH as f64) {
            return Err("the level's terrain was made by a newer Eza".to_string());
        }
        let mut t = Terrain::default();
        let Some(Value::List(patches)) = o.get("patches") else { return Ok(t) };
        for p in patches.iter() {
            let Value::List(p) = p else { return Err(damaged()) };
            let (Some(Value::Num(x)), Some(Value::Num(z)), Some(Value::List(h))) = (p.first(), p.get(1), p.get(2)) else { return Err(damaged()) };
            let heights = h.iter().map(|v| match v {
                Value::Num(n) if n.is_finite() => Some(n.clamp(-MAX_HEIGHT, MAX_HEIGHT) as f32),
                _ => None,
            }).collect::<Option<Vec<f32>>>().ok_or_else(damaged)?;
            if heights.len() != (PATCH * PATCH) as usize || !x.is_finite() || !z.is_finite() {
                return Err(damaged());
            }
            t.patches.insert((*x as i64, *z as i64), heights);
        }
        Ok(t)
    }
}

/// The height inside a grid square from its four corners (north-west, north-east, south-west,
/// south-east), `fx` and `fz` of the way across it. The square is two triangles split from its
/// north-east to its south-west corner, the way it's drawn.
fn between(c: [f64; 4], fx: f64, fz: f64) -> f64 {
    if fx + fz <= 1.0 {
        c[0] + (c[1] - c[0]) * fx + (c[2] - c[0]) * fz
    } else {
        c[3] + (c[2] - c[3]) * (1.0 - fx) + (c[1] - c[3]) * (1.0 - fz)
    }
}

/// One patch of ground, with a ring of heights round it from its neighbours so its edges are
/// shaded the same as theirs. `origin` is its north-west corner, in meters.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub origin: P,
    /// `(PATCH + 3)` squared heights, row by row, from one grid point north-west of the corner
    pub heights: Vec<f32>,
}

impl Piece {
    fn at(&self, i: i64, j: i64) -> f64 {
        let n = PATCH + 3;
        self.heights[((j + 1) * n + i + 1) as usize] as f64
    }

    /// How high it is at a spot, in meters from the level's middle. `None` off the patch.
    pub fn height(&self, at: P) -> Option<f64> {
        let (x, z) = ((at[0] - self.origin[0]) / SPACING, (at[1] - self.origin[1]) / SPACING);
        let size = PATCH as f64;
        if !(0.0..=size).contains(&x) || !(0.0..=size).contains(&z) {
            return None;
        }
        let (i, j) = ((x.floor() as i64).min(PATCH - 1), (z.floor() as i64).min(PATCH - 1));
        Some(between([self.at(i, j), self.at(i + 1, j), self.at(i, j + 1), self.at(i + 1, j + 1)], x - i as f64, z - j as f64))
    }

    /// The ground's surface, around the patch's corner, with its texture laid by the meter.
    /// `flat` lays it all at the level's ground instead, for the 2D view.
    pub fn mesh(&self, flat: bool) -> shape::Slab {
        let n = PATCH + 1;
        let mut s = shape::Slab { positions: vec![], normals: vec![], uvs: vec![], indices: vec![] };
        for j in 0..n {
            for i in 0..n {
                let h = if flat { 0.0 } else { self.at(i, j) };
                s.positions.push([(i as f64 * SPACING) as f32, h as f32, (j as f64 * SPACING) as f32]);
                let normal = if flat {
                    [0.0, 1.0, 0.0]
                } else {
                    let (dx, dz) = (self.at(i + 1, j) - self.at(i - 1, j), self.at(i, j + 1) - self.at(i, j - 1));
                    let v = [-dx, 2.0 * SPACING, -dz];
                    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
                    [(v[0] / l) as f32, (v[1] / l) as f32, (v[2] / l) as f32]
                };
                s.normals.push(normal);
                let world = [self.origin[0] + i as f64 * SPACING, self.origin[1] + j as f64 * SPACING];
                s.uvs.push([(world[0] / TILE) as f32, (world[1] / TILE) as f32]);
            }
        }
        let row = n as u32;
        for j in 0..PATCH as u32 {
            for i in 0..PATCH as u32 {
                let a = j * row + i;
                s.indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
            }
        }
        s
    }

    /// Each grid point's height as a shade from `lo` (dark) to `hi` (light), for the 2D view.
    pub fn shades(&self, lo: f64, hi: f64) -> Vec<[f32; 4]> {
        let n = PATCH + 1;
        let span = (hi - lo).max(1.0);
        let mut out = Vec::with_capacity((n * n) as usize);
        for j in 0..n {
            for i in 0..n {
                let t = ((self.at(i, j) - lo) / span).clamp(0.0, 1.0) as f32;
                let g = 0.12 + 0.76 * t;
                out.push([g, g, g, 1.0]);
            }
        }
        out
    }

    pub fn to_value(&self) -> Value {
        let mut o = Obj::new("dict");
        o.set("origin", Value::list(vec![Value::Num(self.origin[0]), Value::Num(self.origin[1])]));
        o.set("heights", Value::list(self.heights.iter().map(|h| Value::Num(*h as f64)).collect()));
        Value::obj(o)
    }

    /// Read back from a game's `terrain` object.
    pub fn from_obj(o: &Obj) -> Option<Piece> {
        let Some(Value::List(origin)) = o.get("origin") else { return None };
        let (Some(Value::Num(x)), Some(Value::Num(z))) = (origin.first(), origin.get(1)) else { return None };
        let Some(Value::List(h)) = o.get("heights") else { return None };
        let heights = h.iter().map(|v| match v {
            Value::Num(n) => Some(*n as f32),
            _ => None,
        }).collect::<Option<Vec<f32>>>()?;
        (heights.len() == ((PATCH + 3) * (PATCH + 3)) as usize).then_some(Piece { origin: [*x, *z], heights })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raised(at: P, seconds: f64) -> Terrain {
        let mut t = Terrain::default();
        t.sculpt(&Brush::default(), at, seconds, 0.0);
        t
    }

    #[test]
    fn a_brush_raises_a_hill_highest_in_its_middle() {
        let t = raised([0.0, 0.0], 1.0);
        // two meters a second in the middle, nothing at the edge or past it
        assert!((t.point((0, 0)) - 2.0).abs() < 1e-6);
        assert!(t.point((2, 0)) > 0.0 && t.point((2, 0)) < t.point((1, 0)));
        assert_eq!(t.point((4, 0)), 0.0);
        assert_eq!(t.point((9, 9)), 0.0);
        // held longer, it goes higher
        assert!(raised([0.0, 0.0], 2.0).point((0, 0)) > t.point((0, 0)));
        // a brush across the corner of four patches makes all four
        assert_eq!(t.patches.len(), 4);
    }

    #[test]
    fn each_shape_reaches_its_own_outline() {
        let size = 8.0;
        for shape in Shape::ALL {
            for p in shape.outline(size) {
                assert!((shape.reach(p, size) - 1.0).abs() < 1e-6, "{:?} {:?}", shape, p);
            }
            assert_eq!(shape.reach([0.0, 0.0], size), 0.0);
        }
        // a square reaches into its corners, a circle doesn't
        assert!(Shape::Square.weight([3.0, 3.0], size) > 0.0);
        assert_eq!(Shape::Circle.weight([3.0, 3.0], size), 0.0);
        // the triangle points north: farther out that way than south
        assert!(Shape::Triangle.weight([0.0, -3.0], size) > 0.0);
        assert_eq!(Shape::Triangle.weight([0.0, 3.0], size), 0.0);
    }

    #[test]
    fn lowering_smoothing_and_flattening() {
        let mut t = raised([0.0, 0.0], 1.0);
        let b = Brush { mode: Mode::Lower, ..Brush::default() };
        t.sculpt(&b, [0.0, 0.0], 2.0, 0.0);
        assert!(t.point((0, 0)) < 0.0);
        // a spike smoothed out comes down toward the ground round it
        let mut t = Terrain::default();
        t.sculpt(&Brush { size: 1.0, strength: 10.0, ..Brush::default() }, [0.0, 0.0], 1.0, 0.0);
        let spike = t.point((0, 0));
        t.sculpt(&Brush { mode: Mode::Smooth, size: 4.0, ..Brush::default() }, [0.0, 0.0], 0.2, 0.0);
        assert!(t.point((0, 0)) < spike);
        // flattening a hill to 0.5 m brings its middle all the way there
        let mut t = raised([0.0, 0.0], 1.0);
        t.sculpt(&Brush { mode: Mode::Flatten, ..Brush::default() }, [0.0, 0.0], 5.0, 0.5);
        assert!((t.point((0, 0)) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn the_height_between_points_follows_the_drawn_triangles() {
        let mut t = Terrain::default();
        t.patches.insert((0, 0), vec![0.0; (PATCH * PATCH) as usize]);
        t.patches.get_mut(&(0, 0)).unwrap()[(PATCH + 1) as usize] = 2.0; // point (1, 1)
        assert_eq!(t.height([1.0, 1.0]), Some(2.0));
        // on the line between two low corners it's low, and halfway up the slope to the high one
        assert_eq!(t.height([0.5, 0.5]), Some(0.0));
        assert_eq!(t.height([1.5, 1.5]), Some(0.0));
        assert_eq!(t.height([0.75, 0.75]), Some(1.0));
        assert_eq!(t.height([-1.0, 0.5]), None);
        // a piece of it agrees
        let piece = t.piece((0, 0));
        for at in [[1.0, 1.0], [0.5, 0.5], [1.5, 1.5], [1.25, 0.6]] {
            assert!((piece.height(at).unwrap() - t.height(at).unwrap()).abs() < 1e-6);
        }
    }

    #[test]
    fn a_line_of_sight_meets_the_hill() {
        let t = raised([0.0, 0.0], 1.0);
        let hit = t.hit([0.0, 10.0, 0.0], [0.0, -1.0, 0.0], 100.0).unwrap();
        assert!((hit[1] - 2.0).abs() < 1e-6);
        // at a slant from the side, it lands on the hill's slope
        let hit = t.hit([-20.0, 1.0, 0.5], [1.0, 0.0, 0.0], 100.0).unwrap();
        assert!(hit[0] < 0.0 && hit[0] > -4.0, "{:?}", hit);
        assert!(t.hit([0.0, 10.0, 0.0], [0.0, 1.0, 0.0], 100.0).is_none());
    }

    #[test]
    fn terrain_is_saved_and_read_back() {
        let t = raised([3.0, -5.0], 0.7);
        let back = Terrain::from_value(&t.to_value()).unwrap();
        assert_eq!(back.patches.len(), t.patches.len());
        // exactly, or saving would find the level doesn't read back the same
        assert_eq!(back, t);
        // and in few digits
        let text = crate::json::to_json(&t.to_value()).unwrap();
        assert!(text.len() < t.patches.len() * 256 * 12, "{}", text.len());
        let mut o = Obj::new("dict");
        o.set("spacing", Value::Num(0.5));
        o.set("patch", Value::Num(PATCH as f64));
        assert!(Terrain::from_value(&Value::obj(o)).is_err());
        // what a game reads back is the same piece
        let piece = t.piece((0, -1));
        let Value::Obj(o) = piece.to_value() else { panic!() };
        assert_eq!(Piece::from_obj(&o), Some(piece));
    }

    #[test]
    fn a_patch_mesh_has_a_square_for_every_grid_square() {
        let m = raised([0.0, 0.0], 1.0).piece((0, 0)).mesh(false);
        assert_eq!(m.positions.len(), ((PATCH + 1) * (PATCH + 1)) as usize);
        assert_eq!(m.indices.len(), (PATCH * PATCH * 6) as usize);
        assert!((m.positions[0][1] - 2.0).abs() < 1e-6);
        assert!(m.normals.iter().all(|n| n[1] > 0.0));
    }
}
