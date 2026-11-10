//! The texture drawer: a texture drawn pixel by pixel on the left, and on the right a ball
//! wearing it, lit by the engine, turning slowly. What's drawn is kept in the level's textures
//! folder as it's made, so it can go straight on a wall.
//!
//! The basics need nothing but a click: pick a color, draw. The rest is there for when it's
//! wanted: rigid lines that hold to clean pixel angles with Shift, Shift-click to join a line to
//! the last point, mirrors, fill and fill-everywhere, the right button to rub out, Alt to pick a
//! color off the drawing, brush sizes, layers with names, zoom and pan.
//!
//! Besides color, a drawing has depth (pixels extruded out of the surface or carved into it) and
//! roughness (glossy to rough). Every tool paints those the same way. Fill puts them on a whole
//! patch of one color at once, and Same Color keeps a freehand stroke on the color it started
//! on, so a brick is raised or a tile made glossy without lining up every pixel.
use super::*;
use crate::drawing::{self, Drawing, Mirror, Paint, Rgba, EMPTY};
use bevy::image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor};
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input::ButtonState;
use bevy::math::Affine2;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

const RIGHT_WIDTH: f32 = 300.0;
const BALL_HEIGHT: f32 = 240.0;
const SV_HEIGHT: f32 = 132.0;
const HUE_WIDTH: f32 = 16.0;
const SWATCH: f32 = 20.0;
const RECENT: usize = 12;
const MAX_LAYERS: usize = 16;
const UNDO_STEPS: usize = 100;
const MAX_ZOOM: f32 = 64.0;
/// how many screen pixels a drawing's pixel has to be before the grid shows
const GRID_FROM: f32 = 6.0;
/// how long after a change the drawing is written out, so a burst of changes is written once
const SAVE_AFTER: f32 = 0.4;
/// the ball turns this many radians a second when it's left alone
const SPIN: f32 = 0.35;
/// where the ball is: far from any level, and on a layer of its own
pub(super) const BALL_AT: Vec3 = Vec3::new(0.0, 5000.0, 0.0);
pub(super) const BALL_LAYER: usize = 3;
const CANVAS_BACK: Color = Color::srgb(0.11, 0.11, 0.12);

/// The colors always on offer: grays, earth, then the rainbow.
pub(super) const PALETTE: [[u8; 3]; 24] = [
    [0, 0, 0],
    [27, 27, 31],
    [58, 58, 64],
    [94, 94, 102],
    [138, 138, 146],
    [181, 181, 188],
    [220, 220, 224],
    [255, 255, 255],
    [90, 58, 34],
    [139, 90, 43],
    [192, 138, 77],
    [230, 192, 138],
    [110, 30, 30],
    [179, 58, 58],
    [224, 112, 60],
    [242, 179, 61],
    [242, 225, 75],
    [125, 191, 74],
    [47, 125, 58],
    [58, 166, 160],
    [47, 111, 208],
    [31, 58, 138],
    [106, 63, 181],
    [194, 79, 160],
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Pen {
    Pencil,
    Eraser,
    Fill,
    Picker,
}

impl Pen {
    fn name(self) -> &'static str {
        match self {
            Pen::Pencil => "Pencil",
            Pen::Eraser => "Eraser",
            Pen::Fill => "Fill",
            Pen::Picker => "Picker",
        }
    }
}

/// What the tools put down.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Channel {
    Color,
    Depth,
    Rough,
}

impl Channel {
    fn name(self) -> &'static str {
        match self {
            Channel::Color => "Color",
            Channel::Depth => "Depth",
            Channel::Rough => "Roughness",
        }
    }
}

/// Words being typed into the drawer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Typing {
    Name,
    Hex,
    Layer(usize),
}

/// What a held mouse button is doing.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Grab {
    Paint,
    Pan,
    Sv,
    Hue,
    Ball,
}

/// A stroke being drawn: the drawing before it, so it's undone in one go.
struct Stroke {
    before: Drawing,
    value: Paint,
    /// the color it stays on, with Same Color
    only: Option<Rgba>,
}

/// A drawing open in the drawer.
pub(super) struct Session {
    pub(super) doc: Drawing,
    /// the picture it's kept as, as the level names it, once it's been kept
    pub(super) file: Option<String>,
    pub(super) name: String,
    undo: Vec<Drawing>,
    redo: Vec<Drawing>,
    pub(super) pen: Pen,
    pub(super) channel: Channel,
    /// the depth brush carves in rather than extruding out
    pub(super) carve: bool,
    /// how many steps the depth brush goes
    pub(super) amount: i8,
    /// the roughness the roughness brush puts down, in percent
    pub(super) rough: u8,
    /// strokes and lines stay on the color they start on
    pub(super) same_color: bool,
    pub(super) line: bool,
    pub(super) mirror: Mirror,
    grid: bool,
    pub(super) size: u32,
    pub(super) hsv: (f32, f32, f32),
    recent: Vec<[u8; 3]>,
    zoom: f32,
    pan: Vec2,
    /// the view fits the drawing in, until it's zoomed or moved
    fitted: bool,
    stroke: Option<Stroke>,
    /// the start of the rigid line being drawn
    anchor: Option<[i32; 2]>,
    /// the last pixel drawn, which Shift-click draws a line from
    last: Option<[i32; 2]>,
    hover: Option<[i32; 2]>,
    /// the rigid line that a click would draw, while one's being drawn
    preview: Option<([i32; 2], [i32; 2])>,
    pub(super) typing: Option<(Typing, String)>,
    menu: bool,
    /// bumped by every change to the drawing
    version: u64,
    unsaved: bool,
    save_in: f32,
    spin: f32,
    tilt: f32,
    /// how much longer the ball stays where it was turned to
    held: f32,
    /// where the drawing is on screen
    pub(super) picture: Rect,
    grab: Option<Grab>,
    pointer_was: Option<Vec2>,
    /// the last click on a layer, to tell a double click
    clicked: (f32, usize),
}

impl Session {
    fn new(doc: Drawing, file: Option<String>, name: String) -> Session {
        Session {
            doc,
            file,
            name,
            undo: vec![],
            redo: vec![],
            pen: Pen::Pencil,
            channel: Channel::Color,
            carve: false,
            amount: 2,
            rough: 20,
            same_color: false,
            line: false,
            mirror: Mirror::default(),
            grid: true,
            size: 1,
            hsv: drawing::to_hsv([47, 111, 208]),
            recent: vec![],
            zoom: 1.0,
            pan: Vec2::ZERO,
            fitted: true,
            stroke: None,
            anchor: None,
            last: None,
            hover: None,
            preview: None,
            typing: None,
            menu: false,
            version: 1,
            unsaved: false,
            save_in: 0.0,
            spin: 0.6,
            tilt: 0.25,
            held: 0.0,
            picture: Rect::default(),
            grab: None,
            pointer_was: None,
            clicked: (-1.0, usize::MAX),
        }
    }

    /// What a stroke puts down now; rubbing out takes it away.
    pub(super) fn paint(&self, rubbing: bool) -> Paint {
        match self.channel {
            Channel::Color if rubbing => Paint::Color(EMPTY),
            Channel::Color => {
                let [r, g, b] = self.rgb();
                Paint::Color([r, g, b, 255])
            }
            Channel::Depth => Paint::Depth((!rubbing).then_some(if self.carve { -self.amount } else { self.amount })),
            Channel::Rough => Paint::Rough((!rubbing).then_some(self.rough)),
        }
    }

    fn remember_paint(&mut self, paint: Paint) {
        if let Paint::Color(c) = paint {
            if c[3] > 0 {
                self.remember([c[0], c[1], c[2]]);
            }
        }
    }

    /// Takes what's under a pixel as what's put down: its color, depth or roughness.
    fn pick(&mut self, p: [i32; 2]) {
        match self.channel {
            Channel::Color => {
                if let Some(c) = self.doc.pick(p) {
                    self.set_color([c[0], c[1], c[2]]);
                }
            }
            Channel::Depth => {
                if let Some((h, _)) = self.doc.pick_surface(p).filter(|x| x.0 != 0) {
                    self.carve = h < 0;
                    self.amount = h.abs();
                }
            }
            Channel::Rough => {
                if let Some((_, r)) = self.doc.pick_surface(p) {
                    self.rough = r;
                }
            }
        }
    }

    pub(super) fn rgb(&self) -> [u8; 3] {
        drawing::from_hsv(self.hsv.0, self.hsv.1, self.hsv.2)
    }

    fn set_color(&mut self, rgb: [u8; 3]) {
        let (h, s, v) = drawing::to_hsv(rgb);
        // a gray has no hue of its own; the one picked before stays
        self.hsv = (if s == 0.0 { self.hsv.0 } else { h }, s, v);
    }

    fn remember(&mut self, rgb: [u8; 3]) {
        self.recent.retain(|c| *c != rgb);
        self.recent.insert(0, rgb);
        self.recent.truncate(RECENT);
    }

    /// Keeps the drawing as it was before a change, if it did change, for undo.
    fn changed(&mut self, before: Drawing) {
        if before == self.doc {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > UNDO_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.touched();
    }

    fn touched(&mut self) {
        self.version += 1;
        self.unsaved = true;
        self.save_in = SAVE_AFTER;
    }

    fn undo(&mut self) {
        if let Some(d) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.doc, d));
            self.touched();
        }
    }

    fn redo(&mut self) {
        if let Some(d) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.doc, d));
            self.touched();
        }
    }

    /// Changes the drawing in one undoable step.
    fn edit(&mut self, f: impl FnOnce(&mut Drawing)) {
        let before = self.doc.clone();
        f(&mut self.doc);
        self.changed(before);
    }

    /// A stroke is being drawn right now.
    fn drawing_now(&self) -> bool {
        self.stroke.is_some()
    }

    fn layer_of_row(&self, row: usize) -> Option<usize> {
        self.doc.layers.len().checked_sub(row + 1)
    }
}

/// The drawer, and the drawing in it while it's open.
#[derive(Resource, Default)]
pub(super) struct Drawer {
    pub(super) open: Option<Session>,
    /// `EZA_EDIT_DRIVE`: where the pretend mouse is, in the window
    pub(super) fake_pointer: Option<Vec2>,
}

/// The pictures and the ball the drawer shows.
#[derive(Resource)]
pub(super) struct DrawerArt {
    canvas: Handle<Image>,
    /// the drawing's colors, for the ball
    colors: Handle<Image>,
    overlay: Handle<Image>,
    checker: Handle<Image>,
    sv: Handle<Image>,
    ball_material: Handle<StandardMaterial>,
}

#[derive(Component)]
pub(super) struct Ball;

