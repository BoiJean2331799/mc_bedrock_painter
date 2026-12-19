//! Data for the app's 3D view: heights over an area, and the top block and kind of ground
//! of each column, worked out by the same rules the export uses.

use bedrock::world::{MAX_Y, MIN_Y};
use terrain::caves::{Cave, Fill};
use terrain::generate::to_block;
use terrain::surface::{Ground, Rules};

use crate::tile::{VOID, split};
use crate::{Project, Result};

/// Ground codes from here up are painted ground types: `PAINTED + i` is
/// [`terrain::paint::TERRAINS`]`[i]`.
pub const PAINTED: u8 = 16;

/// A column's kind of ground, as a small number for the app: 0 means no ground.
pub fn ground_code(ground: Ground) -> u8 {
    match ground {
        Ground::DeepSeabed => 1,
        Ground::Seabed => 2,
        Ground::Beach => 3,
        Ground::Grass => 4,
        Ground::Cliff => 5,
        Ground::Snow => 6,
    }
}

impl Project {
    /// The settings an export builds the world with.
    pub fn export_settings(&self) -> terrain::Settings {
        terrain::Settings {
            name: self.settings.name.clone(),
            sea_level: self.settings.sea_level,
            snow_line: self.settings.snow_line,
            game_mode: self.settings.game_mode.into(),
            caves: (&self.settings.caves).into(),
            beyond: self.settings.beyond,
            resources: (&self.settings.resources).into(),
            ..terrain::Settings::default()
        }
    }

    /// The y where snow starts on export.
    pub fn snow_line(&self) -> i32 {
        self.export_settings().resolved_snow_line()
    }

    /// Heights at `nx` x `nz` columns, `step` blocks apart, starting at (`x0`, `z0`), row by
    /// row. Columns without ground are NaN.
    pub fn sample_heights(
        &mut self,
        x0: i32,
        z0: i32,
        nx: usize,
        nz: usize,
        step: i32,
    ) -> Result<Vec<f32>> {
        let step = step.max(1);
        let mut out = Vec::with_capacity(nx * nz);
        for j in 0..nz as i32 {
            for i in 0..nx as i32 {
                out.push(
                    self.height(x0 + i * step, z0 + j * step)?
                        .unwrap_or(f32::NAN),
                );
            }
        }
        Ok(out)
    }

    /// Painted ground types at the same points as [`Project::sample_heights`]: 0 where none
    /// is painted, else 1 + an index into [`terrain::paint::TERRAINS`].
    pub fn sample_terrain(
        &mut self,
        x0: i32,
        z0: i32,
        nx: usize,
        nz: usize,
        step: i32,
    ) -> Result<Vec<u8>> {
        self.sample_layer(crate::paint::TERRAIN_LAYER, x0, z0, nx, nz, step)
    }

    /// Lakes above the sea at the same points as [`Project::sample_heights`]: 0 for none,
    /// else the y of the water less [`terrain::generate::LAKE_BASE`].
    pub fn sample_lakes(
        &mut self,
        x0: i32,
        z0: i32,
        nx: usize,
        nz: usize,
        step: i32,
    ) -> Result<Vec<u8>> {
        self.sample_layer(crate::paint::LAKE_LAYER, x0, z0, nx, nz, step)
    }

    fn sample_layer(
        &mut self,
        name: &str,
        x0: i32,
        z0: i32,
        nx: usize,
        nz: usize,
        step: i32,
    ) -> Result<Vec<u8>> {
        let step = step.max(1);
        let Some(id) = self.layer_id(name) else {
            return Ok(vec![0; nx * nz]);
        };
        let mut out = Vec::with_capacity(nx * nz);
        for j in 0..nz as i32 {
            for i in 0..nx as i32 {
                out.push(self.layer(x0 + i * step, z0 + j * step, id)?);
            }
        }
        Ok(out)
    }

    /// The top block's y of a column, as the export rounds it.
    fn top_block(&mut self, x: i32, z: i32) -> Result<Option<i32>> {
        let (key, (lx, lz)) = split(x, z);
        Ok(self.tile(key)?.and_then(|t| {
            let raw = t.raw_height(lx, lz);
            (raw != VOID).then(|| to_block(raw).clamp(MIN_Y + 1, MAX_Y))
        }))
    }

