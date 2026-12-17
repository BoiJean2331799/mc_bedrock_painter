//! Builds a world from a heightmap. Each pixel becomes one column; the middle of the image
//! lands on x = 0, z = 0. Chunks are built on every core at once.

use bedrock::world::{MAX_Y, MIN_Y, biomes};
use bedrock::{Chunk, GameMode, World};
use rayon::prelude::*;

use crate::heightmap::Heightmap;
use crate::surface::{Ground, Palette, Rules, build_column};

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
    pub lowest: i32,
    pub highest: i32,
    pub snow_line: i32,
    pub spawn: (i32, i32, i32),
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
        self
    }

    /// Share of all columns, as a whole percent.
    pub fn percent(&self, n: usize) -> usize {
        (n * 100 + self.columns / 2) / self.columns.max(1)
    }
}

/// A rectangle of columns to build: the block y of each column's top, in row order (x
/// first), with [`Grid::VOID`] for columns that stay empty.
#[derive(Clone, Debug)]
pub struct Grid {
    pub width: usize,
    pub height: usize,
    /// World x and z of the first column.
    pub x0: i32,
    pub z0: i32,
    pub heights: Vec<i32>,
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
        }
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
        Some((top, rules.ground(top, slope)))
    };

    let chunk_range = |start: i32, len: i32| (start >> 4)..=((start + len - 1) >> 4);
    let positions: Vec<(i32, i32)> = chunk_range(z0, h)
        .flat_map(|cz| chunk_range(x0, w).map(move |cx| (cx, cz)))
        .collect();
    let built: Vec<(i32, i32, Chunk, Report)> = positions
        .par_iter()
        .filter_map(|&(cx, cz)| {
            let mut chunk = Chunk::new();
            let mut report = Report::default();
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
                    report.add(ground);
                }
            }
            if report.columns == 0 {
                return None;
            }
            // One biome per chunk for now: ocean when mostly water, beach when mostly sand.
            let biome = if report.water * 2 > report.columns {
                biomes::OCEAN
            } else if report.beach * 2 > report.columns {
                biomes::BEACH
            } else {
                biomes::PLAINS
            };
            chunk.set_biome(biome);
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
}