/// The ball's own light, which the level's time of day leaves alone.
#[derive(Component)]
pub(super) struct BallLight;

#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub(super) enum DBtn {
    Pen(Pen),
    Channel(Channel),
    Carve(bool),
    Amount(i32),
    Rough(i32),
    BaseRough(i32),
    SameColor,
    Line,
    MirrorAcross,
    MirrorDown,
    Grid,
    Brush(i32),
    CanvasMenu,
    CanvasSize(u32),
    Undo,
    Redo,
    Name,
    Done,
    Hex,
    Swatch(usize),
    Recent(usize),
    /// a row of the layer list, the top one first
    Layer(usize),
    Eye(usize),
    AddLayer,
    CopyLayer,
    DeleteLayer,
    LayerUp,
    LayerDown,
    Merge,
}

#[derive(Component, Clone, Copy, PartialEq)]
pub(super) enum DText {
    Name,
    Amount,
    Rough,
    BaseRough,
    Brush,
    Canvas,
    Hex,
    LayerName(usize),
    Eye(usize),
}

/// The parts of the drawer that move about or come and go.
#[derive(Component, Clone, Copy, PartialEq)]
pub(super) enum DPart {
    Root,
    /// the depth brush's settings, shown while it's the one in use
    DepthTools,
    RoughTools,
    Picture,
    SvMark,
    HueMark,
    Menu,
    GridLine { across: bool, at: u32 },
    LayerRow(usize),
    RecentSlot(usize),
}

/// The places the pointer does something in.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub(super) enum DArea {
    Canvas,
    Sv,
    Hue,
    Ball,
}

#[derive(Component, Clone, Copy, PartialEq)]
pub(super) enum DColor {
    Current,
    Swatch(usize),
    Recent(usize),
}

pub(super) fn picture(width: u32, height: u32, data: Vec<u8>, nearest: bool) -> Image {
    picture_as(width, height, data, nearest, TextureFormat::Rgba8UnormSrgb)
}

/// A picture of numbers rather than colors, like a normal map, is `Rgba8Unorm`.
fn picture_as(width: u32, height: u32, data: Vec<u8>, nearest: bool, format: TextureFormat) -> Image {
    let mut im = Image::new(Extent3d { width, height, depth_or_array_layers: 1 }, TextureDimension::D2, data, format, RenderAssetUsages::default());
    let filter = if nearest { ImageFilterMode::Nearest } else { ImageFilterMode::Linear };
    im.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter: filter,
        ..default()
    });
    im
}

/// The checks behind the drawing that show where nothing's been drawn.
fn checks(width: u32, height: u32) -> Vec<u8> {
    (0..width * height).flat_map(|i| if (i % width + i / width) % 2 == 0 { [70, 70, 76, 255] } else { [52, 52, 58, 255] }).collect()
}

fn dbutton(p: &mut ChildSpawnerCommands, fonts: &Fonts, btn: DBtn, label: &str, text: Option<DText>) {
    p.spawn((
        clickable(),
        Node { height: Val::Px(ROW), padding: UiRect::horizontal(Val::Px(8.0)), align_items: AlignItems::Center, flex_shrink: 0.0, border_radius: BorderRadius::all(Val::Px(BUTTON_RADIUS)), ..default() },
        BackgroundColor(Color::NONE),
        btn,
    ))
    .with_children(|b| {
        let mut t = b.spawn((Text::new(label), fonts.inter(), TextColor(TEXT), TextLayout::no_wrap()));
        if let Some(text) = text {
            t.insert(text);
        }
    });
}

fn label(p: &mut ChildSpawnerCommands, fonts: &Fonts, words: &str) {
    p.spawn(Node { padding: UiRect::horizontal(Val::Px(4.0)), flex_shrink: 0.0, ..default() }).with_children(|l| {
        l.spawn((Text::new(words), fonts.inter(), TextColor(TEXT_DIM), TextLayout::no_wrap()));
    });
}