    /// For each column of the `w` x `h` area at (`x0`, `z0`), row by row: its top block's y
    /// and its kind of ground ([`ground_code`]), or `None` without ground.
    pub fn surface(
        &mut self,
        x0: i32,
        z0: i32,
        w: usize,
        h: usize,
    ) -> Result<Vec<Option<(i32, u8)>>> {
        let rules = Rules::new(self.settings.sea_level, self.snow_line());
        // A border for the slope at the edges and for water near a beach.
        let b = rules.beach_reach.max(1) as usize;
        let (bw, bh) = (w + 2 * b, h + 2 * b);
        let mut tops = Vec::with_capacity(bw * bh);
        for z in z0 - b as i32..z0 + (h + b) as i32 {
            for x in x0 - b as i32..x0 + (w + b) as i32 {
                tops.push(self.top_block(x, z)?);
            }
        }
        let at = |i: usize, j: usize| tops[j * bw + i];
        let painted = match self.layer_id(crate::paint::TERRAIN_LAYER) {
            Some(id) => {
                let mut v = Vec::with_capacity(w * h);
                for z in z0..z0 + h as i32 {
                    for x in x0..x0 + w as i32 {
                        v.push(self.layer(x, z, id)?);
                    }
                }
                v
            }
            None => vec![0; w * h],
        };
        let lakes = self.sample_lakes(x0, z0, w, h, 1)?;
        let mut out = Vec::with_capacity(w * h);
        for j in b..h + b {
            for i in b..w + b {
                out.push(at(i, j).map(|top| {
                    let slope = [at(i + 1, j), at(i - 1, j), at(i, j + 1), at(i, j - 1)]
                        .into_iter()
                        .flatten()
                        .map(|n| (n - top).abs())
                        .max()
                        .unwrap_or(0);
                    let t = painted[(j - b) * w + i - b];
                    let lake = lakes[(j - b) * w + i - b];
                    let level = terrain::generate::LAKE_BASE + i32::from(lake);
                    let code = if t > 0 {
                        PAINTED + t - 1
                    } else if lake > 0 && top < level {
                        // A lake bed, as deep under its water as a sea bed would be.
                        let sea = self.settings.sea_level;
                        ground_code(rules.ground(sea - (level - top), slope, false))
                    } else {
                        let near_water = rules.low(top)
                            && rules.near_water(i as i32, j as i32, |x, z| {
                                let inside =
                                    (0..bw as i32).contains(&x) && (0..bh as i32).contains(&z);
                                if inside {
                                    at(x as usize, z as usize)
                                } else {
                                    None
                                }
                            });
                        ground_code(rules.ground(top, slope, near_water))
                    };
                    (top, code)
                }));
            }
        }
        Ok(out)
    }

