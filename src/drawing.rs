//! Textures drawn pixel by pixel in the level editor's texture drawer: a grid of pixels in
//! layers, each layer with a name. Each pixel of a layer can have a color, a depth (raised out of
//! the surface or carved into it) and a roughness (glossy to rough). Plain data with no engine in
//! it, so it's tested without a window. A drawing is kept as its own file beside the picture it
//! makes, so it opens again with its layers; its depth and roughness become maps that the engine
//! lights it with.
#![cfg_attr(not(feature = "engine"), allow(dead_code))]
use std::path::{Path, PathBuf};

/// The biggest grid a drawing can have, either way.
pub const MAX_SIZE: u32 = 256;
/// The grid sizes offered, smallest first.
pub const SIZES: [u32; 6] = [8, 16, 32, 64, 128, 256];
/// The ending of the file a drawing is kept in, beside its picture.
pub const EXTENSION: &str = "ezadraw";
/// A drawing is written out at least this big, each of its pixels a block of the same color, so
/// it stays sharp on a wall instead of being smudged by the graphics card.
pub const EXPORT_AT_LEAST: u32 = 512;
/// The gray a new drawing starts on.
pub const BACKGROUND: Rgba = [128, 128, 128, 255];
/// How far a pixel can be raised or carved, in steps.
pub const MAX_DEPTH: i8 = 8;
/// How the drawing is roughened where nothing says otherwise, in percent.
pub const BASE_ROUGHNESS: u8 = 80;
/// One step of depth, as a part of a pixel's width.
const STEP: f32 = 0.125;
/// How deep the depth picture's white is for the engine's parallax, as a part of the texture's
/// width: as deep as the most raised pixel is above the most carved one.
pub const PARALLAX: f32 = 0.064;

/// A pixel: red, green, blue and how much of it is there. Nothing (alpha 0) lets the layers
/// below show through.
pub type Rgba = [u8; 4];
pub const EMPTY: Rgba = [0, 0, 0, 0];