pub(super) fn setup(mut commands: Commands, fonts: Res<Fonts>, mut images: ResMut<Assets<Image>>, mut mats: ResMut<Assets<StandardMaterial>>, mut meshes: ResMut<Assets<Mesh>>) {
    let fonts = fonts.clone();
    let canvas = images.add(picture(1, 1, vec![128, 128, 128, 255], true));
    let colors = images.add(picture(1, 1, vec![128, 128, 128, 255], true));
    let overlay = images.add(picture(1, 1, vec![0; 4], true));
    let checker = images.add(picture(1, 1, checks(1, 1), true));
    let sv = images.add(picture(1, 1, vec![255; 4], false));
    let hue = images.add(picture(1, 64, (0..64).flat_map(|y| {
        let [r, g, b] = drawing::from_hsv(y as f32 / 64.0 * 360.0, 1.0, 1.0);
        [r, g, b, 255]
    }).collect(), false));
    let ball_material = mats.add(StandardMaterial {
        base_color_texture: Some(colors.clone()),
        perceptual_roughness: drawing::BASE_ROUGHNESS as f32 / 100.0,
        parallax_depth_scale: drawing::PARALLAX,
        max_parallax_layer_count: 16.0,
        // twice round and once top to bottom keeps the pixels square
        uv_transform: Affine2::from_scale(Vec2::new(2.0, 1.0)),
        ..default()
    });
    let mut mesh: Mesh = Sphere::new(1.0).mesh().uv(96, 48);
    let _ = mesh.generate_tangents();
    let layer = RenderLayers::layer(BALL_LAYER);
    commands.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(ball_material.clone()), Transform::from_translation(BALL_AT), Visibility::Hidden, layer.clone(), Ball));
    // a key light up and to the left, like the sun, and a cooler one behind to pick out the edge
    commands.spawn((
        DirectionalLight { illuminance: 7000.0, color: Color::srgb(1.0, 0.97, 0.92), shadow_maps_enabled: false, ..default() },
        Transform::from_translation(BALL_AT + Vec3::new(-3.0, 3.0, 3.5)).looking_at(BALL_AT, Vec3::Y),
        layer.clone(),
        BallLight,
    ));
    commands.spawn((PointLight { intensity: 600_000.0, range: 30.0, color: Color::srgb(0.75, 0.85, 1.0), ..default() }, Transform::from_translation(BALL_AT + Vec3::new(3.5, 1.0, -3.0)), layer, BallLight));
    commands.insert_resource(DrawerArt { canvas: canvas.clone(), colors, overlay: overlay.clone(), checker: checker.clone(), sv: sv.clone(), ball_material });

    commands
        .spawn((Node { position_type: PositionType::Absolute, flex_direction: FlexDirection::Column, display: Display::None, ..default() }, GlobalZIndex(4), DPart::Root))
        .with_children(|root| {
            // the tools along the top: what's put down, then how
            let bar = || {
                (
                    Node { height: Val::Px(TOOLBAR_HEIGHT), flex_shrink: 0.0, padding: UiRect::horizontal(Val::Px(PAD_X)), column_gap: Val::Px(2.0), align_items: AlignItems::Center, border: UiRect::bottom(Val::Px(1.0)), overflow: Overflow::clip(), ..default() },
                    BackgroundColor(BAR),
                    BorderColor::all(EDGE),
                    clickable(),
                )
            };
            let stepper = |b: &mut ChildSpawnerCommands, less: DBtn, text: DText, more: DBtn, width: f32| {
                dbutton(b, &fonts, less, "\u{2212}", None);
                b.spawn(Node { width: Val::Px(width), justify_content: JustifyContent::Center, flex_shrink: 0.0, ..default() }).with_children(|v| {
                    v.spawn((Text::new(""), fonts.mono(), TextColor(TEXT), TextLayout::no_wrap(), text));
                });
                dbutton(b, &fonts, more, "+", None);
            };
            root.spawn(bar()).with_children(|b| {
                label(b, &fonts, "Paint");
                for c in [Channel::Color, Channel::Depth, Channel::Rough] {
                    dbutton(b, &fonts, DBtn::Channel(c), c.name(), None);
                }
                b.spawn((Node { align_items: AlignItems::Center, column_gap: Val::Px(2.0), display: Display::None, ..default() }, DPart::DepthTools)).with_children(|g| {
                    divider(g);
                    dbutton(g, &fonts, DBtn::Carve(false), "Extrude", None);
                    dbutton(g, &fonts, DBtn::Carve(true), "Carve", None);
                    label(g, &fonts, "Amount");
                    stepper(g, DBtn::Amount(-1), DText::Amount, DBtn::Amount(1), 28.0);
                });
                b.spawn((Node { align_items: AlignItems::Center, column_gap: Val::Px(2.0), display: Display::None, ..default() }, DPart::RoughTools)).with_children(|g| {
                    divider(g);
                    label(g, &fonts, "Roughness");
                    stepper(g, DBtn::Rough(-1), DText::Rough, DBtn::Rough(1), 44.0);
                    label(g, &fonts, "Elsewhere");
                    stepper(g, DBtn::BaseRough(-1), DText::BaseRough, DBtn::BaseRough(1), 44.0);
                });
                b.spawn(Node { flex_grow: 1.0, ..default() });
                dbutton(b, &fonts, DBtn::Name, "", Some(DText::Name));
                dbutton(b, &fonts, DBtn::Done, "Done", None);
            });
            root.spawn(bar()).with_children(|b| {
                for pen in [Pen::Pencil, Pen::Eraser, Pen::Fill, Pen::Picker] {
                    dbutton(b, &fonts, DBtn::Pen(pen), pen.name(), None);
                }
                divider(b);
                dbutton(b, &fonts, DBtn::Line, "Line", None);
                dbutton(b, &fonts, DBtn::MirrorAcross, "Mirror X", None);
                dbutton(b, &fonts, DBtn::MirrorDown, "Mirror Y", None);
                dbutton(b, &fonts, DBtn::SameColor, "Same Color", None);
                divider(b);
                label(b, &fonts, "Brush");
                stepper(b, DBtn::Brush(-1), DText::Brush, DBtn::Brush(1), 40.0);
                divider(b);
                label(b, &fonts, "Canvas");
                b.spawn((
                    clickable(),
                    Node { height: Val::Px(ROW), padding: UiRect::horizontal(Val::Px(8.0)), column_gap: Val::Px(6.0), align_items: AlignItems::Center, flex_shrink: 0.0, border_radius: BorderRadius::all(Val::Px(BUTTON_RADIUS)), ..default() },
                    BackgroundColor(CONTROL),
                    DBtn::CanvasMenu,
                ))
                .with_children(|m| {
                    m.spawn((Text::new(""), fonts.mono(), TextColor(TEXT), TextLayout::no_wrap(), DText::Canvas));
                    m.spawn((Text::new(icon::CHEVRON_DOWN.to_string()), fonts.icon(false), TextColor(TEXT_DIM)));
                });
                dbutton(b, &fonts, DBtn::Grid, "Grid", None);
                divider(b);
                dbutton(b, &fonts, DBtn::Undo, "Undo", None);
                dbutton(b, &fonts, DBtn::Redo, "Redo", None);
            });
            root.spawn(Node { flex_grow: 1.0, flex_direction: FlexDirection::Row, min_height: Val::Px(0.0), ..default() }).with_children(|body| {
                // the drawing, which can be zoomed and moved about in its area
                body.spawn((Node { flex_grow: 1.0, overflow: Overflow::clip(), ..default() }, BackgroundColor(CANVAS_BACK), clickable(), DArea::Canvas)).with_children(|area| {
                    area.spawn((Node { position_type: PositionType::Absolute, ..default() }, DPart::Picture)).with_children(|pic| {
                        let full = || Node { position_type: PositionType::Absolute, left: Val::Px(0.0), top: Val::Px(0.0), width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() };
                        pic.spawn((ImageNode { image: checker.clone(), image_mode: NodeImageMode::Stretch, ..default() }, full()));
                        pic.spawn((ImageNode { image: canvas.clone(), image_mode: NodeImageMode::Stretch, ..default() }, full()));
                        for across in [false, true] {
                            for at in 1..drawing::MAX_SIZE {
                                let strong = at % 8 == 0;
                                let line = Color::srgba(0.0, 0.0, 0.0, if strong { 0.55 } else { 0.28 });
                                pic.spawn((Node { position_type: PositionType::Absolute, display: Display::None, ..default() }, BackgroundColor(line), DPart::GridLine { across, at }));
                            }
                        }
                        pic.spawn((ImageNode { image: overlay.clone(), image_mode: NodeImageMode::Stretch, ..default() }, full()));
                    });
                });
                body.spawn((
                    Node { width: Val::Px(RIGHT_WIDTH), flex_shrink: 0.0, flex_direction: FlexDirection::Column, border: UiRect::left(Val::Px(1.0)), ..default() },
                    BorderColor::all(EDGE),
                ))
                .with_children(|right| {
                    // nothing in front of the ball, so the 3D view shows through
                    right.spawn((Node { height: Val::Px(BALL_HEIGHT), flex_shrink: 0.0, ..default() }, clickable(), DArea::Ball));
                    right.spawn((Node { flex_grow: 1.0, flex_direction: FlexDirection::Column, padding: UiRect::axes(Val::Px(PAD_X), Val::Px(0.0)), overflow: Overflow::clip(), ..default() }, BackgroundColor(PANEL), clickable())).with_children(|c| {
                        section(c, &fonts, "Color");
                        c.spawn(Node { height: Val::Px(ROW + 6.0), align_items: AlignItems::Center, column_gap: Val::Px(6.0), ..default() }).with_children(|r| {
                            r.spawn((Node { width: Val::Px(22.0), height: Val::Px(18.0), border: UiRect::all(Val::Px(1.0)), ..default() }, BackgroundColor(Color::WHITE), BorderColor::all(EDGE), DColor::Current));
                            r.spawn((
                                clickable(),
                                Node { height: Val::Px(ROW), width: Val::Px(96.0), padding: UiRect::horizontal(Val::Px(6.0)), align_items: AlignItems::Center, border_radius: BorderRadius::all(Val::Px(BUTTON_RADIUS)), ..default() },
                                BackgroundColor(CONTROL),
                                DBtn::Hex,
                            ))
                            .with_children(|h| {
                                h.spawn((Text::new(""), fonts.mono(), TextColor(TEXT), TextLayout::no_wrap(), DText::Hex));
                            });
                        });
                        c.spawn(Node { column_gap: Val::Px(6.0), flex_shrink: 0.0, ..default() }).with_children(|r| {
                            r.spawn((ImageNode { image: sv.clone(), image_mode: NodeImageMode::Stretch, ..default() }, Node { width: Val::Px(RIGHT_WIDTH - PAD_X * 2.0 - HUE_WIDTH - 7.0), height: Val::Px(SV_HEIGHT), ..default() }, clickable(), DArea::Sv)).with_children(|m| {
                                m.spawn((Node { position_type: PositionType::Absolute, width: Val::Px(10.0), height: Val::Px(10.0), border: UiRect::all(Val::Px(2.0)), border_radius: BorderRadius::all(Val::Px(5.0)), ..default() }, BorderColor::all(Color::WHITE), DPart::SvMark));
                            });
                            r.spawn((ImageNode { image: hue, image_mode: NodeImageMode::Stretch, ..default() }, Node { width: Val::Px(HUE_WIDTH), height: Val::Px(SV_HEIGHT), ..default() }, clickable(), DArea::Hue)).with_children(|m| {
                                m.spawn((Node { position_type: PositionType::Absolute, left: Val::Px(-2.0), width: Val::Px(HUE_WIDTH + 4.0), height: Val::Px(3.0), border: UiRect::all(Val::Px(1.0)), ..default() }, BackgroundColor(Color::WHITE), BorderColor::all(EDGE), DPart::HueMark));
                            });
                        });
                        let swatch = |r: &mut ChildSpawnerCommands, btn: DBtn, color: DColor, part: Option<DPart>| {
                            let mut e = r.spawn((clickable(), Node { width: Val::Px(SWATCH), height: Val::Px(SWATCH), border: UiRect::all(Val::Px(1.0)), flex_shrink: 0.0, ..default() }, BackgroundColor(Color::NONE), BorderColor::all(EDGE), btn, color));
                            if let Some(part) = part {
                                e.insert(part);
                            }
                        };
                        c.spawn(Node { flex_wrap: FlexWrap::Wrap, column_gap: Val::Px(2.0), row_gap: Val::Px(2.0), margin: UiRect::top(Val::Px(6.0)), flex_shrink: 0.0, ..default() }).with_children(|r| {
                            for i in 0..PALETTE.len() {
                                swatch(r, DBtn::Swatch(i), DColor::Swatch(i), None);
                            }
                        });
                        c.spawn(Node { column_gap: Val::Px(2.0), height: Val::Px(SWATCH), margin: UiRect::vertical(Val::Px(4.0)), flex_shrink: 0.0, ..default() }).with_children(|r| {
                            for i in 0..RECENT {
                                swatch(r, DBtn::Recent(i), DColor::Recent(i), Some(DPart::RecentSlot(i)));
                            }
                        });
                        section(c, &fonts, "Layers");
                        c.spawn(Node { height: Val::Px(ROW), align_items: AlignItems::Center, column_gap: Val::Px(2.0), margin: UiRect::vertical(Val::Px(2.0)), flex_shrink: 0.0, ..default() }).with_children(|r| {
                            dbutton(r, &fonts, DBtn::AddLayer, "New", None);
                            dbutton(r, &fonts, DBtn::CopyLayer, "Copy", None);
                            dbutton(r, &fonts, DBtn::LayerUp, "Up", None);
                            dbutton(r, &fonts, DBtn::LayerDown, "Down", None);
                            dbutton(r, &fonts, DBtn::Merge, "Merge", None);
                            dbutton(r, &fonts, DBtn::DeleteLayer, "Delete", None);
                        });
                        for row in 0..MAX_LAYERS {
                            c.spawn((
                                clickable(),
                                Node { height: Val::Px(ROW), flex_shrink: 0.0, align_items: AlignItems::Center, padding: UiRect::horizontal(Val::Px(2.0)), display: Display::None, border_radius: BorderRadius::all(Val::Px(BUTTON_RADIUS)), ..default() },
                                BackgroundColor(Color::NONE),
                                DBtn::Layer(row),
                                DPart::LayerRow(row),
                            ))
                            .with_children(|r| {
                                r.spawn((clickable(), Node { width: Val::Px(ICON_SIZE + 8.0), height: Val::Px(ROW), justify_content: JustifyContent::Center, align_items: AlignItems::Center, flex_shrink: 0.0, ..default() }, DBtn::Eye(row))).with_children(|e| {
                                    e.spawn((Text::new(""), fonts.icon(false), TextColor(TEXT), DText::Eye(row)));
                                });
                                r.spawn(Node { flex_grow: 1.0, margin: UiRect::left(Val::Px(4.0)), overflow: Overflow::clip(), ..default() }).with_children(|n| {
                                    n.spawn((Text::new(""), fonts.inter(), TextColor(TEXT), TextLayout::no_wrap(), DText::LayerName(row)));
                                });
                            });
                        }
                    });
                });
            });
            // the list of canvas sizes, under its button while it's open
            root.spawn((
                Node { position_type: PositionType::Absolute, top: Val::Px(TOOLBAR_HEIGHT * 2.0), flex_direction: FlexDirection::Column, padding: UiRect::all(Val::Px(2.0)), border: UiRect::all(Val::Px(1.0)), display: Display::None, ..default() },
                BackgroundColor(BAR),
                BorderColor::all(EDGE),
                clickable(),
                DPart::Menu,
            ))
            .with_children(|m| {
                for n in drawing::SIZES {
                    dbutton(m, &fonts, DBtn::CanvasSize(n), &format!("{} \u{d7} {}", n, n), None);
                }
            });
        });
}

/// A name for a new drawing that no texture has yet.
fn fresh_name(level: &Path, stem: &str) -> String {
    (1..).map(|n| format!("{} {}", stem, n)).find(|name| !texture::folder(level).join(format!("{}.png", name)).exists() && !texture::folder(level).join(format!("{}.{}", name, drawing::EXTENSION)).exists()).unwrap()
}

/// A name as it can be a file's: letters, numbers, spaces, - and _.
fn clean_name(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(40).collect::<String>().trim().to_string()
}

/// Opens a drawing: a new one, or the texture `file` (from its drawing, if it was drawn here).
pub(super) fn open(drawer: &mut Drawer, ed: &mut Ed, file: Option<String>) {
    let session = match file {
        None => Session::new(Drawing::new(32, 32), None, fresh_name(&ed.path, "Drawing")),
        Some(file) => {
            let picture = texture::full_path(&ed.path, &file);
            let source = drawing::source_path(&picture);
            let doc = if source.exists() {
                std::fs::read_to_string(&source).map_err(|e| e.to_string()).and_then(|t| Drawing::from_text(&t))
            } else {
                std::fs::read(&picture).map_err(|e| e.to_string()).and_then(|b| Drawing::from_picture(&b))
            };
            let doc = match doc {
                Ok(d) => d,
                Err(why) => {
                    ed.message = format!("Can't draw on {}: {}", texture::short_name(&file), why);
                    return;
                }
            };
            // a picture that isn't a PNG is drawn on as a new one beside it
            let png = picture.extension().is_some_and(|e| e.eq_ignore_ascii_case("png"));
            match png {
                true => Session::new(doc, Some(file.clone()), texture::short_name(&file)),
                false => Session::new(doc, None, fresh_name(&ed.path, &texture::short_name(&file))),
            }
        }
    };
    ed.marking = None;
    ed.message.clear();
    drawer.open = Some(session);
}

