//! The app's Rust side. It holds the open project and answers the window's requests:
//! new, open, save, map pictures, brush dabs, undo, redo and export. Slow work (import,
//! save, export) runs on a background thread so the window stays responsive.

mod textures;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use project::newmap::{AutoPaint, land_presets as land_presets_list};
use project::{
    Area, Dab, Erosion, Fade, Footprint, Ground, Mask, Mode, ObjectKind, ObjectSet, Outline, Paint,
    PaintDab, Placement, Preset, Project, Settings, Shape, StructureInfo, TILE, Tool,
};
use serde::{Deserialize, Serialize};
use tauri::State;
use tauri::ipc::Response;
use terrain::Heightmap;
use terrain::caves::Cave;
use terrain::erode::{Hydraulic, Thermal, talus_for_angle};
use terrain::landscape::{Kind as LandKind, Landscape, Place};
use terrain::paint::{BIOMES, Feature, TERRAINS};

#[derive(Default)]
struct Session {
    project: Option<Project>,
    /// The brush shape every tool paints with.
    shape: Shape,
    /// Picture brushes: the built-in ones, then the ones added from PNG files.
    pictures: Vec<Picture>,
    /// Where added PNG brushes are kept, so they are there next time.
    brush_dir: Option<PathBuf>,
    /// The tiles the Erode dialog's preview changed. The preview is the last undo step
    /// while the dialog is open, so a new preview or Cancel undoes it first.
    erode_preview: Option<Vec<(i32, i32)>>,
}

struct Picture {
    id: String,
    mask: Arc<Mask>,
    /// The copy in the brush folder, for brushes added from a file.
    file: Option<PathBuf>,
}

type Shared = Arc<Mutex<Session>>;

fn lock(state: &Shared) -> MutexGuard<'_, Session> {
    // A panic while holding the lock leaves the data as it was; keep going with it.
    state.lock().unwrap_or_else(|e| e.into_inner())
}

// Commands that only read run off the main thread (`#[tauri::command(async)]`), so one
// that waits for the project while an export holds it doesn't freeze the window, and the
// export's progress shows. Commands that change the project stay on the main thread, so
// they run one at a time in the order the window sent them (brush strokes, undo steps).

fn with_project<T>(
    state: &Shared,
    f: impl FnOnce(&mut Project) -> Result<T, String>,
) -> Result<T, String> {
    let mut session = lock(state);
    let project = session.project.as_mut().ok_or("no project is open")?;
    f(project)
}

/// Like [`with_project`], with the brush shape too.
fn with_shaped_project<T>(
    state: &Shared,
    f: impl FnOnce(&mut Project, &Shape) -> Result<T, String>,
) -> Result<T, String> {
    let mut session = lock(state);
    let shape = session.shape.clone();
    let project = session.project.as_mut().ok_or("no project is open")?;
    f(project, &shape)
}

/// Runs slow work off the window's thread.
async fn background<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("the work stopped unexpectedly: {e}"))?
}

/// What the window shows about the open project.
#[derive(Serialize)]
struct Info {
    settings: Settings,
    path: Option<String>,
    unsaved: bool,
    tiles: Vec<[i32; 2]>,
    undo: Option<String>,
    redo: Option<String>,
    /// The y where snow starts on export, with the automatic value filled in.
    snow_line_used: i32,
}

fn info_of(p: &Project) -> Info {
    Info {
        settings: p.settings.clone(),
        path: p.path().map(|p| p.display().to_string()),
        unsaved: p.has_unsaved_changes(),
        tiles: p.tile_keys().into_iter().map(|(x, z)| [x, z]).collect(),
        undo: p.undo_name().map(str::to_string),
        redo: p.redo_name().map(str::to_string),
        snow_line_used: p.snow_line(),
    }
}

#[tauri::command(async)]
fn info(state: State<'_, Shared>) -> Option<Info> {
    lock(&state).project.as_ref().map(info_of)
}

#[derive(Serialize)]
struct HeightmapInfo {
    width: usize,
    height: usize,
    bit_depth: u8,
    min: f32,
    max: f32,
    max_value: f32,
    distinct: usize,
}

#[tauri::command]
async fn heightmap_info(path: String) -> Result<HeightmapInfo, String> {
    background(move || {
        let map = Heightmap::load_png(&PathBuf::from(path)).map_err(|e| e.to_string())?;
        let (min, max) = map.range();
        Ok(HeightmapInfo {
            width: map.width,
            height: map.height,
            bit_depth: map.bit_depth,
            min,
            max,
            max_value: map.max_value,
            distinct: map.distinct_values(),
        })
    })
    .await
}

#[derive(Deserialize)]
struct ImportOptions {
    path: String,
    name: String,
    min_y: i32,
    max_y: i32,
    keep_range: bool,
    sea_level: i32,
    snow_line: Option<i32>,
    /// Resize factor; 1 keeps the image size.
    scale: f64,
    blur: usize,
}

#[tauri::command]
async fn new_from_heightmap(
    state: State<'_, Shared>,
    options: ImportOptions,
) -> Result<Info, String> {
    let state = state.inner().clone();
    background(move || {
        let mut map =
            Heightmap::load_png(&PathBuf::from(&options.path)).map_err(|e| e.to_string())?;
        if !(options.scale > 0.0 && options.scale <= 16.0) {
            return Err("the scale must be above 0 and at most 16".into());
        }
        if (options.scale - 1.0).abs() > 1e-9 {
            let w = ((map.width as f64 * options.scale).round() as usize).max(1);
            let h = ((map.height as f64 * options.scale).round() as usize).max(1);
            if w * h > 16384 * 16384 {
                return Err("the world would be larger than 16384 x 16384 blocks".into());
            }
            map = map.resized(w, h);
        }
        let map = map.blurred(options.blur.min(32));
        let settings = terrain::Settings {
            name: options.name,
            min_y: options.min_y,
            max_y: options.max_y,
            keep_range: options.keep_range,
            sea_level: options.sea_level,
            snow_line: options.snow_line,
            game_mode: bedrock::GameMode::Creative,
            ..terrain::Settings::default()
        };
        let project = Project::from_heightmap(&map, &settings).map_err(|e| e.to_string())?;
        let info = info_of(&project);
        lock(&state).project = Some(project);
        Ok(info)
    })
    .await
}

#[tauri::command]
async fn new_flat(
    state: State<'_, Shared>,
    name: String,
    width: usize,
    height: usize,
    ground: f32,
    sea_level: i32,
) -> Result<Info, String> {
    let state = state.inner().clone();
    background(move || {
        let settings = Settings {
            name,
            sea_level,
            ..Settings::default()
        };
        let project = Project::flat(settings, width, height, ground).map_err(|e| e.to_string())?;
        let info = info_of(&project);
        lock(&state).project = Some(project);
        Ok(info)
    })
    .await
}

