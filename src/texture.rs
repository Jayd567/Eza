//! Pictures on walls: reading them, keeping them next to the level, and working out how they lie
//! on a wall. Plain data with no engine in it, so the editor and running games share the same
//! rules and they're tested without opening a window.
#![cfg_attr(not(feature = "engine"), allow(dead_code))]
use crate::level::WallBox;
use std::path::{Path, PathBuf};

/// The folder next to a level that holds its textures.
pub const FOLDER: &str = "textures";
pub const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "bmp"];
/// Bigger pictures are shrunk to this: graphics cards refuse very large ones, and walls don't need it.
pub const MAX_SIZE: u32 = 4096;

/// A picture ready for the graphics card: full size first, then each half size down to one pixel,
/// so it stays calm from far away instead of shimmering.
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub levels: u32,
    pub data: Vec<u8>,
    /// the picture's overall color, 0 to 1
    pub average: [f32; 3],
}

pub fn decode(bytes: &[u8]) -> Result<Decoded, String> {
    use image::imageops::{resize, FilterType};
    let mut level = image::load_from_memory(bytes).map_err(|_| "it isn't a picture Eza can read".to_string())?.into_rgba8();
    let biggest = level.width().max(level.height());
    if biggest > MAX_SIZE {
        let shrink = |x: u32| (x as u64 * MAX_SIZE as u64 / biggest as u64).max(1) as u32;
        level = resize(&level, shrink(level.width()), shrink(level.height()), FilterType::Triangle);
    }
    let (width, height) = level.dimensions();
    let (mut data, mut levels) = (level.as_raw().clone(), 1);
    while level.width() > 1 || level.height() > 1 {
        level = resize(&level, (level.width() / 2).max(1), (level.height() / 2).max(1), FilterType::Triangle);
        data.extend_from_slice(level.as_raw());
        levels += 1;
    }
    let last = level.get_pixel(0, 0).0;
    let average = [last[0] as f32 / 255.0, last[1] as f32 / 255.0, last[2] as f32 / 255.0];
    Ok(Decoded { width, height, levels, data, average })
}

pub fn read(path: &Path) -> Result<Decoded, String> {
    let bytes = std::fs::read(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "the file isn't there".to_string(),
        _ => e.to_string(),
    })?;
    decode(&bytes)
}

/// The folder a level is in. A bare file name is in the current folder.
pub fn level_dir(level: &Path) -> &Path {
    level.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

pub fn folder(level: &Path) -> PathBuf {
    level_dir(level).join(FOLDER)
}

/// Where a texture named in a level really is. A name that would reach outside the level's
/// folder (which a level that opened can't have) leads nowhere instead.
pub fn full_path(level: &Path, file: &str) -> PathBuf {
    match crate::level::stays_inside(file) {
        true => level_dir(level).join(file),
        false => level_dir(level).join(FOLDER).join("(not allowed)"),
    }
}

fn is_picture(path: &Path) -> bool {
    path.extension().is_some_and(|e| EXTENSIONS.contains(&e.to_string_lossy().to_lowercase().as_str()))
}

/// The textures in a level's folder, as a level names them, in order.
pub fn scan(level: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder(level)) else { return vec![] };
    let mut list: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_file() && is_picture(&e.path()))
        .map(|e| format!("{}/{}", FOLDER, e.file_name().to_string_lossy()))
        .collect();
    list.sort();
    list
}

/// Makes sure a texture is on disk before it goes on a wall.
pub fn ensure(level: &Path, file: &str) -> Result<(), String> {
    match full_path(level, file).exists() {
        true => Ok(()),
        false => Err("the file isn't there".to_string()),
    }
}

/// A level's texture, read and ready.
pub fn load(level: &Path, file: &str) -> Result<Decoded, String> {
    read(&full_path(level, file))
}

/// A picture of one plain color, as PNG bytes. For tests, which need pictures to work with.
#[cfg(any(test, feature = "engine"))]
pub fn plain_png(rgb: [u8; 3]) -> Vec<u8> {
    let picture = image::RgbImage::from_pixel(8, 8, image::Rgb(rgb));
    let mut bytes = std::io::Cursor::new(vec![]);
    picture.write_to(&mut bytes, image::ImageFormat::Png).expect("png");
    bytes.into_inner()
}

