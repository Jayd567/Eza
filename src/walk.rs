//! Characters walking somewhere on their own: `goblin.walk_to(player)` finds a way round the
//! walls and follows it a little every frame, finding it again as the target moves.
use crate::error::R;
use crate::interp::{Interp, VarRef};
use crate::nav::Grid;
use crate::value::*;

/// Where a walker is going: a fixed spot, or something that can move, looked up every frame.
#[derive(Clone)]
pub enum Target {
    Point([f64; 3]),
    Place(VarRef, Vec<PathEl>),
}

pub struct Walker {
    pub var: VarRef,
    pub path: Vec<PathEl>,
    pub target: Target,
    route: Vec<[f64; 2]>,
    /// frames until the way is worked out again
    replan_in: u32,
    /// where the target was when the way was last worked out
    planned_for: Option<[f64; 2]>,
}

impl Walker {
    pub fn new(var: VarRef, path: Vec<PathEl>, target: Target) -> Walker {
        Walker { var, path, target, route: vec![], replan_in: 0, planned_for: None }
    }
}

/// The level's solid things as a grid, kept until they change.
#[derive(Default)]
pub struct NavCache {
    key: u64,
    grid: Option<Grid>,
}

const DT: f64 = 1.0 / 60.0;
const DEFAULT_SPEED: f64 = 3.0;
/// The way is worked out again this often, in frames, and whenever the target moves this far.
const REPLAN_FRAMES: u32 = 30;
const REPLAN_MOVED: f64 = 1.0;
/// Close enough to a spot to call it reached.
const REACHED: f64 = 0.15;
/// A walker following something stops this far from it, rather than walking into it.
const FOLLOW_GAP: f64 = 1.2;

fn position(v: &Value) -> Option<[f64; 3]> {
    let Value::Obj(o) = v else { return None };
    match o.get("position") {
        Some(Value::List(l)) if l.len() == 3 => {
            let n = |i: usize| match &l[i] {
                Value::Num(x) => Some(*x),
                _ => None,
            };
            Some([n(0)?, n(1)?, n(2)?])
        }
        _ => None,
    }
}

fn list3(a: [f64; 3]) -> Value {
    Value::list(a.iter().map(|x| Value::Num(*x)).collect())
}

/// The way from one spot to another on the ground, round anything solid, as the spots to walk
/// to in turn. `None` if there's no way there.
pub fn route(it: &mut Interp, from: [f64; 2], to: [f64; 2]) -> Option<Vec<[f64; 2]>> {
    let blocks = crate::physics::blocks(it);
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for b in &blocks {
            for x in b.center.iter().chain(&b.half).chain([&b.yaw]) {
                x.to_bits().hash(&mut h);
            }
        }
        h.finish()
    };
    let cache = &mut it.nav;
    let fits = cache.grid.as_ref().is_some_and(|g| cache.key == key && g.covers(from) && g.covers(to));
    if !fits {
        cache.grid = Some(Grid::build(&blocks, &[from, to]));
        cache.key = key;
    }
    cache.grid.as_ref()?.path(from, to)
}

/// Moves every walker a frame along its way.
pub fn step(it: &mut Interp) -> R<()> {
    let mut walkers = std::mem::take(&mut it.walkers);
    let mut keep = vec![];
    for mut w in walkers.drain(..) {
        let root = w.var.borrow().get().clone();
        let Ok(me) = get_path(&root, &w.path, it.line) else { continue };
        let Value::Obj(o) = &me else { continue };
        if matches!(o.get("destroyed"), Some(Value::Bool(true))) {
            continue;
        }
        let Some(at) = position(&me) else { continue };
        let goal = match &w.target {
            Target::Point(p) => Some(*p),
            Target::Place(var, path) => {
                let root = var.borrow().get().clone();
                get_path(&root, path, it.line).ok().and_then(|v| position(&v))
            }
        };
        let Some(goal) = goal else { continue };
        let following = matches!(w.target, Target::Place(..));
        let (here, there) = ([at[0], at[2]], [goal[0], goal[2]]);
        let moved = w.planned_for.is_none_or(|p| (p[0] - there[0]).hypot(p[1] - there[1]) > REPLAN_MOVED);
        if w.replan_in == 0 || moved {
            w.route = route(it, here, there).unwrap_or_default();
            w.planned_for = Some(there);
            w.replan_in = REPLAN_FRAMES;
        } else {
            w.replan_in -= 1;
        }
        while w.route.first().is_some_and(|p| (p[0] - here[0]).hypot(p[1] - here[1]) < REACHED) && w.route.len() > 1 {
            w.route.remove(0);
        }
        let gap = (there[0] - here[0]).hypot(there[1] - here[1]);
        let done = if following { gap < FOLLOW_GAP } else { gap < REACHED || w.route.is_empty() && gap < 0.5 };
        // in meters a second; `speed` is the script's own to use as it likes
        let speed = match o.get("walk_speed") {
            Some(Value::Num(s)) => *s,
            _ => DEFAULT_SPEED,
        };
        let step = match (done, w.route.first()) {
            (false, Some(next)) => {
                let d = [next[0] - here[0], next[1] - here[1]];
                let len = d[0].hypot(d[1]);
                if len < 1e-9 { None } else { Some([d[0] / len, d[1] / len, len]) }
            }
            _ => None,
        };
        let mut n = (**o).clone();
        let physical = matches!(o.get("physics"), Some(Value::Bool(true)));
        match step {
            Some([dx, dz, left]) => {
                if physical {
                    let vy = match n.get("velocity") {
                        Some(Value::List(v)) if v.len() == 3 => match &v[1] {
                            Value::Num(y) => *y,
                            _ => 0.0,
                        },
                        _ => 0.0,
                    };
                    n.set("velocity", list3([dx * speed, vy, dz * speed]));
                } else {
                    let s = (speed * DT).min(left);
                    n.set("position", list3([at[0] + dx * s, at[1], at[2] + dz * s]));
                }
                // turn to face the way it's going
                let r = match n.get("rotation") {
                    Some(Value::List(v)) if v.len() == 3 => [0, 1, 2].map(|i| if let Value::Num(x) = v[i] { x } else { 0.0 }),
                    _ => [0.0; 3],
                };
                n.set("rotation", list3([r[0], dx.atan2(dz).to_degrees(), r[2]]));
                n.set("walking", Value::Bool(true));
            }
            None => {
                if physical {
                    if let Some(Value::List(v)) = n.get("velocity").cloned() {
                        if v.len() == 3 {
                            n.set("velocity", list3([0.0, if let Value::Num(y) = v[1] { y } else { 0.0 }, 0.0]));
                        }
                    }
                }
                n.set("walking", Value::Bool(false));
            }
        }
        let new = Value::obj(n);
        if !equals(&new, &me) {
            let root = w.var.borrow().get().clone();
            let updated = set_path(root, &w.path, new, it.line)?;
            it.commit(&w.var, updated);
        }
        // a walker sent to a spot is finished once it's there; one following something keeps on
        if !(done && !following) {
            keep.push(w);
        }
    }
    // walkers started during this frame come after the ones already going
    keep.append(&mut it.walkers);
    it.walkers = keep;
    Ok(())
}