/// A made-up landscape, as the New dialog's Generate tab gives it (see [`Landscape`]).
#[derive(Serialize, Deserialize)]
struct LandOptions {
    kind: String,
    seed: u32,
    width: usize,
    length: usize,
    min_y: i32,
    max_y: i32,
    sea_level: i32,
    roughness: f32,
    mountains: f32,
    mountain_size: f32,
    mountain_shape: f32,
    land: f32,
    big_islands: u32,
    medium_islands: u32,
    small_islands: u32,
    spread: f32,
    coast: f32,
    beach: f32,
    lakes: f32,
    lake_size: f32,
    rivers: f32,
    river_width: f32,
    sea_floor: f32,
    flat: f32,
    plateaus: f32,
    place: String,
    valleys: f32,
}

impl LandOptions {
    fn landscape(&self) -> Result<Landscape, String> {
        let land = Landscape {
            kind: LandKind::from_name(&self.kind).ok_or("unknown kind of land")?,
            seed: self.seed,
            width: self.width,
            length: self.length,
            min_y: self.min_y,
            max_y: self.max_y,
            sea_level: self.sea_level,
            roughness: self.roughness,
            mountains: self.mountains,
            mountain_size: self.mountain_size,
            mountain_shape: self.mountain_shape,
            land: self.land,
            big_islands: self.big_islands,
            medium_islands: self.medium_islands,
            small_islands: self.small_islands,
            spread: self.spread,
            coast: self.coast,
            beach: self.beach,
            lakes: self.lakes,
            lake_size: self.lake_size,
            rivers: self.rivers,
            river_width: self.river_width,
            sea_floor: self.sea_floor,
            flat: self.flat,
            plateaus: self.plateaus,
            place: Place::from_name(&self.place).ok_or("unknown place for mountains")?,
            valleys: self.valleys,
        };
        land.check()?;
        Ok(land)
    }

    fn from_landscape(l: &Landscape) -> LandOptions {
        LandOptions {
            kind: l.kind.name().into(),
            seed: l.seed,
            width: l.width,
            length: l.length,
            min_y: l.min_y,
            max_y: l.max_y,
            sea_level: l.sea_level,
            roughness: l.roughness,
            mountains: l.mountains,
            mountain_size: l.mountain_size,
            mountain_shape: l.mountain_shape,
            land: l.land,
            big_islands: l.big_islands,
            medium_islands: l.medium_islands,
            small_islands: l.small_islands,
            spread: l.spread,
            coast: l.coast,
            beach: l.beach,
            lakes: l.lakes,
            lake_size: l.lake_size,
            rivers: l.rivers,
            river_width: l.river_width,
            sea_floor: l.sea_floor,
            flat: l.flat,
            plateaus: l.plateaus,
            place: l.place.name().into(),
            valleys: l.valleys,
        }
    }
}

#[derive(Serialize)]
struct LandPreview {
    width: usize,
    length: usize,
    /// Heights in whole blocks, in row order.
    heights: Vec<i16>,
    /// The y of lake water above the sea in each cell, or none.
    lakes: Vec<Option<i16>>,
}

/// A quick look at a made-up landscape, at most `size` cells across.
#[tauri::command(async)]
fn landscape_preview(land: LandOptions, size: usize) -> Result<LandPreview, String> {
    let (width, length, heights, water) =
        land.landscape()?.preview_with_water(size.clamp(16, 1024));
    Ok(LandPreview {
        width,
        length,
        heights: heights.iter().map(|&h| h.round() as i16).collect(),
        lakes: water
            .iter()
            .map(|&w| (!w.is_nan()).then_some(w as i16))
            .collect(),
    })
}

#[derive(Serialize)]
struct LandPresetOut {
    id: &'static str,
    name: &'static str,
    land: LandOptions,
    paint: AutoPaint,
}

/// The ready-made kinds of place for a new map, and the defaults as "custom".
#[tauri::command]
fn land_presets() -> Vec<LandPresetOut> {
    std::iter::once(LandPresetOut {
        id: "custom",
        name: "Custom",
        land: LandOptions::from_landscape(&Landscape::default()),
        paint: AutoPaint::default(),
    })
    .chain(land_presets_list().into_iter().map(|p| LandPresetOut {
        id: p.id,
        name: p.name,
        land: LandOptions::from_landscape(&p.land),
        paint: p.paint,
    }))
    .collect()
}

#[tauri::command]
async fn new_generated(
    state: State<'_, Shared>,
    land: LandOptions,
    paint: AutoPaint,
    name: String,
    snow_line: Option<i32>,
) -> Result<Info, String> {
    let state = state.inner().clone();
    background(move || {
        let land = land.landscape()?;
        let settings = Settings {
            name,
            sea_level: land.sea_level,
            snow_line: snow_line.or((!paint.on).then(|| land.snow_line())),
            ..Settings::default()
        };
        let project =
            Project::generated_painted(settings, &land, &paint).map_err(|e| e.to_string())?;
        let info = info_of(&project);
        lock(&state).project = Some(project);
        Ok(info)
    })
    .await
}

/// Saves the ground height as a 16-bit grey PNG and gives the y of black and white.
#[tauri::command]
async fn export_heightmap(state: State<'_, Shared>, path: String) -> Result<(i32, i32), String> {
    let state = state.inner().clone();
    background(move || {
        with_project(&state, |p| {
            p.save_heightmap(&PathBuf::from(path))
                .map_err(|e| e.to_string())
        })
    })
    .await
}

#[tauri::command]
async fn open_project(state: State<'_, Shared>, path: String) -> Result<Info, String> {
    let state = state.inner().clone();
    background(move || {
        let project = Project::open(&PathBuf::from(path)).map_err(|e| e.to_string())?;
        let info = info_of(&project);
        lock(&state).project = Some(project);
        Ok(info)
    })
    .await
}

/// An opened world as a new project, with what was found in it.
#[derive(Serialize)]
struct OpenedWorld {
    info: Info,
    opened: project::open_world::Opened,
}

/// Turns a Minecraft world (.mcworld, .zip, world folder or its level.dat) into a new project.
#[tauri::command]
async fn open_world(state: State<'_, Shared>, path: String) -> Result<OpenedWorld, String> {
    let state = state.inner().clone();
    background(move || {
        let (project, opened) =
            project::open_world::open_world(&PathBuf::from(path)).map_err(|e| e.to_string())?;
        let info = info_of(&project);
        lock(&state).project = Some(project);
        Ok(OpenedWorld { info, opened })
    })
    .await
}

/// Saves to `path`, or where the project was last saved when `path` is `None`.
#[tauri::command]
async fn save_project(state: State<'_, Shared>, path: Option<String>) -> Result<Info, String> {
    let state = state.inner().clone();
    background(move || {
        with_project(&state, |p| {
            let target = match path {
                Some(path) => PathBuf::from(path),
                None => p
                    .path()
                    .map(PathBuf::from)
                    .ok_or("choose where to save the project")?,
            };
            p.save(&target).map_err(|e| e.to_string())?;
            Ok(info_of(p))
        })
    })
    .await
}

