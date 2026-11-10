//! Rooms and hallways painted onto a grid. Each painted square is built from a tileset's pieces,
//! chosen by what's next to it: a room gets a wall where it meets nothing, nothing where it meets
//! more room and a doorway where a hallway comes in; a hallway reaches out to whatever is beside
//! it and is closed off everywhere else.
//!
//! A tileset is an ordinary level with its pieces laid out side by side, so it's made and changed
//! with the same tools as any level. What the tiles build is ordinary walls, floors and lamps too:
//! games need nothing new to show it.
use super::*;

/// How many meters across a square of the grid is, unless a tileset says otherwise.
pub const DEFAULT_SIZE: f64 = 4.0;
/// The meters left between a tileset's pieces, so each one's outline is plain to see.
pub const GAP: f64 = 2.0;
/// The tileset that comes with Eza, which needs no file until it's changed.
pub const BASIC: &str = "Basic";
/// Where a level's tilesets are kept, beside it.
pub const FOLDER: &str = "tilesets";

/// Whether a tileset name is a plain file name, so a level from somewhere else can't point the
/// editor at a file outside its tilesets folder.
pub fn plain_name(name: &str) -> bool {
    use std::path::{Component, Path};
    let mut parts = Path::new(name).components();
    !name.is_empty() && !name.contains(['/', '\\', ':']) && matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none()
}

/// How wide the starter hallways are, in meters.
const HALL_WIDTH: f64 = 2.0;
/// How tall the starter doorways are.
const DOORWAY_HEIGHT: f64 = 2.4;

/// What a square is painted as.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Kind {
    Room,
    Hall,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Room => "room",
            Kind::Hall => "hallway",
        }
    }

    pub fn from_name(name: &str) -> Option<Kind> {
        [Kind::Room, Kind::Hall].into_iter().find(|k| k.name() == name)
    }
}

/// A painted square: what it is, and the tileset it's built from.
#[derive(Clone, PartialEq, Debug)]
pub struct Cell {
    pub kind: Kind,
    pub set: String,
}

/// A grid square, counted in squares from the middle of the level.
pub type At = (i64, i64);

/// The squares painted in a level, and what was built for each.
#[derive(Clone, PartialEq, Debug)]
pub struct Tiles {
    /// meters across a square: of the painted grid, or of a tileset's pieces
    pub size: f64,
    pub cells: BTreeMap<At, Cell>,
    /// the walls, floors and lamps each square built, by their ids
    pub made: BTreeMap<u64, At>,
    /// this level is a tileset: its pieces sit in the slots `slot` gives
    pub tileset: bool,
}

impl Default for Tiles {
    fn default() -> Self {
        Tiles { size: DEFAULT_SIZE, cells: BTreeMap::new(), made: BTreeMap::new(), tileset: false }
    }
}

impl Tiles {
    /// Nothing worth writing in the level file.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.made.is_empty() && !self.tileset
    }

    /// The square a point on the ground is in.
    pub fn at(&self, p: P) -> At {
        ((p[0] / self.size).floor() as i64, (p[1] / self.size).floor() as i64)
    }

    /// A square's corner with the smallest x and z.
    pub fn corner(&self, at: At) -> P {
        [at.0 as f64 * self.size, at.1 as f64 * self.size]
    }
}

/// The parts a tileset is made of. Each piece that faces a side is made for the side toward
/// smaller z (the top in the 2D view) and turned to face the others.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Piece {
    /// a room's floor, ceiling and anything else in the middle of it
    RoomFloor,
    /// the side of a room with nothing beyond it
    RoomWall,
    /// the side of a room a hallway comes into
    RoomDoorway,
    /// a hallway's middle, where its sides meet
    HallMiddle,
    /// a hallway carrying on out of one side
    HallRun,
    /// a hallway closed off on one side
    HallEnd,
}

impl Piece {
    pub const ALL: [Piece; 6] = [Piece::RoomFloor, Piece::RoomWall, Piece::RoomDoorway, Piece::HallMiddle, Piece::HallRun, Piece::HallEnd];

