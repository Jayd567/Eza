//! Finding a way around a 3D scene: the walls and other solid things are drawn onto a grid of
//! small squares on the ground, and a path is searched for through the free ones, then
//! straightened so characters walk in lines rather than zigzags.

/// Something solid standing on the ground: a box turned around the up axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub center: [f64; 3],
    pub half: [f64; 3],
    /// the turn around the up axis, in radians
    pub yaw: f64,
}

/// How wide a walker is from its middle, with a little to spare: paths keep this far from
/// walls. A character is 0.4 across from its middle.
pub const RADIUS: f64 = 0.5;
/// Things lower than this are stepped over, things higher than this are walked under.
const STEP: f64 = 0.35;
const HEAD: f64 = 1.8;
/// How much room to leave around the solid things, so paths can go round the outside.
const MARGIN: f64 = 6.0;
const CELL: f64 = 0.25;
const MOST_CELLS: usize = 4_000_000;

#[derive(Clone, Debug)]
pub struct Grid {
    origin: [f64; 2],
    cell: f64,
    w: usize,
    h: usize,
    blocked: Vec<bool>,
}

impl Grid {
    /// Draws the solid things onto a grid that also covers the points in `around`.
    pub fn build(blocks: &[Block], around: &[[f64; 2]]) -> Grid {
        // only what's in the way of someone walking counts
        let solid: Vec<&Block> = blocks.iter().filter(|b| b.center[1] + b.half[1] > STEP && b.center[1] - b.half[1] < HEAD).collect();
        let mut lo = [f64::MAX; 2];
        let mut hi = [f64::MIN; 2];
        let mut grow = |p: [f64; 2]| {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        };
        for b in &solid {
            let r = b.half[0].hypot(b.half[2]);
            grow([b.center[0] - r, b.center[2] - r]);
            grow([b.center[0] + r, b.center[2] + r]);
        }
        for p in around {
            grow(*p);
        }
        if lo[0] > hi[0] {
            lo = [0.0, 0.0];
            hi = [0.0, 0.0];
        }
        let (lo, hi) = ([lo[0] - MARGIN, lo[1] - MARGIN], [hi[0] + MARGIN, hi[1] + MARGIN]);
        let mut cell = CELL;
        while ((hi[0] - lo[0]) / cell).ceil() * ((hi[1] - lo[1]) / cell).ceil() > MOST_CELLS as f64 {
            cell *= 2.0;
        }
        let (w, h) = (((hi[0] - lo[0]) / cell).ceil() as usize, ((hi[1] - lo[1]) / cell).ceil() as usize);
        let mut g = Grid { origin: lo, cell, w, h, blocked: vec![false; w * h] };
        for b in solid {
            let (sin, cos) = b.yaw.sin_cos();
            let (ex, ez) = (b.half[0] + RADIUS, b.half[2] + RADIUS);
            let r = ex.hypot(ez);
            let (c0, r0) = g.cell_of([b.center[0] - r, b.center[2] - r]);
            let (c1, r1) = g.cell_of([b.center[0] + r, b.center[2] + r]);
            for row in r0..=r1 {
                for col in c0..=c1 {
                    let p = g.middle(col, row);
                    let d = [p[0] - b.center[0], p[1] - b.center[2]];
                    // into the box's own axes, the same turn the physics uses
                    let (x, z) = (d[0] * cos - d[1] * sin, d[0] * sin + d[1] * cos);
                    if x.abs() <= ex && z.abs() <= ez {
                        g.blocked[row * w + col] = true;
                    }
                }
            }
        }
        g
    }

    /// Whether the grid reaches these points, so it doesn't need building again for them.
    pub fn covers(&self, p: [f64; 2]) -> bool {
        p[0] >= self.origin[0] && p[1] >= self.origin[1] && p[0] < self.origin[0] + self.w as f64 * self.cell && p[1] < self.origin[1] + self.h as f64 * self.cell
    }

    fn cell_of(&self, p: [f64; 2]) -> (usize, usize) {
        let c = ((p[0] - self.origin[0]) / self.cell).floor().clamp(0.0, (self.w - 1) as f64) as usize;
        let r = ((p[1] - self.origin[1]) / self.cell).floor().clamp(0.0, (self.h - 1) as f64) as usize;
        (c, r)
    }