#[tauri::command]
fn set_settings(state: State<'_, Shared>, settings: Settings) -> Result<Info, String> {
    with_project(&state, |p| {
        if p.settings != settings {
            p.settings = settings;
            p.mark_unsaved();
        }
        Ok(info_of(p))
    })
}

/// A tile's picture as raw RGBA bytes; empty when there is no tile there.
#[tauri::command(async)]
fn tile_image(
    state: State<'_, Shared>,
    x: i32,
    z: i32,
    lod: u32,
    biomes: bool,
    highlight: Option<String>,
) -> Result<Response, String> {
    let highlight = project::render::Highlight::from_tool(highlight.as_deref().unwrap_or(""));
    with_project(&state, |p| {
        let image = p
            .tile_image((x, z), lod, biomes, highlight)
            .map_err(|e| e.to_string())?;
        Ok(Response::new(image.unwrap_or_default()))
    })
}

/// Heights for the 3D view: `nx` x `nz` columns `step` blocks apart, as little-endian
/// 32-bit floats, row by row; NaN where there is no ground.
#[tauri::command(async)]
fn heights(
    state: State<'_, Shared>,
    x0: i32,
    z0: i32,
    nx: usize,
    nz: usize,
    step: i32,
) -> Result<Response, String> {
    if nx * nz > 1 << 20 {
        return Err("too many heights asked for at once".into());
    }
    with_project(&state, |p| {
        let values = p
            .sample_heights(x0, z0, nx, nz, step)
            .map_err(|e| e.to_string())?;
        Ok(Response::new(
            values
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<u8>>(),
        ))
    })
}

/// Painted ground types for the 3D view at the same points as `heights`: one byte each,
/// 0 for none, else the 1-based ground type; then as many bytes of lake water above the
/// sea, 0 for none, else the water's y less `LAKE_BASE` (63).
#[tauri::command(async)]
fn paint_samples(
    state: State<'_, Shared>,
    x0: i32,
    z0: i32,
    nx: usize,
    nz: usize,
    step: i32,
) -> Result<Response, String> {
    if nx * nz > 1 << 20 {
        return Err("too many points asked for at once".into());
    }
    with_project(&state, |p| {
        let mut out = p
            .sample_terrain(x0, z0, nx, nz, step)
            .map_err(|e| e.to_string())?;
        out.extend(
            p.sample_lakes(x0, z0, nx, nz, step)
                .map_err(|e| e.to_string())?,
        );
        Ok(Response::new(out))
    })
}

/// Blocks for the 3D view: for each column of the area, row by row, 4 bytes: the top
/// block's y (16-bit, little-endian; -32768 without ground), the kind of ground, and 0.
#[tauri::command(async)]
fn surface(
    state: State<'_, Shared>,
    x0: i32,
    z0: i32,
    w: usize,
    h: usize,
) -> Result<Response, String> {
    if w * h > 512 * 512 {
        return Err("too many columns asked for at once".into());
    }
    with_project(&state, |p| {
        let columns = p.surface(x0, z0, w, h).map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(columns.len() * 4);
        for c in columns {
            let (top, kind) = c.map_or((i16::MIN, 0), |(top, kind)| (top as i16, kind));
            out.extend_from_slice(&top.to_le_bytes());
            out.extend_from_slice(&[kind, 0]);
        }
        Ok(Response::new(out))
    })
}

/// Caves for the 3D view's blocks: runs of hollow blocks in the `w` x `h` area, down to
/// 64 blocks under each column's top. 10 bytes each, little-endian: the column's index in
/// row order (32-bit), the lowest and highest y (16-bit each), the fill (0 air, 1 water,
/// 2 lava) and 0.
#[tauri::command(async)]
fn cave_runs(
    state: State<'_, Shared>,
    x0: i32,
    z0: i32,
    w: usize,
    h: usize,
) -> Result<Response, String> {
    if w * h > 512 * 512 {
        return Err("too many columns asked for at once".into());
    }
    with_project(&state, |p| {
        let runs = p.cave_runs(x0, z0, w, h, 64).map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(runs.len() * 10);
        for (i, lo, hi, fill) in runs {
            out.extend_from_slice(&(i as u32).to_le_bytes());
            out.extend_from_slice(&(lo as i16).to_le_bytes());
            out.extend_from_slice(&(hi as i16).to_le_bytes());
            let code = match fill {
                terrain::caves::Fill::Air => 0u8,
                terrain::caves::Fill::Water => 1,
                terrain::caves::Fill::Lava => 2,
            };
            out.extend_from_slice(&[code, 0]);
        }
        Ok(Response::new(out))
    })
}

/// One entry of a paint list: its name and map colour.
#[derive(Serialize)]
struct Swatch {
    name: String,
    colour: [u8; 3],
}

/// What can be painted: ground types and biomes (painted by their 1-based place in these
/// lists) and trees and plants (by `id`).
#[derive(Serialize)]
struct Palettes {
    terrains: Vec<Swatch>,
    biomes: Vec<Swatch>,
    features: Vec<FeatureSwatch>,
    /// Kinds of cave, painted by `id`.
    caves: Vec<FeatureSwatch>,
    /// More resources (`id` 0) or fewer (`id` 1).
    resources: Vec<FeatureSwatch>,
    /// The kinds of resource, for the settings: short name, name and where they go.
    resource_kinds: Vec<ResourceKind>,
    /// Ground codes from the `surface` command at or above this are painted ground types.
    painted_code: u8,
    /// How many of the ground types at the end of `terrains` come from add-ons.
    addon_terrains: usize,
}

#[derive(Serialize)]
struct ResourceKind {
    key: &'static str,
    name: &'static str,
    depth: &'static str,
}

#[derive(Serialize)]
struct FeatureSwatch {
    id: u8,
    name: &'static str,
    colour: [u8; 3],
    /// Painted with the Scatter tool (stones, boulders, logs...) rather than Trees.
    scatter: bool,
}

/// The paint lists. Ground types from the open project's add-ons come after the built-in
/// ones, so they are painted by the numbers that follow.
#[tauri::command(async)]
fn palettes(state: State<'_, Shared>) -> Palettes {
    let mut terrains: Vec<Swatch> = TERRAINS
        .iter()
        .map(|t| Swatch {
            name: t.name.to_string(),
            colour: t.colour,
        })
        .collect();
    let extra = lock(&state)
        .project
        .as_ref()
        .map(|p| p.ground_types())
        .unwrap_or_default();
    let addon_terrains = extra.len();
    terrains.extend(extra.into_iter().map(|g| Swatch {
        name: if g.present {
            g.name
        } else {
            format!("{} (add-on removed)", g.name)
        },
        colour: g.colour,
    }));
    Palettes {
        terrains,
        biomes: BIOMES
            .iter()
            .map(|b| Swatch {
                name: b.name.to_string(),
                colour: b.colour,
            })
            .collect(),
        features: Feature::ALL
            .iter()
            .map(|&f| FeatureSwatch {
                id: f as u8,
                name: f.name(),
                colour: f.colour(),
                scatter: f.is_scatter(),
            })
            .collect(),
        caves: Cave::ALL
            .iter()
            .enumerate()
            .map(|(i, &c)| FeatureSwatch {
                id: i as u8,
                name: c.name(),
                colour: c.colour(),
                scatter: false,
            })
            .collect(),
        resources: vec![
            FeatureSwatch {
                id: 0,
                name: "More resources",
                colour: [235, 190, 50],
                scatter: false,
            },
            FeatureSwatch {
                id: 1,
                name: "Fewer resources",
                colour: [120, 120, 125],
                scatter: false,
            },
        ],
        resource_kinds: terrain::resources::Resource::ALL
            .iter()
            .map(|r| ResourceKind {
                key: r.key(),
                name: r.name(),
                depth: r.depth(),
            })
            .collect(),
        painted_code: project::preview::PAINTED,
        addon_terrains,
    }
}

