//! A painter project: the map you edit, kept apart from the Bedrock world it exports to.
//!
//! - The map is split into [`tile::Tile`]s of 128 x 128 columns, each with a fixed-point
//!   height and a strength for every paint layer.
//! - Edits are grouped into steps ([`Project::begin_edit`] / [`Project::end_edit`]) that
//!   can be undone and redone. Each step keeps a copy of every tile it changed, taken just
//!   before the first change, inside a memory budget.
//! - The project file is a zip: `project.json` (settings, layer names, format version)
//!   and one `tiles/X_Z.tile` per tile. Opening a project reads only `project.json` and
//!   the structures; tiles load the first time they are read, so large maps open at once.
//! - Imported `.mcstructure` files are kept as `structures/N.mcstructure`, and where they
//!   stand on the map is in `project.json` (see [`structures`]).
//! - Add-on packs are kept whole under `addons/N/`, and written into every exported world
//!   (see [`addons`]).

pub mod addons;
pub mod brush;
pub mod colours;
pub mod erode;
pub mod export;
pub mod newmap;
pub mod objects;
pub mod open_world;
pub mod paint;
pub mod presets;
pub mod preview;
pub mod render;
pub mod shape;
pub mod structures;
pub mod tile;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use bedrock::{GameMode, World};
use serde::{Deserialize, Serialize};
use terrain::caves::Cave;
use terrain::paint::Feature;
use terrain::{Grid, Heightmap, Report};

pub use brush::{Dab, Tool};
pub use erode::{Area, Erosion};
pub use export::Exported;
pub use objects::{ObjectKind, ObjectSet, Variant};
pub use paint::{Paint, PaintDab};
pub use presets::{Preset, PresetItem};
pub use shape::{Fade, Mask, Outline, Shape};
pub use structures::{Footprint, Ground, Placement, StructureInfo};
pub use tile::{LayerId, TILE, Tile};

/// What `project.json` says it is.
pub const FORMAT: &str = "mc_bedrock_painter project";
/// The project file version this code writes. Older versions are upgraded when opened;
/// newer ones are refused, so an old copy of the app never damages a newer project.
/// Version 2 added structures, version 3 add-ons, version 4 your own trees and objects,
/// version 5 paint presets.
pub const VERSION: u32 = 5;

/// Undo history keeps tile copies up to this many bytes, dropping the oldest steps.
pub const DEFAULT_UNDO_BUDGET: usize = 512 * 1024 * 1024;

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    /// The file is not a project, is damaged, or is from a newer version of the app.
    Format(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "file error: {e}"),
            Error::Format(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<zip::result::ZipError> for Error {
    fn from(e: zip::result::ZipError) -> Self {
        match e {
            zip::result::ZipError::Io(e) => Error::Io(e),
            other => Error::Format(format!("the project file is damaged: {other}")),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Game mode as written in the project file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Survival,
    #[default]
    Creative,
    Adventure,
}

impl From<Mode> for GameMode {
    fn from(m: Mode) -> Self {
        match m {
            Mode::Survival => GameMode::Survival,
            Mode::Creative => GameMode::Creative,
            Mode::Adventure => GameMode::Adventure,
        }
    }
}

/// Settings used when the project is exported.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub name: String,
    pub sea_level: i32,
    #[serde(default)]
    pub snow_line: Option<i32>,
    #[serde(default)]
    pub game_mode: Mode,
    /// How painted caves are carved. Projects from before caves get the defaults.
    #[serde(default)]
    pub caves: Caves,
    /// What the game makes past the edge of the map: "void", "ocean", "plain" or "normal".
    #[serde(default, with = "beyond_name")]
    pub beyond: bedrock::Beyond,
    /// Ores, other stone, deepslate and geodes. Projects from before resources get the
    /// game's own amounts.
    #[serde(default)]
    pub resources: Resources,
}

/// Keeps [`bedrock::Beyond`] in the project file as its name. An unknown name reads as the
/// void, the choice from before there was one.
mod beyond_name {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(b: &bedrock::Beyond, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(b.name())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<bedrock::Beyond, D::Error> {
        let name = String::deserialize(d)?;
        Ok(bedrock::Beyond::from_name(&name).unwrap_or_default())
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: "Bedrock Painter world".into(),
            sea_level: 62,
            snow_line: None,
            game_mode: Mode::Creative,
            caves: Caves::default(),
            beyond: bedrock::Beyond::Void,
            resources: Resources::default(),
        }
    }
}

/// The resource settings as kept in the project file (see
/// [`terrain::resources::ResourceSettings`]): each amount is a percent of the game's, kept by
/// the resource's short name, so kinds added later get the game's amount in old files.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Resources {
    pub seed: u32,
    pub deepslate: bool,
    pub amounts: std::collections::BTreeMap<String, u16>,
}

impl Default for Resources {
    fn default() -> Self {
        Resources::from(&terrain::resources::ResourceSettings::default())
    }
}

impl From<&terrain::resources::ResourceSettings> for Resources {
    fn from(r: &terrain::resources::ResourceSettings) -> Self {
        use terrain::resources::Resource;
        Resources {
            seed: r.seed,
            deepslate: r.deepslate,
            amounts: Resource::ALL
                .into_iter()
                .map(|k| (k.key().to_string(), r.amounts[k as usize]))
                .collect(),
        }
    }
}

impl From<&Resources> for terrain::resources::ResourceSettings {
    fn from(r: &Resources) -> Self {
        use terrain::resources::{MOST, Resource};
        let mut amounts = [100; 15];
        for (key, &v) in &r.amounts {
            if let Some(k) = Resource::from_key(key) {
                amounts[k as usize] = v.min(MOST);
            }
        }
        terrain::resources::ResourceSettings {
            seed: r.seed,
            amounts,
            deepslate: r.deepslate,
        }
    }
}

/// The cave settings as kept in the project file (see [`terrain::caves::CaveSettings`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Caves {
    pub seed: u32,
    pub lowest: i32,
    pub cover: i32,
    pub lava_below: i32,
    pub lakes: u8,
    pub everywhere: [u8; 4],
}