    pub fn name(self) -> &'static str {
        match self {
            Piece::RoomFloor => "Room Floor",
            Piece::RoomWall => "Room Wall",
            Piece::RoomDoorway => "Room Doorway",
            Piece::HallMiddle => "Hallway Middle",
            Piece::HallRun => "Hallway Run",
            Piece::HallEnd => "Hallway End",
        }
    }

    /// Whether it's made for one side of the square, which is then marked on its slot.
    pub fn faces_a_side(self) -> bool {
        !matches!(self, Piece::RoomFloor | Piece::HallMiddle)
    }

    fn index(self) -> usize {
        Piece::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }

    /// Where the piece is laid out in a tileset: rooms along the first row, hallways the second.
    pub fn slot(self, size: f64) -> (P, P) {
        let (column, row) = ((self.index() % 3) as f64, (self.index() / 3) as f64);
        let lo = [column * (size + GAP), row * (size + GAP)];
        (lo, [lo[0] + size, lo[1] + size])
    }
}

/// A tileset's pieces, each its own small level measured from its slot's corner.
#[derive(Clone, PartialEq, Debug)]
pub struct Tileset {
    pub size: f64,
    pub pieces: Vec<Level>,
}

impl Tileset {
    /// Cuts a tileset's level into its pieces: everything goes with the slot it's in.
    pub fn from_level(doc: &Level) -> Tileset {
        let size = doc.tiles.size;
        // a little past the edges, since walls sit on a slot's edge and are thick
        let reach = GAP * 0.4;
        let slot_of = |p: P| {
            Piece::ALL.into_iter().find(|piece| {
                let (lo, hi) = piece.slot(size);
                p[0] >= lo[0] - reach && p[0] <= hi[0] + reach && p[1] >= lo[1] - reach && p[1] <= hi[1] + reach
            })
        };
        let middle = |pts: &[P]| {
            let n = pts.len().max(1) as f64;
            [pts.iter().map(|p| p[0]).sum::<f64>() / n, pts.iter().map(|p| p[1]).sum::<f64>() / n]
        };
        let pieces = Piece::ALL
            .into_iter()
            .map(|piece| {
                let (lo, _) = piece.slot(size);
                let mut part = Level { verts: doc.verts.clone(), next_id: doc.next_id, ..Level::default() };
                part.tiles.size = size;
                for (id, w) in &doc.walls {
                    if doc.ends(*id).is_some_and(|(a, b)| slot_of(middle(&[a, b])) == Some(piece)) {
                        part.walls.insert(*id, w.clone());
                    }
                }
                for (id, f) in &doc.floors {
                    let corners: Vec<P> = f.corners.iter().filter_map(|c| doc.verts.get(c).copied()).collect();
                    if slot_of(middle(&corners)) == Some(piece) {
                        part.floors.insert(*id, f.clone());
                    }
                }
                for (id, l) in &doc.lamps {
                    if slot_of([l.at[0], l.at[2]]) == Some(piece) {
                        part.lamps.insert(*id, l.clone());
                    }
                }
                part.openings = doc.openings.iter().filter(|(_, o)| part.walls.contains_key(&o.wall)).map(|(id, o)| (*id, o.clone())).collect();
                part.cuts = doc.cuts.iter().filter(|(_, c)| part.walls.contains_key(&c.wall)).map(|(id, c)| (*id, c.clone())).collect();
                part.prune();
                for p in part.verts.values_mut() {
                    *p = [p[0] - lo[0], p[1] - lo[1]];
                }
                for l in part.lamps.values_mut() {
                    l.at[0] -= lo[0];
                    l.at[2] -= lo[1];
                }
                part
            })
            .collect();
        Tileset { size, pieces }
    }

    pub fn piece(&self, piece: Piece) -> &Level {
        &self.pieces[piece.index()]
    }

    pub fn basic() -> Tileset {
        Tileset::from_level(&basic())
    }
}