/// The add-on packs kept in the project.
#[tauri::command(async)]
fn packs(state: State<'_, Shared>) -> Result<Vec<project::addons::PackInfo>, String> {
    with_project(&state, |p| Ok(p.packs()))
}

/// Adds an add-on (.mcaddon, .mcpack, .zip or a pack folder) to the project. Returns the
/// names of the packs it held.
#[tauri::command]
async fn add_addon(state: State<'_, Shared>, path: String) -> Result<Vec<String>, String> {
    let state = state.inner().clone();
    background(move || {
        // Read the file before taking the lock, so the window stays responsive.
        let packs =
            project::addons::read_addon(std::path::Path::new(&path)).map_err(|e| e.to_string())?;
        let mut session = lock(&state);
        let p = session.project.as_mut().ok_or("no project is open")?;
        p.add_packs(packs).map_err(|e| e.to_string())
    })
    .await
}

/// Takes a pack out of the project. Ground painted with its blocks stays painted.
#[tauri::command]
fn remove_pack(state: State<'_, Shared>, index: usize) -> Result<Info, String> {
    let mut session = lock(&state);
    let p = session.project.as_mut().ok_or("no project is open")?;
    p.remove_pack(index).map_err(|e| e.to_string())?;
    Ok(info_of(p))
}

#[derive(Deserialize)]
struct PaintRequest {
    /// "terrain", "biome", "feature", "cave", "resources", "objects" or "preset".
    layer: String,
    /// The ground type or biome, 1-based, the feature's id, or the object set's id.
    value: u32,
    x: f32,
    z: f32,
    radius: f32,
    strength: f32,
    /// For trees, plants, scattered objects and caves: how thick the paint gets, 0 to 1.
    #[serde(default = "full")]
    density: f32,
    erase: bool,
}

fn full() -> f32 {
    1.0
}

/// Applies paint dabs and returns the tiles that changed.
#[tauri::command]
fn paint_dabs(state: State<'_, Shared>, dabs: Vec<PaintRequest>) -> Result<Vec<[i32; 2]>, String> {
    with_shaped_project(&state, |p, shape| {
        let mut changed = std::collections::BTreeSet::new();
        for d in dabs {
            // A preset lays down several kinds of paint; `value` is its id.
            let preset = (d.layer == "preset").then_some(d.value);
            let paint = match preset {
                Some(_) => Paint::Terrain(1),
                None => Paint::from_layer(&d.layer, d.value).map_err(|e| e.to_string())?,
            };
            let dab = PaintDab {
                paint,
                x: d.x,
                z: d.z,
                radius: d.radius.clamp(0.5, 256.0),
                strength: d.strength.clamp(0.0, 1.0),
                density: d.density.clamp(0.0, 1.0),
                erase: d.erase,
            };
            let tiles = match preset {
                Some(id) => p.apply_preset_dab(id, &dab, shape),
                None => p.apply_shaped_paint_dab(&dab, shape),
            };
            changed.extend(tiles.map_err(|e| e.to_string())?);
        }
        Ok(changed.into_iter().map(|(x, z)| [x, z]).collect())
    })
}

/// Trees an export grows in an area, for the 3D view: 12 bytes each, x and z (32-bit),
/// the y of the ground under it (16-bit), its kind (the feature id) and 0, all little-endian.
#[tauri::command(async)]
fn trees(
    state: State<'_, Shared>,
    x0: i32,
    z0: i32,
    w: usize,
    h: usize,
) -> Result<Response, String> {
    if w * h > 1024 * 1024 {
        return Err("too many columns asked for at once".into());
    }
    with_project(&state, |p| {
        let trees = p.trees_in(x0, z0, w, h).map_err(|e| e.to_string())?;
        let sea = p.settings.sea_level;
        let mut out = Vec::with_capacity(trees.len() * 12);
        for (x, z, f) in trees {
            let Some(top) = p.height(x, z).map_err(|e| e.to_string())? else {
                continue;
            };
            let top = terrain::generate::to_block(terrain::generate::to_steps(top));
            if top < sea {
                continue;
            }
            out.extend_from_slice(&x.to_le_bytes());
            out.extend_from_slice(&z.to_le_bytes());
            out.extend_from_slice(&(top as i16).to_le_bytes());
            out.extend_from_slice(&[f as u8, 0]);
        }
        Ok(Response::new(out))
    })
}

#[tauri::command(async)]
fn height_at(state: State<'_, Shared>, x: i32, z: i32) -> Result<Option<f32>, String> {
    with_project(&state, |p| p.height(x, z).map_err(|e| e.to_string()))
}

#[tauri::command]
fn begin_stroke(state: State<'_, Shared>, name: String) -> Result<(), String> {
    with_project(&state, |p| {
        p.begin_edit(&name);
        Ok(())
    })
}

#[derive(Deserialize)]
struct DabRequest {
    tool: String,
    x: f32,
    z: f32,
    radius: f32,
    strength: f32,
    target: f32,
    seed: u32,
}

/// Applies dabs and returns the tiles that changed.
#[tauri::command]
fn dabs(state: State<'_, Shared>, dabs: Vec<DabRequest>) -> Result<Vec<[i32; 2]>, String> {
    with_shaped_project(&state, |p, shape| {
        let mut changed = std::collections::BTreeSet::new();
        for d in dabs {
            let tool = match d.tool.as_str() {
                "raise" => Tool::Raise,
                "lower" => Tool::Lower,
                "smooth" => Tool::Smooth,
                "flatten" => Tool::Flatten,
                "noise" => Tool::Noise,
                "erode" => Tool::Erode,
                other => return Err(format!("unknown brush {other}")),
            };
            let dab = Dab {
                tool,
                x: d.x,
                z: d.z,
                radius: d.radius.clamp(0.5, 256.0),
                strength: d.strength,
                target: d.target,
                seed: d.seed,
            };
            changed.extend(p.apply_shaped_dab(&dab, shape).map_err(|e| e.to_string())?);
        }
        Ok(changed.into_iter().map(|(x, z)| [x, z]).collect())
    })
}

/// The side of the brush pictures sent to the window, in pixels.
const THUMB: usize = 48;

