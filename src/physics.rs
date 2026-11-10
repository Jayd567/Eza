//! Basic physics: gravity plus box collisions against solid scene objects.
//! Opt in per entity with `physics=true`. Meshes (plane, cube, cylinder, sphere) are solid by default;
//! set `solid=false` to walk through one, or `solid=true` on any other scene node to make it an obstacle.
use crate::error::R;
use crate::interp::Interp;
use crate::methods::aabb_with;
use crate::value::*;

/// Velocities are in units per second; one tick is one 60 fps frame.
const DT: f64 = 1.0 / 60.0;
const DEFAULT_GRAVITY: f64 = -20.0;
/// How far under the ground something can sink, past its own height, and still be lifted out.
const GROUND_REACH: f64 = 0.5;
const SOLID_KINDS: &[&str] = &["plane", "cube", "cylinder", "sphere"];

/// An obstacle: a box turned around the up axis. In 3D physics only that turn counts.
struct Solid {
    center: [f64; 3],
    half: [f64; 3],
    cos: f64,
    sin: f64,
    /// a floor's outline on the ground: it's a slab of that shape, which pushes only up or down
    outline: Option<Vec<[f64; 2]>>,
    /// a patch of a level's ground, which holds up whatever is on it or has sunk a little in
    ground: Option<crate::level::terrain::Piece>,
}

/// How a body should be pushed to get out of a solid: the direction (length 1) and distance.
/// `None` if they aren't overlapping. The push is along one of the solid's own axes, so a body
/// slides along a diagonal wall instead of catching on it.
fn push_out(pos: [f64; 3], half: [f64; 3], s: &Solid) -> Option<([f64; 3], f64)> {
    if let Some(g) = &s.ground {
        let pen = g.height([pos[0], pos[2]])? - (pos[1] - half[1]);
        // far under it, something's in a cave, not stuck in the ground
        if pen <= 0.0 || pen > half[1] * 2.0 + GROUND_REACH {
            return None;
        }
        return Some(([0.0, 1.0, 0.0], pen));
    }
    if let Some(outline) = &s.outline {
        let pen = half[1] + s.half[1] - (pos[1] - s.center[1]).abs();
        if pen <= 0.0 || !crate::level::shape::contains(outline, [pos[0], pos[2]]) {
            return None;
        }
        let sign = if pos[1] >= s.center[1] { 1.0 } else { -1.0 };
        return Some(([0.0, sign, 0.0], pen));
    }
    let d = [pos[0] - s.center[0], pos[1] - s.center[1], pos[2] - s.center[2]];
    // the body's position and size, seen along the solid's axes
    let local = [d[0] * s.cos - d[2] * s.sin, d[1], d[0] * s.sin + d[2] * s.cos];
    let (c, n) = (s.cos.abs(), s.sin.abs());
    let body = [c * half[0] + n * half[2], half[1], n * half[0] + c * half[2]];
    let pen = [0, 1, 2].map(|i| body[i] + s.half[i] - local[i].abs());
    if pen.iter().any(|p| *p <= 0.0) {
        return None;
    }
    // push out along the axis with the smallest overlap
    let axis = (0..3).min_by(|&a, &b| pen[a].partial_cmp(&pen[b]).unwrap()).unwrap();
    let sign = if local[axis] >= 0.0 { 1.0 } else { -1.0 };
    let dir = match axis {
        0 => [s.cos, 0.0, -s.sin],
        1 => [0.0, 1.0, 0.0],
        _ => [s.sin, 0.0, s.cos],
    };
    Some((dir.map(|x| x * sign), pen[axis]))
}

fn vec3(v: Option<&Value>) -> Option<[f64; 3]> {
    if let Some(Value::List(l)) = v {
        if let (Some(Value::Num(x)), Some(Value::Num(y)), Some(Value::Num(z))) = (l.first(), l.get(1), l.get(2)) {
            return Some([*x, *y, *z]);
        }
    }
    None
}

fn list3(a: [f64; 3]) -> Value {
    Value::list(a.iter().map(|n| Value::Num(*n)).collect())
}

