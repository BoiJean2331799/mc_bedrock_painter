//! Erosion on a project: over a rectangle of the map (the Erode dialog), or under the brush
//! (the Erode tool). The work itself is in [`terrain::erode`].

use terrain::erode::{Field, Hydraulic, Thermal, hydraulic, thermal};

use std::sync::atomic::{AtomicU32, Ordering};

use crate::brush::Dab;
use crate::{Project, Result, Shape};

/// Counts Erode dabs, so each one rains differently.
static DABS: AtomicU32 = AtomicU32::new(0);

/// What to run, in this order: rain, then crumbling.
#[derive(Clone, Copy, Debug, Default)]
pub struct Erosion {
    /// Rain, with `droplets` worked out from [`Erosion::density`].
    pub rain: Option<Hydraulic>,
    /// Droplets per column of the area, counting a column at half mask as half.
    pub density: f32,
    pub crumble: Option<Thermal>,
}

/// A rectangle of columns, both corners included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x0: i32,
    pub z0: i32,
    pub x1: i32,
    pub z1: i32,
}

impl Project {
    /// Erodes the columns in `area`. `weight(x, z)`, 0 to 1, says how much of the change
    /// each column takes. Returns the tiles that changed.
    pub fn erode(
        &mut self,
        area: Area,
        erosion: &Erosion,
        weight: impl Fn(i32, i32) -> f32,
    ) -> Result<Vec<(i32, i32)>> {
        if area.x1 < area.x0 || area.z1 < area.z0 {
            return Ok(Vec::new());
        }
        // Read a border around the area too, so droplets can run on past its edge; nothing
        // in the border changes.
        let margin = erosion.rain.map_or(0.0, |r| r.radius).ceil() as i32 + 2;
        let (fx0, fz0) = (area.x0 - margin, area.z0 - margin);
        let w = (area.x1 - area.x0 + 1 + 2 * margin) as usize;
        let h = (area.z1 - area.z0 + 1 + 2 * margin) as usize;
        let mut heights = Vec::with_capacity(w * h);
        let mut mask = Vec::with_capacity(w * h);
        for z in fz0..fz0 + h as i32 {
            for x in fx0..fx0 + w as i32 {
                let v = self.height(x, z)?;
                heights.push(v.unwrap_or(f32::NAN));
                let inside = x >= area.x0 && x <= area.x1 && z >= area.z0 && z <= area.z1;
                mask.push(if inside && v.is_some() {
                    weight(x, z).clamp(0.0, 1.0)
                } else {
                    0.0
                });
            }
        }
        let weighted: f32 = mask.iter().sum();
        if weighted <= 0.0 {
            return Ok(Vec::new());
        }
        let before = heights.clone();
        let mut field = Field::new(w, h, heights);
        if let Some(rain) = erosion.rain {
            let droplets = (weighted * erosion.density).round() as usize;
            hydraulic(&mut field, &mask, &Hydraulic { droplets, ..rain });
        }
        if let Some(crumble) = erosion.crumble {
            thermal(&mut field, &mask, &crumble);
        }

        let (lo, hi) = (
            (bedrock::world::MIN_Y + 1) as f32,
            bedrock::world::MAX_Y as f32,
        );
        let mut changed = std::collections::BTreeSet::new();
        for (i, (&old, &new)) in before.iter().zip(&field.heights).enumerate() {
            if old.is_nan() || mask[i] <= 0.0 {
                continue;
            }
            let new = new.clamp(lo, hi);
            if terrain::generate::to_steps(new) != terrain::generate::to_steps(old) {
                let (x, z) = (fx0 + (i % w) as i32, fz0 + (i / w) as i32);
                self.set_height(x, z, Some(new))?;
                changed.insert(crate::tile::split(x, z).0);
            }
        }
        Ok(changed.into_iter().collect())
    }