#[derive(Serialize)]
struct BrushItem {
    id: String,
    name: String,
    /// "round", "square" or "picture".
    kind: &'static str,
    /// Added from a PNG, so it can be removed.
    removable: bool,
    /// THUMB x THUMB grey pixels, unturned, with the current fade for round and square.
    thumb: Vec<u8>,
}

fn shape_of(session: &Session, id: &str) -> Option<Outline> {
    match id {
        "round" => Some(Outline::Round),
        "square" => Some(Outline::Square),
        _ => session
            .pictures
            .iter()
            .find(|p| p.id == id)
            .map(|p| Outline::Picture(p.mask.clone())),
    }
}

fn brush_items(session: &Session) -> Vec<BrushItem> {
    let fade = session.shape.fade;
    let thumb = |outline: Outline| {
        Shape {
            outline,
            fade,
            angle: 0.0,
        }
        .thumbnail(THUMB)
    };
    let mut items = vec![
        BrushItem {
            id: "round".into(),
            name: "Round".into(),
            kind: "round",
            removable: false,
            thumb: thumb(Outline::Round),
        },
        BrushItem {
            id: "square".into(),
            name: "Square".into(),
            kind: "square",
            removable: false,
            thumb: thumb(Outline::Square),
        },
    ];
    for p in &session.pictures {
        items.push(BrushItem {
            id: p.id.clone(),
            name: p.mask.name.clone(),
            kind: "picture",
            removable: p.file.is_some(),
            thumb: thumb(Outline::Picture(p.mask.clone())),
        });
    }
    items
}

#[tauri::command(async)]
fn brushes(state: State<'_, Shared>) -> Vec<BrushItem> {
    brush_items(&lock(&state))
}

/// Picks the brush every tool paints with.
#[tauri::command]
fn set_brush(state: State<'_, Shared>, id: String, fade: Fade, angle: f32) -> Result<(), String> {
    let mut session = lock(&state);
    let outline = shape_of(&session, &id).ok_or("that brush is gone")?;
    session.shape = Shape {
        outline,
        fade,
        angle: angle.rem_euclid(360.0),
    };
    Ok(())
}

/// Adds a PNG as a picture brush, keeping a copy so it is there next time. Returns its id.
#[tauri::command]
async fn add_brush(state: State<'_, Shared>, path: String) -> Result<String, String> {
    let shared = state.inner().clone();
    background(move || {
        let path = PathBuf::from(path);
        let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
        let mask = Mask::load_png(&path).map_err(|e| e.to_string())?;
        keep_brush(&shared, mask, &bytes)
    })
    .await
}

/// Adds a brush drawn in the brush maker: `png` is the picture, `name` what to call it.
/// Returns its id.
#[tauri::command]
async fn make_brush(
    state: State<'_, Shared>,
    name: String,
    png: Vec<u8>,
) -> Result<String, String> {
    let shared = state.inner().clone();
    background(move || {
        let name = sanitize(&name);
        let mask = Mask::read_png(&name, &png).map_err(|e| e.to_string())?;
        keep_brush(&shared, mask, &png)
    })
    .await
}

/// Saves a brush drawn in the brush maker as a PNG file, to share or keep.
#[tauri::command]
async fn save_brush_png(path: String, png: Vec<u8>) -> Result<(), String> {
    background(move || {
        // Only pictures the app can read back as a brush.
        Mask::read_png("brush", &png).map_err(|e| e.to_string())?;
        std::fs::write(&path, &png).map_err(|e| e.to_string())
    })
    .await
}

/// Puts a brush in the list, with a copy of its picture (`bytes`) in the brush folder so it
/// is there next time. Returns its id.
fn keep_brush(shared: &Shared, mask: Mask, bytes: &[u8]) -> Result<String, String> {
    let dir = lock(shared).brush_dir.clone();
    let file = match dir {
        Some(dir) => {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let stem = sanitize(&mask.name);
            let mut target = dir.join(format!("{stem}.png"));
            let mut n = 2;
            while target.exists() {
                target = dir.join(format!("{stem} {n}.png"));
                n += 1;
            }
            std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
            Some(target)
        }
        None => None,
    };
    let id = format!(
        "file:{}",
        file.as_ref()
            .and_then(|f| f.file_name())
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| mask.name.clone())
    );
    let mut session = lock(shared);
    session.pictures.retain(|p| p.id != id);
    session.pictures.push(Picture {
        id: id.clone(),
        mask: Arc::new(mask),
        file,
    });
    Ok(id)
}

/// Removes a brush added from a PNG, and its copy.
#[tauri::command]
fn remove_brush(state: State<'_, Shared>, id: String) -> Result<(), String> {
    let mut session = lock(&state);
    let Some(i) = session.pictures.iter().position(|p| p.id == id) else {
        return Ok(());
    };
    let Some(file) = session.pictures[i].file.clone() else {
        return Err("the brushes that come with the app can't be removed".into());
    };
    std::fs::remove_file(&file).map_err(|e| e.to_string())?;
    let removed = session.pictures.remove(i);
    if matches!(&session.shape.outline, Outline::Picture(m) if Arc::ptr_eq(m, &removed.mask)) {
        session.shape.outline = Outline::Round;
    }
    Ok(())
}

/// A file name made from a brush's name: letters, digits, spaces, - and _ only.
fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .take(60)
        .collect();
    let s = s.trim().to_string();
    if s.is_empty() { "Brush".into() } else { s }
}

/// The built-in picture brushes, then the PNGs kept in `dir`, by name.
fn load_pictures(dir: Option<&std::path::Path>) -> Vec<Picture> {
    let mut pictures: Vec<Picture> = project::shape::built_in()
        .into_iter()
        .map(|m| Picture {
            id: format!("builtin:{}", m.name),
            mask: Arc::new(m),
            file: None,
        })
        .collect();
    let Some(dir) = dir else { return pictures };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return pictures;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")))
        .collect();
    files.sort();
    for file in files {
        match Mask::load_png(&file) {
            Ok(mask) => pictures.push(Picture {
                id: format!(
                    "file:{}",
                    file.file_name().unwrap_or_default().to_string_lossy()
                ),
                mask: Arc::new(mask),
                file: Some(file),
            }),
            Err(e) => eprintln!("skipping brush {}: {e}", file.display()),
        }
    }
    pictures
}

#[tauri::command]
fn end_stroke(state: State<'_, Shared>) -> Result<Info, String> {
    with_project(&state, |p| {
        p.end_edit();
        Ok(info_of(p))
    })
}

#[tauri::command]
fn undo(state: State<'_, Shared>) -> Result<Info, String> {
    with_project(&state, |p| {
        p.undo().map_err(|e| e.to_string())?;
        Ok(info_of(p))
    })
}

#[tauri::command]
fn redo(state: State<'_, Shared>) -> Result<Info, String> {
    with_project(&state, |p| {
        p.redo().map_err(|e| e.to_string())?;
        Ok(info_of(p))
    })
}

// ---- Structures ----

