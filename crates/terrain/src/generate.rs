//! Builds a world from a heightmap. Each pixel becomes one column; the middle of the image
//! lands on x = 0, z = 0. Chunks are built on every core at once.

use bedrock::world::{MAX_Y, MIN_Y, biomes};
use bedrock::{Beyond, Block, Chunk, GameMode, World};
use rayon::prelude::*;

use crate::caves::{Amounts, Cave, CaveSettings, Fill};
use crate::heightmap::Heightmap;
use crate::paint::{self, BIOMES, Feature, SCATTER_REACH, TERRAINS, TREE_REACH};
use crate::resources::{self, ResourceSettings};
use crate::surface::{Ground, Palette, Rules, SOIL_DEPTH, build_column};

/// How a heightmap becomes terrain.
#[derive(Clone, Debug)]
pub struct Settings {
    pub name: String,
    /// The y of the lowest value in the image.
    pub min_y: i32,
    /// The y of the highest value in the image.
    pub max_y: i32,
    /// When true, image value 0 is `min_y` and the largest value the image type can hold
    /// (255 or 65,535) is `max_y`, so several images share one scale. When false, the
    /// image's own lowest and highest values are stretched to `min_y` and `max_y`.
    pub keep_range: bool,
    pub sea_level: i32,
    /// Ground at or above this y is snow. When unset, three quarters of the way from the
    /// sea to `max_y`.
    pub snow_line: Option<i32>,
    pub game_mode: GameMode,
    /// How painted caves are carved.
    pub caves: CaveSettings,
    /// What the game makes past the edge of the map.
    pub beyond: Beyond,
    /// Ores, other stone, deepslate and geodes under the ground.
    pub resources: ResourceSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: "Bedrock Painter world".into(),
            min_y: 30,
            max_y: 140,
            keep_range: false,
            sea_level: 62,
            snow_line: None,
            game_mode: GameMode::Creative,
            caves: CaveSettings::default(),
            beyond: Beyond::Void,
            resources: ResourceSettings::default(),
        }
    }
}

impl Settings {
    pub fn check(&self) -> Result<(), String> {
        if !(MIN_Y + 1..=MAX_Y).contains(&self.min_y) || !(MIN_Y + 1..=MAX_Y).contains(&self.max_y)
        {
            return Err(format!("heights must be between {} and {MAX_Y}", MIN_Y + 1));
        }
        if self.min_y >= self.max_y {
            return Err("the lowest height must be below the highest".into());
        }
        if !(MIN_Y + 1..MAX_Y).contains(&self.sea_level) {
            return Err(format!(
                "sea level must be between {} and {}",
                MIN_Y + 1,
                MAX_Y - 1
            ));
        }
        Ok(())
    }

    /// The snow line, worked out from the sea level and `max_y` when not set.
    pub fn resolved_snow_line(&self) -> i32 {
        self.snow_line
            .unwrap_or(self.sea_level + (self.max_y - self.sea_level) * 3 / 4)
    }

    /// The block y of every pixel, in row order. Heights are first kept to 1/256 of a
    /// block, as painter projects store them, then rounded with halves going up, so a
    /// heightmap builds the same world whether it goes through a project or not.
    pub fn heights(&self, map: &Heightmap) -> Vec<i32> {
        self.exact_heights(map)
            .par_iter()
            .map(|&y| to_block(to_steps(y)).clamp(MIN_Y + 1, MAX_Y))
            .collect()
    }

    /// The height of every pixel before rounding to whole blocks, in row order.
    pub fn exact_heights(&self, map: &Heightmap) -> Vec<f32> {
        let (lo, hi) = if self.keep_range {
            (0.0, map.max_value)
        } else {
            map.range()
        };
        let span = (hi - lo).max(f32::EPSILON);
        let blocks = (self.max_y - self.min_y) as f32;
        map.values()
            .par_iter()
            .map(|&v| self.min_y as f32 + (v - lo) / span * blocks)
            .collect()
    }
}

/// Steps per block in stored heights.
pub const HEIGHT_STEPS: i32 = 256;

/// A height in blocks as a whole number of steps.
pub fn to_steps(height: f32) -> i32 {
    (height * HEIGHT_STEPS as f32).round() as i32
}

/// A height in steps rounded to a whole block, halves going up.
pub fn to_block(steps: i32) -> i32 {
    (steps + HEIGHT_STEPS / 2).div_euclid(HEIGHT_STEPS)
}

/// What a generated world holds, for printing.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub columns: usize,
    pub water: usize,
    pub beach: usize,
    pub grass: usize,
    pub cliff: usize,
    pub snow: usize,
    /// Columns with a painted ground type.
    pub painted: usize,
    pub trees: usize,
    pub plants: usize,
    /// Scattered objects: stones, boulders, fallen logs, bushes and patches.
    pub scattered: usize,
    pub lowest: i32,
    pub highest: i32,
    pub snow_line: i32,
    pub spawn: (i32, i32, i32),
    /// Structures written over the terrain, and their blocks. Set by the caller that
    /// writes them; the terrain itself places none.
    pub structures: usize,
    pub structure_blocks: usize,
    /// Add-on packs written into the world. Set by the caller, like `structures`.
    pub packs: usize,
    /// The project's own trees and objects placed. Set by the caller, like `structures`.
    pub objects: usize,
    /// Blocks carved out by cave layers, and how many of them are lava.
    pub cave_blocks: usize,
    pub lava_blocks: usize,
    /// Of those, how many hold water.
    pub water_blocks: usize,
    /// Ore blocks placed under the ground, how many of them are diamonds, and geodes.
    pub ore_blocks: usize,
    pub diamonds: usize,
    pub geodes: usize,
}

impl Report {
    fn add(&mut self, ground: Ground) {
        self.columns += 1;
        match ground {
            Ground::DeepSeabed | Ground::Seabed => self.water += 1,
            Ground::Beach => self.beach += 1,
            Ground::Grass => self.grass += 1,
            Ground::Cliff => self.cliff += 1,
            Ground::Snow => self.snow += 1,
        }
    }

    fn merge(mut self, other: Report) -> Report {
        self.columns += other.columns;
        self.water += other.water;
        self.beach += other.beach;
        self.grass += other.grass;
        self.cliff += other.cliff;
        self.snow += other.snow;
        self.painted += other.painted;
        self.trees += other.trees;
        self.plants += other.plants;
        self.scattered += other.scattered;
        self.cave_blocks += other.cave_blocks;
        self.lava_blocks += other.lava_blocks;
        self.water_blocks += other.water_blocks;
        self.ore_blocks += other.ore_blocks;
        self.diamonds += other.diamonds;
        self.geodes += other.geodes;
        self
    }