    /// The caves an export carves in the `w` x `h` area at (`x0`, `z0`), for the 3D view: runs
    /// of hollow blocks as (column index in row order, lowest y, highest y, what fills
    /// them), only down to `depth` blocks under each column's top.
    pub fn cave_runs(
        &mut self,
        x0: i32,
        z0: i32,
        w: usize,
        h: usize,
        depth: i32,
    ) -> Result<Vec<(usize, i32, i32, Fill)>> {
        let caves = terrain::caves::CaveSettings::from(&self.settings.caves);
        let layers: Vec<Option<crate::LayerId>> =
            Cave::ALL.iter().map(|c| self.layer_id(c.name())).collect();
        if layers.iter().all(Option::is_none) && caves.everywhere[..3].iter().all(|&e| e == 0) {
            return Ok(Vec::new());
        }
        // Tops with a border of one, for the columns around each.
        let (bw, bh) = (w + 2, h + 2);
        let mut tops = Vec::with_capacity(bw * bh);
        for z in z0 - 1..z0 + h as i32 + 1 {
            for x in x0 - 1..x0 + w as i32 + 1 {
                tops.push(self.top_block(x, z)?);
            }
        }
        let sea = self.settings.sea_level;
        let mut runs: Vec<(usize, i32, i32, Fill)> = Vec::new();
        let mut column: Vec<(i32, Fill)> = Vec::new();
        for j in 0..h {
            for i in 0..w {
                let Some(top) = tops[(j + 1) * bw + i + 1] else {
                    continue;
                };
                let (x, z) = (x0 + i as i32, z0 + j as i32);
                let mut painted = [0u8; 4];
                for (k, layer) in layers.iter().enumerate() {
                    if let Some(id) = layer {
                        painted[k] = self.layer(x, z, *id)?;
                    }
                }
                let amounts = caves.amounts(painted);
                if amounts == [0; 4] {
                    continue;
                }
                let around =
                    [(2, 1), (0, 1), (1, 2), (1, 0)].map(|(di, dj)| tops[(j + dj) * bw + i + di]);
                let wet = top < sea || around.iter().any(|t| t.is_some_and(|t| t < sea));
                let lowest_around = around
                    .iter()
                    .map(|t| t.unwrap_or(i32::MIN))
                    .min()
                    .unwrap_or(top);
                column.clear();
                caves.carve_column(x, z, top, lowest_around, amounts, wet, |y, fill| {
                    if y >= top - depth {
                        column.push((y, fill));
                    }
                });
                // Join blocks next to each other with the same fill into runs. A block
                // carved twice (a cave inside a chasm) counts once.
                column.sort_by_key(|c| c.0);
                column.dedup_by_key(|c| c.0);
                let index = j * w + i;
                for &(y, fill) in &column {
                    match runs.last_mut() {
                        Some(last) if last.0 == index && last.3 == fill && last.2 + 1 == y => {
                            last.2 = y
                        }
                        _ => runs.push((index, y, y, fill)),
                    }
                }
            }
        }
        Ok(runs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn surface_follows_the_export_rules() {
        let mut p = Project::new(Settings::default());
        for z in 0..8 {
            for x in 0..8 {
                p.set_height(x, z, Some(70.0)).unwrap();
            }
        }
        p.set_height(3, 3, Some(80.0)).unwrap(); // a spike: a cliff
        p.set_height(5, 5, Some(55.0)).unwrap(); // a hole under the sea
        let s = p.surface(0, 0, 8, 8).unwrap();
        let at = |x: usize, z: usize| s[z * 8 + x];
        assert_eq!(at(0, 0), Some((70, ground_code(Ground::Grass))));
        assert_eq!(at(3, 3), Some((80, ground_code(Ground::Cliff))));
        assert_eq!(at(2, 3).unwrap().1, ground_code(Ground::Cliff));
        assert_eq!(at(5, 5), Some((55, ground_code(Ground::Seabed))));
        p.begin_edit("sand");
        p.apply_paint_dab(&crate::PaintDab {
            paint: crate::Paint::Terrain(8),
            x: 1.5,
            z: 1.5,
            radius: 1.0,
            strength: 1.0,
            density: 1.0,
            erase: false,
        })
        .unwrap();
        assert_eq!(
            p.surface(0, 0, 8, 8).unwrap()[8 + 1].unwrap().1,
            PAINTED + 7
        );
        // Past the painted area there is no ground.
        assert_eq!(p.surface(8, 0, 1, 1).unwrap(), vec![None]);
    }

    #[test]
    fn samples_skip_by_step_and_mark_void() {
        let mut p = Project::new(Settings::default());
        for x in 0..4 {
            p.set_height(x, 0, Some(64.0 + x as f32)).unwrap();
        }
        let v = p.sample_heights(0, 0, 3, 1, 2).unwrap();
        assert_eq!(v[0], 64.0);
        assert_eq!(v[1], 66.0);
        assert!(v[2].is_nan());
    }

    #[test]
    fn snow_line_matches_export() {
        let p = Project::new(Settings::default());
        assert_eq!(p.snow_line(), 62 + (140 - 62) * 3 / 4);
    }

    #[test]
    fn cave_runs_match_what_the_export_carves() {
        let mut settings = Settings::default();
        settings.caves.everywhere = [0, 0, 255, 0];
        let mut p = Project::flat(settings, 96, 96, 90.0).unwrap();
        let runs = p.cave_runs(-48, -48, 96, 96, 64).unwrap();
        assert!(!runs.is_empty(), "chasms show");
        let world = p.to_world().unwrap().0;
        for &(i, lo, hi, fill) in &runs {
            assert!(lo <= hi && hi <= 90 && lo >= 90 - 64);
            assert_eq!(fill, Fill::Air);
            let (x, z) = (-48 + (i % 96) as i32, -48 + (i / 96) as i32);
            for y in lo..=hi {
                assert_eq!(world.get(x, y, z), 0, "hollow at {x} {y} {z}");
            }
        }
        // No caves painted: nothing to show.
        let mut plain = Project::flat(Settings::default(), 32, 32, 90.0).unwrap();
        assert!(plain.cave_runs(-16, -16, 32, 32, 64).unwrap().is_empty());
    }
}