    fn middle(&self, col: usize, row: usize) -> [f64; 2] {
        [self.origin[0] + (col as f64 + 0.5) * self.cell, self.origin[1] + (row as f64 + 0.5) * self.cell]
    }

    fn free(&self, col: usize, row: usize) -> bool {
        !self.blocked[row * self.w + col]
    }

    /// The free square nearest a point, within a few meters. Of squares about as near as each
    /// other, the one on the side of `toward` (where the walker comes from).
    fn nearest_free(&self, p: [f64; 2], toward: [f64; 2]) -> Option<(usize, usize)> {
        let (col, row) = self.cell_of(p);
        if self.free(col, row) {
            return Some((col, row));
        }
        let reach = (3.0 / self.cell) as i64;
        let mut best: Option<((usize, usize), f64)> = None;
        for dr in -reach..=reach {
            for dc in -reach..=reach {
                let (c, r) = (col as i64 + dc, row as i64 + dr);
                if c < 0 || r < 0 || c >= self.w as i64 || r >= self.h as i64 || !self.free(c as usize, r as usize) {
                    continue;
                }
                let m = self.middle(c as usize, r as usize);
                let score = (m[0] - p[0]).hypot(m[1] - p[1]) + 0.1 * (m[0] - toward[0]).hypot(m[1] - toward[1]);
                if best.is_none_or(|b| score < b.1) {
                    best = Some(((c as usize, r as usize), score));
                }
            }
        }
        best.map(|b| b.0)
    }