/// Copies a picture into the level's textures folder and gives the name to use for it. Nothing is
/// copied unless it can really be read. A different picture of the same name is never overwritten.
pub fn import(source: &Path, level: &Path) -> Result<String, String> {
    if !is_picture(source) {
        return Err("use a .png, .jpg, .gif or .bmp file".to_string());
    }
    let bytes = std::fs::read(source).map_err(|e| e.to_string())?;
    decode(&bytes)?;
    let dir = folder(level);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = source.file_stem().map_or("texture".to_string(), |s| s.to_string_lossy().to_string());
    let extension = source.extension().map_or(String::new(), |e| e.to_string_lossy().to_string());
    for n in 1.. {
        let name = if n == 1 { format!("{}.{}", stem, extension) } else { format!("{}-{}.{}", stem, n, extension) };
        let to = dir.join(&name);
        let same = std::fs::read(&to).ok().map(|there| there == bytes);
        if same != Some(false) {
            if same.is_none() {
                std::fs::write(&to, &bytes).map_err(|e| e.to_string())?;
            }
            return Ok(format!("{}/{}", FOLDER, name));
        }
    }
    unreachable!()
}

/// The folder beside a level's textures that holds the maps drawn textures are lit with.
pub const MAPS: &str = "maps";

/// Where a drawn texture's maps are kept: which way its surface faces, how deep it goes and how
/// rough it is. They're in a folder of their own, so they don't show up as textures.
pub fn map_paths(picture: &Path) -> [PathBuf; 3] {
    let dir = picture.parent().unwrap_or(Path::new(".")).join(MAPS);
    let stem = picture.file_stem().map_or(String::new(), |s| s.to_string_lossy().to_string());
    ["normal", "depth", "rough"].map(|kind| dir.join(format!("{}.{}.png", stem, kind)))
}

/// The maps a texture was drawn with, those there are: normal, depth, roughness.
pub fn drawn_maps(picture: &Path) -> [Option<PathBuf>; 3] {
    map_paths(picture).map(|p| p.exists().then_some(p))
}

/// A texture's name without its folder or ending, for showing to people.
pub fn short_name(file: &str) -> String {
    Path::new(file).file_stem().map_or(file.to_string(), |s| s.to_string_lossy().to_string())
}

/// Where a point on a wall's box lands on its texture. `local` is the point on a unit cube and
/// `normal` the way its face looks.
///
/// When tiling, this goes by where the point really is in the world, in meters. So making a wall
/// longer or taller shows more repeats instead of stretching them, and the two halves of a split
/// wall still line up. Rows start from the ground and every face reads the right way round from
/// outside. With `fit`, one copy of the picture covers each face.
pub fn box_uv(b: &WallBox, local: [f32; 3], normal: [f32; 3], tile: f64, fit: bool) -> [f32; 2] {
    let (l, n) = (local.map(|x| x as f64), normal);
    let (sin, cos) = b.yaw.to_radians().sin_cos();
    let along = b.center[0] * cos - b.center[2] * sin + l[0] * b.size[0];
    let across = b.center[0] * sin + b.center[2] * cos + l[2] * b.size[2];
    let up = b.center[1] + l[1] * b.size[1];
    let side = |x: f32| if x < 0.0 { -1.0 } else { 1.0 };
    let (u, v) = if n[1].abs() > 0.5 {
        if fit { (l[0] + 0.5, l[2] + 0.5) } else { (along / tile, across / tile) }
    } else if n[2].abs() > 0.5 {
        let s = side(n[2]);
        if fit { (0.5 + s * l[0], 0.5 - l[1]) } else { (s * along / tile, -up / tile) }
    } else {
        let s = side(n[0]);
        if fit { (0.5 - s * l[2], 0.5 - l[1]) } else { (-s * across / tile, -up / tile) }
    };
    [u as f32, v as f32]
}

/// A rectangle on a texture that a face can take its picture from, so the face's edges land on
/// the picture's own edges (a trim, a panel, a row of bricks) instead of cutting through it
/// anywhere. Measured from 0 to 1 across the picture, from its top left.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Hotspot {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// How near an edge of the picture a hotspot's edge has to be to count as on it.
const ON_EDGE: f64 = 1e-6;