/// Writes the drawing out: its picture, and the drawing beside it so it opens again with its
/// layers. A new drawing with nothing on it isn't written.
fn save(s: &mut Session, ed: &mut Ed, library: &mut Library) {
    s.unsaved = false;
    if s.file.is_none() && s.doc.is_blank() {
        return;
    }
    let file = s.file.clone().unwrap_or_else(|| format!("{}/{}.png", texture::FOLDER, s.name));
    let path = texture::full_path(&ed.path, &file);
    let written = (|| -> Result<(), String> {
        std::fs::create_dir_all(texture::folder(&ed.path)).map_err(|e| e.to_string())?;
        let png = s.doc.to_png()?;
        let part = path.with_extension("png.part");
        std::fs::write(&part, png).map_err(|e| e.to_string())?;
        std::fs::rename(&part, &path).map_err(|e| e.to_string())?;
        // the maps its depth and roughness make; ones it no longer needs go
        let maps = s.doc.maps();
        let [mw, mh] = maps.size;
        for (data, at) in [maps.normal, maps.depth, maps.rough].into_iter().zip(texture::map_paths(&path)) {
            match data {
                Some(d) => {
                    std::fs::create_dir_all(at.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
                    let part = at.with_extension("png.part");
                    std::fs::write(&part, drawing::png(mw, mh, &d)?).map_err(|e| e.to_string())?;
                    std::fs::rename(&part, &at).map_err(|e| e.to_string())?;
                }
                None if at.exists() => std::fs::remove_file(&at).map_err(|e| e.to_string())?,
                None => {}
            }
        }
        write_safely(&drawing::source_path(&path), &s.doc.to_text()?)
    })();
    match written {
        Ok(()) => {
            s.file = Some(file.clone());
            fresh_picture(ed, library, &file);
        }
        Err(why) => ed.message = format!("Couldn't keep {}: {}", s.name, why),
    }
}

/// Has the editor read a texture again now, rather than when it next looks.
fn fresh_picture(ed: &mut Ed, library: &mut Library, file: &str) {
    library.pictures.remove(file);
    library.stamps.remove(file);
    library.spots.remove(file);
    library.materials.retain(|key, _| key.0 != file);
    ed.broken.remove(file);
    let list = texture::scan(&ed.path);
    if list != ed.library {
        ed.library = list;
    }
    ed.touch();
}

/// Gives the drawing another name, and its files with it. Walls and floors wearing it keep it on.
fn rename(s: &mut Session, ed: &mut Ed, library: &mut Library, wanted: &str) {
    let name = clean_name(wanted);
    if name.is_empty() || name == s.name {
        return;
    }
    let new_file = format!("{}/{}.png", texture::FOLDER, name);
    let new_path = texture::full_path(&ed.path, &new_file);
    if new_path.exists() || drawing::source_path(&new_path).exists() {
        ed.message = format!("There's already a texture called {}", name);
        return;
    }
    if let Some(old) = s.file.clone() {
        let old_path = texture::full_path(&ed.path, &old);
        let moved = std::fs::rename(&old_path, &new_path).and_then(|_| match drawing::source_path(&old_path).exists() {
            true => std::fs::rename(drawing::source_path(&old_path), drawing::source_path(&new_path)),
            false => Ok(()),
        });
        if let Err(e) = moved {
            ed.message = format!("Couldn't rename {}: {}", s.name, e);
            return;
        }
        let hotspots = texture::hotspots_path(&old_path);
        if hotspots.exists() {
            let _ = std::fs::rename(hotspots, texture::hotspots_path(&new_path));
        }
        for (from, to) in texture::map_paths(&old_path).into_iter().zip(texture::map_paths(&new_path)) {
            if from.exists() {
                let _ = std::fs::rename(from, to);
            }
        }
        let wearing = ed.doc.walls.values().filter_map(|w| w.surface.as_ref()).chain(ed.doc.floors.values().filter_map(|f| f.surface.as_ref())).any(|x| x.file == old);
        if wearing {
            ed.edit(|doc| {
                for x in doc.walls.values_mut().filter_map(|w| w.surface.as_mut()).chain(doc.floors.values_mut().filter_map(|f| f.surface.as_mut())) {
                    if x.file == old {
                        x.file = new_file.clone();
                    }
                }
            });
        }
        s.file = Some(new_file.clone());
        fresh_picture(ed, library, &old);
        fresh_picture(ed, library, &new_file);
    }
    ed.message = format!("Renamed to {}", name);
    s.name = name;
}

/// Puts what's been typed where it goes.
fn finish_typing(s: &mut Session, ed: &mut Ed, library: &mut Library) {
    let Some((what, text)) = s.typing.take() else { return };
    match what {
        Typing::Name => rename(s, ed, library, &text),
        Typing::Hex => match drawing::from_hex(&text) {
            Some(rgb) => s.set_color(rgb),
            None if text.trim().is_empty() => {}
            None => ed.message = format!("{} isn't a color: use one like #3A7BD5", text.trim()),
        },
        Typing::Layer(i) => s.edit(|d| {
            d.rename_layer(i, &text);
        }),
    }
}

fn close(drawer: &mut Drawer, ed: &mut Ed, library: &mut Library) {
    if let Some(mut s) = drawer.open.take() {
        finish_typing(&mut s, ed, library);
        if s.unsaved {
            save(&mut s, ed, library);
        }
        if ed.message.is_empty() {
            ed.message = match &s.file {
                Some(f) => format!("{} is in the textures", texture::short_name(f)),
                None => "Nothing was drawn, so nothing was kept".to_string(),
            };
        }
    }
    ed.drawing = false;
    ed.ball_rect = None;
    ed.touch();
}

/// What a click on one of the drawer's buttons does. Whether the drawer should close.
fn press(s: &mut Session, ed: &mut Ed, btn: DBtn, now: f32) -> bool {
    if !matches!(btn, DBtn::CanvasMenu | DBtn::CanvasSize(_)) {
        s.menu = false;
    }
    match btn {
        DBtn::Pen(p) => s.pen = p,
        DBtn::Channel(c) => s.channel = c,
        DBtn::Carve(c) => s.carve = c,
        DBtn::Amount(d) => s.amount = (s.amount as i32 + d).clamp(1, drawing::MAX_DEPTH as i32) as i8,
        DBtn::Rough(d) => s.rough = (s.rough as i32 + d * 10).clamp(0, 100) as u8,
        DBtn::BaseRough(d) => {
            let r = (s.doc.roughness as i32 + d * 10).clamp(0, 100) as u8;
            if r != s.doc.roughness {
                s.edit(|doc| doc.roughness = r);
            }
        }
        DBtn::SameColor => s.same_color = !s.same_color,
        DBtn::Line => {
            s.line = !s.line;
            s.anchor = None;
        }
        DBtn::MirrorAcross => s.mirror.across = !s.mirror.across,
        DBtn::MirrorDown => s.mirror.down = !s.mirror.down,
        DBtn::Grid => s.grid = !s.grid,
        DBtn::Brush(d) => s.size = (s.size as i32 + d).clamp(1, 16) as u32,
        DBtn::CanvasMenu => s.menu = !s.menu,
        DBtn::CanvasSize(n) => {
            s.menu = false;
            let (w, h) = (s.doc.width, s.doc.height);
            // a drawing that isn't square keeps its shape
            let (nw, nh) = if w >= h { (n, (n * h / w).max(1)) } else { ((n * w / h).max(1), n) };
            if (nw, nh) != (w, h) {
                s.edit(|d| *d = d.resized(nw, nh));
                s.fitted = true;
                s.anchor = None;
                s.last = None;
            }
        }
        DBtn::Undo => s.undo(),
        DBtn::Redo => s.redo(),
        DBtn::Name => s.typing = Some((Typing::Name, s.name.clone())),
        DBtn::Done => return true,
        DBtn::Hex => s.typing = Some((Typing::Hex, drawing::to_hex(s.rgb()))),
        DBtn::Swatch(i) => s.set_color(PALETTE[i]),
        DBtn::Recent(i) => {
            if let Some(c) = s.recent.get(i).copied() {
                s.set_color(c);
            }
        }
        DBtn::Layer(row) => {
            if let Some(i) = s.layer_of_row(row) {
                // a second click on it names it
                if s.clicked.1 == row && now - s.clicked.0 < DOUBLE_CLICK {
                    s.typing = Some((Typing::Layer(i), s.doc.layers[i].name.clone()));
                }
                s.clicked = (now, row);
                s.doc.current = i;
            }
        }
        DBtn::Eye(row) => {
            if let Some(i) = s.layer_of_row(row) {
                s.edit(|d| d.layers[i].visible = !d.layers[i].visible);
            }
        }
        DBtn::AddLayer if s.doc.layers.len() < MAX_LAYERS => s.edit(|d| d.add_layer()),
        DBtn::CopyLayer if s.doc.layers.len() < MAX_LAYERS => s.edit(|d| d.duplicate_layer()),
        DBtn::AddLayer | DBtn::CopyLayer => ed.message = format!("A drawing can have up to {} layers", MAX_LAYERS),
        DBtn::DeleteLayer => s.edit(|d| {
            d.delete_layer();
        }),
        DBtn::LayerUp => s.edit(|d| {
            d.move_layer(true);
        }),
        DBtn::LayerDown => s.edit(|d| {
            d.move_layer(false);
        }),
        DBtn::Merge => s.edit(|d| {
            d.merge_down();
        }),
    }
    false
}

/// The drawer's keys, mouse and buttons.
#[allow(clippy::too_many_arguments)]
pub(super) fn input(
    mut ed: ResMut<Ed>,
    mut drawer: ResMut<Drawer>,
    mut library: ResMut<Library>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut typed: MessageReader<KeyboardInput>,
    mut wheel: MessageReader<MouseWheel>,
    windows: Query<&Window, With<PrimaryWindow>>,
    areas: Query<(&ComputedNode, &UiGlobalTransform, &DArea)>,
    pressed: Query<(&Interaction, &DBtn), Changed<Interaction>>,
    time: Res<Time>,
) {
    let (ed, drawer, library) = (&mut *ed, &mut *drawer, &mut *library);
    if let Some(request) = ed.draw_request.take() {
        if let Some(mut was) = drawer.open.take() {
            if was.unsaved {
                save(&mut was, ed, library);
            }
        }
        open(drawer, ed, request);
    }
    let fake = drawer.fake_pointer;
    let Some(s) = drawer.open.as_mut() else {
        typed.clear();
        wheel.clear();
        // the modeler has the window when it's the one that's open
        if ed.drawing && !ed.modeling {
            ed.drawing = false;
            ed.ball_rect = None;
        }
        return;
    };
    ed.drawing = true;
    let now = time.elapsed_secs();
    let dt = time.delta_secs();
    let Ok(window) = windows.single() else { return };
    let rect_of = |which: DArea| {
        areas.iter().find(|a| *a.2 == which).map(|(node, at, _)| {
            let inverse = node.inverse_scale_factor();
            Rect::from_center_size(at.translation * inverse, node.size() * inverse)
        })
    };
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let alt = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let pointer = fake.or(window.cursor_position());

    // words being typed take every key
    let mut closing = false;
    if s.typing.is_some() {
        for ev in typed.read() {
            if ev.state != ButtonState::Pressed {
                continue;
            }
            let Some((what, text)) = s.typing.as_mut() else { break };
            match &ev.logical_key {
                Key::Enter => {
                    finish_typing(s, ed, library);
                    break;
                }
                Key::Escape => {
                    s.typing = None;
                    break;
                }
                Key::Backspace => {
                    text.pop();
                }
                Key::Character(c) if !ctrl => {
                    let most = if *what == Typing::Hex { 7 } else { 40 };
                    for ch in c.chars().filter(|ch| !ch.is_control()) {
                        if text.chars().count() < most {
                            text.push(ch);
                        }
                    }
                }
                Key::Space => {
                    if text.chars().count() < 40 && *what != Typing::Hex {
                        text.push(' ');
                    }
                }
                _ => {}
            }
        }
    } else {
        typed.clear();
    }

    for (interaction, btn) in &pressed {
        if *interaction != Interaction::Pressed {
            continue;
        }
        // clicking anything else puts what was typed in first
        let same = matches!((s.typing.as_ref().map(|t| t.0), btn), (Some(Typing::Name), DBtn::Name) | (Some(Typing::Hex), DBtn::Hex));
        if s.typing.is_some() && !same {
            finish_typing(s, ed, library);
        }
        if same {
            continue;
        }
        closing |= press(s, ed, *btn, now);
    }

    if s.typing.is_none() && !closing {
        let key = |k: KeyCode| keys.just_pressed(k);
        if ctrl && key(KeyCode::KeyZ) {
            if shift {
                s.redo();
            } else {
                s.undo();
            }
        } else if ctrl && key(KeyCode::KeyY) {
            s.redo();
        } else if ctrl && key(KeyCode::KeyS) {
            save(s, ed, library);
            ed.message = format!("Kept {}", s.name);
        } else if !ctrl {
            if key(KeyCode::KeyB) {
                s.pen = Pen::Pencil;
            }
            if key(KeyCode::KeyE) {
                s.pen = Pen::Eraser;
            }
            if key(KeyCode::KeyG) {
                s.pen = Pen::Fill;
            }
            if key(KeyCode::KeyI) {
                s.pen = Pen::Picker;
            }
            if key(KeyCode::KeyC) {
                s.channel = Channel::Color;
            }
            if key(KeyCode::KeyD) {
                s.channel = Channel::Depth;
            }
            if key(KeyCode::KeyR) {
                s.channel = Channel::Rough;
            }
            if key(KeyCode::KeyX) {
                s.carve = !s.carve;
            }
            if key(KeyCode::KeyS) {
                s.same_color = !s.same_color;
            }
            // the number keys set how far the depth brush goes, or how rough it makes things
            let digits = [KeyCode::Digit0, KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6, KeyCode::Digit7, KeyCode::Digit8, KeyCode::Digit9];
            if let Some(n) = digits.iter().position(|k| key(*k)) {
                match s.channel {
                    Channel::Depth if (1..=drawing::MAX_DEPTH as usize).contains(&n) => s.amount = n as i8,
                    Channel::Rough => s.rough = if n == 0 { 100 } else { n as u8 * 10 },
                    _ => {}
                }
            }
            if key(KeyCode::KeyL) {
                s.line = !s.line;
                s.anchor = None;
            }
            if key(KeyCode::KeyM) {
                if shift {
                    s.mirror.down = !s.mirror.down;
                } else {
                    s.mirror.across = !s.mirror.across;
                }
            }
            if key(KeyCode::BracketLeft) {
                s.size = s.size.saturating_sub(1).max(1);
            }
            if key(KeyCode::BracketRight) {
                s.size = (s.size + 1).min(16);
            }
            if key(KeyCode::KeyF) {
                s.fitted = true;
            }
            if key(KeyCode::F2) {
                let i = s.doc.current;
                s.typing = Some((Typing::Layer(i), s.doc.layers[i].name.clone()));
            }
            // Esc lets go of a line, then of the list, then closes
            if key(KeyCode::Escape) || key(KeyCode::Enter) {
                if s.anchor.take().is_none() && !std::mem::take(&mut s.menu) && key(KeyCode::Escape) {
                    closing = true;
                }
            }
        }
    }

    if closing {
        close(drawer, ed, library);
        return;
    }
    let Some(s) = drawer.open.as_mut() else { return };

    // where the drawing is, and the pixel under the pointer
    let canvas = rect_of(DArea::Canvas).unwrap_or_default();
    let size = Vec2::new(s.doc.width as f32, s.doc.height as f32);
    if s.fitted && canvas.width() > 1.0 {
        let fit = ((canvas.width() - 48.0) / size.x).min((canvas.height() - 48.0) / size.y);
        s.zoom = if fit >= 1.0 { fit.floor().min(MAX_ZOOM) } else { fit.max(0.1) };
        s.pan = Vec2::ZERO;
    }
    let scroll: f32 = wheel.read().map(|w| w.y.signum()).sum();
    if let Some(p) = pointer.filter(|p| canvas.contains(*p)) {
        if scroll != 0.0 {
            let old = Rect::from_center_size(canvas.center() + s.pan, size * s.zoom);
            let under = (p - old.min) / s.zoom;
            let zoom = (s.zoom * 1.25f32.powf(scroll)).clamp(0.25, MAX_ZOOM);
            let zoom = if zoom >= 1.0 { zoom.round() } else { zoom };
            let zoom = if zoom == s.zoom { (s.zoom + scroll.signum()).clamp(0.25, MAX_ZOOM) } else { zoom };
            let min = p - under * zoom;
            s.pan = min + size * zoom / 2.0 - canvas.center();
            s.zoom = zoom;
            s.fitted = false;
        }
    }
    s.picture = Rect::from_center_size(canvas.center() + s.pan, size * s.zoom);
    let pixel = pointer.map(|p| ((p - s.picture.min) / s.zoom).floor()).map(|q| [q.x as i32, q.y as i32]);
    let on_canvas = pointer.is_some_and(|p| canvas.contains(p));
    s.hover = pixel.filter(|q| on_canvas && s.doc.index(*q).is_some());

    // what a press starts
    let space = keys.pressed(KeyCode::Space) && s.typing.is_none();
    let left_down = mouse.just_pressed(MouseButton::Left);
    let right_down = mouse.just_pressed(MouseButton::Right);
    let in_rect = |which: DArea| pointer.is_some_and(|p| rect_of(which).is_some_and(|r| r.contains(p)));
    if s.grab.is_none() && (left_down || right_down || mouse.just_pressed(MouseButton::Middle)) {
        if s.typing.is_some() && !in_rect(DArea::Ball) {
            finish_typing(s, ed, library);
        }
        if left_down && in_rect(DArea::Sv) {
            s.grab = Some(Grab::Sv);
        } else if left_down && in_rect(DArea::Hue) {
            s.grab = Some(Grab::Hue);
        } else if (left_down || right_down) && in_rect(DArea::Ball) {
            s.grab = Some(Grab::Ball);
        } else if on_canvas && (mouse.just_pressed(MouseButton::Middle) || (left_down && space)) {
            s.grab = Some(Grab::Pan);
        } else if on_canvas && (left_down || right_down) {
            s.menu = false;
            let rubbing = right_down || s.pen == Pen::Eraser;
            let value = s.paint(rubbing);
            let layer = s.doc.current;
            let hidden = !s.doc.layers[layer].visible;
            // with Same Color, what's drawn stays on the color it starts on
            let only_from = |s: &Session, p: [i32; 2]| if s.same_color { s.doc.pick(p) } else { None };
            match (s.hover, s.pen) {
                (Some(p), _) if left_down && (alt || s.pen == Pen::Picker) => s.pick(p),
                (Some(_), _) if hidden => ed.message = format!("{} is hidden", s.doc.layers[layer].name),
                (Some(p), Pen::Fill) if left_down => {
                    s.edit(|d| {
                        d.fill(layer, p, value, shift);
                    });
                    s.remember_paint(value);
                }
                // a rigid line goes from click to click
                (Some(p), _) if s.line && left_down => match s.anchor {
                    None => s.anchor = Some(p),
                    Some(a) => {
                        let b = if shift { drawing::clean_angle(a, p) } else { p };
                        let (size, mirror, only) = (s.size, s.mirror, only_from(s, a));
                        s.edit(|d| {
                            d.line(layer, a, b, size, value, mirror, only);
                        });
                        s.remember_paint(value);
                        s.anchor = Some(b);
                        s.last = Some(b);
                    }
                },
                (_, _) if s.line && right_down => s.anchor = None,
                (Some(p), _) => {
                    let before = s.doc.clone();
                    let (size, mirror) = (s.size, s.mirror);
                    match s.last.filter(|_| shift) {
                        // Shift joins this click to the last one with a line
                        Some(from) => {
                            let to = if ctrl { drawing::clean_angle(from, p) } else { p };
                            let only = only_from(s, from);
                            s.doc.line(layer, from, to, size, value, mirror, only);
                            s.last = Some(to);
                            s.changed(before);
                        }
                        None => {
                            let only = only_from(s, p);
                            s.doc.stamp(layer, p, size, value, mirror, only);
                            s.last = Some(p);
                            s.version += 1;
                            s.stroke = Some(Stroke { before, value, only });
                            s.grab = Some(Grab::Paint);
                        }
                    }
                    s.remember_paint(value);
                }
                _ => {}
            }
        }
    }

    // what a held button keeps doing
    let held = mouse.any_pressed([MouseButton::Left, MouseButton::Right, MouseButton::Middle]);
    let moved = match (pointer, s.pointer_was) {
        (Some(p), Some(q)) => p - q,
        _ => Vec2::ZERO,
    };
    match s.grab {
        Some(Grab::Paint) => {
            if let (Some(p), Some(last), Some(stroke)) = (pixel, s.last, &s.stroke) {
                if p != last {
                    let (layer, size, value, mirror, only) = (s.doc.current, s.size, stroke.value, s.mirror, stroke.only);
                    if s.doc.line(layer, last, p, size, value, mirror, only) {
                        s.version += 1;
                    }
                    s.last = Some(p);
                }
            }
        }
        Some(Grab::Pan) => {
            s.pan += moved;
            s.fitted = false;
        }
        Some(Grab::Sv) => {
            if let (Some(p), Some(r)) = (pointer, rect_of(DArea::Sv)) {
                let f = ((p - r.min) / r.size().max(Vec2::ONE)).clamp(Vec2::ZERO, Vec2::ONE);
                s.hsv.1 = f.x;
                s.hsv.2 = 1.0 - f.y;
            }
        }
        Some(Grab::Hue) => {
            if let (Some(p), Some(r)) = (pointer, rect_of(DArea::Hue)) {
                s.hsv.0 = ((p.y - r.min.y) / r.height().max(1.0)).clamp(0.0, 0.9999) * 360.0;
            }
        }
        Some(Grab::Ball) => {
            s.spin += moved.x * 0.012;
            s.tilt = (s.tilt + moved.y * 0.012).clamp(-1.3, 1.3);
            s.held = 3.0;
        }
        None => {}
    }
    if !held {
        if let Some(stroke) = s.stroke.take() {
            s.changed(stroke.before);
        }
        s.grab = None;
    }
    s.pointer_was = pointer;
    s.held -= dt;
    if s.held <= 0.0 && s.grab != Some(Grab::Ball) {
        s.spin += dt * SPIN;
    }

    // the rigid line a click would draw
    s.preview = match (s.line, s.anchor, s.hover) {
        (true, Some(a), Some(p)) => Some((a, if shift { drawing::clean_angle(a, p) } else { p })),
        _ => None,
    };

    // written out a moment after it's changed, never in the middle of a stroke
    if s.unsaved && s.stroke.is_none() {
        s.save_in -= dt;
        if s.save_in <= 0.0 {
            save(s, ed, library);
        }
    }

    let layer = &s.doc.layers[s.doc.current];
    let paint = match s.channel {
        Channel::Color => "Color".to_string(),
        Channel::Depth => format!("{} {}", if s.carve { "Carve" } else { "Extrude" }, s.amount),
        Channel::Rough => format!("Roughness {}%", s.rough),
    };
    let mut words = format!("{} - {} - {} px", paint, if alt && s.pen != Pen::Picker { "Picker" } else { s.pen.name() }, s.size);
    if s.same_color {
        words += " - Same Color";
    }
    if s.line {
        words += match s.anchor {
            Some(_) => " - Line from the last point",
            None => " - Line",
        };
    }
    if s.mirror.across || s.mirror.down {
        words += " - Mirrored";
    }
    words += &format!(" - {}{}", layer.name, if layer.visible { "" } else { " (hidden)" });
    ed.draw_status = words;
    ed.draw_measure = match s.hover {
        Some(p) => {
            let color = s.doc.pick(p).map_or("empty".to_string(), |c| drawing::to_hex([c[0], c[1], c[2]]));
            let under = match (s.channel, s.doc.pick_surface(p)) {
                (Channel::Depth, Some((h, _))) => format!("{}  depth {:+}", color, h),
                (Channel::Rough, Some((_, r))) => format!("{}  roughness {}%", color, r),
                _ => color,
            };
            match s.preview {
                Some((a, b)) => format!("{}, {}  to {}, {}  ({} x {})  {:.0}%", a[0], a[1], b[0], b[1], (b[0] - a[0]).abs() + 1, (b[1] - a[1]).abs() + 1, s.zoom * 100.0),
                None => format!("{}, {}  {}  {:.0}%", p[0], p[1], under, s.zoom * 100.0),
            }
        }
        None => format!("{} x {}  {:.0}%", s.doc.width, s.doc.height, s.zoom * 100.0),
    };
}

/// What was last shown, so pictures are only made again when something changed.
#[derive(Default)]
pub(super) struct Shown {
    version: u64,
    channel: Option<Channel>,
    /// the drawing the ball's maps were made from, and when
    maps: (u64, f32),
    size: (u32, u32),
    overlay: Option<(u64, Option<[i32; 2]>, Option<([i32; 2], [i32; 2])>, Option<[i32; 2]>, u32, Mirror, [u8; 3], bool)>,
    hue: Option<u32>,
    grid: Option<(u32, u32, bool)>,
    open: bool,
}

/// Brings the drawer's pictures, words and layout in line with the drawing.
#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    mut ed: ResMut<Ed>,
    drawer: Res<Drawer>,
    art: Res<DrawerArt>,
    mut images: ResMut<Assets<Image>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut parts: Query<(&DPart, &mut Node)>,
    mut texts: Query<(&DText, &mut Text)>,
    mut colors: Query<(&DColor, &mut BackgroundColor)>,
    areas: Query<(&ComputedNode, &UiGlobalTransform, &DArea)>,
    menu_at: Query<(&ComputedNode, &UiGlobalTransform, &DBtn)>,
    time: Res<Time>,
    mut shown: Local<Shown>,
) {
    let Ok(window) = windows.single() else { return };
    let Some(s) = &drawer.open else {
        if shown.open {
            shown.open = false;
            for (part, mut node) in &mut parts {
                if *part == DPart::Root {
                    node.display = Display::None;
                }
            }
        }
        return;
    };
    shown.open = true;
    let view = view_rect(window);
    let rect_of = |which: DArea| {
        areas.iter().find(|a| *a.2 == which).map(|(node, at, _)| {
            let inverse = node.inverse_scale_factor();
            Rect::from_center_size(at.translation * inverse, node.size() * inverse)
        })
    };
    ed.ball_rect = rect_of(DArea::Ball).filter(|r| r.width() > 1.0);
    let canvas = rect_of(DArea::Canvas).unwrap_or_default();
    let (w, h) = (s.doc.width, s.doc.height);

    // the drawing itself, for the canvas and the ball
    if shown.version != s.version || shown.size != (w, h) || shown.channel != Some(s.channel) {
        // the canvas shows what's being painted; the ball always wears the colors
        let colors: Vec<u8> = s.doc.composite().concat();
        let data = match s.channel {
            Channel::Color => colors.clone(),
            _ => s.doc.view(s.paint(false)),
        };
        let _ = images.insert(art.colors.id(), picture(w, h, colors, true));
        if shown.size != (w, h) {
            let _ = images.insert(art.canvas.id(), picture(w, h, data, true));
            let _ = images.insert(art.checker.id(), picture(w, h, checks(w, h), true));
        } else if let Some(mut im) = images.get_mut(&art.canvas) {
            im.data = Some(data);
        }
        // the ball's material is told too, so it picks the new picture up
        if let Some(mut m) = mats.get_mut(&art.ball_material) {
            m.base_color_texture = Some(art.colors.clone());
        }
        shown.version = s.version;
        shown.size = (w, h);
        shown.channel = Some(s.channel);
        shown.overlay = None;
    }

    // the ball's depth and roughness, made again a little after the drawing changes: they're
    // big, so not on every step of a stroke
    let now = time.elapsed_secs();
    if shown.maps.0 != s.version && (now - shown.maps.1 > 0.25 || !s.drawing_now()) {
        shown.maps = (s.version, now);
        let maps = s.doc.maps();
        let [mw, mh] = maps.size;
        let data = |d: Vec<u8>| picture_as(mw, mh, d, false, TextureFormat::Rgba8Unorm);
        let normal = maps.normal.map(|d| images.add(data(d)));
        let depth = maps.depth.map(|d| images.add(data(d)));
        let rough = maps.rough.map(|d| images.add(data(d)));
        if let Some(mut m) = mats.get_mut(&art.ball_material) {
            m.perceptual_roughness = if rough.is_some() { 1.0 } else { s.doc.roughness as f32 / 100.0 };
            m.normal_map_texture = normal;
            m.metallic_roughness_texture = rough;
            m.depth_map = depth;
        }
    }

    // what's under the pointer, and the line a click would draw
    let rgb = s.rgb();
    let key = (s.version, s.hover, s.preview, s.anchor, s.size, s.mirror, rgb, s.pen == Pen::Fill || s.pen == Pen::Picker);
    if shown.overlay != Some(key) {
        shown.overlay = Some(key);
        let mut over = vec![0u8; (w * h * 4) as usize];
        let mut put = |p: [i32; 2], c: [u8; 4]| {
            if let Some(i) = s.doc.index(p) {
                over[i * 4..i * 4 + 4].copy_from_slice(&c);
            }
        };
        let ink = [rgb[0], rgb[1], rgb[2], 200];
        let mark = [255, 255, 255, 110];
        if let Some((a, b)) = s.preview {
            for p in drawing::line_points(a, b) {
                for q in s.doc.footprint(p, s.size, s.mirror) {
                    put(q, if s.pen == Pen::Eraser { mark } else { ink });
                }
            }
        }
        if let Some(a) = s.anchor {
            put(a, [255, 255, 255, 230]);
        }
        if let Some(p) = s.hover {
            let footprint = if key.7 { vec![p] } else { s.doc.footprint(p, s.size, s.mirror) };
            for q in footprint {
                put(q, mark);
            }
        }
        let _ = images.insert(art.overlay.id(), picture(w, h, over, true));
    }

    // the saturation and brightness square, for the hue picked
    let hue_key = (s.hsv.0 * 10.0) as u32;
    if shown.hue != Some(hue_key) {
        shown.hue = Some(hue_key);
        const N: u32 = 48;
        let data = (0..N * N).flat_map(|i| {
            let (x, y) = (i % N, i / N);
            let [r, g, b] = drawing::from_hsv(s.hsv.0, x as f32 / (N - 1) as f32, 1.0 - y as f32 / (N - 1) as f32);
            [r, g, b, 255]
        });
        let _ = images.insert(art.sv.id(), picture(N, N, data.collect(), false));
    }

    let grid_on = s.grid && s.zoom >= GRID_FROM;
    let grid_key = (w, h, grid_on);
    let grid_changed = shown.grid != Some(grid_key);
    shown.grid = Some(grid_key);
    let menu_left = menu_at.iter().find(|x| *x.2 == DBtn::CanvasMenu).map(|(node, at, _)| {
        let inverse = node.inverse_scale_factor();
        Rect::from_center_size(at.translation * inverse, node.size() * inverse).min.x - view.min.x
    });
    for (part, mut node) in &mut parts {
        match *part {
            DPart::DepthTools | DPart::RoughTools => {
                let want = if (*part == DPart::DepthTools && s.channel == Channel::Depth) || (*part == DPart::RoughTools && s.channel == Channel::Rough) { Display::Flex } else { Display::None };
                if node.display != want {
                    node.display = want;
                }
            }
            DPart::Root => {
                node.display = Display::Flex;
                (node.left, node.top, node.width, node.height) = (Val::Px(view.min.x), Val::Px(view.min.y), Val::Px(view.width()), Val::Px(view.height()));
            }
            DPart::Picture => {
                let at = s.picture.min - canvas.min;
                let want = (Val::Px(at.x), Val::Px(at.y), Val::Px(s.picture.width()), Val::Px(s.picture.height()));
                if (node.left, node.top, node.width, node.height) != want {
                    (node.left, node.top, node.width, node.height) = want;
                }
            }
            DPart::SvMark => {
                (node.left, node.top) = (Val::Percent(s.hsv.1 * 100.0), Val::Percent((1.0 - s.hsv.2) * 100.0));
                node.margin = UiRect { left: Val::Px(-5.0), top: Val::Px(-5.0), ..default() };
            }
            DPart::HueMark => {
                node.top = Val::Percent(s.hsv.0 / 360.0 * 100.0);
                node.margin.top = Val::Px(-1.5);
            }
            DPart::Menu => {
                node.display = if s.menu { Display::Flex } else { Display::None };
                if let Some(x) = menu_left {
                    node.left = Val::Px(x);
                }
            }
            DPart::GridLine { across, at } if grid_changed => {
                let total = if across { h } else { w };
                if !grid_on || at >= total {
                    node.display = Display::None;
                    continue;
                }
                node.display = Display::Flex;
                let place = Val::Percent(at as f32 * 100.0 / total as f32);
                if across {
                    (node.left, node.top, node.width, node.height) = (Val::Px(0.0), place, Val::Percent(100.0), Val::Px(1.0));
                } else {
                    (node.left, node.top, node.width, node.height) = (place, Val::Px(0.0), Val::Px(1.0), Val::Percent(100.0));
                }
            }
            DPart::GridLine { .. } => {}
            DPart::LayerRow(row) => {
                let want = if row < s.doc.layers.len() { Display::Flex } else { Display::None };
                if node.display != want {
                    node.display = want;
                }
            }
            DPart::RecentSlot(i) => {
                let want = if i < s.recent.len() { Display::Flex } else { Display::None };
                if node.display != want {
                    node.display = want;
                }
            }
        }
    }

    let caret = |what: Typing, plain: String| match &s.typing {
        Some((t, text)) if *t == what => format!("{}|", text),
        _ => plain,
    };
    for (which, mut text) in &mut texts {
        let words = match *which {
            DText::Name => caret(Typing::Name, s.name.clone()),
            DText::Brush => format!("{} px", s.size),
            DText::Amount => s.amount.to_string(),
            DText::Rough => format!("{}%", s.rough),
            DText::BaseRough => format!("{}%", s.doc.roughness),
            DText::Canvas => format!("{} \u{d7} {}", w, h),
            DText::Hex => caret(Typing::Hex, drawing::to_hex(rgb)),
            DText::LayerName(row) => match s.layer_of_row(row) {
                Some(i) => caret(Typing::Layer(i), s.doc.layers[i].name.clone()),
                None => String::new(),
            },
            DText::Eye(row) => match s.layer_of_row(row).map(|i| s.doc.layers[i].visible) {
                Some(true) => icon::EYE.to_string(),
                Some(false) => icon::EYE_OFF.to_string(),
                None => String::new(),
            },
        };
        if text.0 != words {
            text.0 = words;
        }
    }
    let srgb = |c: [u8; 3]| Color::srgb_u8(c[0], c[1], c[2]);
    for (which, mut bg) in &mut colors {
        let want = match *which {
            DColor::Current => srgb(rgb),
            DColor::Swatch(i) => srgb(PALETTE[i]),
            DColor::Recent(i) => s.recent.get(i).map_or(Color::NONE, |c| srgb(*c)),
        };
        if bg.0 != want {
            bg.0 = want;
        }
    }
}