fn collect_solids(v: &Value, out: &mut Vec<Solid>) {
    let Value::Obj(o) = v else { return };
    let moving = matches!(o.get("physics"), Some(Value::Bool(true)));
    let solid = match o.get("solid") {
        Some(Value::Bool(b)) => *b,
        _ => SOLID_KINDS.contains(&o.type_name.as_str()),
    };
    if o.type_name == "terrain" && !matches!(o.get("solid"), Some(Value::Bool(false))) {
        if let Some(g) = crate::level::terrain::Piece::from_obj(o) {
            out.push(Solid { center: [0.0; 3], half: [0.0; 3], cos: 1.0, sin: 0.0, outline: None, ground: Some(g) });
        }
    } else if o.type_name == "floor" && !matches!(o.get("solid"), Some(Value::Bool(false))) {
        if let Some(f) = floor_solid(o) {
            out.push(f);
        }
    } else if solid && !moving {
        if let Some((center, half)) = aabb_with(o, true) {
            let yaw = vec3(o.get("rotation")).map_or(0.0, |r| r[1].to_radians());
            out.push(Solid { center, half, cos: yaw.cos(), sin: yaw.sin(), outline: None, ground: None });
        }
    }
    if let Some(Value::List(ch)) = o.get("children") {
        for c in ch.iter() {
            collect_solids(c, out);
        }
    }
}

/// The solid things in the scene, for finding a way round them. Floors aren't in the way of
/// anyone walking on them, and things that move by themselves are left out.
pub fn blocks(it: &Interp) -> Vec<crate::nav::Block> {
    let mut solids = vec![];
    if let Some(scene) = it.global("scene") {
        collect_solids(&scene, &mut solids);
    }
    for v in it.solid_values() {
        collect_solids(&v, &mut solids);
    }
    solids
        .into_iter()
        .filter(|s| s.outline.is_none() && s.ground.is_none())
        .map(|s| crate::nav::Block { center: s.center, half: s.half, yaw: s.sin.atan2(s.cos) })
        .collect()
}

/// A level's floor: its outline, and how high it is.
fn floor_solid(o: &Obj) -> Option<Solid> {
    let Some(Value::List(pts)) = o.get("points") else { return None };
    let outline = pts.iter().map(|p| match p {
        Value::List(xz) => match (xz.first(), xz.get(1)) {
            (Some(Value::Num(x)), Some(Value::Num(z))) => Some([*x, *z]),
            _ => None,
        },
        _ => None,
    }).collect::<Option<Vec<_>>>()?;
    let n = |k: &str| match o.get(k) {
        Some(Value::Num(x)) => Some(*x),
        _ => None,
    };
    let (bottom, thickness) = (n("bottom")?, n("thickness")?);
    Some(Solid { center: [0.0, bottom + thickness / 2.0, 0.0], half: [0.0, thickness / 2.0, 0.0], cos: 1.0, sin: 0.0, outline: Some(outline), ground: None })
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9)
}

/// Advances every `physics=true` entity (scene entities and spawned ones) by one frame.
pub fn step(it: &mut Interp) -> R<()> {
    let bodies = it.physics_vars();
    if bodies.is_empty() {
        return Ok(());
    }
    let mut solids = vec![];
    if let Some(scene) = it.global("scene") {
        collect_solids(&scene, &mut solids);
    }
    for v in it.solid_values() {
        collect_solids(&v, &mut solids);
    }
    // `scene gravity=-20` (like `stage gravity=`), or the older `param gravity = -20`
    let from_scene = match it.global("scene") {
        Some(Value::Obj(s)) => match s.get("gravity") {
            Some(Value::Num(g)) => Some(*g),
            _ => None,
        },
        _ => None,
    };
    let gravity = match (from_scene, it.global("gravity")) {
        (Some(g), _) => g,
        (None, Some(Value::Num(g))) => g,
        _ => DEFAULT_GRAVITY,
    };
    for var in bodies {
        let Value::Obj(o) = var.borrow().get().clone() else { continue };
        if matches!(o.get("destroyed"), Some(Value::Bool(true))) {
            continue;
        }
        let (Some(old_pos), Some((_, half))) = (vec3(o.get("position")), aabb_with(&o, true)) else { continue };
        let old_vel = vec3(o.get("velocity")).unwrap_or([0.0; 3]);
        let (mut pos, mut vel) = (old_pos, old_vel);

        vel[1] += gravity * DT;
        for i in 0..3 {
            pos[i] += vel[i] * DT;
        }
        let mut grounded = false;
        // a few passes so corners resolve cleanly
        for _ in 0..3 {
            for s in &solids {
                let Some((dir, depth)) = push_out(pos, half, s) else { continue };
                let into = vel[0] * dir[0] + vel[1] * dir[1] + vel[2] * dir[2];
                for i in 0..3 {
                    pos[i] += dir[i] * depth;
                    if into < 0.0 {
                        vel[i] -= dir[i] * into;
                    }
                }
                if dir[1] > 0.0 {
                    grounded = true;
                }
            }
        }
        let was_grounded = matches!(o.get("grounded"), Some(Value::Bool(true)));
        if close(pos, old_pos) && close(vel, old_vel) && grounded == was_grounded {
            continue; // at rest: don't spam the history
        }
        let mut n = (*o).clone();
        n.set("position", list3(pos));
        n.set("velocity", list3(vel));
        n.set("grounded", Value::Bool(grounded));
        it.commit(&var, Value::obj(n));
    }
    Ok(())
}

