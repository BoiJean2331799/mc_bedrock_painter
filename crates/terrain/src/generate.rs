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

    fn snow_line(&self) -> i32 {
        self.snow_line
            .unwrap_or(self.sea_level + (self.max_y - self.sea_level) * 3 / 4)
    }

    /// The block y of every pixel, in row order.
    pub fn heights(&self, map: &Heightmap) -> Vec<i32> {
        let (lo, hi) = if self.keep_range {
            (0.0, map.max_value)
        } else {
            map.range()
        };
        let span = (hi - lo).max(f32::EPSILON);
        let blocks = (self.max_y - self.min_y) as f32;
        map.values()
            .par_iter()
            .map(|&v| {
                let y = self.min_y as f32 + (v - lo) / span * blocks;
                (y.round() as i32).clamp(MIN_Y + 1, MAX_Y)
            })
            .collect()
    }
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

/// Builds the world. The image's top-left pixel is at the most negative x and z.
pub fn generate(map: &Heightmap, settings: &Settings) -> Result<(World, Report), String> {
    settings.check()?;
    let mut world = World::new(&settings.name);
    world.game_mode = settings.game_mode;
    let ids = Palette::register(&mut world);
    let rules = Rules::new(settings.sea_level, settings.snow_line());
    let heights = settings.heights(map);

    let (w, h) = (map.width as i32, map.height as i32);
    let (x0, z0) = (-(w / 2), -(h / 2));
    let height_at = |px: i32, pz: i32| -> i32 {
        heights[(pz.clamp(0, h - 1) * w + px.clamp(0, w - 1)) as usize]
    };
    let ground_at = |px: i32, pz: i32| -> (i32, Ground) {
        let top = height_at(px, pz);
        let slope = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .map(|(dx, dz)| (height_at(px + dx, pz + dz) - top).abs())
            .max()
            .unwrap_or(0);
        (top, rules.ground(top, slope))
    };

    let chunk_range = |start: i32, len: i32| (start >> 4)..=((start + len - 1) >> 4);
    let positions: Vec<(i32, i32)> = chunk_range(z0, h)
        .flat_map(|cz| chunk_range(x0, w).map(move |cx| (cx, cz)))
        .collect();
    let built: Vec<(i32, i32, Chunk, Report)> = positions
        .par_iter()
        .map(|&(cx, cz)| {
            let mut chunk = Chunk::new();
            let mut report = Report::default();
            for lz in 0..16 {
                for lx in 0..16 {
                    let (px, pz) = (cx * 16 + lx - x0, cz * 16 + lz - z0);
                    if px < 0 || pz < 0 || px >= w || pz >= h {
                        continue;
                    }
                    let (top, ground) = ground_at(px, pz);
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
            (cx, cz, chunk, report)
        })
        .collect();

    let mut report = Report::default();
    for (cx, cz, chunk, part) in built {
        world.insert_chunk(cx, cz, chunk);
        report = report.merge(part);
    }
    report.lowest = heights.iter().copied().min().unwrap_or(0);
    report.highest = heights.iter().copied().max().unwrap_or(0);
    report.snow_line = rules.snow_line;

    // Spawn on dry land nearest the middle; the middle itself when the map is all water.
    let (cx, cz) = (w / 2, h / 2);
    let spawn_pixel = (0..h)
        .flat_map(|pz| (0..w).map(move |px| (px, pz)))
        .filter(|&(px, pz)| {
            matches!(
                ground_at(px, pz).1,
                Ground::Grass | Ground::Beach | Ground::Snow
            )
        })
        .min_by_key(|&(px, pz)| (px - cx).pow(2) + (pz - cz).pow(2))
        .unwrap_or((cx, cz));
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