    /// Share of all columns, as a whole percent.
    pub fn percent(&self, n: usize) -> usize {
        (n * 100 + self.columns / 2) / self.columns.max(1)
    }
}

/// A rectangle of columns to build: the block y of each column's top, in row order (x
/// first), with [`Grid::VOID`] for columns that stay empty, and any painted layers in the
/// same order (see [`paint`]). An empty layer means nothing is painted.
#[derive(Clone, Debug, Default)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
    /// World x and z of the first column.
    pub x0: i32,
    pub z0: i32,
    pub heights: Vec<i32>,
    /// Painted ground type of each column: 0 for none, else 1 + an index into [`TERRAINS`].
    pub terrain: Vec<u8>,
    /// Painted biome of each column: 0 for none, else 1 + an index into [`BIOMES`].
    pub biome: Vec<u8>,
    /// How thickly each tree kind or plants grow, 0 to 255 per column.
    pub features: Vec<(Feature, Vec<u8>)>,
    /// Top blocks of ground types beyond [`TERRAINS`], such as add-on blocks: painted value
    /// `TERRAINS.len() + 1 + i` puts `custom_tops[i]` on top and leaves the soil under it.
    pub custom_tops: Vec<Block>,
    /// How much of each kind of cave each column has, 0 to 255 (see [`crate::caves`]).
    pub caves: Vec<(Cave, Vec<u8>)>,
    /// How rich in resources each column is painted (see [`resources::richness`]).
    pub resources: Vec<u8>,
    /// Lakes above the sea: 0 for none, else the y of the water is [`LAKE_BASE`] plus this.
    pub lakes: Vec<u8>,
}

/// Lake water is kept as its height above this y, so lakes from y 64 to y 318 fit a byte.
pub const LAKE_BASE: i32 = 63;

impl Grid {
    /// A column with nothing in it.
    pub const VOID: i32 = i32::MIN;

    /// The middle of a heightmap on x = 0, z = 0.
    pub fn centred(width: usize, height: usize, heights: Vec<i32>) -> Self {
        assert_eq!(heights.len(), width * height, "one height per column");
        Grid {
            width,
            height,
            x0: -(width as i32 / 2),
            z0: -(height as i32 / 2),
            heights,
            ..Grid::default()
        }
    }

    fn index(&self, px: i32, pz: i32) -> Option<usize> {
        (px >= 0 && pz >= 0 && px < self.width as i32 && pz < self.height as i32)
            .then(|| pz as usize * self.width + px as usize)
    }

    /// The index of a column by its world x and z, `None` outside the grid.
    pub fn index_at(&self, x: i32, z: i32) -> Option<usize> {
        self.index(x - self.x0, z - self.z0)
    }

    /// The top block of a column by its world x and z; `None` outside the grid or for void.
    pub fn top_at(&self, x: i32, z: i32) -> Option<i32> {
        self.at(x - self.x0, z - self.z0)
    }

    /// The columns of the grid from world x `from` up to (not including) `to`, clipped to
    /// the grid, over its whole depth, with every painted layer cut the same way.
    pub fn columns(&self, from: i32, to: i32) -> Grid {
        let a = (from - self.x0).clamp(0, self.width as i32) as usize;
        let b = (to - self.x0).clamp(a as i32, self.width as i32) as usize;
        let cut = |layer: &Vec<u8>| -> Vec<u8> {
            if layer.is_empty() {
                return Vec::new();
            }
            layer
                .chunks(self.width)
                .flat_map(|row| row[a..b].iter().copied())
                .collect()
        };
        let heights: Vec<i32> = self
            .heights
            .chunks(self.width.max(1))
            .flat_map(|row| row[a..b].iter().copied())
            .collect();
        Grid {
            width: b - a,
            height: if b > a { self.height } else { 0 },
            x0: self.x0 + a as i32,
            z0: self.z0,
            heights: if b > a { heights } else { Vec::new() },
            terrain: cut(&self.terrain),
            biome: cut(&self.biome),
            features: self.features.iter().map(|(f, l)| (*f, cut(l))).collect(),
            custom_tops: self.custom_tops.clone(),
            caves: self.caves.iter().map(|(c, l)| (*c, cut(l))).collect(),
            resources: cut(&self.resources),
            lakes: cut(&self.lakes),
        }
    }

    /// A painted layer's value at a column, 0 outside the grid or when nothing is painted.
    fn value(layer: &[u8], i: Option<usize>) -> u8 {
        i.and_then(|i| layer.get(i).copied()).unwrap_or(0)
    }

    /// The top of a column, by position inside the grid; `None` outside it or for void.
    fn at(&self, px: i32, pz: i32) -> Option<i32> {
        if px < 0 || pz < 0 || px >= self.width as i32 || pz >= self.height as i32 {
            return None;
        }
        let h = self.heights[pz as usize * self.width + px as usize];
        (h != Self::VOID).then_some(h)
    }
}

/// Builds the world from a heightmap. The middle of the image lands on x = 0, z = 0.
pub fn generate(map: &Heightmap, settings: &Settings) -> Result<(World, Report), String> {
    settings.check()?;
    let grid = Grid::centred(map.width, map.height, settings.heights(map));
    generate_grid(&grid, settings)
}

/// Builds the world from a grid of column heights. Only `name`, `sea_level`, `snow_line`,
/// `game_mode` and `caves` of the settings are used; heights are already in blocks.
pub fn generate_grid(grid: &Grid, settings: &Settings) -> Result<(World, Report), String> {
    let area = Area::of(grid);
    let mut strip = build(grid, settings, None, area.centre())?;
    if strip.world.chunk_count() == 0 {
        return Err("there are no columns to build".into());
    }
    let mut total = Totals::default();
    total.take(&mut strip);
    let (spawn, report) = total.finish(settings)?;
    strip.world.spawn = Some(spawn);
    Ok((strip.world, report))
}

/// The map an export covers: the world x and z of its first column, and its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x0: i32,
    pub z0: i32,
    pub width: usize,
    pub height: usize,
}

impl Area {
    /// The area a grid covers.
    pub fn of(grid: &Grid) -> Area {
        Area {
            x0: grid.x0,
            z0: grid.z0,
            width: grid.width,
            height: grid.height,
        }
    }