impl Hotspot {
    /// A hotspot right across the picture one way repeats that way without a seam: across, then
    /// down.
    pub fn repeats(&self) -> [bool; 2] {
        [self.x <= ON_EDGE && self.x + self.w >= 1.0 - ON_EDGE, self.y <= ON_EDGE && self.y + self.h >= 1.0 - ON_EDGE]
    }
}

/// A texture's hotspots as they're kept beside it, in the picture's own pixels: `size` is how big
/// the picture was when they were marked.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Hotspots {
    pub size: [u32; 2],
    /// left, top, width, height
    pub rects: Vec<[u32; 4]>,
}

impl Hotspots {
    pub fn spots(&self) -> Vec<Hotspot> {
        let [w, h] = self.size.map(|x| x.max(1) as f64);
        self.rects.iter().filter(|r| r[2] > 0 && r[3] > 0).map(|r| Hotspot { x: r[0] as f64 / w, y: r[1] as f64 / h, w: r[2] as f64 / w, h: r[3] as f64 / h }).collect()
    }
}

/// Where a picture's hotspots are kept: beside it, named after the whole file, so `brick.png` and
/// `brick.jpg` keep their own.
pub fn hotspots_path(picture: &Path) -> PathBuf {
    let mut name = picture.as_os_str().to_owned();
    name.push(".hotspots");
    PathBuf::from(name)
}

/// A picture's hotspots. One without any is simply laid out by the meter.
pub fn read_hotspots(picture: &Path) -> Result<Hotspots, String> {
    use crate::value::Value;
    let text = match std::fs::read_to_string(hotspots_path(picture)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Hotspots::default()),
        Err(e) => return Err(e.to_string()),
    };
    let damaged = || "its hotspots file is damaged".to_string();
    let Value::Obj(doc) = crate::json::from_json(&text)? else { return Err(damaged()) };
    let numbers = |v: &Value| -> Option<Vec<u32>> {
        let Value::List(l) = v else { return None };
        l.iter().map(|x| if let Value::Num(n) = x { (*n >= 0.0).then_some(*n as u32) } else { None }).collect()
    };
    let size = doc.get("size").and_then(numbers).filter(|s| s.len() == 2).ok_or_else(damaged)?;
    let Some(Value::List(list)) = doc.get("rects") else { return Err(damaged()) };
    let rects = list.iter().map(|r| numbers(r).filter(|r| r.len() == 4).map(|r| [r[0], r[1], r[2], r[3]]).ok_or_else(damaged)).collect::<Result<_, _>>()?;
    Ok(Hotspots { size: [size[0], size[1]], rects })
}

/// Keeps a picture's hotspots beside it, or takes the file away when there are none.
pub fn write_hotspots(picture: &Path, spots: &Hotspots) -> Result<(), String> {
    use crate::value::{Obj, Value};
    let path = hotspots_path(picture);
    if spots.rects.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let numbers = |v: &[u32]| Value::list(v.iter().map(|x| Value::Num(*x as f64)).collect());
    let mut doc = Obj::new("dict");
    doc.set("eza_hotspots", Value::Num(1.0));
    doc.set("size", numbers(&spots.size));
    doc.set("rects", Value::list(spots.rects.iter().map(|r| numbers(r)).collect()));
    crate::level::write_safely(&path, &crate::json::to_json(&Value::obj(doc))?)
}

/// The hotspot a face takes its picture from, and how.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Placed {
    pub spot: Hotspot,
    /// on its side: the picture's across runs up the face
    pub turned: bool,
    /// how many whole repeats each way, across then down, or 0 where it's stretched to fit
    pub repeats: [f64; 2],
}

