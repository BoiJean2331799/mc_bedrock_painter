//! What a new made-up map starts with: ready-made settings for kinds of place, and the
//! painting done on the land once it is made (sandy beaches, forests on the lower hills,
//! stone on cliffs and snow on the peaks).

use terrain::landscape::{Kind, Landscape, Place, patches};
use terrain::paint::{BIOMES, Feature, TERRAINS};

use crate::{Project, Result, paint};

/// Painting done on a new map, each amount 0 (none) to 1 (lots).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AutoPaint {
    pub on: bool,
    /// How far sand reaches up from the water.
    pub sand: f32,
    /// How much of the lower hills is forest.
    pub forests: f32,
    /// How much bare stone shows on slopes and high ground.
    pub cliffs: f32,
    /// How far down the mountains snow comes.
    pub snow: f32,
    /// Dry land, like badlands: red sand and terracotta in place of grass, sand and
    /// stone, and acacia in place of forests.
    #[serde(default)]
    pub dry: bool,
}

impl Default for AutoPaint {
    fn default() -> Self {
        AutoPaint {
            on: true,
            sand: 0.4,
            forests: 0.5,
            cliffs: 0.4,
            snow: 0.5,
            dry: false,
        }
    }
}

impl AutoPaint {
    pub const OFF: AutoPaint = AutoPaint {
        on: false,
        sand: 0.0,
        forests: 0.0,
        cliffs: 0.0,
        snow: 0.5,
        dry: false,
    };

    /// The y snow starts at for this landscape: at 0.5 the usual line, three quarters of
    /// the way from the sea to the top; at 0 above the highest peak.
    pub fn snow_line(&self, land: &Landscape) -> i32 {
        let share = 0.35 + 0.8 * (1.0 - self.snow.clamp(0.0, 1.0));
        land.sea_level + ((land.max_y - land.sea_level) as f32 * share).round() as i32
    }

    /// How many blocks from water sand reaches; 0 for no painted sand.
    fn sand_reach(&self) -> i32 {
        if !self.on || self.sand <= 0.0 {
            0
        } else {
            (2.0 + 10.0 * self.sand.clamp(0.0, 1.0)).round() as i32
        }
    }

    /// Rows of land past a band that painting it needs to look at.
    pub(crate) fn margin(&self) -> usize {
        self.sand_reach().max(1) as usize + 1
    }
}

/// A ready-made new map: its id, the name shown, and what it sets.
pub struct LandPreset {
    pub id: &'static str,
    pub name: &'static str,
    pub land: Landscape,
    pub paint: AutoPaint,
}

/// The ready-made kinds of place for a new map. Each starts from the defaults, so the
/// map's size, seed and heights stay the user's.
pub fn land_presets() -> Vec<LandPreset> {
    let d = Landscape::default;
    let p = AutoPaint::default;
    vec![
        LandPreset {
            id: "archipelago",
            name: "Archipelago",
            land: Landscape {
                kind: Kind::Islands,
                big_islands: 2,
                medium_islands: 10,
                small_islands: 40,
                spread: 0.8,
                coast: 0.5,
                beach: 0.5,
                sea_floor: 0.25,
                mountains: 0.45,
                ..d()
            },
            paint: AutoPaint { sand: 0.6, ..p() },
        },
        LandPreset {
            id: "atoll",
            name: "Tropical atoll",
            land: Landscape {
                kind: Kind::Atoll,
                big_islands: 1,
                medium_islands: 3,
                small_islands: 20,
                spread: 0.5,
                coast: 0.3,
                beach: 0.85,
                sea_floor: 0.15,
                mountains: 0.1,
                roughness: 0.3,
                ..d()
            },
            paint: AutoPaint {
                sand: 0.9,
                forests: 0.35,
                cliffs: 0.1,
                snow: 0.0,
                ..p()
            },
        },
        LandPreset {
            id: "fjords",
            name: "Fjord coast",
            land: Landscape {
                kind: Kind::Continent,
                land: 0.55,
                coast: 0.95,
                beach: 0.05,
                sea_floor: 0.9,
                mountains: 0.85,
                mountain_shape: 0.65,
                place: Place::Coast,
                valleys: 0.85,
                flat: 0.2,
                ..d()
            },
            paint: AutoPaint {
                sand: 0.1,
                forests: 0.6,
                cliffs: 0.5,
                snow: 0.7,
                ..p()
            },
        },
        LandPreset {
            id: "alpine",
            name: "Alpine lakes",
            land: Landscape {
                kind: Kind::Mountains,
                lakes: 0.8,
                lake_size: 0.5,
                rivers: 0.3,
                mountains: 0.9,
                mountain_shape: 0.75,
                valleys: 0.7,
                flat: 0.35,
                ..d()
            },
            paint: AutoPaint {
                sand: 0.15,
                forests: 0.7,
                cliffs: 0.6,
                snow: 0.6,
                ..p()
            },
        },
        LandPreset {
            id: "volcano",
            name: "Volcanic island",
            land: Landscape {
                kind: Kind::Volcano,
                big_islands: 1,
                medium_islands: 1,
                small_islands: 5,
                spread: 0.4,
                coast: 0.45,
                beach: 0.2,
                sea_floor: 0.8,
                mountains: 0.9,
                ..d()
            },
            paint: AutoPaint {
                sand: 0.3,
                forests: 0.45,
                cliffs: 0.8,
                snow: 0.3,
                ..p()
            },
        },
        LandPreset {
            id: "river-plains",
            name: "River plains",
            land: Landscape {
                kind: Kind::Continent,
                land: 0.7,
                mountains: 0.2,
                flat: 0.9,
                rivers: 0.8,
                river_width: 0.6,
                lakes: 0.3,
                roughness: 0.3,
                ..d()
            },
            paint: AutoPaint {
                sand: 0.3,
                forests: 0.4,
                cliffs: 0.1,
                snow: 0.3,
                ..p()
            },
        },
        LandPreset {
            id: "mesas",
            name: "Badlands mesas",
            land: Landscape {
                kind: Kind::Hills,
                plateaus: 0.9,
                flat: 0.7,
                mountains: 0.3,
                roughness: 0.4,
                rivers: 0.2,
                ..d()
            },
            paint: AutoPaint {
                sand: 0.5,
                forests: 0.1,
                cliffs: 0.5,
                snow: 0.0,
                dry: true,
                ..p()
            },
        },
    ]
}