    /// Where spawn is looked for from: x = 0, z = 0 when the area holds it, else its middle.
    fn centre(&self) -> (i32, i32) {
        let (w, h) = (self.width as i32, self.height as i32);
        if (self.x0..self.x0 + w).contains(&0) && (self.z0..self.z0 + h).contains(&0) {
            (0, 0)
        } else {
            (self.x0 + w / 2, self.z0 + h / 2)
        }
    }
}

/// About how many chunks one strip of a big export holds.
pub const STRIP_CHUNKS: usize = 4096;

/// Columns a strip's grid needs past each side of the strip: what a column's ground looks
/// at (its beach reach) plus what a tree reaches, with room to spare.
pub fn strip_margin(settings: &Settings) -> i32 {
    let rules = Rules::new(settings.sea_level, settings.resolved_snow_line());
    TREE_REACH + rules.beach_reach + 2
}

/// Builds the world a strip of chunk columns at a time, so the whole world never has to be
/// in memory: the size of a big export is then only limited by disk space. Strips run
/// along z, so each one holds few chunk x values; Bedrock's database keys start with the
/// chunk's x, so each strip's records land close together and writing stays fast.
///
/// `grid_for(from_x, to_x)` gives the columns of the area from world x `from_x` up to (not
/// including) `to_x`, over the area's whole depth; it may give more columns than asked.
/// `on_strip` gets each strip's world, the grid it was built from and its chunk x values;
/// the world holds those chunks only. Returns a world with no chunks but the name, game
/// mode and spawn, for `level.dat`, and the report of the whole world. The chunks come out
/// the same as [`generate_grid`] builds them. A strip holds about `strip_chunks` chunks, at
/// least one column of them; [`STRIP_CHUNKS`] suits an export.
pub fn generate_strips(
    area: Area,
    settings: &Settings,
    strip_chunks: usize,
    mut grid_for: impl FnMut(i32, i32) -> Result<Grid, String>,
    mut on_strip: impl FnMut(World, &Grid, std::ops::RangeInclusive<i32>) -> Result<(), String>,
) -> Result<(World, Report), String> {
    check_sea_level(settings)?;
    if area.width == 0 || area.height == 0 {
        return Err("there are no columns to build".into());
    }
    let margin = strip_margin(settings);
    let (w, h) = (area.width as i32, area.height as i32);
    let per_column = ((area.z0 + h - 1) >> 4) - (area.z0 >> 4) + 1;
    let columns_per_strip = (strip_chunks.min(i32::MAX as usize) as i32 / per_column).max(1);
    let (first, last) = (area.x0 >> 4, (area.x0 + w - 1) >> 4);
    let centre = area.centre();
    let mut total = Totals::default();
    let mut cx = first;
    while cx <= last {
        let end = (cx + columns_per_strip - 1).min(last);
        let from = (cx * 16 - margin).max(area.x0);
        let to = ((end + 1) * 16 + margin).min(area.x0 + w);
        let grid = grid_for(from, to)?;
        let mut strip = build(&grid, settings, Some(cx..=end), centre)?;
        total.take(&mut strip);
        on_strip(strip.world, &grid, cx..=end)?;
        cx = end + 1;
    }
    if total.report.columns == 0 {
        return Err("there are no columns to build".into());
    }
    let (spawn, report) = total.finish(settings)?;
    let mut top = World::new(&settings.name);
    top.game_mode = settings.game_mode;
    top.beyond = settings.beyond;
    top.sea_level = settings.sea_level;
    top.spawn = Some(spawn);
    Ok((top, report))
}

/// The best place for players to appear in a strip: dry land first, then the nearest to
/// the centre, then the first in row order (z, then x), wherever the strips were cut.
#[derive(Clone, Copy, Debug)]
struct SpawnPick {
    dry: bool,
    distance: i64,
    at: (i32, i32, i32),
}

impl SpawnPick {
    fn beats(&self, other: &Option<SpawnPick>) -> bool {
        match other {
            None => true,
            Some(o) => {
                let key = |p: &SpawnPick| (!p.dry, p.distance, p.at.2, p.at.0);
                key(self) < key(o)
            }
        }
    }
}

/// One strip, built.
struct Strip {
    world: World,
    report: Report,
    spawn: Option<SpawnPick>,
    /// Lowest and highest column top in the strip's own columns.
    range: Option<(i32, i32)>,
}

/// What the strips add up to.
#[derive(Default)]
struct Totals {
    report: Report,
    spawn: Option<SpawnPick>,
    range: Option<(i32, i32)>,
}

impl Totals {
    fn take(&mut self, strip: &mut Strip) {
        self.report = std::mem::take(&mut self.report).merge(std::mem::take(&mut strip.report));
        if let Some(pick) = strip.spawn.take()
            && pick.beats(&self.spawn)
        {
            self.spawn = Some(pick);
        }
        if let Some((lo, hi)) = strip.range {
            self.range = Some(match self.range {
                Some((a, b)) => (a.min(lo), b.max(hi)),
                None => (lo, hi),
            });
        }
    }

    fn finish(self, settings: &Settings) -> Result<((i32, i32, i32), Report), String> {
        let mut report = self.report;
        let (lo, hi) = self.range.unwrap_or((0, 0));
        report.lowest = lo.clamp(MIN_Y + 1, MAX_Y);
        report.highest = hi.clamp(MIN_Y + 1, MAX_Y);
        report.snow_line = settings.resolved_snow_line();
        let spawn = self.spawn.ok_or("there are no columns to build")?.at;
        report.spawn = spawn;
        Ok((spawn, report))
    }
}

fn check_sea_level(settings: &Settings) -> Result<(), String> {
    if !(MIN_Y + 1..MAX_Y).contains(&settings.sea_level) {
        return Err(format!(
            "sea level must be between {} and {}",
            MIN_Y + 1,
            MAX_Y - 1
        ));
    }
    Ok(())
}