/// The drawer's buttons light up when they're on or under the pointer, and go dim when they
/// can't be used.
#[allow(clippy::type_complexity)]
pub(super) fn style(
    drawer: Res<Drawer>,
    mut controls: Query<(&DBtn, &Interaction, &mut BackgroundColor, Option<&Children>), Without<DColor>>,
    mut swatches: Query<(&DBtn, &Interaction, &mut BorderColor), With<DColor>>,
    mut labels: Query<&mut TextColor>,
) {
    let Some(s) = &drawer.open else { return };
    let current = s.rgb();
    for (btn, interaction, mut border) in &mut swatches {
        let color = match *btn {
            DBtn::Swatch(i) => Some(PALETTE[i]),
            DBtn::Recent(i) => s.recent.get(i).copied(),
            _ => None,
        };
        let want = if *interaction != Interaction::None {
            Color::WHITE
        } else if color == Some(current) {
            ACCENT_HOVER
        } else {
            EDGE
        };
        if border.top != want {
            *border = BorderColor::all(want);
        }
    }
    let layers = s.doc.layers.len();
    for (btn, interaction, mut bg, children) in &mut controls {
        let on = match *btn {
            DBtn::Pen(p) => s.pen == p,
            DBtn::Channel(c) => s.channel == c,
            DBtn::Carve(c) => s.carve == c,
            DBtn::SameColor => s.same_color,
            DBtn::Line => s.line,
            DBtn::MirrorAcross => s.mirror.across,
            DBtn::MirrorDown => s.mirror.down,
            DBtn::Grid => s.grid,
            DBtn::CanvasMenu => s.menu,
            DBtn::CanvasSize(n) => n == s.doc.width.max(s.doc.height),
            DBtn::Layer(row) => s.layer_of_row(row) == Some(s.doc.current),
            DBtn::Name => matches!(s.typing, Some((Typing::Name, _))),
            DBtn::Hex => matches!(s.typing, Some((Typing::Hex, _))),
            _ => false,
        };
        let enabled = match *btn {
            DBtn::Undo => !s.undo.is_empty(),
            DBtn::Redo => !s.redo.is_empty(),
            DBtn::DeleteLayer => layers > 1,
            DBtn::Merge | DBtn::LayerDown => s.doc.current > 0,
            DBtn::LayerUp => s.doc.current + 1 < layers,
            DBtn::AddLayer | DBtn::CopyLayer => layers < MAX_LAYERS,
            DBtn::Brush(d) => (d < 0 && s.size > 1) || (d > 0 && s.size < 16),
            DBtn::Amount(d) => (d < 0 && s.amount > 1) || (d > 0 && s.amount < drawing::MAX_DEPTH),
            DBtn::Rough(d) => (d < 0 && s.rough > 0) || (d > 0 && s.rough < 100),
            DBtn::BaseRough(d) => (d < 0 && s.doc.roughness > 0) || (d > 0 && s.doc.roughness < 100),
            _ => true,
        };
        let hovered = enabled && *interaction != Interaction::None;
        let rest = match *btn {
            DBtn::CanvasMenu | DBtn::Hex | DBtn::Brush(_) | DBtn::Amount(_) | DBtn::Rough(_) | DBtn::BaseRough(_) | DBtn::AddLayer | DBtn::CopyLayer | DBtn::DeleteLayer | DBtn::LayerUp | DBtn::LayerDown | DBtn::Merge => CONTROL,
            _ => Color::NONE,
        };
        let want = match (on, hovered, *btn) {
            (_, _, DBtn::Eye(_)) => Color::NONE,
            (true, true, _) => ACCENT_HOVER,
            (true, false, _) => ACCENT,
            (false, true, _) => HOVER,
            (false, false, _) => rest,
        };
        if bg.0 != want {
            bg.0 = want;
        }
        for child in children.into_iter().flatten() {
            if let Ok(mut label) = labels.get_mut(*child) {
                let want = if enabled { TEXT } else { TEXT_DIM };
                if label.0 != want {
                    label.0 = want;
                }
            }
        }
    }
}