/// A ground type's layer value, by its name.
fn ground(name: &str) -> u8 {
    TERRAINS
        .iter()
        .position(|t| t.name == name)
        .map_or(0, |i| i as u8 + 1)
}

/// Paints one band of a new map's rows. `heights` and `water` cover rows `from` up to
/// `from + heights.len() / width`; the band is rows `first` to `first + count`. Columns
/// are placed with their corner at (`x0`, `z0`).
#[allow(clippy::too_many_arguments, clippy::needless_range_loop)]
pub(crate) fn paint_band(
    project: &mut Project,
    land: &Landscape,
    auto: &AutoPaint,
    (x0, z0): (i32, i32),
    from: usize,
    heights: &[f32],
    water: &[Option<i32>],
    (first, count): (usize, usize),
) -> Result<()> {
    if !auto.on {
        return Ok(());
    }
    let w = land.width;
    let rows = heights.len() / w;
    let top = |px: usize, row: usize| heights[row * w + px].round() as i32;
    let level = |px: usize, row: usize| water[row * w + px].unwrap_or(land.sea_level);
    let wet = |px: usize, row: usize| top(px, row) < level(px, row);
    let reach = auto.sand_reach();
    // Each row's distance along it to the nearest water, capped past the reach.
    let cap = reach + 1;
    let along: Vec<Vec<i32>> = (0..rows)
        .map(|row| {
            let mut d = vec![cap; w];
            let mut last = cap;
            for (px, d) in d.iter_mut().enumerate() {
                last = if wet(px, row) { 0 } else { (last + 1).min(cap) };
                *d = last;
            }
            last = cap;
            for (px, d) in d.iter_mut().enumerate().rev() {
                last = if wet(px, row) { 0 } else { (last + 1).min(cap) };
                *d = (*d).min(last);
            }
            d
        })
        .collect();
    let snow_line = auto.snow_line(land);
    let sea = land.sea_level;
    let woods_top = sea + ((snow_line - sea) as f32 * 0.55) as i32;
    let spruce_from = sea + ((snow_line - sea) as f32 * 0.28) as i32;
    let rock_from = sea + ((snow_line - sea) as f32 * 0.6) as i32;
    let (sand, stone, andesite, gravel, bare) = if auto.dry {
        let clay = ground("Terracotta");
        (
            ground("Red sand"),
            clay,
            clay,
            ground("Coarse dirt"),
            ground("Red sand"),
        )
    } else {
        (
            ground("Sand"),
            ground("Stone"),
            ground("Andesite"),
            ground("Gravel"),
            0,
        )
    };
    let ground_layer = project.add_layer(paint::TERRAIN_LAYER);
    let badlands = auto.dry.then(|| {
        let value = BIOMES
            .iter()
            .position(|b| b.name == "Badlands")
            .map_or(0, |i| i + 1);
        (project.add_layer(paint::BIOME_LAYER), value as u8)
    });
    let mut trees = if auto.dry {
        [Feature::Acacia; 3]
    } else {
        [Feature::Oak, Feature::Birch, Feature::Spruce]
    }
    .map(|f| (f, None));
    let seed = land.seed;
    for row in (first - from)..(first - from + count) {
        for px in 0..w {
            let h = top(px, row);
            if wet(px, row) {
                continue;
            }
            let (x, z) = (x0 + px as i32, z0 + (from + row) as i32);
            let (fx, fz) = (px as f32, (from + row) as f32);
            if let Some((id, value)) = badlands {
                project.set_layer(x, z, id, value)?;
            }
            // Dry land is bare red sand, with patches of coarse dirt, wherever nothing
            // else is painted below.
            if bare > 0 {
                let patch = patches(fx, fz, 30.0, seed ^ 0xd1);
                project.set_layer(x, z, ground_layer, if patch > 0.5 { gravel } else { bare })?;
            }
            let slope = [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)]
                .iter()
                .filter_map(|&(dx, dz)| {
                    let (nx, nz) = (px as i32 + dx, row as i32 + dz);
                    (nx >= 0 && nz >= 0 && (nx as usize) < w && (nz as usize) < rows)
                        .then(|| (top(nx as usize, nz as usize) - h).abs())
                })
                .max()
                .unwrap_or(0);
            // Sand: low ground close to water.
            let shore = level(px, row).max(sea);
            if reach > 0 && h <= shore + 1 + (4.0 * auto.sand) as i32 && slope < 3 {
                let near = (-reach..=reach).any(|dz| {
                    let r = row as i32 + dz;
                    r >= 0 && (r as usize) < rows && {
                        let a = along[r as usize][px];
                        a * a + dz * dz <= reach * reach
                    }
                });
                if near {
                    project.set_layer(x, z, ground_layer, sand)?;
                    continue;
                }
            }
            // Stone: steep slopes and bare high ground, more of both with more cliffs.
            if auto.cliffs > 0.0 {
                let n = patches(fx, fz, 24.0, seed ^ 0x5701);
                let steep = slope >= 2 && n < auto.cliffs * 2.0 - 1.0;
                let high = h >= rock_from && h < snow_line && n < auto.cliffs * 1.6 - 1.1;
                if steep || high {
                    let pick = patches(fx, fz, 9.0, seed ^ 0x6a);
                    let block = if pick > 0.45 {
                        andesite
                    } else if pick < -0.5 {
                        gravel
                    } else {
                        stone
                    };
                    project.set_layer(x, z, ground_layer, block)?;
                    continue;
                }
            }
            // Forests: patches on the gentler lower hills, spruce higher up.
            if auto.forests > 0.0 && h >= shore + 2 && h < woods_top && slope <= 2 {
                let n = patches(fx, fz, 90.0, seed ^ 0xf0e5);
                let cover = n - (1.0 - 2.0 * auto.forests.clamp(0.0, 1.0)) * 0.7;
                if cover > 0.0 {
                    let most = if auto.dry { 90.0 } else { 230.0 };
                    let density = (90.0 + 600.0 * cover).min(most) as u8;
                    let kind = if h >= spruce_from {
                        2
                    } else if patches(fx, fz, 60.0, seed ^ 0xb1) > 0.25 {
                        1
                    } else {
                        0
                    };
                    let (f, id) = &mut trees[kind];
                    let id = *id.get_or_insert_with(|| project.add_layer(f.name()));
                    project.set_layer(x, z, id, density)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Settings, paint::LAKE_LAYER};

    #[test]
    fn mountain_lakes_hold_water_above_the_sea() {
        let alpine = land_presets()
            .into_iter()
            .find(|p| p.id == "alpine")
            .unwrap();
        // The first pattern that has a lake on a small map.
        let land = (1..60)
            .map(|seed| Landscape {
                width: 384,
                length: 384,
                seed,
                ..alpine.land.clone()
            })
            .find(|l| l.rows_with_water(0, 384).1.iter().any(Option::is_some))
            .expect("some pattern has a lake");
        let settings = Settings {
            sea_level: land.sea_level,
            ..Settings::default()
        };
        let mut p = Project::generated_painted(settings, &land, &alpine.paint).unwrap();
        let id = p.layer_id(LAKE_LAYER).expect("the alpine map has lakes");
        let area = p.export_area().unwrap();
        let mut lake = None;
        'find: for z in area.z0..area.z0 + area.height as i32 {
            for x in area.x0..area.x0 + area.width as i32 {
                let v = p.layer(x, z, id).unwrap();
                if v > 0 {
                    lake = Some((x, z, terrain::generate::LAKE_BASE + i32::from(v)));
                    break 'find;
                }
            }
        }
        let (x, z, level) = lake.unwrap();
        assert!(level > land.sea_level + 1, "{level}");
        let top = p.height(x, z).unwrap().unwrap().round() as i32;
        assert!(top < level);
        // Painting put ground down, and snow where asked.
        assert!(p.layer_id(paint::TERRAIN_LAYER).is_some());
        assert_eq!(p.settings.snow_line, Some(alpine.paint.snow_line(&land)));
        let (world, _) = p.to_world().unwrap();
        let water = world.block(world.get(x, level, z));
        assert!(water.name.ends_with("water"), "{}", water.name);
        assert_eq!(world.get(x, level + 1, z), 0);
    }

    #[test]
    fn painting_off_leaves_the_map_bare() {
        let land = Landscape {
            width: 128,
            length: 128,
            ..Landscape::default()
        };
        let p = Project::generated(Settings::default(), &land).unwrap();
        assert!(p.layer_id(paint::TERRAIN_LAYER).is_none());
        assert!(p.layers().iter().all(|l| l.name == LAKE_LAYER));
        let on = Project::generated_painted(Settings::default(), &land, &AutoPaint::default());
        assert!(on.unwrap().layer_id(paint::TERRAIN_LAYER).is_some());
    }
}