/// Builds the chunks of `grid` whose x is in `strip` (all of them for `None`), and finds
/// the strip's spawn pick, nearest to `centre`, among the columns of those chunks.
fn build(
    grid: &Grid,
    settings: &Settings,
    strip: Option<std::ops::RangeInclusive<i32>>,
    centre: (i32, i32),
) -> Result<Strip, String> {
    check_sea_level(settings)?;
    let mut world = World::new(&settings.name);
    world.game_mode = settings.game_mode;
    world.beyond = settings.beyond;
    world.sea_level = settings.sea_level;
    let ids = Palette::register(&mut world);
    let resource_ids = settings
        .resources
        .any()
        .then(|| resources::Ids::register(&mut world));
    let rules = Rules::new(settings.sea_level, settings.resolved_snow_line());

    let (w, h) = (grid.width as i32, grid.height as i32);
    let (x0, z0) = (grid.x0, grid.z0);
    // The y the water comes up to over a column: the sea's, or a lake's above it.
    let water_at = |px: i32, pz: i32| -> i32 {
        let lake = Grid::value(&grid.lakes, grid.index(px, pz));
        if lake == 0 {
            settings.sea_level
        } else {
            settings.sea_level.max(LAKE_BASE + i32::from(lake))
        }
    };
    // Slope compares a column with its four neighbours; void and the grid's edge don't count.
    let ground_at = |px: i32, pz: i32| -> Option<(i32, Ground)> {
        let top = grid.at(px, pz)?.clamp(MIN_Y + 1, MAX_Y);
        let slope = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .filter_map(|(dx, dz)| grid.at(px + dx, pz + dz))
            .map(|n| (n.clamp(MIN_Y + 1, MAX_Y) - top).abs())
            .max()
            .unwrap_or(0);
        let level = water_at(px, pz);
        if top < level && level > settings.sea_level {
            // A lake bed, as deep under its water as a sea bed would be under the sea.
            return Some((
                top,
                rules.ground(settings.sea_level - (level - top), slope, false),
            ));
        }
        let near_water = rules.low(top)
            && rules.near_water(px, pz, |x, z| {
                grid.at(x, z).map(|t| t.clamp(MIN_Y + 1, MAX_Y))
            });
        Some((top, rules.ground(top, slope, near_water)))
    };

    let chunk_range = |start: i32, len: i32| (start >> 4)..=((start + len - 1) >> 4);
    let positions: Vec<(i32, i32)> = chunk_range(z0, h)
        .flat_map(|cz| chunk_range(x0, w).map(move |cx| (cx, cz)))
        .filter(|(cx, _)| strip.as_ref().is_none_or(|r| r.contains(cx)))
        .collect();
    let painted = paint::Blocks::register(&mut world);
    let custom: Vec<u16> = grid.custom_tops.iter().map(|b| world.id(b)).collect();
    let terrain_at = |px: i32, pz: i32| Grid::value(&grid.terrain, grid.index(px, pz));
    let trees: Vec<&(Feature, Vec<u8>)> =
        grid.features.iter().filter(|(f, _)| f.is_tree()).collect();
    let scattered: Vec<&(Feature, Vec<u8>)> = grid
        .features
        .iter()
        .filter(|(f, _)| f.is_scatter())
        .collect();
    let plants = grid
        .features
        .iter()
        .find(|(f, _)| *f == Feature::Plants)
        .map(|(_, d)| d.as_slice());
    // Caves: what each column has, and whether it or a neighbour is under the sea.
    let lava = world.id(&bedrock::blocks::lava());
    let water = world.id(&bedrock::blocks::water());
    let any_caves = !grid.caves.is_empty() || settings.caves.everywhere[..3].iter().any(|&e| e > 0);
    let cave_at = |px: i32, pz: i32, top: i32| -> (Amounts, bool) {
        let i = grid.index(px, pz);
        let mut painted = [0u8; 4];
        for (kind, layer) in &grid.caves {
            painted[Cave::ALL.iter().position(|k| k == kind).unwrap_or(0)] = Grid::value(layer, i);
        }
        let wet = top < water_at(px, pz)
            || [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dz)| {
                grid.at(px + dx, pz + dz)
                    .is_some_and(|t| t < water_at(px + dx, pz + dz))
            });
        (settings.caves.amounts(painted), wet)
    };
    // Whether a column's top is carved away, so no tree or plant stands on it.
    let opened = |px: i32, pz: i32, top: i32| {
        any_caves && {
            let (amounts, wet) = cave_at(px, pz, top);
            settings
                .caves
                .opens_top(px + x0, pz + z0, top, amounts, wet)
        }
    };
    let built: Vec<(i32, i32, Chunk, Report)> = positions
        .par_iter()
        .filter_map(|&(cx, cz)| {
            let mut chunk = Chunk::new();
            let mut report = Report::default();
            // Columns whose top grass or flowers may grow on, for plants below.
            let mut grassy = [false; 256];
            for lz in 0..16 {
                for lx in 0..16 {
                    let (px, pz) = (cx * 16 + lx - x0, cz * 16 + lz - z0);
                    let Some((top, ground)) = ground_at(px, pz) else {
                        continue;
                    };
                    build_column(
                        &mut chunk,
                        lx as usize,
                        lz as usize,
                        top,
                        ground,
                        &ids,
                        water_at(px, pz),
                    );
                    let t = terrain_at(px, pz);
                    let dry = top >= water_at(px, pz);
                    if let Some(kind) = (t as usize).checked_sub(1).filter(|&i| i < TERRAINS.len())
                    {
                        // The painted type replaces the top block and the soil under it.
                        let (top_id, under) = painted.terrains[kind];
                        chunk.fill_column(
                            lx as usize,
                            lz as usize,
                            top - SOIL_DEPTH,
                            top - 1,
                            under,
                        );
                        chunk.set(lx as usize, top, lz as usize, top_id);
                        report.painted += 1;
                        grassy[(lx + lz * 16) as usize] = dry && TERRAINS[kind].plants;
                    } else if let Some(&top_id) = (t as usize)
                        .checked_sub(1 + TERRAINS.len())
                        .and_then(|i| custom.get(i))
                    {
                        chunk.set(lx as usize, top, lz as usize, top_id);
                        report.painted += 1;
                    } else {
                        grassy[(lx + lz * 16) as usize] = ground == Ground::Grass;
                    }
                    report.add(ground);
                    if any_caves {
                        let (amounts, wet) = cave_at(px, pz, top);
                        let (ux, uz) = (lx as usize, lz as usize);
                        // Past the map's edge there is no ground, so no water next to it.
                        let lowest_around = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                            .iter()
                            .map(|(dx, dz)| grid.at(px + dx, pz + dz).unwrap_or(i32::MIN))
                            .min()
                            .unwrap_or(top);
                        settings.caves.carve_column(
                            cx * 16 + lx,
                            cz * 16 + lz,
                            top,
                            lowest_around,
                            amounts,
                            wet,
                            |y, fill| {
                                report.cave_blocks += 1;
                                match fill {
                                    Fill::Lava => {
                                        report.lava_blocks += 1;
                                        chunk.set(ux, y, uz, lava);
                                    }
                                    Fill::Water => {
                                        report.water_blocks += 1;
                                        chunk.set(ux, y, uz, water);
                                    }
                                    Fill::Air => chunk.set(ux, y, uz, 0),
                                }
                            },
                        );
                        if chunk.get(ux, top, uz) == 0 {
                            grassy[(lx + lz * 16) as usize] = false;
                        }
                    }
                }
            }
            if report.columns == 0 {
                return None;
            }
            if let Some(rids) = &resource_ids {
                let placed = resources::place(
                    &settings.resources,
                    settings.sea_level,
                    rids,
                    &mut chunk,
                    (cx, cz),
                    |x, z| grid.at(x - x0, z - z0).map(|t| t.clamp(MIN_Y + 1, MAX_Y)),
                    |x, z| Grid::value(&grid.resources, grid.index(x - x0, z - z0)),
                );
                report.ore_blocks += placed.ores;
                report.diamonds += placed.diamonds;
                report.geodes += placed.geodes;
            }
            // One automatic biome per chunk: ocean when mostly water, beach when mostly
            // sand. Painted columns get their own.
            let biome = if report.water * 2 > report.columns {
                biomes::OCEAN
            } else if report.beach * 2 > report.columns {
                biomes::BEACH
            } else {
                biomes::PLAINS
            };
            chunk.set_biome(biome);
            if !grid.biome.is_empty() {
                for lz in 0..16 {
                    for lx in 0..16 {
                        let i = grid.index(cx * 16 + lx - x0, cz * 16 + lz - z0);
                        if let Some(b) = (Grid::value(&grid.biome, i) as usize)
                            .checked_sub(1)
                            .and_then(|b| BIOMES.get(b))
                        {
                            chunk.set_column_biome(lx as usize, lz as usize, b.id);
                        }
                    }
                }
            }

            // Trees: every tree whose blocks can reach this chunk, in the same order in
            // every chunk, so trees that cross a chunk's edge come out the same on both sides.
            let (bx, bz) = (cx * 16, cz * 16);
            let in_chunk =
                |x: i32, z: i32| (bx..bx + 16).contains(&x) && (bz..bz + 16).contains(&z);
            for wz in bz - TREE_REACH..bz + 16 + TREE_REACH {
                for wx in bx - TREE_REACH..bx + 16 + TREE_REACH {
                    let (px, pz) = (wx - x0, wz - z0);
                    let i = grid.index(px, pz);
                    for (feature, density) in &trees {
                        if !paint::tree_at(*feature, wx, wz, Grid::value(density, i)) {
                            continue;
                        }
                        let Some((top, _)) = ground_at(px, pz) else {
                            continue;
                        };
                        if top < water_at(px, pz) || opened(px, pz, top) {
                            continue;
                        }
                        let (log, leaves) = painted.log_and_leaves(*feature);
                        if in_chunk(wx, wz) {
                            report.trees += 1;
                            // Trees stand on dirt, not grass.
                            let (lx, lz) = ((wx - bx) as usize, (wz - bz) as usize);
                            if chunk.get(lx, top, lz) == ids.grass {
                                chunk.set(lx, top, lz, painted.dirt);
                            }
                        }
                        for part in paint::tree_shape(*feature, wx, wz) {
                            let (x, z) = (wx + part.dx, wz + part.dz);
                            if !in_chunk(x, z) {
                                continue;
                            }
                            let (lx, lz, y) = ((x - bx) as usize, (z - bz) as usize, top + part.dy);
                            let here = chunk.get(lx, y, lz);
                            if part.log {
                                if here == 0 || painted.trees.iter().any(|t| t.1 == here) {
                                    chunk.set(lx, y, lz, log);
                                }
                                // A wide trunk on a slope: where its own column's ground is
                                // lower, the log goes on down to it, so no trunk floats.
                                if part.dy == 1
                                    && (part.dx, part.dz) != (0, 0)
                                    && let Some((own, _)) = ground_at(x - x0, z - z0)
                                {
                                    for y in (own + 1).max(settings.sea_level)..y {
                                        if chunk.get(lx, y, lz) == 0 {
                                            chunk.set(lx, y, lz, log);
                                        }
                                    }
                                }
                            } else if here == 0 {
                                chunk.set(lx, y, lz, leaves);
                            }
                        }
                        // One tree per column, the first kind in the list that grows there.
                        break;
                    }
                }
            }

            // Scattered objects: like trees, every one that can reach this chunk, in the same
            // order everywhere. They only go into air (and, for patches, the top ground
            // block), so they never cut into a tree or each other.
            for wz in bz - SCATTER_REACH..bz + 16 + SCATTER_REACH {
                for wx in bx - SCATTER_REACH..bx + 16 + SCATTER_REACH {
                    let (px, pz) = (wx - x0, wz - z0);
                    let i = grid.index(px, pz);
                    for (feature, density) in &scattered {
                        if !paint::scatter_at(*feature, wx, wz, Grid::value(density, i)) {
                            continue;
                        }
                        let Some((top, _)) = ground_at(px, pz) else {
                            continue;
                        };
                        if top < water_at(px, pz) || opened(px, pz, top) {
                            continue;
                        }
                        let lying = *feature == Feature::FallenLogs;
                        let mut placed = false;
                        for piece in paint::scatter_shape(*feature, wx, wz) {
                            let (x, z) = (wx + piece.dx, wz + piece.dz);
                            if !in_chunk(x, z) {
                                continue;
                            }
                            let Some((own, _)) = ground_at(x - x0, z - z0) else {
                                continue;
                            };
                            // Nothing goes under water or on a column opened by a cave.
                            if own < water_at(x - x0, z - z0) || opened(x - x0, z - z0, own) {
                                continue;
                            }
                            let (lx, lz) = ((x - bx) as usize, (z - bz) as usize);
                            let block = painted.stuff(piece.block);
                            if piece.dy == 0 {
                                // A patch takes the place of the ground's own top block.
                                if chunk.get(lx, own, lz) != 0 {
                                    chunk.set(lx, own, lz, block);
                                    placed = true;
                                }
                                continue;
                            }
                            // A patch's moss carpet sits on its own column's ground.
                            let base = if piece.block == paint::Stuff::MossCarpet && !lying {
                                own
                            } else {
                                top
                            };
                            // A log only lies where the ground is level with its middle.
                            if lying && own != top {
                                continue;
                            }
                            let y = base + piece.dy;
                            // Pieces come bottom up, so one with nothing under it would
                            // float: it is left out.
                            if chunk.get(lx, y, lz) != 0
                                || (piece.dy >= 2 && chunk.get(lx, y - 1, lz) == 0)
                            {
                                continue;
                            }
                            chunk.set(lx, y, lz, block);
                            placed = true;
                            // Where the ground drops away under a stone, the stone goes on
                            // down to it, so nothing floats.
                            if piece.dy == 1 && !lying {
                                for y in (own + 1).max(settings.sea_level)..y {
                                    if chunk.get(lx, y, lz) == 0 {
                                        chunk.set(lx, y, lz, block);
                                    }
                                }
                            }
                        }
                        if placed && in_chunk(wx, wz) {
                            report.scattered += 1;
                        }
                        // One object per column, the first kind in the list.
                        break;
                    }
                }
            }

            // Plants, on grassy dry columns where nothing stands yet.
            if let Some(density) = plants {
                for lz in 0..16 {
                    for lx in 0..16 {
                        let (wx, wz) = (bx + lx, bz + lz);
                        let i = grid.index(wx - x0, wz - z0);
                        if !grassy[(lx + lz * 16) as usize]
                            || !paint::plant_at(wx, wz, Grid::value(density, i))
                        {
                            continue;
                        }
                        let Some((top, _)) = ground_at(wx - x0, wz - z0) else {
                            continue;
                        };
                        let (ux, uz) = (lx as usize, lz as usize);
                        if chunk.get(ux, top + 1, uz) != 0 {
                            continue;
                        }
                        // No grass on a rocky patch.
                        let under = chunk.get(ux, top, uz);
                        if under != painted.stuff(paint::Stuff::MossBlock)
                            && painted.stuff.contains(&under)
                        {
                            continue;
                        }
                        let (lower, upper) = painted.plant(wx, wz);
                        match upper {
                            Some(u) if chunk.get(ux, top + 2, uz) == 0 => {
                                chunk.set(ux, top + 1, uz, lower);
                                chunk.set(ux, top + 2, uz, u);
                            }
                            Some(_) => continue,
                            None => chunk.set(ux, top + 1, uz, lower),
                        }
                        report.plants += 1;
                    }
                }
            }
            chunk.compact();
            Some((cx, cz, chunk, report))
        })
        .collect();
    let mut report = Report::default();
    for (cx, cz, chunk, part) in built {
        world.insert_chunk(cx, cz, chunk);
        report = report.merge(part);
    }

    // The strip's own columns of the grid: their lowest and highest tops, and the column
    // where players appear (dry land nearest the centre; any built column when there is
    // no dry land).
    let (px0, px1) = match &strip {
        Some(r) => (
            (r.start() * 16 - x0).max(0),
            ((r.end() + 1) * 16 - x0).min(w),
        ),
        None => (0, w),
    };
    let mut range: Option<(i32, i32)> = None;
    let mut spawn: Option<SpawnPick> = None;
    for pz in 0..h {
        for px in px0..px1 {
            let Some(top) = grid.at(px, pz) else {
                continue;
            };
            range = Some(match range {
                Some((lo, hi)) => (lo.min(top), hi.max(top)),
                None => (top, top),
            });
            let dry = matches!(
                ground_at(px, pz),
                Some((_, Ground::Grass | Ground::Beach | Ground::Snow))
            );
            let (x, z) = (px + x0, pz + z0);
            let distance = i64::from(x - centre.0).pow(2) + i64::from(z - centre.1).pow(2);
            let pick = SpawnPick {
                dry,
                distance,
                at: (x, 0, z),
            };
            if pick.beats(&spawn) {
                spawn = Some(pick);
            }
        }
    }
    if let Some(pick) = &mut spawn {
        let (x, _, z) = pick.at;
        pick.at.1 = world.top_y(x, z).unwrap_or(settings.sea_level) + 1;
    }
    Ok(Strip {
        world,
        report,
        spawn,
        range,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bedrock::blocks;

    /// A 64 x 64 cone: water at the edges, beach, grass, then a peak.
    fn cone() -> Heightmap {
        let mut values = Vec::new();
        for y in 0..64 {
            for x in 0..64 {
                let d = ((x as f32 - 31.5).powi(2) + (y as f32 - 31.5).powi(2)).sqrt();
                values.push((255.0 - d * 6.0).max(0.0));
            }
        }
        Heightmap::from_values(64, 64, 255.0, values)
    }

    #[test]
    fn heights_stretch_or_keep_the_range() {
        let map = Heightmap::from_values(3, 1, 255.0, vec![100.0, 150.0, 200.0]);
        let s = Settings::default();
        assert_eq!(s.heights(&map), vec![30, 85, 140]);
        let keep = Settings {
            keep_range: true,
            min_y: 0,
            max_y: 255,
            ..Settings::default()
        };
        assert_eq!(keep.heights(&map), vec![100, 150, 200]);
    }

    #[test]
    fn void_columns_stay_empty_and_empty_chunks_are_left_out() {
        // A 40 x 20 grid whose right half is void: 20 x 20 columns of land at y 70.
        let heights = (0..40 * 20)
            .map(|i| if i % 40 < 20 { 70 } else { Grid::VOID })
            .collect();
        let grid = Grid {
            width: 40,
            height: 20,
            x0: 0,
            z0: 0,
            heights,
            ..Grid::default()
        };
        let (world, report) = generate_grid(&grid, &Settings::default()).unwrap();
        assert_eq!(report.columns, 400);
        assert_eq!(world.top_y(19, 0), Some(70));
        assert_eq!(world.top_y(20, 0), None);
        // Chunks 0 and 1 across, 0 and 1 down; chunk x 2 (x 32 to 47) holds only void.
        assert_eq!(world.chunk_count(), 4);
        assert_eq!(report.spawn, (0, 71, 0), "x 0, z 0 is inside the grid");
        let all_void = Grid {
            heights: vec![Grid::VOID; 800],
            ..grid
        };
        assert!(generate_grid(&all_void, &Settings::default()).is_err());
    }

    #[test]
    fn bad_settings_are_refused() {
        let s = Settings {
            min_y: 100,
            max_y: 90,
            ..Settings::default()
        };
        assert!(generate(&cone(), &s).is_err());
    }

    #[test]
    fn a_cone_becomes_an_island() {
        let settings = Settings {
            max_y: 90,
            ..Settings::default()
        };
        let (world, report) = generate(&cone(), &settings).unwrap();
        assert_eq!(report.columns, 64 * 64);
        assert_eq!(world.chunk_count(), 16);
        assert!(
            report.water > 0 && report.beach > 0 && report.grass > 0,
            "{report:?}"
        );
        assert_eq!((report.lowest, report.highest), (30, 90));

        // The corner is under water, with a sea bed below it.
        let water = world.existing_id(&blocks::water()).unwrap();
        assert_eq!(world.get(-32, 62, -32), water);
        assert_eq!(world.get(-32, 63, -32), 0);
        // The peak is in the middle, and players spawn on land near it.
        let (sx, sy, sz) = report.spawn;
        assert!(sx.abs() <= 2 && sz.abs() <= 2, "{:?}", report.spawn);
        assert!(sy > 62);
        assert_eq!(world.top_y(sx, sz), Some(sy - 1));
    }

    #[test]
    fn low_land_is_beach_only_near_water() {
        // 48 x 48 of flat land at y 64, two above the sea at 62, with a pond in one corner.
        let (w, h) = (48usize, 48usize);
        let mut heights = vec![64; w * h];
        for z in 0..4 {
            for x in 0..4 {
                heights[z * w + x] = 58;
            }
        }
        let grid = Grid {
            width: w,
            height: h,
            x0: 0,
            z0: 0,
            heights,
            ..Grid::default()
        };
        let (mut world, _) = generate_grid(&grid, &Settings::default()).unwrap();
        let sand = world.id(&blocks::sand());
        let grass = world.id(&blocks::grass_block());
        let water = world.id(&blocks::water());
        assert_eq!(world.get(2, 62, 2), water, "the pond is full");
        assert_eq!(world.get(6, 64, 2), sand, "beach beside the pond");
        assert_eq!(world.get(30, 64, 30), grass, "grass far from water");
    }

    #[test]
    fn wide_trunks_reach_the_ground_on_slopes() {
        // A slope falling one block every column along x, full of dark oaks (2 x 2 trunks).
        let (w, h) = (48usize, 48usize);
        let grid = Grid {
            width: w,
            height: h,
            x0: 0,
            z0: 0,
            heights: (0..w * h).map(|i| 110 - (i % w) as i32).collect(),
            features: vec![(Feature::DarkOak, vec![255; w * h])],
            ..Grid::default()
        };
        let (mut world, report) = generate_grid(&grid, &Settings::default()).unwrap();
        assert!(report.trees > 5, "{report:?}");
        let log = paint::Blocks::register(&mut world)
            .log_and_leaves(Feature::DarkOak)
            .0;
        let mut checked = 0;
        for z in 0..h as i32 {
            for x in 0..w as i32 {
                let lowest = (60..130).find(|&y| world.get(x, y, z) == log);
                if let Some(y) = lowest {
                    assert_ne!(world.get(x, y - 1, z), 0, "log floating at {x} {y} {z}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 20);
    }

    #[test]
    fn scattered_objects_sit_on_the_ground_and_patches_replace_it() {
        // A slope rising one block every 4 columns, all of it painted with each kind in a
        // band of its own.
        let (w, h) = (96usize, 96usize);
        let grid = Grid {
            width: w,
            height: h,
            x0: 0,
            z0: 0,
            heights: (0..w * h).map(|i| 70 + (i % w) as i32 / 4).collect(),
            features: Feature::SCATTER
                .iter()
                .enumerate()
                .map(|(k, &f)| {
                    let band = (0..w * h)
                        .map(|i| if (i / w) / 16 == k { 255 } else { 0 })
                        .collect();
                    (f, band)
                })
                .collect(),
            ..Grid::default()
        };
        let (mut world, report) = generate_grid(&grid, &Settings::default()).unwrap();
        assert!(report.scattered > 40, "{report:?}");
        let ground = |x: i32| 70 + x / 4;
        let names = [
            "cobblestone",
            "stone",
            "andesite",
            "mossy_cobblestone",
            "moss_block",
            "gravel",
        ];
        let ids: Vec<u16> = names
            .iter()
            .map(|n| world.id(&bedrock::Block::new(n)))
            .collect();
        let (mut above, mut patched) = (0, 0);
        for z in 0..h as i32 {
            for x in 0..w as i32 {
                let g = ground(x);
                if ids.contains(&world.get(x, g, z)) && world.get(x, g, z) != ids[1] {
                    patched += 1;
                }
                for y in g + 1..g + 6 {
                    let b = world.get(x, y, z);
                    if b != 0 && ids[..4].contains(&b) {
                        above += 1;
                        assert_ne!(world.get(x, y - 1, z), 0, "rock floating at {x} {y} {z}");
                    }
                }
            }
        }
        assert!(above > 50 && patched > 20, "{above} {patched}");
    }

    #[test]
    fn painted_layers_reach_the_world() {
        // 64 x 64 of flat land at y 70, sea at 62. Left half painted red sand and desert,
        // right half full of oak trees and plants.
        let (w, h) = (64usize, 64usize);
        let mut grid = Grid {
            width: w,
            height: h,
            x0: 0,
            z0: 0,
            heights: vec![70; w * h],
            ..Grid::default()
        };
        let red_sand = TERRAINS.iter().position(|t| t.name == "Red sand").unwrap() as u8 + 1;
        let desert = BIOMES.iter().position(|b| b.name == "Desert").unwrap() as u8 + 1;
        grid.terrain = (0..w * h)
            .map(|i| if i % w < 32 { red_sand } else { 0 })
            .collect();
        grid.biome = (0..w * h)
            .map(|i| if i % w < 32 { desert } else { 0 })
            .collect();
        let right: Vec<u8> = (0..w * h)
            .map(|i| if i % w >= 32 { 255 } else { 0 })
            .collect();
        grid.features = vec![(Feature::Oak, right.clone()), (Feature::Plants, right)];
        let (mut world, report) = generate_grid(&grid, &Settings::default()).unwrap();
        assert_eq!(report.painted, 32 * 64);
        assert!(report.trees > 20 && report.trees < 120, "{report:?}");
        assert!(report.plants > 300, "{report:?}");

        let sand = world.id(&bedrock::Block::new("red_sand"));
        assert_eq!(world.get(5, 70, 5), sand);
        assert_eq!(world.get(5, 68, 5), sand, "the soil under it too");
        assert_eq!(world.get(5, 71, 5), 0, "no plants on sand");
        let grass = world.id(&blocks::grass_block());
        assert_eq!(world.get(40, 70, 40), grass);

        // Biomes: chunk 0 is desert everywhere, chunk 2 (x 32 to 47) is plains.
        let biomes = World::read_biomes(&world.data3d_of(0, 0).unwrap()).unwrap();
        assert!(biomes.iter().all(|&b| b == 2), "{biomes:?}");
        let plains = World::read_biomes(&world.data3d_of(2, 0).unwrap()).unwrap();
        assert!(plains.iter().all(|&b| b == 1));

        // Every trunk stands on dirt; logs and leaves exist on the right only.
        let log =
            world
                .id(&bedrock::Block::new("oak_log")
                    .with("pillar_axis", bedrock::nbt::Tag::string("y")));
        let dirt = world.id(&blocks::dirt());
        let mut trunks = 0;
        for z in 0..64 {
            for x in 0..64 {
                if world.get(x, 71, z) == log {
                    trunks += 1;
                    assert!(x >= 32);
                    assert_eq!(world.get(x, 70, z), dirt);
                }
            }
        }
        assert_eq!(trunks, report.trees);
    }

    #[test]
    fn trees_across_a_chunk_edge_are_whole() {
        // A strip one tree wide at x 16, the chunk edge, so its crown spans two chunks.
        let (w, h) = (48usize, 48usize);
        let mut density = vec![0u8; w * h];
        let mut origin = None;
        'find: for z in 6..42 {
            for x in 15..18 {
                if paint::tree_at(Feature::Oak, x, z, 255) {
                    density[z as usize * w + x as usize] = 255;
                    origin = Some((x, z));
                    break 'find;
                }
            }
        }
        let (ox, oz) = origin.expect("a tree somewhere along x 15 to 17");
        let grid = Grid {
            width: w,
            height: h,
            x0: 0,
            z0: 0,
            heights: vec![70; w * h],
            features: vec![(Feature::Oak, density)],
            ..Grid::default()
        };
        let (mut world, _) = generate_grid(&grid, &Settings::default()).unwrap();
        let leaves = world.id(&bedrock::Block::new("oak_leaves")
            .with("persistent_bit", bedrock::nbt::Tag::bool(false))
            .with("update_bit", bedrock::nbt::Tag::bool(false)));
        for part in paint::tree_shape(Feature::Oak, ox, oz) {
            let id = world.get(ox + part.dx, 70 + part.dy, oz + part.dz);
            assert_ne!(id, 0, "{part:?}");
            if !part.log {
                assert_eq!(id, leaves, "{part:?}");
            }
        }
        let xs: Vec<i32> = paint::tree_shape(Feature::Oak, ox, oz)
            .iter()
            .map(|p| ox + p.dx)
            .collect();
        assert!(
            xs.iter().any(|&x| x < 16) && xs.iter().any(|&x| x >= 16),
            "the crown spans chunks 0 and 1"
        );
    }
    /// A busy 150 x 170 map that doesn't line up with chunks: an island with sea, beaches
    /// and snow, painted ground, biomes, trees, plants and caves.
    fn busy_grid() -> Grid {
        let (w, h) = (150usize, 170usize);
        let mut heights = Vec::with_capacity(w * h);
        for z in 0..h {
            for x in 0..w {
                let d = ((x as f32 - 70.0).powi(2) + (z as f32 - 90.0).powi(2)).sqrt();
                let top = (130.0 - d * 1.1) as i32;
                heights.push(if x < 3 && z < 3 {
                    Grid::VOID
                } else {
                    top.max(20)
                });
            }
        }
        let layer = |f: &dyn Fn(usize, usize) -> u8| -> Vec<u8> {
            (0..w * h).map(|i| f(i % w, i / w)).collect()
        };
        let red_sand = TERRAINS.iter().position(|t| t.name == "Red sand").unwrap() as u8 + 1;
        let desert = BIOMES.iter().position(|b| b.name == "Desert").unwrap() as u8 + 1;
        Grid {
            width: w,
            height: h,
            x0: -37,
            z0: -53,
            heights,
            terrain: layer(&|x, z| {
                if (x / 20 + z / 20) % 3 == 0 {
                    red_sand
                } else {
                    0
                }
            }),
            biome: layer(&|x, _| if x > 100 { desert } else { 0 }),
            features: vec![
                (Feature::Oak, layer(&|x, _| if x < 75 { 200 } else { 0 })),
                (
                    Feature::Plants,
                    layer(&|_, z| if z % 7 < 4 { 255 } else { 0 }),
                ),
            ],
            custom_tops: Vec::new(),
            caves: vec![(Cave::ALL[0], layer(&|_, z| if z > 60 { 255 } else { 0 }))],
            resources: layer(&|x, _| if x > 90 { 255 } else { 0 }),
            lakes: Vec::new(),
        }
    }

    #[test]
    fn a_world_built_in_strips_is_the_same_as_in_one_piece() {
        let grid = busy_grid();
        let mut settings = Settings::default();
        settings.caves.everywhere = [0, 40, 0, 0];
        let (whole, report) = generate_grid(&grid, &settings).unwrap();
        assert!(report.trees > 10 && report.plants > 100 && report.cave_blocks > 1000);
        assert!(report.ore_blocks > 1000, "{report:?}");
        assert!(report.water > 0 && report.beach > 0, "{report:?}");

        for strip_chunks in [1, 25, 100_000] {
            let mut hashes = std::collections::BTreeMap::new();
            let mut strips = 0;
            let (top, strip_report) = generate_strips(
                Area::of(&grid),
                &settings,
                strip_chunks,
                |from, to| Ok(grid.columns(from, to)),
                |world, _, strip| {
                    assert!(
                        world
                            .chunk_hashes()
                            .keys()
                            .all(|(cx, _)| strip.contains(cx))
                    );
                    hashes.extend(world.chunk_hashes());
                    strips += 1;
                    Ok(())
                },
            )
            .unwrap();
            assert_eq!(
                hashes,
                whole.chunk_hashes(),
                "{strip_chunks} chunks a strip"
            );
            assert_eq!(format!("{strip_report:?}"), format!("{report:?}"));
            assert_eq!(top.spawn, whole.spawn);
            assert_eq!(top.chunk_count(), 0);
            if strip_chunks == 1 {
                assert_eq!(strips, 11, "one strip per column of chunks");
            }
        }
    }

    #[test]
    fn grid_columns_cut_every_layer() {
        let grid = busy_grid();
        let part = grid.columns(-10, 5);
        assert_eq!((part.x0, part.width, part.height), (-10, 15, 170));
        assert_eq!(part.top_at(3, 40), grid.top_at(3, 40));
        assert_eq!(part.heights.len(), part.terrain.len());
        assert_eq!(part.features[1].1.len(), 15 * 170);
        assert_eq!(
            part.index_at(-10, 7).map(|i| part.biome[i]),
            grid.index_at(-10, 7).map(|i| grid.biome[i])
        );
        let clipped = grid.columns(-100, -35);
        assert_eq!((clipped.x0, clipped.width), (-37, 2));
        assert_eq!(grid.columns(500, 600).width, 0);
    }
}