impl Default for Caves {
    fn default() -> Self {
        Caves::from(&terrain::caves::CaveSettings::default())
    }
}

impl From<&terrain::caves::CaveSettings> for Caves {
    fn from(c: &terrain::caves::CaveSettings) -> Self {
        Caves {
            seed: c.seed,
            lowest: c.lowest,
            cover: c.cover,
            lava_below: c.lava_below,
            lakes: c.lakes,
            everywhere: c.everywhere,
        }
    }
}

impl From<&Caves> for terrain::caves::CaveSettings {
    fn from(c: &Caves) -> Self {
        use bedrock::world::{MAX_Y, MIN_Y};
        terrain::caves::CaveSettings {
            seed: c.seed,
            lowest: c.lowest.clamp(MIN_Y + 2, MAX_Y),
            cover: c.cover.clamp(0, 64),
            lava_below: c.lava_below.clamp(MIN_Y, MAX_Y),
            lakes: c.lakes.min(100),
            everywhere: c.everywhere,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerDef {
    pub id: LayerId,
    pub name: String,
}

/// `project.json`.
#[derive(Debug, Serialize, Deserialize)]
struct Header {
    format: String,
    version: u32,
    settings: Settings,
    #[serde(default)]
    layers: Vec<LayerDef>,
    /// Every tile in the file, as [x, z].
    tiles: Vec<[i32; 2]>,
    /// Structure names; the Nth is in `structures/N.mcstructure`.
    #[serde(default)]
    structures: Vec<String>,
    #[serde(default)]
    placements: Vec<Placement>,
    /// Pack names; the Nth pack's files are under `addons/N/`.
    #[serde(default)]
    addons: Vec<String>,
    /// Add-on blocks that can be painted as ground: painted value
    /// `TERRAINS.len() + 1 + i` is `ground_blocks[i]`. Entries are never removed, so
    /// painted ground keeps its meaning when an add-on is taken out and put back.
    #[serde(default)]
    ground_blocks: Vec<String>,
    /// Your own trees and objects, each painted on layer `Objects N`.
    #[serde(default)]
    objects: Vec<ObjectSet>,
    /// Paint presets: several kinds of paint laid down by one brush.
    #[serde(default)]
    presets: Vec<Preset>,
}

/// Upgrades a header read from an older project file. Version 1 had no structures and
/// version 2 no add-ons, version 3 no object sets, version 4 no presets, which read as empty lists, so they need no change.
fn upgrade(header: Header) -> Result<Header> {
    if header.format != FORMAT {
        return Err(Error::Format(
            "this is not a Bedrock Painter project".into(),
        ));
    }
    match header.version {
        0 => Err(Error::Format("project file version 0 is not valid".into())),
        v if v > VERSION => Err(Error::Format(format!(
            "this project was saved by a newer version of the app (file version {v}, this app reads up to {VERSION}); update the app to open it"
        ))),
        _ => Ok(header),
    }
}

fn tile_name((x, z): (i32, i32)) -> String {
    format!("tiles/{x}_{z}.tile")
}

enum Slot {
    /// In the project file, not read yet.
    OnDisk,
    Loaded(Tile),
}

/// One undo or redo step: each tile it touched, as it was before (`None`: no tile), and
/// the structures on the map before it, when it moved any.
struct Step {
    name: String,
    tiles: Vec<((i32, i32), Option<Tile>)>,
    placements: Option<Vec<Placement>>,
}

impl Step {
    fn size(&self) -> usize {
        self.tiles
            .iter()
            .map(|(_, t)| 16 + t.as_ref().map_or(0, Tile::size))
            .sum::<usize>()
            + self.placements.as_ref().map_or(0, |p| p.len() * 96)
    }

    fn is_empty(&self) -> bool {
        self.tiles.is_empty() && self.placements.is_none()
    }
}

#[derive(Default)]
struct History {
    undo: Vec<Step>,
    redo: Vec<Step>,
    open: Option<(Step, HashSet<(i32, i32)>)>,
    budget: usize,
}

impl History {
    fn trim(&mut self) {
        let mut used: usize = self.undo.iter().chain(&self.redo).map(Step::size).sum();
        while used > self.budget && !self.undo.is_empty() {
            used -= self.undo.remove(0).size();
        }
    }
}

pub struct Project {
    pub settings: Settings,
    layers: Vec<LayerDef>,
    tiles: HashMap<(i32, i32), Slot>,
    /// The file tiles marked `OnDisk` are read from.
    file: Option<(PathBuf, zip::ZipArchive<BufReader<File>>)>,
    /// Tiles changed since the last save, so they can't be dropped from memory.
    changed: HashSet<(i32, i32)>,
    /// Anything changed since the last save, settings and layers included.
    unsaved: bool,
    history: History,
    structures: Vec<structures::Stored>,
    placements: Vec<Placement>,
    addons: Vec<addons::Pack>,
    ground_blocks: Vec<String>,
    /// The blocks `addons` add, worked out again whenever they change.
    custom: Vec<addons::CustomBlock>,
    objects: Vec<ObjectSet>,
    presets: Vec<Preset>,
}

impl Project {
    pub fn new(settings: Settings) -> Self {
        Project {
            settings,
            layers: Vec::new(),
            tiles: HashMap::new(),
            file: None,
            changed: HashSet::new(),
            unsaved: true,
            history: History {
                budget: DEFAULT_UNDO_BUDGET,
                ..History::default()
            },
            structures: Vec::new(),
            placements: Vec::new(),
            addons: Vec::new(),
            ground_blocks: Vec::new(),
            custom: Vec::new(),
            objects: Vec::new(),
            presets: Vec::new(),
        }
    }

    /// A project holding a heightmap, placed and scaled the way `terrain::generate` would
    /// build it, but keeping heights to 1/256 of a block.
    pub fn from_heightmap(map: &Heightmap, import: &terrain::Settings) -> Result<Self> {
        import.check().map_err(Error::Format)?;
        let mut project = Project::new(Settings {
            name: import.name.clone(),
            sea_level: import.sea_level,
            snow_line: Some(import.resolved_snow_line()),
            game_mode: match import.game_mode {
                GameMode::Survival => Mode::Survival,
                GameMode::Creative => Mode::Creative,
                GameMode::Adventure => Mode::Adventure,
            },
            caves: Caves::from(&import.caves),
            beyond: import.beyond,
            resources: Resources::from(&import.resources),
        });
        let heights = import.exact_heights(map);
        // The same placement as Grid::centred: the middle of the image on x = 0, z = 0.
        let (x0, z0) = (-(map.width as i32 / 2), -(map.height as i32 / 2));
        for pz in 0..map.height {
            for px in 0..map.width {
                let h = heights[pz * map.width + px];
                project.set_height(x0 + px as i32, z0 + pz as i32, Some(h))?;
            }
        }
        project.unsaved = true;
        Ok(project)
    }

    /// A project holding a made-up landscape, centred on x = 0, z = 0.
    pub fn generated(settings: Settings, land: &terrain::landscape::Landscape) -> Result<Self> {
        Project::generated_painted(settings, land, &newmap::AutoPaint::OFF)
    }

    /// A made-up landscape, painted as `auto` says (see [`newmap`]). With painting on and
    /// no snow line in `settings`, snow starts where `auto` puts it.
    pub fn generated_painted(
        settings: Settings,
        land: &terrain::landscape::Landscape,
        auto: &newmap::AutoPaint,
    ) -> Result<Self> {
        land.check().map_err(Error::Format)?;
        let mut settings = settings;
        if auto.on && settings.snow_line.is_none() {
            settings.snow_line = Some(auto.snow_line(land));
        }
        let mut project = Project::new(settings);
        let (x0, z0) = (-(land.width as i32 / 2), -(land.length as i32 / 2));
        let margin = if auto.on { auto.margin() } else { 0 };
        // A band of rows at a time, so the heights are never all in memory twice. Painting
        // looks a few rows past the band, so those come too.
        for first in (0..land.length).step_by(TILE) {
            let count = TILE.min(land.length - first);
            let from = first.saturating_sub(margin);
            let to = (first + count + margin).min(land.length);
            let (heights, water) = land.rows_with_water(from, to - from);
            let band = (first - from) * land.width..(first - from + count) * land.width;
            for (i, (&h, &lake)) in heights[band.clone()].iter().zip(&water[band]).enumerate() {
                let (px, pz) = (i % land.width, first + i / land.width);
                let (x, z) = (x0 + px as i32, z0 + pz as i32);
                project.set_height(x, z, Some(h))?;
                if let Some(level) = lake {
                    let value = (level - terrain::generate::LAKE_BASE).clamp(0, 255) as u8;
                    if value > 0 && (h.round() as i32) < level {
                        let id = project.add_layer(paint::LAKE_LAYER);
                        project.set_layer(x, z, id, value)?;
                    }
                }
            }
            newmap::paint_band(
                &mut project,
                land,
                auto,
                (x0, z0),
                from,
                &heights,
                &water,
                (first, count),
            )?;
        }
        Ok(project)
    }

    /// Writes the ground height as a 16-bit grey PNG, cropped to the columns that have
    /// ground, and gives the heights that black and white stand for: importing the picture
    /// with those as the lowest and highest y, keeping its full range, gives the same
    /// ground back (to within 1/256 of a block). Columns with no ground are black.
    pub fn save_heightmap(&mut self, path: &Path) -> Result<(i32, i32)> {
        let area = self.export_area()?;
        let (lo, hi) = (f32::MAX, f32::MIN);
        let mut range = (lo, hi);
        let mut bounds = (i32::MAX, i32::MIN, i32::MAX, i32::MIN);
        self.each_height(
            area.x0,
            area.x0 + area.width as i32,
            area.z0,
            area.height,
            |x, z, h| {
                if let Some(h) = h {
                    range = (range.0.min(h), range.1.max(h));
                    bounds = (
                        bounds.0.min(x),
                        bounds.1.max(x),
                        bounds.2.min(z),
                        bounds.3.max(z),
                    );
                }
            },
        )?;
        if range.0 > range.1 {
            return Err(Error::Format("the project has no ground".into()));
        }
        let lo = range.0.floor() as i32;
        let hi = (range.1.ceil() as i32).max(lo + 1);
        let span = (hi - lo) as f32;
        let (x0, x1, z0, z1) = bounds;
        let (width, height) = ((x1 - x0 + 1) as usize, (z1 - z0 + 1) as usize);

        let file = BufWriter::new(File::create(path)?);
        let mut encoder = png::Encoder::new(file, width as u32, height as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Sixteen);
        let png_error = |e: png::EncodingError| Error::Format(format!("PNG: {e}"));
        let mut writer = encoder.write_header().map_err(png_error)?;
        let mut stream = writer.stream_writer().map_err(png_error)?;
        let mut bytes = Vec::with_capacity(width * 2);
        let mut failed = None;
        self.each_height(x0, x1 + 1, z0, height, |x, _, h| {
            let v = h.map_or(0.0, |h| (h - lo as f32) / span * 65535.0);
            bytes.extend((v.round().clamp(0.0, 65535.0) as u16).to_be_bytes());
            if x == x1 && failed.is_none() {
                failed = stream.write_all(&bytes).err();
                bytes.clear();
            }
        })?;
        if let Some(e) = failed {
            return Err(e.into());
        }
        stream.finish().map_err(png_error)?;
        Ok((lo, hi))
    }

    /// Calls `f` with every column's height from x `x0` up to `x1` and `rows` rows down
    /// from z `z0`, row by row. Saved tiles are let go after each row of tiles, so a big
    /// map is never all in memory.
    fn each_height(
        &mut self,
        x0: i32,
        x1: i32,
        z0: i32,
        rows: usize,
        mut f: impl FnMut(i32, i32, Option<f32>),
    ) -> Result<()> {
        for z in z0..z0 + rows as i32 {
            for x in x0..x1 {
                f(x, z, self.height(x, z)?);
            }
            if (z + 1).rem_euclid(TILE as i32) == 0 {
                self.unload_saved_tiles();
            }
        }
        Ok(())
    }

    /// A flat project, `width` x `height` columns at height `y`, centred on x = 0, z = 0.
    pub fn flat(settings: Settings, width: usize, height: usize, y: f32) -> Result<Self> {
        if width == 0 || height == 0 || width > 16384 || height > 16384 {
            return Err(Error::Format(
                "the size must be 1 to 16384 blocks a side".into(),
            ));
        }
        let mut project = Project::new(settings);
        let (x0, z0) = (-(width as i32 / 2), -(height as i32 / 2));
        for z in z0..z0 + height as i32 {
            for x in x0..x0 + width as i32 {
                project.set_height(x, z, Some(y))?;
            }
        }
        Ok(project)
    }

    pub fn set_undo_budget(&mut self, bytes: usize) {
        self.history.budget = bytes;
        self.history.trim();
    }

    /// True when something changed since the project was last saved or opened.
    pub fn has_unsaved_changes(&self) -> bool {
        self.unsaved
    }

    /// Records a change made outside the project's own methods, such as to `settings`.
    pub fn mark_unsaved(&mut self) {
        self.unsaved = true;
    }

    /// Where the project was last saved or opened from.
    pub fn path(&self) -> Option<&Path> {
        self.file.as_ref().map(|(p, _)| p.as_path())
    }

    // ---- Tiles ----

    /// Every tile, loaded or not, in a stable order.
    pub fn tile_keys(&self) -> Vec<(i32, i32)> {
        let mut keys: Vec<_> = self.tiles.keys().copied().collect();
        keys.sort_unstable();
        keys
    }

    pub fn loaded_tile_count(&self) -> usize {
        self.tiles
            .values()
            .filter(|s| matches!(s, Slot::Loaded(_)))
            .count()
    }

    fn load(&mut self, key: (i32, i32)) -> Result<()> {
        if !matches!(self.tiles.get(&key), Some(Slot::OnDisk)) {
            return Ok(());
        }
        let (_, archive) = self
            .file
            .as_mut()
            .expect("tiles on disk always come with a file");
        let mut bytes = Vec::new();
        archive.by_name(&tile_name(key))?.read_to_end(&mut bytes)?;
        let tile = Tile::from_bytes(&bytes)
            .map_err(|e| Error::Format(format!("tile {} {}: {e}", key.0, key.1)))?;
        self.tiles.insert(key, Slot::Loaded(tile));
        Ok(())
    }

    /// A tile, read from the file if needed. `None` where the map has no tile.
    pub fn tile(&mut self, key: (i32, i32)) -> Result<Option<&Tile>> {
        self.load(key)?;
        Ok(match self.tiles.get(&key) {
            Some(Slot::Loaded(t)) => Some(t),
            _ => None,
        })
    }

    /// A tile to change, made (all void) if missing. Inside an edit, the tile is copied
    /// into the undo step the first time it is changed.
    fn tile_mut(&mut self, key: (i32, i32)) -> Result<&mut Tile> {
        self.load(key)?;
        if let Some((step, touched)) = self.history.open.as_mut()
            && touched.insert(key)
        {
            let before = match self.tiles.get(&key) {
                Some(Slot::Loaded(t)) => Some(t.clone()),
                _ => None,
            };
            step.tiles.push((key, before));
        }
        self.changed.insert(key);
        self.unsaved = true;
        let slot = self
            .tiles
            .entry(key)
            .or_insert_with(|| Slot::Loaded(Tile::void()));
        match slot {
            Slot::Loaded(t) => Ok(t),
            Slot::OnDisk => unreachable!("loaded above"),
        }
    }

    /// Drops tiles from memory that match the saved file; they load again when needed.
    pub fn unload_saved_tiles(&mut self) {
        if self.file.is_none() {
            return;
        }
        for (key, slot) in self.tiles.iter_mut() {
            if !self.changed.contains(key) {
                *slot = Slot::OnDisk;
            }
        }
    }

    // ---- Columns ----

    /// The height of a column in blocks; `None` where there is no ground.
    pub fn height(&mut self, x: i32, z: i32) -> Result<Option<f32>> {
        let (key, (lx, lz)) = tile::split(x, z);
        Ok(self.tile(key)?.and_then(|t| t.height(lx, lz)))
    }

    /// Sets the height of a column in blocks; `None` removes the ground.
    pub fn set_height(&mut self, x: i32, z: i32, height: Option<f32>) -> Result<()> {
        let (key, (lx, lz)) = tile::split(x, z);
        if height.is_none() && !self.tiles.contains_key(&key) {
            return Ok(());
        }
        self.tile_mut(key)?.set_height(lx, lz, height);
        Ok(())
    }

    // ---- Layers ----

    pub fn layers(&self) -> &[LayerDef] {
        &self.layers
    }

    /// Adds a paint layer, or returns the id of the layer with that name.
    pub fn add_layer(&mut self, name: &str) -> LayerId {
        if let Some(l) = self.layers.iter().find(|l| l.name == name) {
            return l.id;
        }
        let id = self.layers.iter().map(|l| l.id + 1).max().unwrap_or(0);
        self.layers.push(LayerDef {
            id,
            name: name.to_string(),
        });
        self.unsaved = true;
        id
    }

    /// How strongly a layer is painted on a column, 0 to 255.
    pub fn layer(&mut self, x: i32, z: i32, layer: LayerId) -> Result<u8> {
        let (key, (lx, lz)) = tile::split(x, z);
        Ok(self.tile(key)?.map_or(0, |t| t.layer(layer, lx, lz)))
    }

    pub fn set_layer(&mut self, x: i32, z: i32, layer: LayerId, strength: u8) -> Result<()> {
        if !self.layers.iter().any(|l| l.id == layer) {
            return Err(Error::Format(format!("there is no layer {layer}")));
        }
        let (key, (lx, lz)) = tile::split(x, z);
        if strength == 0 && !self.tiles.contains_key(&key) {
            return Ok(());
        }
        self.tile_mut(key)?.set_layer(layer, lx, lz, strength);
        Ok(())
    }

    // ---- Undo and redo ----

    /// Starts a step, such as one brush stroke. Every change until [`Project::end_edit`]
    /// is undone together. Starting a step while one is open ends that one first.
    pub fn begin_edit(&mut self, name: &str) {
        self.end_edit();
        self.history.open = Some((
            Step {
                name: name.to_string(),
                tiles: Vec::new(),
                placements: None,
            },
            HashSet::new(),
        ));
    }

    /// Ends the open step. A new step clears the redo list.
    pub fn end_edit(&mut self) {
        if let Some((step, _)) = self.history.open.take()
            && !step.is_empty()
        {
            self.history.undo.push(step);
            self.history.redo.clear();
            self.history.trim();
        }
    }

    /// The name of the step [`Project::undo`] would undo.
    pub fn undo_name(&self) -> Option<&str> {
        self.history.undo.last().map(|s| s.name.as_str())
    }

    pub fn redo_name(&self) -> Option<&str> {
        self.history.redo.last().map(|s| s.name.as_str())
    }

    /// Undoes the last step. Returns false when there is nothing to undo.
    pub fn undo(&mut self) -> Result<bool> {
        self.end_edit();
        let Some(step) = self.history.undo.pop() else {
            return Ok(false);
        };
        let back = self.swap_in(step)?;
        self.history.redo.push(back);
        Ok(true)
    }

    /// Redoes the last undone step. Returns false when there is nothing to redo.
    pub fn redo(&mut self) -> Result<bool> {
        self.end_edit();
        let Some(step) = self.history.redo.pop() else {
            return Ok(false);
        };
        let back = self.swap_in(step)?;
        self.history.undo.push(back);
        Ok(true)
    }

    /// Puts a step's tiles in place and returns a step holding the tiles they replaced.
    fn swap_in(&mut self, step: Step) -> Result<Step> {
        let mut replaced = Vec::with_capacity(step.tiles.len());
        for (key, tile) in step.tiles {
            self.load(key)?;
            let current = match self.tiles.remove(&key) {
                Some(Slot::Loaded(t)) => Some(t),
                _ => None,
            };
            if let Some(t) = tile {
                self.tiles.insert(key, Slot::Loaded(t));
            }
            replaced.push((key, current));
            self.changed.insert(key);
        }
        let placements = step
            .placements
            .map(|p| std::mem::replace(&mut self.placements, p));
        self.unsaved = true;
        Ok(Step {
            name: step.name,
            tiles: replaced,
            placements,
        })
    }

    // ---- Files ----

    /// Saves the project. The file is written beside the target first and then moved into
    /// place, so a crash while saving leaves the old file whole.
    pub fn save(&mut self, path: &Path) -> Result<()> {
        self.end_edit();
        // Drop tiles that hold nothing, so the file only grows with real ground.
        let keys = self.tile_keys();
        for key in keys {
            if let Some(Slot::Loaded(t)) = self.tiles.get(&key)
                && t.is_empty()
            {
                self.tiles.remove(&key);
            }
        }
        let keys = self.tile_keys();
        let header = Header {
            format: FORMAT.into(),
            version: VERSION,
            settings: self.settings.clone(),
            layers: self.layers.clone(),
            tiles: keys.iter().map(|&(x, z)| [x, z]).collect(),
            structures: self.structures.iter().map(|s| s.name.clone()).collect(),
            placements: self.placements.clone(),
            addons: self.addons.iter().map(|a| a.name.clone()).collect(),
            ground_blocks: self.ground_blocks.clone(),
            objects: self.objects.clone(),
            presets: self.presets.clone(),
        };
        let temp = path.with_extension("bpaint-saving");
        {
            let mut zip = zip::ZipWriter::new(BufWriter::new(File::create(&temp)?));
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("project.json", options)?;
            let json =
                serde_json::to_vec_pretty(&header).map_err(|e| Error::Format(e.to_string()))?;
            zip.write_all(&json)?;
            for (i, s) in self.structures.iter().enumerate() {
                zip.start_file(format!("structures/{i}.mcstructure"), options)?;
                zip.write_all(&s.bytes)?;
            }
            for (i, pack) in self.addons.iter().enumerate() {
                for (path, bytes) in &pack.files {
                    zip.start_file(format!("addons/{i}/{path}"), options)?;
                    zip.write_all(bytes)?;
                }
            }
            for key in &keys {
                match self.tiles.get(key) {
                    Some(Slot::Loaded(t)) => {
                        zip.start_file(tile_name(*key), options)?;
                        zip.write_all(&t.to_bytes())?;
                    }
                    Some(Slot::OnDisk) => {
                        // Unchanged tiles are copied still compressed, without reading them.
                        let (_, archive) = self.file.as_mut().expect("tiles on disk need a file");
                        zip.raw_copy_file(archive.by_name_raw(tile_name(*key).as_bytes())?)?;
                    }
                    None => unreachable!("keys come from the map"),
                }
            }
            zip.finish()?.flush()?;
        }
        fs::rename(&temp, path)?;
        let archive = zip::ZipArchive::new(BufReader::new(File::open(path)?))?;
        self.file = Some((path.to_path_buf(), archive));
        self.changed.clear();
        self.unsaved = false;
        Ok(())
    }

    /// Opens a project. Only the settings are read now; tiles load when first used.
    pub fn open(path: &Path) -> Result<Self> {
        let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path)?))
            .map_err(|_| Error::Format("this is not a Bedrock Painter project".into()))?;
        let header: Header = {
            let mut json = Vec::new();
            archive
                .by_name("project.json")
                .map_err(|_| Error::Format("this is not a Bedrock Painter project".into()))?
                .read_to_end(&mut json)?;
            serde_json::from_slice(&json)
                .map_err(|e| Error::Format(format!("project.json can't be read: {e}")))?
        };
        let header = upgrade(header)?;
        let names: BTreeSet<String> = archive
            .file_names()
            .filter_map(|n| n.ok().map(|n| n.into_owned()))
            .collect();
        let mut tiles = HashMap::new();
        for &[x, z] in &header.tiles {
            if !names.contains(&tile_name((x, z))) {
                return Err(Error::Format(format!(
                    "the project file is missing tile {x} {z}"
                )));
            }
            tiles.insert((x, z), Slot::OnDisk);
        }
        let mut structures = Vec::with_capacity(header.structures.len());
        for (i, name) in header.structures.iter().enumerate() {
            let mut bytes = Vec::new();
            archive
                .by_name(&format!("structures/{i}.mcstructure"))
                .map_err(|_| {
                    Error::Format(format!("the project file is missing structure {name}"))
                })?
                .read_to_end(&mut bytes)?;
            structures.push(structures::Stored::new(name.clone(), bytes)?);
        }
        let mut packs = Vec::with_capacity(header.addons.len());
        for (i, name) in header.addons.iter().enumerate() {
            let prefix = format!("addons/{i}/");
            let paths: Vec<String> = names
                .iter()
                .filter(|n| n.starts_with(&prefix) && !n.ends_with('/'))
                .cloned()
                .collect();
            let mut files = Vec::with_capacity(paths.len());
            for path in paths {
                let mut bytes = Vec::new();
                archive.by_name(&path)?.read_to_end(&mut bytes)?;
                files.push((path[prefix.len()..].to_string(), bytes));
            }
            let mut pack = addons::Pack::from_files(files).map_err(|e| {
                Error::Format(format!("the project's add-on {name} can't be read: {e}"))
            })?;
            pack.name = name.clone();
            packs.push(pack);
        }
        let custom = addons::custom_blocks(&packs);
        Ok(Project {
            settings: header.settings,
            layers: header.layers,
            tiles,
            file: Some((path.to_path_buf(), archive)),
            changed: HashSet::new(),
            unsaved: false,
            history: History {
                budget: DEFAULT_UNDO_BUDGET,
                ..History::default()
            },
            structures,
            placements: header.placements,
            addons: packs,
            ground_blocks: header
                .ground_blocks
                .into_iter()
                .take(addons::MAX_ADDON_GROUND)
                .collect(),
            custom,
            objects: header.objects,
            presets: header.presets,
        })
    }