/// The tileset Eza comes with, as the level it's made from: plain rooms 4 m across and 3 m high,
/// joined by hallways 2 m wide.
pub fn basic() -> Level {
    let size = DEFAULT_SIZE;
    let mut doc = Level::default();
    doc.tiles = Tiles { size, tileset: true, ..Tiles::default() };
    let wall = |doc: &mut Level, piece: Piece, a: P, b: P| {
        let (lo, _) = piece.slot(size);
        let at = |p: P| [lo[0] + p[0], lo[1] + p[1]];
        doc.add_wall(Snap::Free(at(a)), Snap::Free(at(b)), DEFAULT_HEIGHT, DEFAULT_THICKNESS)
    };
    let slab = |doc: &mut Level, piece: Piece, a: P, b: P| {
        let (lo, _) = piece.slot(size);
        let at = |p: P| [lo[0] + p[0], lo[1] + p[1]];
        doc.add_floor_box(at(a), at(b), false);
        doc.add_floor_box(at(a), at(b), true);
    };
    let (near, far) = ((size - HALL_WIDTH) / 2.0, (size + HALL_WIDTH) / 2.0);
    slab(&mut doc, Piece::RoomFloor, [0.0, 0.0], [size, size]);
    wall(&mut doc, Piece::RoomWall, [0.0, 0.0], [size, 0.0]);
    // in three, so the hallway's walls join it where they meet it
    wall(&mut doc, Piece::RoomDoorway, [0.0, 0.0], [near, 0.0]);
    wall(&mut doc, Piece::RoomDoorway, [far, 0.0], [size, 0.0]);
    if let Some(id) = wall(&mut doc, Piece::RoomDoorway, [near, 0.0], [far, 0.0]) {
        // as wide as the hallway between its walls
        let mut door = Opening::new(id, OpeningKind::Door, HALL_WIDTH / 2.0);
        door.width = HALL_WIDTH - DEFAULT_THICKNESS;
        door.height = DOORWAY_HEIGHT;
        let o = doc.new_id();
        doc.openings.insert(o, door);
    }
    slab(&mut doc, Piece::HallMiddle, [near, near], [far, far]);
    slab(&mut doc, Piece::HallRun, [near, 0.0], [far, near]);
    wall(&mut doc, Piece::HallRun, [near, 0.0], [near, near]);
    wall(&mut doc, Piece::HallRun, [far, 0.0], [far, near]);
    wall(&mut doc, Piece::HallEnd, [near, near], [far, near]);
    doc
}