/// A structure on the map, with the rectangle it covers.
#[derive(Serialize)]
struct PlacementView {
    #[serde(flatten)]
    placement: Placement,
    footprint: Footprint,
}

fn placements_of(p: &Project) -> Vec<PlacementView> {
    p.placements()
        .iter()
        .filter_map(|q| {
            Some(PlacementView {
                placement: q.clone(),
                footprint: p.footprint(q)?,
            })
        })
        .collect()
}

/// Tiles a change around a footprint may have touched: flattening reaches past its edges.
fn tiles_around(f: Footprint) -> Vec<[i32; 2]> {
    let reach = project::structures::BLEND + 2;
    let t = TILE as i32;
    let (x0, z0) = ((f.x0 - reach).div_euclid(t), (f.z0 - reach).div_euclid(t));
    let (x1, z1) = (
        (f.x0 + f.width + reach).div_euclid(t),
        (f.z0 + f.depth + reach).div_euclid(t),
    );
    (z0..=z1)
        .flat_map(|z| (x0..=x1).map(move |x| [x, z]))
        .collect()
}

#[derive(Serialize)]
struct PlaceResult {
    id: u32,
    info: Info,
    placements: Vec<PlacementView>,
    /// Tiles whose ground changed (flattening), to draw again.
    changed: Vec<[i32; 2]>,
}

/// Opens the structure editor in a window of its own, or brings it to the front.
#[tauri::command]
fn open_structure_editor(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;
    if let Some(w) = app.get_webview_window("structures") {
        let _ = w.unminimize();
        return w.set_focus().map_err(|e| e.to_string());
    }
    tauri::WebviewWindowBuilder::new(
        &app,
        "structures",
        tauri::WebviewUrl::App("structure.html".into()),
    )
    .title("Structure editor")
    .inner_size(1280.0, 820.0)
    .min_inner_size(800.0, 500.0)
    .build()
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Downloads the vanilla block textures for the structure editor from Mojang's own
/// bedrock-samples repository, as a zip laid out like the pack. `on_progress` gets the
/// pictures done and the pictures to do.
#[tauri::command]
async fn download_textures(
    on_progress: tauri::ipc::Channel<(usize, usize)>,
) -> Result<Response, String> {
    let zip = background(move || {
        textures::download(|done, total| {
            // Every 20 pictures is plenty for a progress bar.
            if done % 20 == 0 || done == total {
                let _ = on_progress.send((done, total));
            }
        })
    })
    .await?;
    Ok(Response::new(zip))
}

/// Saves a file from the structure editor where the user picks in the save dialog.
/// Returns the file's name, or nothing when the dialog was cancelled.
#[tauri::command]
async fn save_editor_file(
    app: tauri::AppHandle,
    name: String,
    data: Vec<u8>,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let ext = std::path::Path::new(&name)
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut dialog = app.dialog().file().set_file_name(&name);
    if !ext.is_empty() {
        dialog = dialog.add_filter(ext.to_uppercase(), &[ext.as_str()]);
    }
    let Some(path) = dialog.blocking_save_file() else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|e| e.to_string())?;
    let shown = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.clone());
    background(move || std::fs::write(&path, data).map_err(|e| format!("{}: {e}", path.display())))
        .await?;
    Ok(Some(shown))
}

/// Adds a structure from the structure editor to the project, and tells the main window.
#[tauri::command]
fn structure_from_editor(
    app: tauri::AppHandle,
    state: State<'_, Shared>,
    name: String,
    data: Vec<u8>,
) -> Result<String, String> {
    use tauri::Emitter;
    let name = with_project(&state, |p| {
        p.import_structure(&name, data).map_err(|e| e.to_string())
    })?;
    let _ = app.emit_to("main", "structure-added", name.clone());
    Ok(name)
}

/// Adds a `.mcstructure` file to the project. Returns the name it is kept under.
#[tauri::command]
async fn import_structure(state: State<'_, Shared>, path: String) -> Result<String, String> {
    let path = PathBuf::from(path);
    let bytes = background({
        let path = path.clone();
        move || std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
    })
    .await?;
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "structure".into());
    with_project(&state, |p| {
        p.import_structure(&name, bytes).map_err(|e| e.to_string())
    })
}

#[tauri::command(async)]
fn presets(state: State<'_, Shared>) -> Result<Vec<Preset>, String> {
    with_project(&state, |p| Ok(p.presets().to_vec()))
}

#[derive(Serialize)]
struct Presets {
    /// The preset just saved.
    id: Option<u32>,
    presets: Vec<Preset>,
    info: Info,
}

/// Adds a preset, or changes the one with the same id.
#[tauri::command]
fn save_preset(state: State<'_, Shared>, preset: Preset) -> Result<Presets, String> {
    with_project(&state, |p| {
        let id = p.save_preset(preset).map_err(|e| e.to_string())?;
        Ok(Presets {
            id: Some(id),
            presets: p.presets().to_vec(),
            info: info_of(p),
        })
    })
}

#[tauri::command]
fn remove_preset(state: State<'_, Shared>, id: u32) -> Result<Presets, String> {
    with_project(&state, |p| {
        p.remove_preset(id).map_err(|e| e.to_string())?;
        Ok(Presets {
            id: None,
            presets: p.presets().to_vec(),
            info: info_of(p),
        })
    })
}

#[tauri::command(async)]
fn object_sets(state: State<'_, Shared>) -> Result<Vec<ObjectSet>, String> {
    with_project(&state, |p| Ok(p.object_sets().to_vec()))
}

#[derive(Serialize)]
struct ObjectSets {
    /// The set just made, for a new one.
    id: Option<u32>,
    sets: Vec<ObjectSet>,
    info: Info,
}

fn object_sets_of(p: &Project, id: Option<u32>) -> ObjectSets {
    ObjectSets {
        id,
        sets: p.object_sets().to_vec(),
        info: info_of(p),
    }
}

/// Makes a new set of your own trees ("tree") or objects ("scatter").
#[tauri::command]
fn add_object_set(
    state: State<'_, Shared>,
    name: String,
    kind: ObjectKind,
) -> Result<ObjectSets, String> {
    with_project(&state, |p| {
        let id = p.add_object_set(&name, kind).map_err(|e| e.to_string())?;
        Ok(object_sets_of(p, Some(id)))
    })
}

#[tauri::command]
fn update_object_set(state: State<'_, Shared>, set: ObjectSet) -> Result<ObjectSets, String> {
    with_project(&state, |p| {
        p.update_object_set(set).map_err(|e| e.to_string())?;
        Ok(object_sets_of(p, None))
    })
}

#[tauri::command]
fn remove_object_set(state: State<'_, Shared>, id: u32) -> Result<ObjectSets, String> {
    with_project(&state, |p| {
        p.remove_object_set(id).map_err(|e| e.to_string())?;
        Ok(object_sets_of(p, None))
    })
}