    /// Whether a walker can go straight from `a` to `b` without touching anything solid.
    fn clear_line(&self, a: [f64; 2], b: [f64; 2]) -> bool {
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let steps = (len / (self.cell * 0.5)).ceil().max(1.0) as usize;
        (0..=steps).all(|i| {
            let t = i as f64 / steps as f64;
            let (c, r) = self.cell_of([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            self.free(c, r)
        })
    }

    /// The way from `from` to `to` on the ground, as the points to walk to in turn (the last is
    /// `to`, or the nearest free place to it). `None` if there's no way there.
    pub fn path(&self, from: [f64; 2], to: [f64; 2]) -> Option<Vec<[f64; 2]>> {
        let start = self.nearest_free(from, to)?;
        let goal = self.nearest_free(to, from)?;
        let id = |(c, r): (usize, usize)| r * self.w + c;
        let h = |(c, r): (usize, usize)| {
            let (dx, dy) = ((c as f64 - goal.0 as f64).abs(), (r as f64 - goal.1 as f64).abs());
            dx.max(dy) + (std::f64::consts::SQRT_2 - 1.0) * dx.min(dy)
        };
        let mut cost = vec![f64::INFINITY; self.w * self.h];
        let mut came = vec![usize::MAX; self.w * self.h];
        let mut open = std::collections::BinaryHeap::new();
        cost[id(start)] = 0.0;
        open.push(Open(h(start), id(start)));
        let mut found = false;
        while let Some(Open(_, at)) = open.pop() {
            if at == id(goal) {
                found = true;
                break;
            }
            let (c, r) = (at % self.w, at / self.w);
            for (dc, dr) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                let (nc, nr) = (c as i64 + dc, r as i64 + dr);
                if nc < 0 || nr < 0 || nc >= self.w as i64 || nr >= self.h as i64 {
                    continue;
                }
                let (nc, nr) = (nc as usize, nr as usize);
                if !self.free(nc, nr) {
                    continue;
                }
                // never cut across the corner of something solid
                if dc != 0 && dr != 0 && (!self.free(nc, r) || !self.free(c, nr)) {
                    continue;
                }
                let step = if dc != 0 && dr != 0 { std::f64::consts::SQRT_2 } else { 1.0 };
                let n = id((nc, nr));
                let through = cost[at] + step;
                if through < cost[n] {
                    cost[n] = through;
                    came[n] = at;
                    open.push(Open(through + h((nc, nr)), n));
                }
            }
        }
        if !found {
            return None;
        }
        let mut cells = vec![id(goal)];
        while *cells.last().unwrap() != id(start) {
            cells.push(came[*cells.last().unwrap()]);
        }
        cells.reverse();
        let mut points: Vec<[f64; 2]> = cells.iter().map(|i| self.middle(i % self.w, i / self.w)).collect();
        // the goal itself where it's free, rather than the middle of its square
        let (gc, gr) = self.cell_of(to);
        if self.free(gc, gr) {
            *points.last_mut().unwrap() = to;
        }
        // straight lines wherever nothing's in the way
        let mut out = vec![];
        let mut at = from;
        let mut i = 0;
        while i < points.len() {
            let mut far = i;
            for j in (i..points.len()).rev() {
                if self.clear_line(at, points[j]) {
                    far = j;
                    break;
                }
            }
            out.push(points[far]);
            at = points[far];
            i = far + 1;
        }
        Some(out)
    }
}

/// A square waiting to be looked at, the cheapest first.
struct Open(f64, usize);

impl PartialEq for Open {
    fn eq(&self, o: &Self) -> bool {
        self.0 == o.0
    }
}
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(a: [f64; 2], b: [f64; 2]) -> Block {
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dz);
        // a wall along x turned to run from a to b, the way the levels lay them out
        Block { center: [(a[0] + b[0]) / 2.0, 1.5, (a[1] + b[1]) / 2.0], half: [len / 2.0, 1.5, 0.1], yaw: dz.atan2(dx) }
    }

    fn length(from: [f64; 2], path: &[[f64; 2]]) -> f64 {
        let mut at = from;
        let mut total = 0.0;
        for p in path {
            total += (p[0] - at[0]).hypot(p[1] - at[1]);
            at = *p;
        }
        total
    }

    #[test]
    fn an_open_field_is_one_straight_line() {
        let g = Grid::build(&[], &[[0.0, 0.0], [10.0, 5.0]]);
        assert_eq!(g.path([0.0, 0.0], [10.0, 5.0]), Some(vec![[10.0, 5.0]]));
    }

    #[test]
    fn a_wall_is_walked_round_and_a_doorway_walked_through() {
        // a wall across the way from z = -10 to 10 at x = 0, with a doorway at z 2 to 4
        let blocks = [wall([0.0, -10.0], [0.0, 2.0]), wall([0.0, 4.0], [0.0, 10.0])];
        let g = Grid::build(&blocks, &[[-5.0, 0.0], [5.0, 0.0]]);
        let p = g.path([-5.0, 0.0], [5.0, 0.0]).unwrap();
        assert_eq!(*p.last().unwrap(), [5.0, 0.0]);
        // it goes through the doorway, not round the end of the wall
        assert!(p.iter().any(|q| q[1] > 2.0 && q[1] < 4.0 && q[0].abs() < 1.0), "{:?}", p);
        let len = length([-5.0, 0.0], &p);
        assert!(len < 14.0, "{}", len);
        // and never through the wall: every leg is clear
        let mut at = [-5.0, 0.0];
        for q in &p {
            assert!(g.clear_line(at, *q));
            at = *q;
        }
    }

    #[test]
    fn a_closed_room_has_no_way_in() {
        let room = [wall([0.0, 0.0], [6.0, 0.0]), wall([6.0, 0.0], [6.0, 6.0]), wall([6.0, 6.0], [0.0, 6.0]), wall([0.0, 6.0], [0.0, 0.0])];
        let g = Grid::build(&room, &[[-4.0, 3.0], [3.0, 3.0]]);
        assert_eq!(g.path([-4.0, 3.0], [3.0, 3.0]), None);
        // low things are stepped over and high ones walked under
        let low = Block { center: [0.0, 0.1, 0.0], half: [5.0, 0.1, 0.2], yaw: 0.0 };
        let high = Block { center: [0.0, 3.0, 0.0], half: [5.0, 0.2, 0.2], yaw: 0.0 };
        let g = Grid::build(&[low, high], &[[0.0, -3.0], [0.0, 3.0]]);
        assert_eq!(g.path([0.0, -3.0], [0.0, 3.0]), Some(vec![[0.0, 3.0]]));
    }

    #[test]
    fn a_goal_inside_a_wall_gets_as_near_as_it_can() {
        let blocks = [wall([0.0, -5.0], [0.0, 5.0])];
        let g = Grid::build(&blocks, &[[-3.0, 0.0], [0.0, 0.0]]);
        let p = g.path([-3.0, 0.0], [0.0, 0.0]).unwrap();
        let end = *p.last().unwrap();
        assert!(end[0] < -0.3 && end[0] > -0.8, "{:?}", end);
    }
}