/// What a brush puts down.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Paint {
    Color(Rgba),
    /// steps out (more than 0) or in; `None` takes the layer's depth away there
    Depth(Option<i8>),
    /// percent; `None` takes the layer's roughness away there
    Rough(Option<u8>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Layer {
    pub name: String,
    pub visible: bool,
    /// row by row from the top left
    pub color: Vec<Rgba>,
    pub depth: Vec<Option<i8>>,
    pub rough: Vec<Option<u8>>,
}

impl Layer {
    pub fn empty(name: &str, n: usize) -> Layer {
        Layer { name: name.to_string(), visible: true, color: vec![EMPTY; n], depth: vec![None; n], rough: vec![None; n] }
    }

    /// Puts paint on one pixel. Whether it changed.
    fn put(&mut self, i: usize, paint: Paint) -> bool {
        match paint {
            Paint::Color(c) => std::mem::replace(&mut self.color[i], c) != c,
            Paint::Depth(d) => std::mem::replace(&mut self.depth[i], d.map(|d| d.clamp(-MAX_DEPTH, MAX_DEPTH))) != d,
            Paint::Rough(r) => std::mem::replace(&mut self.rough[i], r.map(|r| r.min(100))) != r,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Drawing {
    pub width: u32,
    pub height: u32,
    /// bottom first
    pub layers: Vec<Layer>,
    /// the layer being drawn on
    pub current: usize,
    /// percent, where no layer says
    pub roughness: u8,
}

/// Which ways a stroke is copied across the middle of the drawing as it's made.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Mirror {
    pub across: bool,
    pub down: bool,
}

/// The pictures that light a drawing, each `size` across and down, row by row, four bytes a
/// pixel. A drawing with no depth has no normal or depth picture, and one with no roughness
/// drawn no roughness picture.
pub struct Maps {
    pub size: [u32; 2],
    /// which way each spot faces: red across, green up, blue out
    pub normal: Option<Vec<u8>>,
    /// how deep each spot is, white deepest (`PARALLAX` down), for the engine's parallax
    pub depth: Option<Vec<u8>>,
    /// roughness in green, as the engine reads it
    pub rough: Option<Vec<u8>>,
}

impl Drawing {
    /// A new drawing: a gray background layer to draw over.
    pub fn new(width: u32, height: u32) -> Drawing {
        let (width, height) = (width.clamp(1, MAX_SIZE), height.clamp(1, MAX_SIZE));
        let n = (width * height) as usize;
        let mut background = Layer::empty("Background", n);
        background.color = vec![BACKGROUND; n];
        Drawing { width, height, layers: vec![background], current: 0, roughness: BASE_ROUGHNESS }
    }

    /// Where a pixel is in a layer, if it's on the drawing.
    pub fn index(&self, p: [i32; 2]) -> Option<usize> {
        (p[0] >= 0 && p[1] >= 0 && (p[0] as u32) < self.width && (p[1] as u32) < self.height).then(|| (p[1] as u32 * self.width + p[0] as u32) as usize)
    }

    /// The pixels a square brush `size` across covers with its middle on `at`, and their copies
    /// in the mirrors, each once.
    pub fn footprint(&self, at: [i32; 2], size: u32, mirror: Mirror) -> Vec<[i32; 2]> {
        let size = size.max(1) as i32;
        let start = [at[0] - (size - 1) / 2, at[1] - (size - 1) / 2];
        let mut out = vec![];
        for y in start[1]..start[1] + size {
            for x in start[0]..start[0] + size {
                let p = [x, y];
                let flip_x = [self.width as i32 - 1 - x, y];
                let flip_y = [x, self.height as i32 - 1 - y];
                let flip_both = [self.width as i32 - 1 - x, self.height as i32 - 1 - y];
                for (on, q) in [(true, p), (mirror.across, flip_x), (mirror.down, flip_y), (mirror.across && mirror.down, flip_both)] {
                    if on && self.index(q).is_some() && !out.contains(&q) {
                        out.push(q);
                    }
                }
            }
        }
        out
    }

    /// Puts paint on the pixels under a brush on a layer. With `only`, just on pixels showing
    /// that color, so a stroke stays inside a patch of it however roughly it's drawn. Whether
    /// anything changed.
    pub fn stamp(&mut self, layer: usize, at: [i32; 2], size: u32, paint: Paint, mirror: Mirror, only: Option<Rgba>) -> bool {
        let pixels = self.footprint(at, size, mirror);
        let shown = only.map(|_| self.composite());
        let mut changed = false;
        for p in pixels {
            let Some(i) = self.index(p) else { continue };
            if let (Some(c), Some(shown)) = (only, &shown) {
                if shown[i] != c {
                    continue;
                }
            }
            let Some(l) = self.layers.get_mut(layer) else { return false };
            changed |= l.put(i, paint);
        }
        changed
    }

    /// A straight line of brush stamps from one pixel to another, both ends included.
    pub fn line(&mut self, layer: usize, a: [i32; 2], b: [i32; 2], size: u32, paint: Paint, mirror: Mirror, only: Option<Rgba>) -> bool {
        let mut changed = false;
        for p in line_points(a, b) {
            changed |= self.stamp(layer, p, size, paint, mirror, only);
        }
        changed
    }

    /// The pixels in the patch `at` is in: side to side and up and down (not across corners), as
    /// far as `same` holds. With `everywhere`, every pixel `same` holds for, joined or not.
    fn patch(&self, at: [i32; 2], everywhere: bool, same: impl Fn(usize) -> bool) -> Vec<usize> {
        let (w, h) = (self.width as i32, self.height as i32);
        if everywhere {
            return (0..(w * h) as usize).filter(|i| same(*i)).collect();
        }
        let mut seen = vec![false; (w * h) as usize];
        let (mut todo, mut out) = (vec![at], vec![]);
        while let Some([x, y]) = todo.pop() {
            if x < 0 || y < 0 || x >= w || y >= h {
                continue;
            }
            let i = (y * w + x) as usize;
            if seen[i] || !same(i) {
                continue;
            }
            seen[i] = true;
            out.push(i);
            todo.extend([[x + 1, y], [x - 1, y], [x, y + 1], [x, y - 1]]);
        }
        out
    }

    /// Fills a patch. Color fills the patch of one color on the layer itself. Depth and roughness
    /// go on the patch of one color as the drawing shows it, so a brick, say, is raised or made
    /// rough in one click however it was drawn. With `everywhere`, every pixel of that color.
    pub fn fill(&mut self, layer: usize, at: [i32; 2], paint: Paint, everywhere: bool) -> bool {
        let Some(start) = self.index(at) else { return false };
        let Some(l) = self.layers.get(layer) else { return false };
        let pixels = match paint {
            Paint::Color(_) => {
                let old = l.color[start];
                self.patch(at, everywhere, |i| l.color[i] == old)
            }
            Paint::Depth(_) | Paint::Rough(_) => {
                let shown = self.composite();
                let old = shown[start];
                self.patch(at, everywhere, |i| shown[i] == old)
            }
        };
        let l = &mut self.layers[layer];
        let mut changed = false;
        for i in pixels {
            changed |= l.put(i, paint);
        }
        changed
    }

    /// What the drawing looks like: each pixel from the top layer that's shown and has something
    /// there. Colors are never mixed.
    pub fn composite(&self) -> Vec<Rgba> {
        let mut out = vec![EMPTY; (self.width * self.height) as usize];
        for l in self.layers.iter().filter(|l| l.visible) {
            for (o, px) in out.iter_mut().zip(&l.color) {
                if px[3] > 0 {
                    *o = *px;
                }
            }
        }
        out
    }

    /// How far each pixel is raised (or carved, below 0): the top shown layer that says.
    pub fn heights(&self) -> Vec<i8> {
        let mut out = vec![0; (self.width * self.height) as usize];
        for l in self.layers.iter().filter(|l| l.visible) {
            for (o, d) in out.iter_mut().zip(&l.depth) {
                if let Some(d) = d {
                    *o = *d;
                }
            }
        }
        out
    }

    /// How rough each pixel is, in percent: the top shown layer that says, or the drawing's own.
    pub fn roughs(&self) -> Vec<u8> {
        let mut out = vec![self.roughness; (self.width * self.height) as usize];
        for l in self.layers.iter().filter(|l| l.visible) {
            for (o, r) in out.iter_mut().zip(&l.rough) {
                if let Some(r) = r {
                    *o = *r;
                }
            }
        }
        out
    }

    /// The color showing at a pixel, if there's any.
    pub fn pick(&self, at: [i32; 2]) -> Option<Rgba> {
        let i = self.index(at)?;
        self.layers.iter().rev().filter(|l| l.visible).map(|l| l.color[i]).find(|px| px[3] > 0)
    }

    /// The depth and roughness showing at a pixel.
    pub fn pick_surface(&self, at: [i32; 2]) -> Option<(i8, u8)> {
        let i = self.index(at)?;
        Some((self.heights()[i], self.roughs()[i]))
    }

    /// What the canvas shows while one kind of paint is being put down: the colors, or the
    /// depth or roughness in gray over a faint copy of them, so where things are stays clear.
    pub fn view(&self, what: Paint) -> Vec<u8> {
        let colors = self.composite();
        let gray: Vec<u8> = match what {
            Paint::Color(_) => return colors.concat(),
            Paint::Depth(_) => self.heights().iter().map(|h| (128 + *h as i32 * 15).clamp(0, 255) as u8).collect(),
            Paint::Rough(_) => self.roughs().iter().map(|r| (*r as u32 * 255 / 100) as u8).collect(),
        };
        colors
            .iter()
            .zip(gray)
            .flat_map(|(c, g)| {
                let mix = |c: u8| ((c as u32 * 35 + g as u32 * 65) / 100) as u8;
                [mix(c[0]), mix(c[1]), mix(c[2]), 255]
            })
            .collect()
    }

    /// The same drawing on a grid of another size, each pixel taken from the one nearest it.
    pub fn resized(&self, width: u32, height: u32) -> Drawing {
        let (width, height) = (width.clamp(1, MAX_SIZE), height.clamp(1, MAX_SIZE));
        let from = |x: u32, y: u32| ((y * self.height / height) * self.width + x * self.width / width) as usize;
        let layers = self
            .layers
            .iter()
            .map(|l| {
                let mut out = Layer::empty(&l.name, (width * height) as usize);
                out.visible = l.visible;
                for y in 0..height {
                    for x in 0..width {
                        let (i, j) = ((y * width + x) as usize, from(x, y));
                        (out.color[i], out.depth[i], out.rough[i]) = (l.color[j], l.depth[j], l.rough[j]);
                    }
                }
                out
            })
            .collect();
        Drawing { width, height, layers, current: self.current, roughness: self.roughness }
    }

    /// A name for a new layer that no layer has yet.
    fn fresh_name(&self, stem: &str) -> String {
        (1..).map(|n| format!("{} {}", stem, n)).find(|name| self.layers.iter().all(|l| &l.name != name)).unwrap()
    }

    /// A new empty layer just above the current one, which it becomes.
    pub fn add_layer(&mut self) {
        let name = self.fresh_name("Layer");
        let at = (self.current + 1).min(self.layers.len());
        self.layers.insert(at, Layer::empty(&name, (self.width * self.height) as usize));
        self.current = at;
    }

    /// A copy of the current layer, just above it.
    pub fn duplicate_layer(&mut self) {
        let Some(mut copy) = self.layers.get(self.current).cloned() else { return };
        copy.name = (1..).map(|n| if n == 1 { format!("{} copy", copy.name) } else { format!("{} copy {}", copy.name, n) }).find(|name| self.layers.iter().all(|l| &l.name != name)).unwrap();
        self.layers.insert(self.current + 1, copy);
        self.current += 1;
    }

    /// Takes the current layer away; the last one left stays.
    pub fn delete_layer(&mut self) -> bool {
        if self.layers.len() <= 1 {
            return false;
        }
        self.layers.remove(self.current);
        self.current = self.current.min(self.layers.len() - 1);
        true
    }

    /// Moves the current layer up (towards the top) or down one place.
    pub fn move_layer(&mut self, up: bool) -> bool {
        let to = if up { self.current + 1 } else { self.current.wrapping_sub(1) };
        if to >= self.layers.len() {
            return false;
        }
        self.layers.swap(self.current, to);
        self.current = to;
        true
    }

    /// Puts what's on the current layer onto the one below it, and takes the current one away.
    pub fn merge_down(&mut self) -> bool {
        if self.current == 0 || self.current >= self.layers.len() {
            return false;
        }
        let top = self.layers.remove(self.current);
        self.current -= 1;
        if !top.visible {
            return true;
        }
        let below = &mut self.layers[self.current];
        for i in 0..below.color.len() {
            if top.color[i][3] > 0 {
                below.color[i] = top.color[i];
            }
            if top.depth[i].is_some() {
                below.depth[i] = top.depth[i];
            }
            if top.rough[i].is_some() {
                below.rough[i] = top.rough[i];
            }
        }
        true
    }

    /// Renames a layer. Names are trimmed and can't be empty.
    pub fn rename_layer(&mut self, layer: usize, name: &str) -> bool {
        let name = name.trim();
        match self.layers.get_mut(layer) {
            Some(l) if !name.is_empty() && l.name != name => {
                l.name = name.chars().take(40).collect();
                true
            }
            _ => false,
        }
    }

    /// Whether nothing has been drawn: one layer of the background color and nothing else.
    pub fn is_blank(&self) -> bool {
        self.layers.len() == 1 && self.layers[0].color.iter().all(|px| *px == BACKGROUND) && !self.has_depth() && !self.has_roughness()
    }

    pub fn has_depth(&self) -> bool {
        self.layers.iter().any(|l| l.visible && l.depth.iter().any(|d| d.is_some_and(|d| d != 0)))
    }

    pub fn has_roughness(&self) -> bool {
        self.roughness != BASE_ROUGHNESS || self.layers.iter().any(|l| l.visible && l.rough.iter().any(Option::is_some))
    }

    /// The drawing as kept in its file.
    pub fn to_text(&self) -> Result<String, String> {
        use crate::value::{Obj, Value};
        let mut doc = Obj::new("dict");
        doc.set("eza_drawing", Value::Num(1.0));
        doc.set("width", Value::Num(self.width as f64));
        doc.set("height", Value::Num(self.height as f64));
        doc.set("current", Value::Num(self.current as f64));
        doc.set("roughness", Value::Num(self.roughness as f64));
        let layers = self.layers.iter().map(|l| {
            let mut o = Obj::new("dict");
            o.set("name", Value::Str(l.name.clone()));
            o.set("visible", Value::Bool(l.visible));
            o.set("color", Value::Str(to_base64(&l.color.concat())));
            // a byte a pixel: 0 for nothing, otherwise the depth moved up by 128
            if l.depth.iter().any(Option::is_some) {
                let bytes: Vec<u8> = l.depth.iter().map(|d| d.map_or(0, |d| (d as i32 + 128) as u8)).collect();
                o.set("depth", Value::Str(to_base64(&bytes)));
            }
            // a byte a pixel: 255 for nothing
            if l.rough.iter().any(Option::is_some) {
                let bytes: Vec<u8> = l.rough.iter().map(|r| r.unwrap_or(255)).collect();
                o.set("rough", Value::Str(to_base64(&bytes)));
            }
            Value::obj(o)
        });
        doc.set("layers", Value::list(layers.collect()));
        crate::json::to_json(&Value::obj(doc))
    }

    pub fn from_text(text: &str) -> Result<Drawing, String> {
        use crate::value::Value;
        let damaged = || "it isn't a drawing Eza can read".to_string();
        let Ok(Value::Obj(doc)) = crate::json::from_json(text) else { return Err(damaged()) };
        if !matches!(doc.get("eza_drawing"), Some(Value::Num(_))) {
            return Err(damaged());
        }
        let num = |k: &str| match doc.get(k) {
            Some(Value::Num(n)) if *n >= 0.0 => Some(*n as u32),
            _ => None,
        };
        let (width, height) = (num("width").ok_or_else(damaged)?, num("height").ok_or_else(damaged)?);
        if width == 0 || height == 0 || width > MAX_SIZE || height > MAX_SIZE {
            return Err(format!("it's {} by {}, and drawings go up to {} by {}", width, height, MAX_SIZE, MAX_SIZE));
        }
        let Some(Value::List(list)) = doc.get("layers") else { return Err(damaged()) };
        let n = (width * height) as usize;
        let bytes_of = |o: &crate::value::Obj, key: &str, per: usize| match o.get(key) {
            Some(Value::Str(data)) => from_base64(data).filter(|b| b.len() == n * per).map(Some),
            None => Some(None),
            _ => None,
        };
        let layers = list
            .iter()
            .map(|v| {
                let Value::Obj(o) = v else { return None };
                let Some(Value::Str(name)) = o.get("name") else { return None };
                let mut l = Layer::empty(name, n);
                l.visible = !matches!(o.get("visible"), Some(Value::Bool(false)));
                l.color = bytes_of(o, "color", 4)??.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
                if let Some(d) = bytes_of(o, "depth", 1)? {
                    l.depth = d.iter().map(|b| (*b != 0).then(|| (*b as i32 - 128).clamp(-MAX_DEPTH as i32, MAX_DEPTH as i32) as i8)).collect();
                }
                if let Some(r) = bytes_of(o, "rough", 1)? {
                    l.rough = r.iter().map(|b| (*b != 255).then_some((*b).min(100))).collect();
                }
                Some(l)
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(damaged)?;
        if layers.is_empty() {
            return Err(damaged());
        }
        let current = num("current").unwrap_or(0).min(layers.len() as u32 - 1) as usize;
        let roughness = num("roughness").map_or(BASE_ROUGHNESS, |r| r.min(100) as u8);
        Ok(Drawing { width, height, layers, current, roughness })
    }

    /// A drawing of a picture, so a texture that wasn't drawn here can be drawn on.
    pub fn from_picture(bytes: &[u8]) -> Result<Drawing, String> {
        let picture = image::load_from_memory(bytes).map_err(|_| "it isn't a picture Eza can read".to_string())?.into_rgba8();
        let (width, height) = picture.dimensions();
        if width > MAX_SIZE || height > MAX_SIZE {
            return Err(format!("it's {} by {}, and drawings go up to {} by {}", width, height, MAX_SIZE, MAX_SIZE));
        }
        let mut layer = Layer::empty("Picture", (width * height) as usize);
        layer.color = picture.pixels().map(|p| p.0).collect();
        Ok(Drawing { width, height, layers: vec![layer], current: 0, roughness: BASE_ROUGHNESS })
    }

    /// How many times bigger the picture is written than the drawing.
    pub fn export_scale(&self) -> u32 {
        (EXPORT_AT_LEAST / self.width.max(self.height)).max(1)
    }

    /// The picture the drawing makes, as PNG bytes, blown up by `export_scale`.
    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        let k = self.export_scale();
        png(self.width * k, self.height * k, &self.blown_up(&self.composite().concat(), k))
    }

    /// Four bytes a pixel of the drawing, each pixel made a block `k` across.
    fn blown_up(&self, data: &[u8], k: u32) -> Vec<u8> {
        let (w, h) = (self.width * k, self.height * k);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let i = (((y / k) * self.width + x / k) * 4) as usize;
                out.extend_from_slice(&data[i..i + 4]);
            }
        }
        out
    }

    /// The pictures the depth and roughness make, as big as the drawing's picture. A raised pixel
    /// is a block with its edges rounded off a little, so they catch the light; everything wraps
    /// round at the edges, the way the texture repeats.
    pub fn maps(&self) -> Maps {
        let k = self.export_scale();
        let (w, h) = (self.width * k, self.height * k);
        let size = [w, h];
        let heights = self.heights();
        let (normal, depth) = match self.has_depth() {
            false => (None, None),
            true => {
                // in the picture's own pixels: a step is an eighth of the drawing's pixel
                let mut field: Vec<f32> = (0..w * h).map(|i| heights[((i / w / k) * self.width + (i % w) / k) as usize] as f32 * STEP * k as f32).collect();
                let r = (k / 8).max(1) as i32;
                for _ in 0..2 {
                    field = blur(&field, w as i32, h as i32, r);
                }
                let at = |x: i32, y: i32| field[(y.rem_euclid(h as i32) * w as i32 + x.rem_euclid(w as i32)) as usize];
                let mut normal = Vec::with_capacity((w * h * 4) as usize);
                for y in 0..h as i32 {
                    for x in 0..w as i32 {
                        // up the picture is up: the slope down the rows turns the face up
                        let dx = (at(x + 1, y) - at(x - 1, y)) / 2.0;
                        let dy = (at(x, y + 1) - at(x, y - 1)) / 2.0;
                        let len = (dx * dx + dy * dy + 1.0).sqrt();
                        let n = [-dx / len, dy / len, 1.0 / len];
                        normal.extend(n.map(|c| ((c * 0.5 + 0.5) * 255.0).round() as u8));
                        normal.push(255);
                    }
                }
                // the depth picture starts at the highest pixel and goes down from there, every
                // step as deep as every other
                let top = *heights.iter().max().unwrap_or(&0) as i32;
                let deep: Vec<u8> = heights.iter().flat_map(|h| {
                    let g = ((top - *h as i32) * 255 / (2 * MAX_DEPTH as i32)) as u8;
                    [g, g, g, 255]
                }).collect();
                (Some(normal), Some(self.blown_up(&deep, k)))
            }
        };
        let rough = self.has_roughness().then(|| {
            let data: Vec<u8> = self.roughs().iter().flat_map(|r| [0, (*r as u32 * 255 / 100) as u8, 0, 255]).collect();
            self.blown_up(&data, k)
        });
        Maps { size, normal, depth, rough }
    }
}

/// A box blur of `r` either way, wrapping round at the edges.
fn blur(field: &[f32], w: i32, h: i32, r: i32) -> Vec<f32> {
    let n = (2 * r + 1) as f32;
    // a running sum along each row, then down each column
    let mut across = vec![0.0; field.len()];
    for y in 0..h {
        let at = |x: i32| field[(y * w + x.rem_euclid(w)) as usize];
        let mut sum: f32 = (-r..=r).map(at).sum();
        for x in 0..w {
            across[(y * w + x) as usize] = sum / n;
            sum += at(x + r + 1) - at(x - r);
        }
    }
    let mut out = vec![0.0; field.len()];
    for x in 0..w {
        let at = |y: i32| across[(y.rem_euclid(h) * w + x) as usize];
        let mut sum: f32 = (-r..=r).map(at).sum();
        for y in 0..h {
            out[(y * w + x) as usize] = sum / n;
            sum += at(y + r + 1) - at(y - r);
        }
    }
    out
}

/// Four bytes a pixel as PNG bytes.
pub fn png(width: u32, height: u32, data: &[u8]) -> Result<Vec<u8>, String> {
    let picture = image::RgbaImage::from_raw(width, height, data.to_vec()).ok_or("the picture is the wrong size")?;
    let mut bytes = std::io::Cursor::new(vec![]);
    picture.write_to(&mut bytes, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(bytes.into_inner())
}

/// Where the drawing a picture was made from is kept: beside it, with the same name.
pub fn source_path(picture: &Path) -> PathBuf {
    picture.with_extension(EXTENSION)
}

/// The pixels on a straight line from one to another, both ends included, with no gaps and no
/// doubled steps (each one a step across, down, or both).
pub fn line_points(a: [i32; 2], b: [i32; 2]) -> Vec<[i32; 2]> {
    let (dx, dy) = ((b[0] - a[0]).abs(), -(b[1] - a[1]).abs());
    let (sx, sy) = ((b[0] - a[0]).signum(), (b[1] - a[1]).signum());
    let (mut err, mut p) = (dx + dy, a);
    let mut out = vec![p];
    while p != b {
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            p[0] += sx;
        }
        if e2 <= dx {
            err += dx;
            p[1] += sy;
        }
        out.push(p);
    }
    out
}

/// The end of a line from `a` towards `b` turned to the nearest clean pixel angle: flat, upright,
/// or one, two or three steps across for each step down (or the other way). Lines at those angles
/// have even steps, which is what makes pixel art look neat.
pub fn clean_angle(a: [i32; 2], b: [i32; 2]) -> [i32; 2] {
    let d = [(b[0] - a[0]) as f64, (b[1] - a[1]) as f64];
    if d == [0.0, 0.0] {
        return b;
    }
    let ratios: [[f64; 2]; 7] = [[1.0, 0.0], [3.0, 1.0], [2.0, 1.0], [1.0, 1.0], [1.0, 2.0], [1.0, 3.0], [0.0, 1.0]];
    let (ax, ay) = (d[0].abs(), d[1].abs());
    let len = (ax * ax + ay * ay).sqrt();
    let best = ratios
        .iter()
        .max_by(|r, s| {
            let dot = |r: &[f64; 2]| (r[0] * ax + r[1] * ay) / (r[0] * r[0] + r[1] * r[1]).sqrt();
            dot(r).partial_cmp(&dot(s)).unwrap()
        })
        .unwrap();
    // as many whole steps as reach about as far
    let unit = (best[0] * best[0] + best[1] * best[1]).sqrt();
    let steps = (len / unit).round().max(1.0);
    [a[0] + (best[0] * steps * d[0].signum()) as i32, a[1] + (best[1] * steps * d[1].signum()) as i32]
}

/// A color from hue (0 to 360), saturation and value (0 to 1).
pub fn from_hsv(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = (h.rem_euclid(360.0)) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r, g, b].map(|n| ((n + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// A color's hue (0 to 360), saturation and value (0 to 1).
pub fn to_hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = rgb.map(|n| n as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

/// A color written the usual way, like `#3A7BD5`.
pub fn to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// A color from `#3A7BD5`, `3a7bd5` or the short `#37D`.
pub fn from_hex(text: &str) -> Option<[u8; 3]> {
    let t = text.trim().trim_start_matches('#');
    let digits: Vec<u8> = t.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    match digits.len() {
        3 => Some([digits[0] * 17, digits[1] * 17, digits[2] * 17]),
        6 => Some([digits[0] * 16 + digits[1], digits[2] * 16 + digits[3], digits[4] * 16 + digits[5]]),
        _ => None,
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(BASE64[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut n, mut bits) = (0u32, 0);
    for c in text.bytes().filter(|c| *c != b'=') {
        let v = BASE64.iter().position(|x| *x == c)? as u32;
        n = n << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits & 255) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgba = [255, 0, 0, 255];
    const BLUE: Rgba = [0, 0, 255, 255];

    #[test]
    fn a_new_drawing_is_gray_and_blank() {
        let d = Drawing::new(16, 16);
        assert_eq!(d.layers.len(), 1);
        assert!(d.composite().iter().all(|p| *p == BACKGROUND));
        assert!(d.is_blank());
        assert_eq!(Drawing::new(1000, 0).width, MAX_SIZE);
    }

    #[test]
    fn brushes_and_mirrors_cover_the_right_pixels() {
        let d = Drawing::new(8, 8);
        assert_eq!(d.footprint([0, 0], 1, Mirror::default()), vec![[0, 0]]);
        // a brush 2 across starts on the pixel and goes right and down; off the edge is left out
        assert_eq!(d.footprint([7, 7], 2, Mirror::default()), vec![[7, 7]]);
        assert_eq!(d.footprint([3, 3], 3, Mirror::default()).len(), 9);
        let both = Mirror { across: true, down: true };
        let mut four = d.footprint([1, 2], 1, both);
        four.sort();
        assert_eq!(four, vec![[1, 2], [1, 5], [6, 2], [6, 5]]);
        // in the middle the copies land on each other and count once
        let d = Drawing::new(5, 5);
        assert_eq!(d.footprint([2, 2], 1, both), vec![[2, 2]]);
    }

    #[test]
    fn lines_have_no_gaps_and_clean_angles_have_even_steps() {
        let pts = line_points([0, 0], [5, 2]);
        assert_eq!(pts.first(), Some(&[0, 0]));
        assert_eq!(pts.last(), Some(&[5, 2]));
        assert!(pts.windows(2).all(|w| (w[1][0] - w[0][0]).abs() <= 1 && (w[1][1] - w[0][1]).abs() <= 1));
        assert_eq!(pts.len(), 6);
        assert_eq!(line_points([3, 3], [3, 3]), vec![[3, 3]]);
        assert_eq!(clean_angle([0, 0], [10, 1]), [10, 0]);
        assert_eq!(clean_angle([0, 0], [-9, 10]), [-10, 10]);
        assert_eq!(clean_angle([4, 4], [4 + 8, 4 - 5]), [12, 0]);
        assert_eq!(clean_angle([0, 0], [1, 9]), [0, 9]);
    }

    #[test]
    fn drawing_lines_filling_and_rubbing_out() {
        let mut d = Drawing::new(8, 8);
        d.add_layer();
        assert_eq!(d.current, 1);
        // a box round the middle, then the inside filled
        let corners = [[1, 1], [6, 1], [6, 6], [1, 6]];
        for i in 0..4 {
            assert!(d.line(1, corners[i], corners[(i + 1) % 4], 1, Paint::Color(RED), Mirror::default(), None));
        }
        assert!(d.fill(1, [3, 3], Paint::Color(BLUE), false));
        assert_eq!(d.pick([3, 3]), Some(BLUE));
        assert_eq!(d.pick([1, 1]), Some(RED));
        // outside the box the fill didn't go; the gray background shows
        assert_eq!(d.pick([0, 0]), Some(BACKGROUND));
        // rubbed out on the top layer, the background shows through again
        assert!(d.stamp(1, [3, 3], 1, Paint::Color(EMPTY), Mirror::default(), None));
        assert_eq!(d.pick([3, 3]), Some(BACKGROUND));
        assert!(!d.stamp(1, [3, 3], 1, Paint::Color(EMPTY), Mirror::default(), None));
        // the same color everywhere on the layer, joined or not
        assert!(d.fill(1, [1, 1], Paint::Color(BLUE), true));
        assert!(d.layers[1].color.iter().all(|p| *p != RED));
        // a hidden layer doesn't show
        d.layers[1].visible = false;
        assert!(d.composite().iter().all(|p| *p == BACKGROUND));
    }

    #[test]
    fn layers_are_added_moved_merged_and_named() {
        let mut d = Drawing::new(4, 4);
        d.add_layer();
        d.stamp(1, [0, 0], 1, Paint::Color(RED), Mirror::default(), None);
        d.duplicate_layer();
        assert_eq!(d.layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Background", "Layer 1", "Layer 1 copy"]);
        assert!(d.rename_layer(2, "  Bricks "));
        assert!(!d.rename_layer(2, "   "));
        assert_eq!(d.layers[2].name, "Bricks");
        assert!(d.move_layer(false));
        assert_eq!(d.current, 1);
        assert_eq!(d.layers[1].name, "Bricks");
        assert!(!{
            let mut top = d.clone();
            top.current = 2;
            top.move_layer(true)
        });
        d.current = 2;
        assert!(d.merge_down());
        assert_eq!(d.layers.len(), 2);
        assert_eq!(d.pick([0, 0]), Some(RED));
        assert!(d.delete_layer());
        assert!(!d.delete_layer());
        assert_eq!(d.layers.len(), 1);
        d.add_layer();
        assert_eq!(d.layers[1].name, "Layer 1");
    }

    #[test]
    fn a_drawing_is_kept_and_opened_again_the_same() {
        let mut d = Drawing::new(5, 3);
        d.add_layer();
        d.stamp(1, [4, 2], 1, Paint::Color([1, 2, 3, 255]), Mirror::default(), None);
        d.layers[0].visible = false;
        d.rename_layer(1, "Ink \"best\"");
        let back = Drawing::from_text(&d.to_text().unwrap()).unwrap();
        assert_eq!(back, d);
        assert!(Drawing::from_text("{\"eza_drawing\":1,\"width\":999,\"height\":2,\"layers\":[]}").unwrap_err().contains("999"));
        assert!(Drawing::from_text("nonsense").is_err());
        for bytes in [vec![], vec![1], vec![1, 2], vec![1, 2, 3], vec![0, 255, 7, 9, 200]] {
            assert_eq!(from_base64(&to_base64(&bytes)), Some(bytes));
        }
    }

    #[test]
    fn a_drawing_makes_a_sharp_picture_and_reads_one_back() {
        let mut d = Drawing::new(16, 8);
        d.stamp(0, [0, 0], 1, Paint::Color(RED), Mirror::default(), None);
        assert_eq!(d.export_scale(), 32);
        let png = d.to_png().unwrap();
        let picture = image::load_from_memory(&png).unwrap().into_rgba8();
        assert_eq!(picture.dimensions(), (512, 256));
        // the first pixel is a block 32 across, and it stops sharp
        assert_eq!(picture.get_pixel(31, 31).0, RED);
        assert_eq!(picture.get_pixel(32, 0).0, BACKGROUND);
        let small = Drawing::from_picture(&crate::texture::plain_png([9, 8, 7])).unwrap();
        assert_eq!((small.width, small.height), (8, 8));
        assert_eq!(small.pick([3, 3]), Some([9, 8, 7, 255]));
        let big = image::RgbaImage::new(300, 10);
        let mut bytes = std::io::Cursor::new(vec![]);
        big.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        assert!(Drawing::from_picture(&bytes.into_inner()).is_err());
        assert_eq!(source_path(Path::new("textures/brick.png")), PathBuf::from("textures/brick.ezadraw"));
    }

    #[test]
    fn depth_and_roughness_go_on_a_patch_of_one_color_or_where_they_are_drawn() {
        let mut d = Drawing::new(8, 8);
        // two red bricks with gray mortar between them
        for x in 0..8 {
            if x != 4 {
                for y in 1..3 {
                    d.stamp(0, [x, y], 1, Paint::Color(RED), Mirror::default(), None);
                }
            }
        }
        d.add_layer();
        // one click raises the brick it's on and not the mortar or the other brick
        assert!(d.fill(1, [1, 1], Paint::Depth(Some(3)), false));
        let h = d.heights();
        assert_eq!((h[8 + 1], h[8 * 2 + 3], h[8 + 4], h[8 + 5], h[0]), (3, 3, 0, 0, 0));
        // Shift: every brick
        assert!(d.fill(1, [1, 1], Paint::Rough(Some(10)), true));
        let r = d.roughs();
        assert_eq!((r[8 + 1], r[8 + 6], r[8 + 4]), (10, 10, BASE_ROUGHNESS));
        // a stroke kept to one color doesn't spill onto the mortar
        assert!(d.line(1, [3, 1], [5, 1], 1, Paint::Depth(Some(-2)), Mirror::default(), Some(RED)));
        let h = d.heights();
        assert_eq!((h[8 + 3], h[8 + 4], h[8 + 5]), (-2, 0, -2));
        // the eraser takes depth away; the color stays
        assert!(d.stamp(1, [3, 1], 1, Paint::Depth(None), Mirror::default(), None));
        assert_eq!(d.heights()[8 + 3], 0);
        assert_eq!(d.pick([3, 1]), Some(RED));
        assert_eq!(d.pick_surface([1, 1]), Some((3, 10)));
        // depth past the most there is stops there
        d.stamp(1, [0, 7], 1, Paint::Depth(Some(100)), Mirror::default(), None);
        assert_eq!(d.heights()[8 * 7], MAX_DEPTH);
        // kept and opened again the same; merged down, it all goes onto the layer below
        assert_eq!(Drawing::from_text(&d.to_text().unwrap()).unwrap(), d);
        let (before_h, before_r) = (d.heights(), d.roughs());
        assert!(d.merge_down());
        assert_eq!((d.heights(), d.roughs()), (before_h, before_r));
        // the views gray it over the colors
        assert_eq!(d.view(Paint::Color(RED)).len(), 8 * 8 * 4);
        assert_ne!(d.view(Paint::Depth(None))[(8 + 1) * 4], d.view(Paint::Depth(None))[(8 + 4) * 4]);
    }

    #[test]
    fn depth_makes_maps_that_face_away_from_raised_pixels() {
        let mut d = Drawing::new(8, 8);
        assert!(d.maps().normal.is_none() && d.maps().rough.is_none());
        d.stamp(0, [3, 3], 2, Paint::Depth(Some(4)), Mirror::default(), None);
        d.roughness = 30;
        let m = d.maps();
        let k = d.export_scale();
        assert_eq!(m.size, [8 * k, 8 * k]);
        let normal = m.normal.unwrap();
        let at = |x: u32, y: u32| &normal[((y * 8 * k + x) * 4) as usize..((y * 8 * k + x) * 4 + 3) as usize];
        // the middle of the raised block faces straight out; its left edge leans left, its top
        // edge leans up (green high)
        let mid = 4 * k;
        assert_eq!(at(mid, mid), &[128, 128, 255]);
        assert!(at(3 * k, mid)[0] < 100);
        assert!(at(mid, 3 * k)[1] > 160);
        // far from it, flat
        assert_eq!(at(0, 0), &[128, 128, 255]);
        // the raised block is the top of the depth picture; the rest is deeper
        let depth = m.depth.unwrap();
        assert_eq!(depth[((mid * 8 * k + mid) * 4) as usize], 0);
        assert_eq!(depth[0], (4 * 255 / 16) as u8);
        assert_eq!(m.rough.unwrap()[1], (30 * 255 / 100) as u8);
        assert!(png(m.size[0], m.size[1], &normal).is_ok());
    }

    #[test]
    fn resizing_keeps_the_picture() {
        let mut d = Drawing::new(4, 4);
        d.stamp(0, [3, 3], 1, Paint::Color(RED), Mirror::default(), None);
        let big = d.resized(8, 8);
        assert_eq!(big.pick([7, 7]), Some(RED));
        assert_eq!(big.pick([6, 6]), Some(RED));
        assert_eq!(big.pick([5, 5]), Some(BACKGROUND));
        assert_eq!(big.resized(4, 4), d);
    }

    #[test]
    fn colors_go_between_hsv_and_hex() {
        assert_eq!(from_hsv(0.0, 1.0, 1.0), [255, 0, 0]);
        assert_eq!(from_hsv(120.0, 1.0, 1.0), [0, 255, 0]);
        assert_eq!(from_hsv(240.0, 1.0, 0.5), [0, 0, 128]);
        assert_eq!(from_hsv(360.0, 0.0, 1.0), [255, 255, 255]);
        for c in [[58u8, 123, 213], [0, 0, 0], [255, 255, 255], [12, 200, 99]] {
            let (h, s, v) = to_hsv(c);
            assert_eq!(from_hsv(h, s, v), c);
        }
        assert_eq!(to_hex([58, 123, 213]), "#3A7BD5");
        assert_eq!(from_hex("#3a7bd5"), Some([58, 123, 213]));
        assert_eq!(from_hex("37D"), Some([51, 119, 221]));
        assert_eq!(from_hex("#12345"), None);
        assert_eq!(from_hex("zzzzzz"), None);
    }
}