/// The ball shows while the drawer's open, turned as it was left.
pub(super) fn ball(drawer: Res<Drawer>, mut balls: Query<(&mut Transform, &mut Visibility), With<Ball>>) {
    for (mut tf, mut vis) in &mut balls {
        let want = if drawer.open.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        if *vis != want {
            *vis = want;
        }
        if let Some(s) = &drawer.open {
            tf.rotation = Quat::from_rotation_x(s.tilt) * Quat::from_rotation_y(s.spin);
        }
    }
}

/// `EZA_EDIT_DRIVE=drawer`: draws a texture with the real drawer and a pretend mouse, prints what
/// happened, and takes pictures of it.
#[allow(clippy::too_many_arguments)]
pub(super) fn drive(
    mut ed: ResMut<Ed>,
    mut drawer: ResMut<Drawer>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    mut keyboard: ResMut<ButtonInput<KeyCode>>,
    mut press: Query<(&DBtn, &mut Interaction)>,
    mut commands: Commands,
    mut closing: MessageWriter<WindowCloseRequested>,
    mut windows: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    mut typed: MessageWriter<KeyboardInput>,
    mut frame: Local<u32>,
    time: Res<Time>,
    mut waited: Local<f32>,
) {
    use bevy::render::view::screenshot::{save_to_disk, Screenshot};
    if std::env::var("EZA_EDIT_DRIVE").ok().as_deref() != Some("drawer") {
        return;
    }
    let Ok((window, mut win)) = windows.single_mut() else { return };
    // the real pointer takes no part, wherever it happens to be
    if win.physical_cursor_position().is_some() {
        win.set_physical_cursor_position(None);
    }
    // before the picture, the ball's shaders are given time to be readied: until they are, it
    // isn't drawn
    if matches!(*frame, 108 | 196) {
        if *waited < 4.0 {
            *waited += time.delta_secs();
            return;
        }
        *waited = 0.0;
    }
    *frame += 1;
    let (ed, drawer) = (&mut *ed, &mut *drawer);
    let mut type_key = |key: Key| {
        let text = match &key {
            Key::Character(c) => Some(c.clone()),
            _ => None,
        };
        typed.write(KeyboardInput { key_code: KeyCode::KeyA, logical_key: key, state: ButtonState::Pressed, text, repeat: false, window });
    };
    let shot = |commands: &mut Commands, name: &str| {
        if let Ok(dir) = std::env::var("EZA_EDIT_DRIVE_SHOTS") {
            commands.spawn(Screenshot::primary_window()).observe(save_to_disk(Path::new(&dir).join(name)));
        }
    };
    let mut press_btn = |btn: DBtn| {
        if let Some((_, mut interaction)) = press.iter_mut().find(|(b, _)| **b == btn) {
            *interaction = Interaction::Pressed;
        }
    };
    // the middle of a pixel of the drawing, on screen
    let at = |drawer: &Drawer, x: i32, y: i32| drawer.open.as_ref().map(|s| s.picture.min + (Vec2::new(x as f32, y as f32) + 0.5) * s.zoom);
    let to = |drawer: &mut Drawer, x: i32, y: i32| drawer.fake_pointer = at(drawer, x, y);
    let report = |ed: &Ed, drawer: &Drawer| match &drawer.open {
        Some(s) => format!(
            "{} {}x{} layers [{}] on {} / {} / undo {}",
            s.name,
            s.doc.width,
            s.doc.height,
            s.doc.layers.iter().map(|l| format!("{}{}", l.name, if l.visible { "" } else { " hidden" })).collect::<Vec<_>>().join(", "),
            s.doc.layers[s.doc.current].name,
            ed.draw_status,
            s.undo.len()
        ),
        None => "closed".to_string(),
    };
    let left = MouseButton::Left;
    let heights = |drawer: &Drawer, at: &[[i32; 2]]| drawer.open.as_ref().map_or(String::new(), |s| format!("{:?}", at.iter().map(|p| s.doc.pick_surface(*p).map_or(0, |x| x.0)).collect::<Vec<_>>()));
    let px = |drawer: &Drawer, x: i32, y: i32| drawer.open.as_ref().and_then(|s| s.doc.pick([x, y])).map_or("empty".to_string(), |c| drawing::to_hex([c[0], c[1], c[2]]));
    match *frame {
        5 => {
            // a texture folder of its own, so every run starts the same
            ed.draw_request = Some(None);
        }
        8 => println!("opened: {} / drawing {}", report(ed, drawer), ed.drawing),
        // 16 by 16 is picked from the list
        10 => press_btn(DBtn::CanvasMenu),
        12 => press_btn(DBtn::CanvasSize(16)),
        14 => press_btn(DBtn::Swatch(13)),
        // a stroke across, held down
        20 => to(drawer, 1, 1),
        22 => buttons.press(left),
        23..=30 => to(drawer, 1 + (*frame as i32 - 22), 1),
        32 => buttons.release(left),
        34 => println!("stroke: {} / {} {} {} / undo {}", px(drawer, 1, 1), px(drawer, 5, 1), px(drawer, 9, 1), px(drawer, 10, 1), drawer.open.as_ref().map_or(0, |s| s.undo.len())),
        // a new layer, a rigid line at a clean angle with Shift
        36 => press_btn(DBtn::AddLayer),
        38 => press_btn(DBtn::Swatch(20)),
        40 => keyboard.press(KeyCode::KeyL),
        41 => keyboard.release(KeyCode::KeyL),
        42 => to(drawer, 2, 12),
        44 => buttons.press(left),
        45 => buttons.release(left),
        46 => {
            to(drawer, 12, 7);
            keyboard.press(KeyCode::ShiftLeft);
        }
        48 => println!("line from 2,12: {}", ed.draw_measure),
        49 => buttons.press(left),
        50 => buttons.release(left),
        52 => {
            keyboard.release(KeyCode::ShiftLeft);
            keyboard.press(KeyCode::Escape);
        }
        53 => keyboard.release(KeyCode::Escape),
        54 => println!("line: {} {} {} / {}", px(drawer, 2, 12), px(drawer, 12, 7), px(drawer, 12, 2), report(ed, drawer)),
        // filled round the outside on the bottom layer, after a mirror
        56 => {
            keyboard.press(KeyCode::KeyL);
            if let Some(s) = drawer.open.as_mut() {
                s.doc.current = 0;
            }
        }
        57 => keyboard.release(KeyCode::KeyL),
        58 => press_btn(DBtn::MirrorAcross),
        60 => press_btn(DBtn::Swatch(10)),
        62 => to(drawer, 1, 14),
        64 => buttons.press(left),
        65 => buttons.release(left),
        66 => println!("mirrored: {} {}", px(drawer, 1, 14), px(drawer, 14, 14)),
        68 => {
            press_btn(DBtn::MirrorAcross);
            keyboard.press(KeyCode::KeyG);
        }
        69 => keyboard.release(KeyCode::KeyG),
        70 => press_btn(DBtn::Swatch(5)),
        72 => to(drawer, 0, 8),
        74 => buttons.press(left),
        75 => buttons.release(left),
        76 => println!("filled: {} {} {}", px(drawer, 0, 8), px(drawer, 15, 15), px(drawer, 1, 1)),
        // Alt picks a color off the drawing
        78 => {
            keyboard.press(KeyCode::AltLeft);
            to(drawer, 5, 1);
        }
        80 => buttons.press(left),
        81 => buttons.release(left),
        82 => {
            keyboard.release(KeyCode::AltLeft);
            println!("picked: {}", drawer.open.as_ref().map_or(String::new(), |s| drawing::to_hex(s.rgb())));
        }
        // named, undone and done again
        84 => {
            if let Some(s) = drawer.open.as_mut() {
                s.doc.current = 1;
            }
            keyboard.press(KeyCode::F2);
        }
        85 => keyboard.release(KeyCode::F2),
        // the name typed over, a key at a time
        86 => {
            for _ in 0..12 {
                type_key(Key::Backspace);
            }
            for c in "Trim".chars() {
                type_key(Key::Character(c.to_string().into()));
            }
            type_key(Key::Enter);
        }
        88 => {
            println!("named: {}", report(ed, drawer));
            keyboard.press(KeyCode::ControlLeft);
            keyboard.press(KeyCode::KeyZ);
        }
        89 => keyboard.release(KeyCode::KeyZ),
        90 => {
            println!("undone: {}", report(ed, drawer));
            keyboard.press(KeyCode::KeyY);
        }
        91 => {
            keyboard.release(KeyCode::KeyY);
            keyboard.release(KeyCode::ControlLeft);
        }
        92 => println!("done again: {}", report(ed, drawer)),
        // the ball turned by hand
        94 => drawer.fake_pointer = ed.ball_rect.map(|r| r.center()),
        96 => buttons.press(left),
        97..=106 => {
            if let Some(p) = drawer.fake_pointer.as_mut() {
                p.x += 6.0;
            }
        }
        107 => buttons.release(left),
        110 => {
            drawer.fake_pointer = at(drawer, 8, 8);
            shot(&mut commands, "drawer.png");
        }
        // kept, closed, and the file it was kept in
        120 => press_btn(DBtn::Done),
        124 => {
            println!("closed: {} / {} / in the browser {}", report(ed, drawer), ed.message, ed.library.iter().any(|f| f.contains("Drawing 1")));
            let path = texture::full_path(&ed.path, &format!("{}/Drawing 1.png", texture::FOLDER));
            let size = texture::read(&path).map(|d| format!("{}x{}", d.width, d.height)).unwrap_or_else(|e| e);
            println!("kept: Drawing 1.png {} and its drawing {}", size, drawing::source_path(&path).exists());
        }
        // opened again from the file, with its layers
        126 => ed.draw_request = Some(Some(format!("{}/Drawing 1.png", texture::FOLDER))),
        130 => println!("again: {} / {}", report(ed, drawer), px(drawer, 3, 1)),
        // the depth brush: the red stroke raised in one click with fill
        132 => press_btn(DBtn::Channel(Channel::Depth)),
        134 => keyboard.press(KeyCode::Digit4),
        135 => keyboard.release(KeyCode::Digit4),
        136 => keyboard.press(KeyCode::KeyG),
        137 => keyboard.release(KeyCode::KeyG),
        138 => {
            if let Some(s) = drawer.open.as_mut() {
                s.doc.current = 0;
            }
            to(drawer, 3, 1);
        }
        140 => buttons.press(left),
        141 => buttons.release(left),
        142 => println!("extruded: {} / {}", heights(drawer, &[[1, 1], [9, 1], [10, 1], [3, 2]]), ed.draw_status),
        // carved freehand, kept on the blue line by Same Color
        144 => {
            keyboard.press(KeyCode::KeyX);
            keyboard.press(KeyCode::KeyB);
            keyboard.press(KeyCode::KeyS);
            if let Some(s) = drawer.open.as_mut() {
                s.doc.current = 1;
            }
        }
        145 => {
            keyboard.release(KeyCode::KeyX);
            keyboard.release(KeyCode::KeyB);
            keyboard.release(KeyCode::KeyS);
        }
        146 => to(drawer, 2, 12),
        148 => buttons.press(left),
        149..=152 => to(drawer, 2 + (*frame as i32 - 148), 12),
        154 => buttons.release(left),
        156 => println!("carved: {} / {}", heights(drawer, &[[2, 12], [3, 12], [4, 12]]), ed.draw_status),
        // roughness on every red pixel, with Shift
        158 => {
            keyboard.press(KeyCode::KeyR);
            keyboard.press(KeyCode::KeyG);
            keyboard.press(KeyCode::Digit1);
        }
        159 => {
            keyboard.release(KeyCode::KeyR);
            keyboard.release(KeyCode::KeyG);
            keyboard.release(KeyCode::Digit1);
            keyboard.press(KeyCode::ShiftLeft);
            to(drawer, 3, 1);
        }
        160 => buttons.press(left),
        161 => buttons.release(left),
        162 => {
            keyboard.release(KeyCode::ShiftLeft);
            println!("roughened: {} / {}", drawer.open.as_ref().map_or(String::new(), |s| format!("{:?}", [[5, 1], [0, 0]].map(|p| s.doc.pick_surface(p).map(|x| x.1)))), ed.draw_status);
        }
        // the ball, lit with the depth and the shine
        164 => drawer.fake_pointer = at(drawer, 8, 3),
        200 => shot(&mut commands, "drawer_depth.png"),
        210 => press_btn(DBtn::Done),
        214 => {
            let picture = texture::full_path(&ed.path, &format!("{}/Drawing 1.png", texture::FOLDER));
            println!("maps: {:?} / drawing {}", texture::drawn_maps(&picture).map(|m| m.is_some()), ed.drawing);
        }
        240 => {
            closing.write(WindowCloseRequested { window });
        }
        _ => {}
    }
}