    // ---- Export ----

    /// Every column's top in whole blocks, over the smallest rectangle of tiles that holds
    /// the map. Columns without ground are [`Grid::VOID`].
    pub fn grid(&mut self) -> Result<Grid> {
        let area = self.export_area()?;
        self.grid_columns(area.x0, area.x0 + area.width as i32)
    }

    /// The smallest rectangle of tiles that holds the map: what an export covers.
    pub fn export_area(&self) -> Result<terrain::Area> {
        let keys = self.tile_keys();
        let Some(&(first_x, first_z)) = keys.first() else {
            return Err(Error::Format("the project has no ground to export".into()));
        };
        let (mut tx0, mut tx1, mut tz0, mut tz1) = (first_x, first_x, first_z, first_z);
        for &(x, z) in &keys {
            (tx0, tx1, tz0, tz1) = (tx0.min(x), tx1.max(x), tz0.min(z), tz1.max(z));
        }
        Ok(terrain::Area {
            x0: tx0 * TILE as i32,
            z0: tz0 * TILE as i32,
            width: (tx1 - tx0 + 1) as usize * TILE,
            height: (tz1 - tz0 + 1) as usize * TILE,
        })
    }

    /// The columns of [`Project::grid`] from world x `from` up to (not including) `to`,
    /// clipped to the export area, over its whole depth: only the tiles those columns
    /// touch are read.
    pub fn grid_columns(&mut self, from: i32, to: i32) -> Result<Grid> {
        let area = self.export_area()?;
        let from = from.clamp(area.x0, area.x0 + area.width as i32);
        let to = to.clamp(from, area.x0 + area.width as i32);
        let tz0 = area.z0.div_euclid(TILE as i32);
        let width = (to - from) as usize;
        let height = area.height;
        let keys: Vec<(i32, i32)> = self
            .tile_keys()
            .into_iter()
            .filter(|&(tx, _)| {
                let x = tx * TILE as i32;
                x < to && x + TILE as i32 > from
            })
            .collect();
        let mut heights = vec![Grid::VOID; width * height];
        // Painted layers the project has, each with its grid of values.
        let named = |name: &str| {
            self.layer_id(name)
                .map(|id| (id, vec![0u8; width * height]))
        };
        let mut terrain = named(paint::TERRAIN_LAYER);
        let mut biome = named(paint::BIOME_LAYER);
        let mut features: Vec<(Feature, (LayerId, Vec<u8>))> = Feature::ALL
            .into_iter()
            .filter_map(|f| named(f.name()).map(|l| (f, l)))
            .collect();
        let mut caves: Vec<(Cave, (LayerId, Vec<u8>))> = Cave::ALL
            .into_iter()
            .filter_map(|c| named(c.name()).map(|l| (c, l)))
            .collect();
        let mut resources = named(paint::RESOURCES_LAYER);
        let mut lakes = named(paint::LAKE_LAYER);
        for key in keys {
            let Some(tile) = self.tile(key)? else {
                continue;
            };
            let oz = (key.1 - tz0) as usize * TILE;
            // The tile's columns inside the asked columns, and where they land in the grid.
            let tile_x = key.0 * TILE as i32;
            let (first, end) = ((from - tile_x).max(0), (to - tile_x).min(TILE as i32));
            for lz in 0..TILE {
                for lx in first as usize..end as usize {
                    let i = (oz + lz) * width + (tile_x + lx as i32 - from) as usize;
                    let raw = tile.raw_height(lx, lz);
                    if raw != tile::VOID {
                        heights[i] = terrain::generate::to_block(raw);
                    }
                    for (id, values) in terrain
                        .iter_mut()
                        .chain(biome.iter_mut())
                        .chain(features.iter_mut().map(|(_, l)| l))
                        .chain(caves.iter_mut().map(|(_, l)| l))
                        .chain(resources.iter_mut())
                        .chain(lakes.iter_mut())
                    {
                        values[i] = tile.layer(*id, lx, lz);
                    }
                }
            }
        }
        let mut grid = Grid {
            width,
            height,
            x0: from,
            z0: area.z0,
            heights,
            terrain: terrain.map(|(_, v)| v).unwrap_or_default(),
            biome: biome.map(|(_, v)| v).unwrap_or_default(),
            features: features.into_iter().map(|(f, (_, v))| (f, v)).collect(),
            caves: caves.into_iter().map(|(c, (_, v))| (c, v)).collect(),
            resources: resources.map(|(_, v)| v).unwrap_or_default(),
            lakes: lakes.map(|(_, v)| v).unwrap_or_default(),
            custom_tops: (0..self.ground_blocks.len())
                .map(|i| self.ground_block(i))
                .collect(),
        };
        self.clear_under_structures(&mut grid);
        Ok(grid)
    }

    /// Builds the Bedrock world: the terrain, then the structures over it.
    pub fn to_world(&mut self) -> Result<(World, Report)> {
        let grid = self.grid()?;
        let (mut world, mut report) =
            terrain::generate_grid(&grid, &self.export_settings()).map_err(Error::Format)?;
        let area = self.export_area()?;
        let roots = self.object_roots(area.x0, area.x0 + area.width as i32)?;
        report.objects =
            self.stamp_objects_in(&mut world, &grid, &roots, self.settings.sea_level, None);
        (report.structures, report.structure_blocks) = self.stamp_structures(&mut world, &grid);
        world.packs = self
            .addons
            .iter()
            .map(addons::Pack::to_world_pack)
            .collect();
        report.packs = world.packs.len();
        Ok((world, report))
    }
}

#[cfg(test)]
mod tests;