/// Imports `.mcstructure` files as variants of a set.
#[tauri::command]
async fn add_object_variants(
    state: State<'_, Shared>,
    id: u32,
    paths: Vec<String>,
) -> Result<ObjectSets, String> {
    let files = background(move || {
        paths
            .into_iter()
            .map(|path| {
                let path = PathBuf::from(path);
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let name = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "structure".into());
                Ok((name, bytes))
            })
            .collect::<Result<Vec<_>, String>>()
    })
    .await?;
    with_project(&state, |p| {
        p.add_object_variants(id, files)
            .map_err(|e| e.to_string())?;
        Ok(object_sets_of(p, None))
    })
}

#[tauri::command(async)]
fn structures(state: State<'_, Shared>) -> Result<Vec<StructureInfo>, String> {
    with_project(&state, |p| Ok(p.structures()))
}

#[tauri::command]
fn remove_structure(state: State<'_, Shared>, name: String) -> Result<Info, String> {
    with_project(&state, |p| {
        p.remove_structure(&name).map_err(|e| e.to_string())?;
        Ok(info_of(p))
    })
}

#[tauri::command(async)]
fn placements(state: State<'_, Shared>) -> Result<Vec<PlacementView>, String> {
    with_project(&state, |p| Ok(placements_of(p)))
}

#[tauri::command]
fn place_structure(state: State<'_, Shared>, placement: Placement) -> Result<PlaceResult, String> {
    with_project(&state, |p| {
        let flatten = placement.ground == Ground::Flatten;
        let id = p.place(placement).map_err(|e| e.to_string())?;
        let changed = match p.placements().iter().find(|q| q.id == id) {
            Some(q) if flatten => p.footprint(q).map(tiles_around).unwrap_or_default(),
            _ => Vec::new(),
        };
        Ok(PlaceResult {
            id,
            info: info_of(p),
            placements: placements_of(p),
            changed,
        })
    })
}

#[tauri::command]
fn update_placement(state: State<'_, Shared>, placement: Placement) -> Result<PlaceResult, String> {
    with_project(&state, |p| {
        let id = placement.id;
        let before = p
            .placements()
            .iter()
            .find(|q| q.id == id)
            .and_then(|q| p.footprint(q));
        let flatten = placement.ground == Ground::Flatten;
        p.update_placement(placement).map_err(|e| e.to_string())?;
        let mut changed = Vec::new();
        if flatten {
            if let Some(f) = p
                .placements()
                .iter()
                .find(|q| q.id == id)
                .and_then(|q| p.footprint(q))
            {
                changed.extend(tiles_around(f));
            }
            changed.extend(before.map(tiles_around).unwrap_or_default());
        }
        Ok(PlaceResult {
            id,
            info: info_of(p),
            placements: placements_of(p),
            changed,
        })
    })
}

#[tauri::command]
fn remove_placement(state: State<'_, Shared>, id: u32) -> Result<Info, String> {
    with_project(&state, |p| {
        p.remove_placement(id).map_err(|e| e.to_string())?;
        Ok(info_of(p))
    })
}

/// A structure seen from above: width and depth (32-bit, little-endian), then one RGBA
/// pixel per column.
#[tauri::command(async)]
fn structure_top(
    state: State<'_, Shared>,
    name: String,
    turn: u8,
    mirror: bool,
) -> Result<Response, String> {
    with_project(&state, |p| {
        let (w, d, pixels) = p
            .structure_top(&name, turn, mirror)
            .ok_or_else(|| format!("there is no structure called {name}"))?;
        let mut out = Vec::with_capacity(8 + pixels.len());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&d.to_le_bytes());
        out.extend_from_slice(&pixels);
        Ok(Response::new(out))
    })
}

/// The most structure blocks the 3D view is sent at once.
const MAX_STRUCTURE_BLOCKS: usize = 300_000;

/// Structure blocks in an area, for the 3D view: 16 bytes each, x, y and z (32-bit,
/// little-endian), then red, green, blue and 255, or 128 for blocks light shows through.
#[tauri::command(async)]
fn structure_blocks(
    state: State<'_, Shared>,
    x0: i32,
    z0: i32,
    w: usize,
    h: usize,
) -> Result<Response, String> {
    if w * h > 4096 * 4096 {
        return Err("too many columns asked for at once".into());
    }
    with_project(&state, |p| {
        let blocks = p
            .structure_blocks_in(x0, z0, w, h)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity(blocks.len().min(MAX_STRUCTURE_BLOCKS) * 16);
        for (x, y, z, block) in blocks.into_iter().take(MAX_STRUCTURE_BLOCKS) {
            let (rgb, clear) = p.block_colour(&block);
            out.extend_from_slice(&x.to_le_bytes());
            out.extend_from_slice(&y.to_le_bytes());
            out.extend_from_slice(&z.to_le_bytes());
            out.extend_from_slice(&rgb);
            out.push(if clear { 128 } else { 255 });
        }
        Ok(Response::new(out))
    })
}

#[derive(Deserialize)]
struct ErodeRequest {
    /// The columns to erode: x0, z0, x1, z1, corners included.
    area: [i32; 4],
    /// Droplets per column; 0 for no rain.
    rain: f32,
    /// How much ground each droplet can carry; see [`Hydraulic::capacity`].
    carve: f32,
    /// Slopes steeper than this many degrees crumble; `None` for no crumbling.
    crumble: Option<f32>,
    seed: u32,
}

#[derive(Serialize)]
struct ErodeResult {
    /// Every tile the map needs to draw again: the ones the old preview changed and the
    /// new ones.
    tiles: Vec<[i32; 2]>,
    info: Info,
}

/// How much of the change a column `inside` blocks in from the area's nearest edge takes,
/// so erosion fades out at the edge instead of leaving a step.
fn edge_fade(inside: i32) -> f32 {
    ((inside as f32 + 1.0) / 12.0).clamp(0.0, 1.0)
}

/// Shows erosion on the map: undoes the last preview, then erodes the area as one step.
#[tauri::command]
async fn erode_preview(
    state: State<'_, Shared>,
    request: ErodeRequest,
) -> Result<ErodeResult, String> {
    let state = state.inner().clone();
    background(move || {
        let mut session = lock(&state);
        let previous = session.erode_preview.take().unwrap_or_default();
        let project = session.project.as_mut().ok_or("no project is open")?;
        if !previous.is_empty() {
            project.undo().map_err(|e| e.to_string())?;
        }
        let [x0, z0, x1, z1] = request.area;
        let area = Area { x0, z0, x1, z1 };
        let erosion = Erosion {
            rain: (request.rain > 0.0).then(|| Hydraulic {
                capacity: request.carve.clamp(0.01, 2.0),
                seed: request.seed,
                ..Default::default()
            }),
            density: request.rain.clamp(0.0, 10.0),
            crumble: request.crumble.map(|angle| Thermal {
                talus: talus_for_angle(angle),
                ..Default::default()
            }),
        };
        project.begin_edit("Erosion");
        let changed = project
            .erode(area, &erosion, |x, z| {
                edge_fade((x - x0).min(x1 - x).min(z - z0).min(z1 - z))
            })
            .map_err(|e| e.to_string());
        project.end_edit();
        let changed = changed?;
        let mut tiles: std::collections::BTreeSet<(i32, i32)> = previous.into_iter().collect();
        tiles.extend(changed.iter().copied());
        let info = info_of(project);
        if !changed.is_empty() {
            session.erode_preview = Some(changed);
        }
        Ok(ErodeResult {
            tiles: tiles.into_iter().map(|(x, z)| [x, z]).collect(),
            info,
        })
    })
    .await
}

