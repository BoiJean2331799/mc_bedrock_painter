//! Builds a world from a heightmap. Each pixel becomes one column; the middle of the image
//! lands on x = 0, z = 0. Chunks are built on every core at once.

use bedrock::world::{MAX_Y, MIN_Y, biomes};
use bedrock::{Block, Chunk, GameMode, World};
use rayon::prelude::*;

use crate::caves::{Amounts, Cave, CaveSettings, Fill};
use crate::heightmap::Heightmap;
use crate::paint::{self, BIOMES, Feature, TERRAINS, TREE_REACH};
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
    /// Blocks carved out by cave layers, and how many of them are lava.
    pub cave_blocks: usize,
    pub lava_blocks: usize,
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
        self.cave_blocks += other.cave_blocks;
        self.lava_blocks += other.lava_blocks;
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
}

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

/// Builds the world from a grid of column heights. Only `name`, `sea_level`, `snow_line`
/// and `game_mode` of the settings are used; heights are already in blocks.
pub fn generate_grid(grid: &Grid, settings: &Settings) -> Result<(World, Report), String> {
    if !(MIN_Y + 1..MAX_Y).contains(&settings.sea_level) {
        return Err(format!(
            "sea level must be between {} and {}",
            MIN_Y + 1,
            MAX_Y - 1
        ));
    }
    let mut world = World::new(&settings.name);
    world.game_mode = settings.game_mode;
    let ids = Palette::register(&mut world);
    let rules = Rules::new(settings.sea_level, settings.resolved_snow_line());

    let (w, h) = (grid.width as i32, grid.height as i32);
    let (x0, z0) = (grid.x0, grid.z0);
    // Slope compares a column with its four neighbours; void and the grid's edge don't count.
    let ground_at = |px: i32, pz: i32| -> Option<(i32, Ground)> {
        let top = grid.at(px, pz)?.clamp(MIN_Y + 1, MAX_Y);
        let slope = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .filter_map(|(dx, dz)| grid.at(px + dx, pz + dz))
            .map(|n| (n.clamp(MIN_Y + 1, MAX_Y) - top).abs())
            .max()
            .unwrap_or(0);
        let near_water = rules.low(top)
            && rules.near_water(px, pz, |x, z| {
                grid.at(x, z).map(|t| t.clamp(MIN_Y + 1, MAX_Y))
            });
        Some((top, rules.ground(top, slope, near_water)))
    };

    let chunk_range = |start: i32, len: i32| (start >> 4)..=((start + len - 1) >> 4);
    let positions: Vec<(i32, i32)> = chunk_range(z0, h)
        .flat_map(|cz| chunk_range(x0, w).map(move |cx| (cx, cz)))
        .collect();
    let painted = paint::Blocks::register(&mut world);
    let custom: Vec<u16> = grid.custom_tops.iter().map(|b| world.id(b)).collect();
    let terrain_at = |px: i32, pz: i32| Grid::value(&grid.terrain, grid.index(px, pz));
    let trees: Vec<&(Feature, Vec<u8>)> = grid
        .features
        .iter()
        .filter(|(f, _)| *f != Feature::Plants)
        .collect();
    let plants = grid
        .features
        .iter()
        .find(|(f, _)| *f == Feature::Plants)
        .map(|(_, d)| d.as_slice());
    // Caves: what each column has, and whether it or a neighbour is under the sea.
    let lava = world.id(&bedrock::blocks::lava());
    let any_caves = !grid.caves.is_empty() || settings.caves.everywhere[..3].iter().any(|&e| e > 0);
    let cave_at = |px: i32, pz: i32, top: i32| -> (Amounts, bool) {
        let i = grid.index(px, pz);
        let mut painted = [0u8; 4];
        for (kind, layer) in &grid.caves {
            painted[Cave::ALL.iter().position(|k| k == kind).unwrap_or(0)] = Grid::value(layer, i);
        }
        let wet = top < settings.sea_level
            || [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|(dx, dz)| {
                grid.at(px + dx, pz + dz)
                    .is_some_and(|t| t < settings.sea_level)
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
                        settings.sea_level,
                    );
                    let t = terrain_at(px, pz);
                    let dry = top >= settings.sea_level;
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
                        settings.caves.carve_column(
                            cx * 16 + lx,
                            cz * 16 + lz,
                            top,
                            amounts,
                            wet,
                            |y, fill| {
                                report.cave_blocks += 1;
                                if fill == Fill::Lava {
                                    report.lava_blocks += 1;
                                    chunk.set(ux, y, uz, lava);
                                } else {
                                    chunk.set(ux, y, uz, 0);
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
                        if top < settings.sea_level || opened(px, pz, top) {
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
    if built.is_empty() {
        return Err("there are no columns to build".into());
    }

    let mut report = Report::default();
    for (cx, cz, chunk, part) in built {
        world.insert_chunk(cx, cz, chunk);
        report = report.merge(part);
    }
    let tops = grid.heights.iter().filter(|&&y| y != Grid::VOID);
    report.lowest = tops
        .clone()
        .copied()
        .min()
        .unwrap_or(0)
        .clamp(MIN_Y + 1, MAX_Y);
    report.highest = tops.copied().max().unwrap_or(0).clamp(MIN_Y + 1, MAX_Y);
    report.snow_line = rules.snow_line;

    // Spawn on dry land nearest the world's centre of x = 0, z = 0 when it is inside the
    // grid, else the grid's middle; any built column when there is no dry land.
    let (cx, cz) = if (x0..x0 + w).contains(&0) && (z0..z0 + h).contains(&0) {
        (-x0, -z0)
    } else {
        (w / 2, h / 2)
    };
    let columns = || (0..h).flat_map(|pz| (0..w).map(move |px| (px, pz)));
    let nearest = |pixels: &mut dyn Iterator<Item = (i32, i32)>| {
        pixels.min_by_key(|&(px, pz)| (px - cx).pow(2) + (pz - cz).pow(2))
    };
    let spawn_pixel = nearest(&mut columns().filter(|&(px, pz)| {
        matches!(
            ground_at(px, pz),
            Some((_, Ground::Grass | Ground::Beach | Ground::Snow))
        )
    }))
    .or_else(|| nearest(&mut columns().filter(|&(px, pz)| grid.at(px, pz).is_some())))
    .expect("at least one column was built");
    let (sx, sz) = (spawn_pixel.0 + x0, spawn_pixel.1 + z0);
    let sy = world.top_y(sx, sz).unwrap_or(settings.sea_level) + 1;
    world.spawn = Some((sx, sy, sz));
    report.spawn = (sx, sy, sz);
    Ok((world, report))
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
}