/// Picks the hotspot that suits a face `face` meters across and high, with one copy of the
/// picture `tile` meters square. Each way, a hotspot that repeats is fitted with the nearest whole
/// number of repeats, and one that doesn't is stretched; the one that has to stretch least wins.
/// A hotspot may be turned on its side, which tall thin faces like a wall's ends need.
pub fn choose(spots: &[Hotspot], face: [f64; 2], tile: f64) -> Option<Placed> {
    let tile = tile.max(1e-6);
    let mut best: Option<(f64, Placed)> = None;
    for spot in spots.iter().filter(|s| s.w > 0.0 && s.h > 0.0) {
        for turned in [false, true] {
            let face = if turned { [face[1], face[0]] } else { face };
            let natural = [spot.w * tile, spot.h * tile];
            let repeats = spot.repeats();
            let mut cost = if turned { 0.01 } else { 0.0 };
            let mut n = [0.0; 2];
            for i in 0..2 {
                let length = face[i].max(1e-6);
                let copies = if repeats[i] { (length / natural[i]).round().max(1.0) } else { 1.0 };
                cost += (length / (copies * natural[i])).ln().abs();
                n[i] = if repeats[i] { copies } else { 0.0 };
            }
            if best.is_none_or(|b| cost < b.0) {
                best = Some((cost, Placed { spot: *spot, turned, repeats: n }));
            }
        }
    }
    best.map(|b| b.1)
}