/// Closes the Erode dialog: keeps the preview as an undo step, or undoes it.
#[tauri::command]
fn erode_finish(state: State<'_, Shared>, keep: bool) -> Result<ErodeResult, String> {
    let mut session = lock(&state);
    let previous = session.erode_preview.take().unwrap_or_default();
    let project = session.project.as_mut().ok_or("no project is open")?;
    if !keep && !previous.is_empty() {
        project.undo().map_err(|e| e.to_string())?;
    }
    Ok(ErodeResult {
        tiles: if keep {
            Vec::new()
        } else {
            previous.into_iter().map(|(x, z)| [x, z]).collect()
        },
        info: info_of(project),
    })
}

#[derive(Serialize)]
struct ExportReport {
    chunks: usize,
    water: usize,
    beach: usize,
    grass: usize,
    cliff: usize,
    snow: usize,
    trees: usize,
    plants: usize,
    scattered: usize,
    /// Your own trees and objects.
    objects: usize,
    structures: usize,
    packs: usize,
    cave_blocks: usize,
    lava_blocks: usize,
    water_blocks: usize,
    ore_blocks: usize,
    diamonds: usize,
    geodes: usize,
    spawn: [i32; 3],
    seconds: f32,
}

/// Exports the project to `target` a strip at a time, telling the window how far along it
/// is with `export-progress` events (0 to 1).
fn export_project(
    state: &Shared,
    app: &tauri::AppHandle,
    target: bedrock::Target,
) -> Result<project::Exported, String> {
    use tauri::Emitter;
    let mut last = -1.0f32;
    with_project(state, |p| {
        p.export(target, |share| {
            // A few dozen updates are plenty for a progress line.
            if share - last >= 0.02 || share >= 1.0 {
                last = share;
                let _ = app.emit("export-progress", share);
            }
        })
        .map_err(|e| e.to_string())
    })
}

/// Exports the world: `format` is "mcworld", "zip" (with the world in the folder
/// `zip_folder` inside it, if given) or "folder".
#[tauri::command]
async fn export_world(
    app: tauri::AppHandle,
    state: State<'_, Shared>,
    path: String,
    format: String,
    zip_folder: Option<String>,
) -> Result<ExportReport, String> {
    let state = state.inner().clone();
    background(move || {
        let start = std::time::Instant::now();
        let path = PathBuf::from(path);
        // The save dialog has already asked whether to replace an existing file.
        if format != "folder" && path.is_file() {
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        let target = match format.as_str() {
            "folder" => bedrock::Target::Folder(path),
            "zip" => bedrock::Target::Zip {
                file: path,
                folder: zip_folder,
            },
            _ => bedrock::Target::Mcworld(path),
        };
        let done = export_project(&state, &app, target)?;
        let report = done.report;
        let (x, y, z) = report.spawn;
        Ok(ExportReport {
            chunks: done.finished.chunks,
            water: report.percent(report.water),
            beach: report.percent(report.beach),
            grass: report.percent(report.grass),
            cliff: report.percent(report.cliff),
            snow: report.percent(report.snow),
            trees: report.trees,
            plants: report.plants,
            scattered: report.scattered,
            objects: report.objects,
            structures: report.structures,
            packs: report.packs,
            cave_blocks: report.cave_blocks,
            lava_blocks: report.lava_blocks,
            water_blocks: report.water_blocks,
            ore_blocks: report.ore_blocks,
            diamonds: report.diamonds,
            geodes: report.geodes,
            spawn: [x, y, z],
            seconds: start.elapsed().as_secs_f32(),
        })
    })
    .await
}

#[derive(Serialize)]
struct UpdateReport {
    chunks: usize,
    written: usize,
    removed: usize,
    had_record: bool,
    packs: usize,
    seconds: f32,
}

/// Updates a world folder exported earlier, rewriting only the chunks that changed.
#[tauri::command]
async fn update_world(
    app: tauri::AppHandle,
    state: State<'_, Shared>,
    path: String,
) -> Result<UpdateReport, String> {
    let state = state.inner().clone();
    background(move || {
        let start = std::time::Instant::now();
        let done = export_project(&state, &app, bedrock::Target::Update(PathBuf::from(path)))?;
        let update = done.finished.update.unwrap_or_default();
        Ok(UpdateReport {
            chunks: update.chunks,
            written: update.written,
            removed: update.removed,
            had_record: update.had_record,
            packs: done.report.packs,
            seconds: start.elapsed().as_secs_f32(),
        })
    })
    .await
}

#[tauri::command(async)]
fn game_modes() -> Vec<Mode> {
    vec![Mode::Creative, Mode::Survival, Mode::Adventure]
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // A project named on the command line opens at start.
    let mut session = Session::default();
    if let Some(path) = std::env::args_os().skip(1).map(PathBuf::from).find(|p| {
        p.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("bpaint"))
    }) {
        match Project::open(&path) {
            Ok(project) => session.project = Some(project),
            Err(e) => eprintln!("couldn't open {}: {e}", path.display()),
        }
    }
    let shared: Shared = Arc::new(Mutex::new(session));
    let for_setup = shared.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(shared)
        .setup(move |app| {
            use tauri::Manager;
            let dir = app.path().app_data_dir().ok().map(|d| d.join("brushes"));
            let pictures = load_pictures(dir.as_deref());
            let mut session = lock(&for_setup);
            session.pictures = pictures;
            session.brush_dir = dir;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            info,
            heightmap_info,
            new_from_heightmap,
            new_flat,
            landscape_preview,
            land_presets,
            new_generated,
            export_heightmap,
            open_project,
            open_world,
            save_project,
            set_settings,
            tile_image,
            height_at,
            heights,
            surface,
            cave_runs,
            palettes,
            paint_samples,
            trees,
            begin_stroke,
            dabs,
            paint_dabs,
            brushes,
            set_brush,
            add_brush,
            make_brush,
            save_brush_png,
            remove_brush,
            end_stroke,
            erode_preview,
            erode_finish,
            undo,
            redo,
            export_world,
            update_world,
            game_modes,
            import_structure,
            open_structure_editor,
            save_editor_file,
            download_textures,
            structure_from_editor,
            structures,
            remove_structure,
            placements,
            place_structure,
            update_placement,
            remove_placement,
            structure_top,
            structure_blocks,
            presets,
            save_preset,
            remove_preset,
            object_sets,
            add_object_set,
            update_object_set,
            remove_object_set,
            add_object_variants,
            packs,
            add_addon,
            remove_pack,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Bedrock Painter");
}