    /// One dab of the Erode tool: rain under the brush, then a little crumbling to round
    /// off what it leaves. `strength` is 0 to 1.
    pub(crate) fn erode_dab(&mut self, dab: &Dab, shape: &Shape) -> Result<Vec<(i32, i32)>> {
        let r = dab.radius.max(0.5);
        let reach = shape.reach(r);
        let area = Area {
            x0: (dab.x - reach).floor() as i32,
            z0: (dab.z - reach).floor() as i32,
            x1: (dab.x + reach).ceil() as i32,
            z1: (dab.z + reach).ceil() as i32,
        };
        // A different rain each dab, so holding still keeps carving.
        let seed = dab
            .seed
            .wrapping_mul(0x9E37_79B9)
            .wrapping_add((dab.x * 31.0) as i32 as u32)
            .wrapping_add((dab.z * 131.0) as i32 as u32)
            .wrapping_add(DABS.fetch_add(1, Ordering::Relaxed));
        let erosion = Erosion {
            rain: Some(Hydraulic {
                radius: (r / 8.0).clamp(1.0, 4.0),
                lifetime: (r as usize * 2).clamp(16, 64),
                seed,
                ..Default::default()
            }),
            density: 1.5 * dab.strength.clamp(0.0, 1.0),
            crumble: Some(Thermal {
                talus: 1.5,
                amount: 0.3,
                passes: 2,
            }),
        };
        self.erode(area, &erosion, |x, z| {
            shape.weight(x as f32 + 0.5 - dab.x, z as f32 + 0.5 - dab.z, r)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;
    use crate::brush::Tool;

    /// A hill 40 blocks high on flat ground at 64, 160 by 160 blocks.
    fn hill() -> Project {
        let mut p = Project::new(Settings::default());
        for z in -80..80 {
            for x in -80..80 {
                let d = ((x * x + z * z) as f32).sqrt() / 60.0;
                let y = 64.0 + 40.0 * (1.0 - d).max(0.0).powf(1.5);
                p.set_height(x, z, Some(y)).unwrap();
            }
        }
        p
    }

    #[test]
    fn rain_over_an_area_carves_the_hill_and_leaves_the_rest() {
        let mut p = hill();
        let top = p.height(0, 0).unwrap().unwrap();
        let area = Area {
            x0: -70,
            z0: -70,
            x1: 0,
            z1: 70,
        };
        let erosion = Erosion {
            rain: Some(Hydraulic::default()),
            density: 1.0,
            crumble: Some(Thermal::default()),
        };
        p.begin_edit("Erosion");
        let tiles = p.erode(area, &erosion, |_, _| 1.0).unwrap();
        p.end_edit();
        assert!(!tiles.is_empty());
        assert!(p.height(0, 0).unwrap().unwrap() <= top);
        // The other side of the hill is as it was.
        let mut q = hill();
        for (x, z) in [(10, 0), (30, 20), (50, -40)] {
            assert_eq!(p.height(x, z).unwrap(), q.height(x, z).unwrap());
        }
        // One step, so one undo puts it all back.
        assert!(p.undo().unwrap());
        for (x, z) in [(-30, 0), (-10, 10), (-50, 40)] {
            assert_eq!(p.height(x, z).unwrap(), q.height(x, z).unwrap());
        }
    }

    #[test]
    fn the_erode_brush_only_changes_ground_under_it() {
        let mut p = hill();
        let mut q = hill();
        let dab = Dab {
            tool: Tool::Erode,
            x: -30.0,
            z: 0.0,
            radius: 12.0,
            strength: 1.0,
            target: 0.0,
            seed: 7,
        };
        let mut changed = 0;
        for _ in 0..10 {
            changed += p.apply_dab(&dab).unwrap().len();
        }
        assert!(changed > 0);
        let mut moved = 0;
        for z in -80..80 {
            for x in -80..80 {
                let (a, b) = (p.height(x, z).unwrap(), q.height(x, z).unwrap());
                if a != b {
                    moved += 1;
                    let d = (((x + 30) * (x + 30) + z * z) as f32).sqrt();
                    assert!(d <= 13.0, "{x},{z} changed, {d} blocks from the middle");
                }
            }
        }
        assert!(moved > 20, "only {moved} columns changed");
    }
}
