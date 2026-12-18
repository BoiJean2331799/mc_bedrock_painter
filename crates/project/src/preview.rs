//! Data for the app's 3D view: heights over an area, and the top block and kind of ground
//! of each column, worked out by the same rules the export uses.

use bedrock::world::{MAX_Y, MIN_Y};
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
        let step = step.max(1);
        let Some(id) = self.layer_id(crate::paint::TERRAIN_LAYER) else {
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
                    let code = if t > 0 {
                        PAINTED + t - 1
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
}