/// The four sides of a square, in turns from the one pieces are made for: toward smaller z, then
/// larger x, larger z and smaller x.
const SIDES: [At; 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// A point on the ground rounded to a tenth of a millimetre, for finding corners in the same place.
fn key(p: P) -> (i64, i64) {
    ((p[0] * 1e4).round() as i64, (p[1] * 1e4).round() as i64)
}

impl Level {
    /// Paints squares, or rubs them out with `None`, and builds them and the squares beside them
    /// again. Returns how many squares changed.
    pub fn paint_tiles(&mut self, squares: &[At], cell: Option<&Cell>, sets: &BTreeMap<String, Tileset>) -> usize {
        let mut changed = BTreeSet::new();
        for at in squares {
            if self.tiles.cells.get(at) != cell {
                match cell {
                    Some(c) => self.tiles.cells.insert(*at, c.clone()),
                    None => self.tiles.cells.remove(at),
                };
                changed.insert(*at);
            }
        }
        let around: BTreeSet<At> = changed.iter().flat_map(|at| std::iter::once(*at).chain(SIDES.iter().map(|d| (at.0 + d.0, at.1 + d.1)))).collect();
        self.build_tiles(&around, sets);
        changed.len()
    }

    /// Builds every square painted from one tileset again, or every square with `None`: after the
    /// tileset has changed.
    pub fn rebuild_tiles(&mut self, set: Option<&str>, sets: &BTreeMap<String, Tileset>) -> usize {
        let which: BTreeSet<At> = self.tiles.cells.iter().filter(|(_, c)| set.is_none_or(|s| c.set == s)).map(|(at, _)| *at).collect();
        self.build_tiles(&which, sets);
        which.len()
    }

    /// Takes away what these squares built before, and builds the painted ones again from their
    /// tilesets. A square whose tileset isn't there is built from the starter one.
    fn build_tiles(&mut self, which: &BTreeSet<At>, sets: &BTreeMap<String, Tileset>) {
        let gone: Vec<u64> = self.tiles.made.iter().filter(|(_, at)| which.contains(at)).map(|(id, _)| *id).collect();
        for id in &gone {
            self.walls.remove(id);
            self.floors.remove(id);
            self.lamps.remove(id);
            self.tiles.made.remove(id);
        }
        self.prune();
        let mut corners: HashMap<(i64, i64), u64> = self.verts.iter().map(|(id, p)| (key(*p), *id)).collect();
        let basic = Tileset::basic();
        for at in which {
            let Some(cell) = self.tiles.cells.get(at).cloned() else { continue };
            let set = sets.get(&cell.set).unwrap_or(&basic);
            let beside = |side: usize| self.tiles.cells.get(&(at.0 + SIDES[side].0, at.1 + SIDES[side].1)).map(|c| c.kind);
            let mut pieces = vec![];
            match cell.kind {
                Kind::Room => {
                    pieces.push((Piece::RoomFloor, 0));
                    for side in 0..4 {
                        match beside(side) {
                            None => pieces.push((Piece::RoomWall, side)),
                            Some(Kind::Hall) => pieces.push((Piece::RoomDoorway, side)),
                            Some(Kind::Room) => {}
                        }
                    }
                }
                Kind::Hall => {
                    pieces.push((Piece::HallMiddle, 0));
                    for side in 0..4 {
                        pieces.push((if beside(side).is_some() { Piece::HallRun } else { Piece::HallEnd }, side));
                    }
                }
            }
            let corner = self.tiles.corner(*at);
            for (piece, turns) in pieces {
                self.place(set.piece(piece), set.size, corner, turns, *at, &mut corners);
            }
        }
    }

    /// Copies a piece into a square, turned a quarter `turns` times about the square's middle.
    /// Its corners join any already in the same place.
    fn place(&mut self, piece: &Level, size: f64, corner: P, turns: usize, at: At, corners: &mut HashMap<(i64, i64), u64>) {
        let half = size / 2.0;
        let moved = |p: P| {
            let mut d = [p[0] - half, p[1] - half];
            for _ in 0..turns {
                d = [-d[1], d[0]];
            }
            [corner[0] + half + d[0], corner[1] + half + d[1]]
        };
        let mut new_corner: HashMap<u64, u64> = HashMap::new();
        let mut corner_for = |doc: &mut Level, v: u64| -> Option<u64> {
            if let Some(id) = new_corner.get(&v) {
                return Some(*id);
            }
            let p = moved(*piece.verts.get(&v)?);
            let id = *corners.entry(key(p)).or_insert_with(|| doc.add_vertex(p));
            new_corner.insert(v, id);
            Some(id)
        };
        for (old, w) in &piece.walls {
            let (Some(a), Some(b)) = (corner_for(self, w.a), corner_for(self, w.b)) else { continue };
            if a == b {
                continue;
            }
            let id = self.new_id();
            self.walls.insert(id, Wall { a, b, ..w.clone() });
            self.tiles.made.insert(id, at);
            for o in piece.openings.values().filter(|o| o.wall == *old) {
                let n = self.new_id();
                self.openings.insert(n, Opening { wall: id, ..o.clone() });
            }
            for c in piece.cuts.values().filter(|c| c.wall == *old) {
                let n = self.new_id();
                self.cuts.insert(n, Cut { wall: id, ..c.clone() });
            }
        }
        for f in piece.floors.values() {
            let Some(cs) = f.corners.iter().map(|c| corner_for(self, *c)).collect::<Option<Vec<u64>>>() else { continue };
            let id = self.new_id();
            self.floors.insert(id, Floor { corners: cs, ..f.clone() });
            self.tiles.made.insert(id, at);
        }
        for l in piece.lamps.values() {
            let p = moved([l.at[0], l.at[2]]);
            let id = self.new_id();
            self.lamps.insert(id, Lamp { at: [p[0], l.at[1], p[1]], ..l.clone() });
            self.tiles.made.insert(id, at);
        }
    }
}

/// The squares a stroke passes through from one square to the next, each beside the one before,
/// so a hallway dragged at a slant still joins up.
pub fn steps_between(from: At, to: At) -> Vec<At> {
    let (mut x, mut z) = from;
    let mut out = vec![];
    let (dx, dz) = ((to.0 - from.0).abs(), (to.1 - from.1).abs());
    let (sx, sz) = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
    // walks along whichever way is further behind its share of the line
    let (mut i, mut j) = (0, 0);
    while i < dx || j < dz {
        if (1 + 2 * i) * dz < (1 + 2 * j) * dx {
            x += sx;
            i += 1;
        } else {
            z += sz;
            j += 1;
        }
        out.push((x, z));
    }
    out
}

/// Every square in the rectangle between two squares.
pub fn squares_between(a: At, b: At) -> Vec<At> {
    let (x0, x1, z0, z1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    (x0..=x1).flat_map(|x| (z0..=z1).map(move |z| (x, z))).collect()
}

impl Tiles {
    pub fn to_value(&self) -> Value {
        let n = |x: f64| Value::Num(x);
        let mut o = Obj::new("dict");
        o.set("size", n(self.size));
        if self.tileset {
            o.set("tileset", Value::Bool(true));
        }
        o.set("cells", Value::list(self.cells.iter().map(|(at, c)| Value::list(vec![n(at.0 as f64), n(at.1 as f64), Value::Str(c.kind.name().to_string()), Value::Str(c.set.clone())])).collect()));
        o.set("made", Value::list(self.made.iter().map(|(id, at)| Value::list(vec![n(*id as f64), n(at.0 as f64), n(at.1 as f64)])).collect()));
        Value::obj(o)
    }

    pub fn from_value(v: &Value) -> Result<Tiles, String> {
        let damaged = || "the level's painted tiles are damaged".to_string();
        let Value::Obj(o) = v else { return Err(damaged()) };
        let mut tiles = Tiles::default();
        match o.get("size") {
            Some(Value::Num(s)) if *s > MIN_LENGTH && s.is_finite() => tiles.size = *s,
            _ => return Err(damaged()),
        }
        tiles.tileset = matches!(o.get("tileset"), Some(Value::Bool(true)));
        let num = |v: Option<&Value>| match v {
            Some(Value::Num(x)) if x.is_finite() => Ok(*x as i64),
            _ => Err(damaged()),
        };
        if let Some(Value::List(cells)) = o.get("cells") {
            for c in cells.iter() {
                let Value::List(c) = c else { return Err(damaged()) };
                let (Some(Value::Str(kind)), Some(Value::Str(set))) = (c.get(2), c.get(3)) else { return Err(damaged()) };
                let kind = Kind::from_name(kind).ok_or_else(damaged)?;
                let set = if plain_name(set) { set.to_string() } else { BASIC.to_string() };
                tiles.cells.insert((num(c.first())?, num(c.get(1))?), Cell { kind, set });
            }
        }
        if let Some(Value::List(made)) = o.get("made") {
            for m in made.iter() {
                let Value::List(m) = m else { return Err(damaged()) };
                tiles.made.insert(num(m.first())? as u64, (num(m.get(1))?, num(m.get(2))?));
            }
        }
        Ok(tiles)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sets() -> BTreeMap<String, Tileset> {
        BTreeMap::from([(BASIC.to_string(), Tileset::basic())])
    }

    fn room() -> Cell {
        Cell { kind: Kind::Room, set: BASIC.to_string() }
    }

    fn hall() -> Cell {
        Cell { kind: Kind::Hall, set: BASIC.to_string() }
    }

    #[test]
    fn tileset_names_stay_in_their_folder() {
        for bad in ["", "..", "../x", "a/b", r"a\b", "C:x", "/etc"] {
            assert!(!plain_name(bad), "{bad}");
        }
        assert!(plain_name("Tileset 1"));
        let mut t = Tiles::default();
        t.cells.insert((0, 0), Cell { kind: Kind::Room, set: "../../evil".into() });
        let back = Tiles::from_value(&t.to_value()).unwrap();
        assert_eq!(back.cells[&(0, 0)].set, BASIC);
    }

    /// The walls as their two ends, rounded, each written smaller end first, in order.
    fn walls(l: &Level) -> Vec<[[i64; 2]; 2]> {
        let r = |p: P| [(p[0] * 10.0).round() as i64, (p[1] * 10.0).round() as i64];
        let mut out: Vec<_> = l.walls.keys().filter_map(|id| l.ends(*id)).map(|(a, b)| {
            let (a, b) = (r(a), r(b));
            if a <= b { [a, b] } else { [b, a] }
        }).collect();
        out.sort();
        out
    }

    #[test]
    fn the_starter_tileset_has_every_piece() {
        let t = Tileset::basic();
        let count = |p: Piece| {
            let l = t.piece(p);
            (l.walls.len(), l.floors.len(), l.openings.len())
        };
        assert_eq!(count(Piece::RoomFloor), (0, 2, 0));
        assert_eq!(count(Piece::RoomWall), (1, 0, 0));
        assert_eq!(count(Piece::RoomDoorway), (3, 0, 1));
        assert_eq!(count(Piece::HallMiddle), (0, 2, 0));
        assert_eq!(count(Piece::HallRun), (2, 2, 0));
        assert_eq!(count(Piece::HallEnd), (1, 0, 0));
        // each piece is measured from its own slot: the wall runs along the top edge
        let w = t.piece(Piece::RoomWall);
        let id = *w.walls.keys().next().unwrap();
        assert_eq!(w.ends(id), Some(([0.0, 0.0], [4.0, 0.0])));
    }

    #[test]
    fn one_room_square_is_closed_on_all_four_sides() {
        let mut l = Level::default();
        assert_eq!(l.paint_tiles(&[(0, 0)], Some(&room()), &sets()), 1);
        assert_eq!(walls(&l), vec![[[0, 0], [0, 40]], [[0, 0], [40, 0]], [[0, 40], [40, 40]], [[40, 0], [40, 40]]]);
        assert_eq!(l.floors.len(), 2);
        // the corners are shared, so the room is one closed loop with no open ends
        assert_eq!((l.verts.len(), l.open_ends()), (4, 0));
    }

    #[test]
    fn rooms_side_by_side_open_into_each_other() {
        let mut l = Level::default();
        l.paint_tiles(&squares_between((0, 0), (1, 0)), Some(&room()), &sets());
        // no wall down the middle: six walls round the outside of the two squares
        assert_eq!(walls(&l).len(), 6);
        assert!(!walls(&l).contains(&[[40, 0], [40, 40]]));
        assert_eq!(l.open_ends(), 0);
        // painting the same again changes nothing
        let before = l.clone();
        assert_eq!(l.paint_tiles(&[(0, 0)], Some(&room()), &sets()), 0);
        assert_eq!(l, before);
    }

    #[test]
    fn a_hallway_comes_into_a_room_through_a_doorway() {
        let mut l = Level::default();
        l.paint_tiles(&[(0, 0)], Some(&room()), &sets());
        l.paint_tiles(&[(1, 0), (2, 0)], Some(&hall()), &sets());
        // the room's side toward the hallway has a door in it, as wide as the hallway inside
        assert_eq!(l.openings.len(), 1);
        let door = l.openings.values().next().unwrap();
        let (a, b) = l.ends(door.wall).unwrap();
        assert_eq!((a[0], b[0]), (4.0, 4.0));
        assert!((door.width - 1.8).abs() < 1e-9);
        // and the hallway's walls join the room's where they meet, so nothing is left open
        assert_eq!(l.open_ends(), 0);
        // the hallway runs straight: walls along both sides, closed at the far end
        let w = walls(&l);
        for side in [[[40, 10], [50, 10]], [[50, 10], [70, 10]], [[70, 10], [80, 10]], [[80, 10], [90, 10]], [[90, 10], [110, 10]], [[110, 10], [110, 30]]] {
            assert!(w.contains(&side), "{:?} in {:?}", side, w);
        }
        // and nothing closes it off where it meets the next square
        for open in [[[50, 10], [50, 30]], [[70, 10], [70, 30]], [[90, 10], [90, 30]]] {
            assert!(!w.contains(&open), "{:?} in {:?}", open, w);
        }
    }

    #[test]
    fn rubbing_out_puts_the_neighbours_walls_back() {
        let mut l = Level::default();
        l.paint_tiles(&squares_between((0, 0), (1, 0)), Some(&room()), &sets());
        let one = {
            let mut l = Level::default();
            l.paint_tiles(&[(0, 0)], Some(&room()), &sets());
            walls(&l)
        };
        assert_eq!(l.paint_tiles(&[(1, 0)], None, &sets()), 1);
        assert_eq!(walls(&l), one);
        assert_eq!(l.floors.len(), 2);
        assert!(l.tiles.made.keys().all(|id| l.walls.contains_key(id) || l.floors.contains_key(id)));
        // everything gone: nothing left behind, not even corners
        l.paint_tiles(&[(0, 0)], None, &sets());
        assert!(l.walls.is_empty() && l.floors.is_empty() && l.verts.is_empty() && l.tiles.made.is_empty());
    }

    #[test]
    fn hallway_corners_and_crossings_join_up() {
        let mut l = Level::default();
        // a plus sign: a crossing in the middle and a dead end on each arm
        l.paint_tiles(&[(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)], Some(&hall()), &sets());
        assert_eq!(l.open_ends(), 0);
        // the middle square has no walls of its own, only its four runs' sides
        let middle_walls = l.tiles.made.iter().filter(|(id, at)| **at == (0, 0) && l.walls.contains_key(id)).count();
        assert_eq!(middle_walls, 8);
    }

    #[test]
    fn walls_bent_into_a_turn_meet_at_corners() {
        let mut l = Level::default();
        l.paint_tiles(&[(0, 0), (1, 0), (1, 1)], Some(&hall()), &sets());
        // one closed outline round the whole bend
        assert_eq!(l.open_ends(), 0);
        assert_eq!(l.parts(), 1);
    }

    #[test]
    fn a_changed_tileset_rebuilds_its_squares() {
        let mut l = Level::default();
        l.paint_tiles(&squares_between((0, 0), (1, 1)), Some(&room()), &sets());
        let mut doc = basic();
        for w in doc.walls.values_mut() {
            w.height = 5.0;
        }
        let tall = BTreeMap::from([(BASIC.to_string(), Tileset::from_level(&doc))]);
        assert_eq!(l.rebuild_tiles(Some(BASIC), &tall), 4);
        assert_eq!(walls(&l).len(), 8);
        assert!(l.walls.values().all(|w| w.height == 5.0));
        // a lamp in a piece goes in every square built from it
        doc.add_lamp([2.0, 2.5, 2.0]);
        let lit = BTreeMap::from([(BASIC.to_string(), Tileset::from_level(&doc))]);
        l.rebuild_tiles(None, &lit);
        assert_eq!(l.lamps.len(), 4);
        let mut spots: Vec<[i64; 2]> = l.lamps.values().map(|x| [x.at[0] as i64, x.at[2] as i64]).collect();
        spots.sort();
        assert_eq!(spots, vec![[2, 2], [2, 6], [6, 2], [6, 6]]);
    }

    #[test]
    fn pieces_turn_to_face_their_side() {
        // a room wall with a window off to one end shows which way it was turned
        let mut doc = basic();
        let (lo, _) = Piece::RoomWall.slot(doc.tiles.size);
        let id = doc.walls.iter().find(|(id, _)| doc.ends(**id).is_some_and(|(a, _)| a == lo)).map(|(id, _)| *id).unwrap();
        doc.add_opening(id, OpeningKind::Window, [lo[0] + 1.0, lo[1]]);
        let sets = BTreeMap::from([(BASIC.to_string(), Tileset::from_level(&doc))]);
        let mut l = Level::default();
        l.paint_tiles(&[(0, 0)], Some(&room()), &sets);
        let mut at: Vec<[i64; 2]> = l.openings.keys().filter_map(|id| l.opening_at(*id)).map(|(m, _)| [(m[0] * 10.0).round() as i64, (m[1] * 10.0).round() as i64]).collect();
        at.sort();
        // a quarter of the way along each side, going round the same way
        assert_eq!(at, vec![[0, 30], [10, 0], [30, 40], [40, 10]]);
    }

    #[test]
    fn strokes_step_through_squares_that_touch() {
        assert_eq!(steps_between((0, 0), (3, 0)), vec![(1, 0), (2, 0), (3, 0)]);
        let slant = steps_between((0, 0), (2, 2));
        assert_eq!(slant.len(), 4);
        let mut last = (0, 0);
        for s in slant {
            assert_eq!((s.0 - last.0).abs() + (s.1 - last.1).abs(), 1);
            last = s;
        }
        assert_eq!(last, (2, 2));
        assert_eq!(steps_between((5, 5), (5, 5)), vec![]);
        assert_eq!(squares_between((1, 1), (0, 0)).len(), 4);
    }

    #[test]
    fn painted_tiles_are_saved_with_the_level() {
        let mut l = Level::default();
        l.paint_tiles(&[(0, 0)], Some(&room()), &sets());
        l.paint_tiles(&[(1, 0), (-3, 7)], Some(&hall()), &sets());
        let back = Level::from_text(&l.to_text().unwrap()).unwrap();
        assert_eq!(back, l);
        assert_eq!(back.tiles.cells.len(), 3);
        // and so is a tileset, which stays one
        let t = basic();
        let back = Level::from_text(&t.to_text().unwrap()).unwrap();
        assert!(back.tiles.tileset);
        assert_eq!(Tileset::from_level(&back), Tileset::basic());
    }
}