/// Advances every 2D `physics=true` sprite by one frame: gravity (the stage's `gravity`,
/// default -980 pixels/s^2), then pushes it out of solid sprites and tilemap tiles.
pub fn step2d(it: &mut Interp) -> R<()> {
    use crate::two_d::{aabb2d, is_2d, tiles_in, vec2};
    let bodies: Vec<_> = it
        .physics_vars()
        .into_iter()
        .filter(|v| matches!(v.borrow().get(), Value::Obj(o) if is_2d(o)))
        .collect();
    if bodies.is_empty() {
        return Ok(());
    }
    let stage = it.global("stage");
    let gravity = match &stage {
        Some(Value::Obj(s)) => match s.get("gravity") {
            Some(Value::Num(g)) => *g,
            _ => -980.0,
        },
        _ => -980.0,
    };
    // static obstacles: sprites with solid=true, and tilemaps (solid unless solid=false)
    let mut boxes: Vec<([f64; 2], [f64; 2])> = vec![];
    let mut maps: Vec<Value> = vec![];
    let mut add = |v: &Value| {
        let Value::Obj(o) = v else { return };
        if matches!(o.get("physics"), Some(Value::Bool(true))) || matches!(o.get("visible"), Some(Value::Bool(false))) {
            return;
        }
        if o.type_name == "tilemap" {
            if !matches!(o.get("solid"), Some(Value::Bool(false))) {
                maps.push(v.clone());
            }
        } else if matches!(o.get("solid"), Some(Value::Bool(true))) {
            if let Some(b) = aabb2d(o) {
                boxes.push(b);
            }
        }
    };
    if let Some(Value::Obj(s)) = &stage {
        if let Some(Value::List(kids)) = s.get("children") {
            kids.iter().for_each(&mut add);
        }
    }
    it.solid_values().iter().for_each(&mut add);

    for var in bodies {
        let Value::Obj(o) = var.borrow().get().clone() else { continue };
        if matches!(o.get("destroyed"), Some(Value::Bool(true))) {
            continue;
        }
        let (Some(old_pos), Some((c0, half))) = (vec2(o.get("position")), aabb2d(&o)) else { continue };
        let offset = [c0[0] - old_pos[0], c0[1] - old_pos[1]];
        let old_vel = vec2(o.get("velocity")).unwrap_or([0.0, 0.0]);
        let (mut pos, mut vel) = (old_pos, old_vel);
        vel[1] += gravity * DT;
        let mut grounded = false;
        // move along x, fix overlaps along x; then the same for y. Resolving one axis at a time
        // stops bodies from snagging on the seams between neighbouring tiles.
        for axis in 0..2 {
            pos[axis] += vel[axis] * DT;
            let c = [pos[0] + offset[0], pos[1] + offset[1]];
            let (lo, hi) = ([c[0] - half[0] - 1.0, c[1] - half[1] - 1.0], [c[0] + half[0] + 1.0, c[1] + half[1] + 1.0]);
            let mut nearby = boxes.clone();
            for m in &maps {
                if let Value::Obj(mo) = m {
                    nearby.extend(tiles_in(mo, lo, hi).into_iter().map(|t| (t.center, t.half)));
                }
            }
            for (bc, bh) in nearby {
                let c = [pos[0] + offset[0], pos[1] + offset[1]];
                let d = [c[0] - bc[0], c[1] - bc[1]];
                let pen = [half[0] + bh[0] - d[0].abs(), half[1] + bh[1] - d[1].abs()];
                if pen[0] <= 1e-6 || pen[1] <= 1e-6 {
                    continue;
                }
                // push back against the direction of travel on this axis
                let sign = if vel[axis] > 0.0 {
                    -1.0
                } else if vel[axis] < 0.0 {
                    1.0
                } else if d[axis] >= 0.0 {
                    1.0
                } else {
                    -1.0
                };
                pos[axis] += sign * pen[axis];
                if vel[axis] * sign < 0.0 {
                    vel[axis] = 0.0;
                }
                if axis == 1 && sign > 0.0 {
                    grounded = true;
                }
            }
        }
        let was_grounded = matches!(o.get("grounded"), Some(Value::Bool(true)));
        let same = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
        if same(pos, old_pos) && same(vel, old_vel) && grounded == was_grounded {
            continue;
        }
        let mut n = (*o).clone();
        n.set("position", Value::list(vec![Value::Num(pos[0]), Value::Num(pos[1])]));
        n.set("velocity", Value::list(vec![Value::Num(vel[0]), Value::Num(vel[1])]));
        n.set("grounded", Value::Bool(grounded));
        it.commit(&var, Value::obj(n));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: [f64; 3] = [0.4, 0.9, 0.4];

    /// A wall 10 long, turned by some degrees. At -45 it runs along the line x = z.
    fn wall(yaw_degrees: f64) -> Solid {
        let yaw = yaw_degrees.to_radians();
        Solid { center: [0.0; 3], half: [5.0, 1.5, 0.1], cos: yaw.cos(), sin: yaw.sin(), outline: None, ground: None }
    }

    #[test]
    fn straight_boxes_push_along_the_world_axes() {
        let (dir, depth) = push_out([0.0, 0.0, 0.3], BODY, &wall(0.0)).unwrap();
        assert_eq!(dir, [0.0, 0.0, 1.0]);
        assert!((depth - 0.2).abs() < 1e-9);
    }

    #[test]
    fn a_diagonal_wall_blocks_where_it_really_is() {
        assert!(push_out([3.0, 0.0, 3.0], BODY, &wall(-45.0)).is_some());
        assert!(push_out([3.0, 0.0, -3.0], BODY, &wall(-45.0)).is_none());
        // this spot is inside the wall when straight, and clear of it when turned
        assert!(push_out([4.0, 0.0, 0.0], BODY, &wall(0.0)).is_some());
        assert!(push_out([4.0, 0.0, 0.0], BODY, &wall(-45.0)).is_none());
    }

    #[test]
    fn the_ground_holds_up_what_stands_on_it() {
        let mut t = crate::level::terrain::Terrain::default();
        t.sculpt(&crate::level::terrain::Brush::default(), [4.0, 4.0], 1.0, 0.0);
        let Value::Obj(o) = t.piece((0, 0)).to_value() else { panic!() };
        let mut obj = Obj::new("terrain");
        for k in ["origin", "heights"] {
            obj.set(k, o.get(k).unwrap().clone());
        }
        let mut solids = vec![];
        collect_solids(&Value::obj(obj), &mut solids);
        let ground = &solids[0];
        let body = [0.4, 0.9, 0.4];
        // on top of the 2 m hill, sunk 0.1 m into it: lifted back out
        let (dir, depth) = push_out([4.0, 2.8, 4.0], body, ground).unwrap();
        assert_eq!(dir, [0.0, 1.0, 0.0]);
        assert!((depth - 0.1).abs() < 1e-6);
        // standing clear of it, and deep under it, nothing
        assert!(push_out([4.0, 3.0, 4.0], body, ground).is_none());
        assert!(push_out([4.0, -2.0, 4.0], body, ground).is_none());
        // off the patch, nothing
        assert!(push_out([-3.0, 0.0, 4.0], body, ground).is_none());
        // and it isn't in the way of finding a path
        assert!(solids.iter().all(|s| s.ground.is_some()));
    }

    #[test]
    fn a_floor_holds_up_what_stands_inside_it() {
        // an L-shaped floor from 1 to 1.2 m up
        let pts = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [2.0, 2.0], [2.0, 4.0], [0.0, 4.0]];
        let mut o = Obj::new("floor");
        o.set("points", Value::list(pts.iter().map(|p| Value::list(vec![Value::Num(p[0]), Value::Num(p[1])])).collect()));
        o.set("bottom", Value::Num(1.0));
        o.set("thickness", Value::Num(0.2));
        let floor = floor_solid(&o).unwrap();
        let body = [0.4, 0.9, 0.4];
        // sinking into it from above: pushed back up onto its top
        let (dir, depth) = push_out([1.0, 2.0, 1.0], body, &floor).unwrap();
        assert_eq!(dir, [0.0, 1.0, 0.0]);
        assert!((2.0 + depth - 2.1).abs() < 1e-9);
        // in the corner the L leaves out, nothing holds it up
        assert!(push_out([3.0, 2.0, 3.0], body, &floor).is_none());
        // well under it, nothing either
        assert!(push_out([1.0, -1.0, 1.0], body, &floor).is_none());
    }

    #[test]
    fn a_diagonal_wall_pushes_straight_out_of_its_face() {
        let (dir, _) = push_out([-0.2, 0.0, 0.2], BODY, &wall(-45.0)).unwrap();
        let side = 0.5f64.sqrt();
        assert!((dir[0] + side).abs() < 1e-9 && (dir[2] - side).abs() < 1e-9, "{:?}", dir);
    }
}