/// `box_uv`, for a texture with hotspots: each face of the box takes its picture from the one
/// that suits it, and its edges land on that one's edges. Without any, it's `box_uv`.
pub fn box_uv_spots(b: &WallBox, local: [f32; 3], normal: [f32; 3], tile: f64, fit: bool, spots: &[Hotspot]) -> [f32; 2] {
    if fit || spots.is_empty() {
        return box_uv(b, local, normal, tile, fit);
    }
    let (l, n) = (local.map(|x| x as f64), normal);
    let side = |x: f32| if x < 0.0 { -1.0 } else { 1.0 };
    // where on the face, from 0 to 1 the way it reads from outside, and how big the face is
    let ((u, v), face) = if n[1].abs() > 0.5 {
        ((l[0] + 0.5, l[2] + 0.5), [b.size[0], b.size[2]])
    } else if n[2].abs() > 0.5 {
        ((0.5 + side(n[2]) * l[0], 0.5 - l[1]), [b.size[0], b.size[1]])
    } else {
        ((0.5 - side(n[0]) * l[2], 0.5 - l[1]), [b.size[2], b.size[1]])
    };
    let Some(p) = choose(spots, face, tile) else { return box_uv(b, local, normal, tile, fit) };
    let (u, v) = if p.turned { (v, 1.0 - u) } else { (u, v) };
    let lay = |t: f64, start: f64, length: f64, repeats: f64| if repeats > 0.0 { start + t * repeats * length } else { start + t * length };
    [lay(u, p.spot.x, p.spot.w, p.repeats[0]) as f32, lay(v, p.spot.y, p.spot.h, p.repeats[1]) as f32]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{Level, Snap, DEFAULT_HEIGHT, DEFAULT_THICKNESS};

    const FRONT: [f32; 3] = [0.0, 0.0, 1.0];

    fn wall_box(length: f64) -> WallBox {
        WallBox { center: [length / 2.0, 1.5, 0.0], size: [length, 3.0, 0.2], yaw: 0.0 }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("eza_texture_test_{}_{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn png(color: [u8; 3]) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(vec![]);
        image::RgbImage::from_pixel(8, 8, image::Rgb(color)).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn a_longer_wall_shows_more_repeats_not_a_stretched_picture() {
        let width = |b: &WallBox| box_uv(b, [0.5, 0.0, 0.5], FRONT, 1.0, false)[0] - box_uv(b, [-0.5, 0.0, 0.5], FRONT, 1.0, false)[0];
        assert_eq!(width(&wall_box(2.0)), 2.0);
        assert_eq!(width(&wall_box(6.0)), 6.0);
    }

    #[test]
    fn stretching_a_wall_leaves_the_start_of_the_pattern_where_it_was() {
        let start = |b: &WallBox| box_uv(b, [-0.5, 0.0, 0.5], FRONT, 1.0, false)[0];
        assert_eq!(start(&wall_box(2.0)), start(&wall_box(6.0)));
    }

    #[test]
    fn rows_count_up_from_the_ground_however_tall_the_wall_is() {
        let at = |height: f64, y: f32| {
            let b = WallBox { center: [1.0, height / 2.0, 0.0], size: [2.0, height, 0.2], yaw: 0.0 };
            box_uv(&b, [0.0, y, 0.5], FRONT, 1.0, false)[1]
        };
        assert_eq!(at(3.0, -0.5), 0.0);
        assert_eq!(at(5.0, -0.5), 0.0);
        assert_eq!(at(5.0, 0.5), -5.0);
    }

    #[test]
    fn tile_size_is_in_meters() {
        let b = wall_box(4.0);
        let width = box_uv(&b, [0.5, 0.0, 0.5], FRONT, 2.0, false)[0] - box_uv(&b, [-0.5, 0.0, 0.5], FRONT, 2.0, false)[0];
        assert_eq!(width, 2.0);
    }

    #[test]
    fn the_two_halves_of_a_split_wall_line_up() {
        let mut l = Level::default();
        let id = l.add_wall(Snap::Free([1.0, 2.0]), Snap::Free([6.0, 5.0]), DEFAULT_HEIGHT, DEFAULT_THICKNESS).unwrap();
        let cut = [3.5, 3.5];
        let v = l.split_wall(id, cut).unwrap();
        let other = *l.walls.iter().find(|(i, w)| **i != id && w.a == v).unwrap().0;
        let end = |wall: u64, x: f32| box_uv(&l.wall_box(wall).unwrap(), [x, 0.0, 0.5], FRONT, 1.0, false)[0];
        assert!((end(id, 0.5) - end(other, -0.5)).abs() < 1e-5);
    }

    #[test]
    fn both_sides_of_a_wall_read_the_right_way_round() {
        let b = wall_box(4.0);
        let u = |x: f32, n: [f32; 3]| box_uv(&b, [x, 0.0, 0.5], n, 1.0, false)[0];
        assert!(u(0.5, FRONT) > u(-0.5, FRONT));
        // from behind, the wall's far end is on the left
        assert!(u(-0.5, [0.0, 0.0, -1.0]) > u(0.5, [0.0, 0.0, -1.0]));
    }

    #[test]
    fn fit_puts_one_copy_on_a_face_whatever_its_size() {
        let b = wall_box(9.0);
        assert_eq!(box_uv(&b, [-0.5, 0.5, 0.5], FRONT, 1.0, true), [0.0, 0.0]);
        assert_eq!(box_uv(&b, [0.5, -0.5, 0.5], FRONT, 1.0, true), [1.0, 1.0]);
    }

    /// A trim sheet: a strip of trim right across the top, a big panel, and a small square.
    fn sheet() -> Vec<Hotspot> {
        Hotspots { size: [256, 256], rects: vec![[0, 0, 256, 32], [0, 32, 128, 224], [128, 32, 64, 64]] }.spots()
    }

    #[test]
    fn a_long_thin_face_takes_the_trim_and_repeats_it_a_whole_number_of_times() {
        // the trim is 4 m by 0.5 m at 4 m a picture; a 9 m by 0.5 m face fits it twice
        let p = choose(&sheet(), [9.0, 0.5], 4.0).unwrap();
        assert_eq!((p.spot, p.turned, p.repeats), (sheet()[0], false, [2.0, 0.0]));
    }

    #[test]
    fn a_tall_thin_face_takes_the_trim_turned_on_its_side() {
        let p = choose(&sheet(), [0.5, 9.0], 4.0).unwrap();
        assert_eq!((p.spot, p.turned), (sheet()[0], true));
    }

    #[test]
    fn a_face_the_size_of_the_panel_takes_the_panel() {
        let p = choose(&sheet(), [2.0, 3.5], 4.0).unwrap();
        assert_eq!((p.spot, p.repeats), (sheet()[1], [0.0, 0.0]));
    }

    #[test]
    fn a_face_lands_on_its_hotspots_edges() {
        // a wall 8 m long and 0.5 m tall: its front is the trim, twice across, top to bottom
        let b = WallBox { center: [4.0, 0.25, 0.0], size: [8.0, 0.5, 0.2], yaw: 0.0 };
        let uv = |x: f32, y: f32| box_uv_spots(&b, [x, y, 0.5], FRONT, 4.0, false, &sheet());
        assert_eq!(uv(-0.5, 0.5), [0.0, 0.0]);
        assert_eq!(uv(0.5, -0.5), [2.0, 0.125]);
    }

    #[test]
    fn without_hotspots_or_when_fitted_a_face_is_laid_out_as_ever() {
        let b = wall_box(4.0);
        for (fit, spots) in [(false, vec![]), (true, sheet())] {
            assert_eq!(box_uv_spots(&b, [0.5, 0.5, 0.5], FRONT, 1.0, fit, &spots), box_uv(&b, [0.5, 0.5, 0.5], FRONT, 1.0, fit));
        }
    }

    #[test]
    fn hotspots_are_kept_beside_their_picture() {
        let dir = scratch("hotspots");
        let picture = dir.join("trim.png");
        assert_eq!(read_hotspots(&picture).unwrap(), Hotspots::default());
        let spots = Hotspots { size: [256, 256], rects: vec![[0, 0, 256, 32], [128, 32, 64, 64]] };
        write_hotspots(&picture, &spots).unwrap();
        assert!(dir.join("trim.png.hotspots").exists());
        assert_eq!(read_hotspots(&picture).unwrap(), spots);
        // none left: the file goes
        write_hotspots(&picture, &Hotspots { size: [256, 256], rects: vec![] }).unwrap();
        assert!(!dir.join("trim.png.hotspots").exists());
        std::fs::write(hotspots_path(&picture), "{\"size\": [1]}").unwrap();
        assert!(read_hotspots(&picture).is_err());
    }

    #[test]
    fn pictures_come_with_every_smaller_size() {
        let d = decode(&png([255, 0, 0])).unwrap();
        assert_eq!((d.width, d.height, d.levels), (8, 8, 4));
        assert_eq!(d.data.len(), (64 + 16 + 4 + 1) * 4);
        assert_eq!(d.average, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn something_that_isnt_a_picture_is_refused() {
        assert!(decode(b"this is not a picture").is_err());
    }

    #[test]
    fn importing_copies_a_picture_next_to_the_level() {
        let dir = scratch("import");
        let (level, source) = (dir.join("a.level"), dir.join("stone.png"));
        std::fs::write(&source, png([9, 9, 9])).unwrap();
        assert_eq!(import(&source, &level).unwrap(), "textures/stone.png");
        assert_eq!(scan(&level), vec!["textures/stone.png"]);
        // the same picture again is the same texture
        assert_eq!(import(&source, &level).unwrap(), "textures/stone.png");
        assert_eq!(scan(&level).len(), 1);
    }

    #[test]
    fn a_different_picture_never_overwrites_one_of_the_same_name() {
        let dir = scratch("clash");
        let level = dir.join("a.level");
        std::fs::create_dir_all(dir.join("other")).unwrap();
        let (first, second) = (dir.join("stone.png"), dir.join("other").join("stone.png"));
        std::fs::write(&first, png([1, 1, 1])).unwrap();
        std::fs::write(&second, png([2, 2, 2])).unwrap();
        assert_eq!(import(&first, &level).unwrap(), "textures/stone.png");
        assert_eq!(import(&second, &level).unwrap(), "textures/stone-2.png");
    }

    #[test]
    fn a_bad_import_leaves_nothing_behind() {
        let dir = scratch("bad");
        let level = dir.join("a.level");
        std::fs::write(dir.join("fake.png"), b"not really").unwrap();
        std::fs::write(dir.join("notes.txt"), b"hello").unwrap();
        assert!(import(&dir.join("fake.png"), &level).is_err());
        assert!(import(&dir.join("notes.txt"), &level).is_err());
        assert!(scan(&level).is_empty());
    }

    #[test]
    fn only_pictures_in_the_folder_are_offered() {
        let dir = scratch("offered");
        let level = dir.join("a.level");
        assert!(scan(&level).is_empty());
        assert!(ensure(&level, "textures/stone.png").is_err());
        std::fs::create_dir_all(dir.join("textures")).unwrap();
        std::fs::write(dir.join("textures/stone.png"), plain_png([5, 5, 5])).unwrap();
        std::fs::write(dir.join("textures/notes.txt"), b"hello").unwrap();
        assert_eq!(scan(&level), vec!["textures/stone.png"]);
        assert!(ensure(&level, "textures/stone.png").is_ok());
    }

    #[test]
    fn a_missing_file_says_so() {
        let dir = scratch("missing");
        assert_eq!(load(&dir.join("a.level"), "textures/gone.png").err().unwrap(), "the file isn't there");
    }
}
