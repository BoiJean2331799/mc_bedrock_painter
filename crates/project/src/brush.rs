//! Brushes: each mouse position along a stroke is a dab that changes the heights under the
//! brush. How much each column changes comes from the brush [`Shape`]: by default a circle,
//! strongest in the middle and fading to nothing at the edge.

use crate::{Project, Result, Shape};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Adds `strength` blocks in the middle of each dab.
    Raise,
    /// Removes `strength` blocks in the middle of each dab.
    Lower,
    /// Moves each column towards the average of the columns around it; `strength` is 0 to
    /// 1. The area averaged grows with the brush, so a big brush evens out big bumps.
    Smooth,
    /// Moves each column towards `target`; `strength` is 0 to 1.
    Flatten,
    /// Adds bumps up to `strength` blocks high, from a fixed noise pattern.
    Noise,
    /// Rain under the brush carves gullies and drops what it washes off lower down;
    /// `strength` is 0 to 1.
    Erode,
}

#[derive(Clone, Copy, Debug)]
pub struct Dab {
    pub tool: Tool,
    /// The middle of the dab, in blocks.
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub strength: f32,
    /// The height `Flatten` moves towards, usually the height where the stroke started.
    pub target: f32,
    /// The noise pattern `Noise` uses.
    pub seed: u32,
}

/// How much of a dab reaches a column `d` blocks from its middle: 1 in the middle, easing
/// to 0 at the radius.
pub fn falloff(d: f32, radius: f32) -> f32 {
    if d >= radius {
        return 0.0;
    }
    let t = 1.0 - (d / radius).powi(2);
    t * t
}

/// How many columns each way Smooth averages over: a quarter of the radius, 1 to 16.
fn smooth_reach(radius: f32) -> i32 {
    ((radius / 4.0).round() as i32).clamp(1, 16)
}

/// Summed-area tables of the heights and of the columns that have ground, each with a row
/// and column of zeros in front, so (w + 1) by (h + 1).
fn summed_area(values: &[Option<f32>], w: usize, h: usize) -> (Vec<f64>, Vec<f64>) {
    let sw = w + 1;
    let mut sums = vec![0.0; sw * (h + 1)];
    let mut counts = vec![0.0; sw * (h + 1)];
    for z in 0..h {
        let (mut row_sum, mut row_count) = (0.0, 0.0);
        for x in 0..w {
            if let Some(v) = values[z * w + x] {
                row_sum += v as f64;
                row_count += 1.0;
            }
            let i = (z + 1) * sw + x + 1;
            sums[i] = sums[i - sw] + row_sum;
            counts[i] = counts[i - sw] + row_count;
        }
    }
    (sums, counts)
}

impl Project {
    /// Applies one dab and returns the tiles it changed. Columns without ground are left
    /// alone; brushes shape ground, they don't make it.
    pub fn apply_dab(&mut self, dab: &Dab) -> Result<Vec<(i32, i32)>> {
        self.apply_shaped_dab(dab, &Shape::default())
    }

    /// Applies one dab with a brush shape (round, square or a picture).
    pub fn apply_shaped_dab(&mut self, dab: &Dab, shape: &Shape) -> Result<Vec<(i32, i32)>> {
        if dab.tool == Tool::Erode {
            return self.erode_dab(dab, shape);
        }
        let r = dab.radius.max(0.5);
        let reach = shape.reach(r);
        let x0 = (dab.x - reach).floor() as i32;
        let z0 = (dab.z - reach).floor() as i32;
        let x1 = (dab.x + reach).ceil() as i32;
        let z1 = (dab.z + reach).ceil() as i32;
        // Smoothing averages a square `kr` columns each way, so it reads that far past the edge.
        let kr = if dab.tool == Tool::Smooth {
            smooth_reach(r)
        } else {
            0
        };
        let (rx0, rz0) = (x0 - kr, z0 - kr);
        let (w, h) = (
            (x1 - x0 + 1 + 2 * kr) as usize,
            (z1 - z0 + 1 + 2 * kr) as usize,
        );
        let mut before = Vec::with_capacity(w * h);
        for z in rz0..rz0 + h as i32 {
            for x in rx0..rx0 + w as i32 {
                before.push(self.height(x, z)?);
            }
        }
        let at = |x: i32, z: i32| before[(z - rz0) as usize * w + (x - rx0) as usize];
        // Running sums of heights and of columns with ground, so each average is four lookups.
        let (sums, counts) = if kr > 0 {
            summed_area(&before, w, h)
        } else {
            (Vec::new(), Vec::new())
        };
        let mean = |x: i32, z: i32| -> f32 {
            // The square from (x - kr, z - kr) to (x + kr, z + kr), as indices into the sums,
            // which have one extra row and column of zeros in front.
            let (ax, az) = ((x - kr - rx0) as usize, (z - kr - rz0) as usize);
            let (bx, bz) = (ax + 2 * kr as usize + 1, az + 2 * kr as usize + 1);
            let sw = w + 1;
            let pick =
                |t: &[f64]| t[bz * sw + bx] - t[az * sw + bx] - t[bz * sw + ax] + t[az * sw + ax];
            (pick(&sums) / pick(&counts).max(1.0)) as f32
        };

        let mut changed = std::collections::BTreeSet::new();
        for z in z0..=z1 {
            for x in x0..=x1 {
                let Some(current) = at(x, z) else { continue };
                let weight = shape.weight(x as f32 + 0.5 - dab.x, z as f32 + 0.5 - dab.z, r);
                if weight <= 0.0 {
                    continue;
                }
                let new = match dab.tool {
                    Tool::Raise => current + dab.strength * weight,
                    Tool::Lower => current - dab.strength * weight,
                    Tool::Smooth => {
                        let k = (dab.strength * weight).clamp(0.0, 1.0);
                        current + (mean(x, z) - current) * k
                    }
                    Tool::Flatten => {
                        let k = (dab.strength * weight).clamp(0.0, 1.0);
                        current + (dab.target - current) * k
                    }
                    Tool::Noise => {
                        let n = terrain::island::fbm(x as f32 / 24.0, z as f32 / 24.0, dab.seed);
                        current + (n - 0.5) * 2.0 * dab.strength * weight
                    }
                    Tool::Erode => unreachable!("handled above"),
                };
                let new = new.clamp(
                    (bedrock::world::MIN_Y + 1) as f32,
                    bedrock::world::MAX_Y as f32,
                );
                if terrain::generate::to_steps(new) != terrain::generate::to_steps(current) {
                    self.set_height(x, z, Some(new))?;
                    changed.insert(crate::tile::split(x, z).0);
                }
            }
        }
        Ok(changed.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    fn flat(y: f32) -> Project {
        let mut p = Project::new(Settings::default());
        for z in -40..40 {
            for x in -40..40 {
                p.set_height(x, z, Some(y)).unwrap();
            }
        }
        p
    }

    fn dab(tool: Tool, strength: f32) -> Dab {
        Dab {
            tool,
            x: 0.0,
            z: 0.0,
            radius: 8.0,
            strength,
            target: 0.0,
            seed: 1,
        }
    }

    #[test]
    fn falloff_is_one_in_the_middle_and_zero_at_the_edge() {
        assert_eq!(falloff(0.0, 5.0), 1.0);
        assert_eq!(falloff(5.0, 5.0), 0.0);
        assert!(falloff(2.0, 5.0) > falloff(3.0, 5.0));
    }

    #[test]
    fn raise_and_lower_are_strongest_in_the_middle() {
        let mut p = flat(64.0);
        let tiles = p.apply_dab(&dab(Tool::Raise, 2.0)).unwrap();
        assert_eq!(tiles, vec![(-1, -1), (-1, 0), (0, -1), (0, 0)]);
        let middle = p.height(0, 0).unwrap().unwrap();
        let side = p.height(5, 0).unwrap().unwrap();
        assert!(middle > 65.9 && middle <= 66.0, "{middle}");
        assert!(side > 64.0 && side < middle, "{side}");
        assert_eq!(p.height(9, 0).unwrap(), Some(64.0), "outside the radius");
        p.apply_dab(&dab(Tool::Lower, 2.0)).unwrap();
        assert!((p.height(0, 0).unwrap().unwrap() - 64.0).abs() < 0.01);
    }

    #[test]
    fn smooth_evens_out_a_hill_as_wide_as_the_brush() {
        // A cone 12 blocks across its base and 20 blocks high, like a bump on the map.
        let mut p = flat(64.0);
        for z in -12..=12 {
            for x in -12..=12 {
                let d = ((x * x + z * z) as f32).sqrt();
                p.set_height(x, z, Some(64.0 + (20.0 - d * 20.0 / 12.0).max(0.0)))
                    .unwrap();
            }
        }
        // The app's default: a 16-block brush at strength 30, a dozen dabs in one place.
        let mut d = dab(Tool::Smooth, 0.3);
        d.radius = 16.0;
        for _ in 0..12 {
            p.apply_dab(&d).unwrap();
        }
        let top = p.height(0, 0).unwrap().unwrap();
        assert!(top < 76.0, "the top only went down to {top}");
        // Smoothing moves ground around; it doesn't dig below the flat ground.
        assert!(p.height(30, 0).unwrap().unwrap() >= 64.0);
    }

    #[test]
    fn smooth_pulls_a_spike_down_and_flatten_reaches_the_target() {
        let mut p = flat(64.0);
        p.set_height(0, 0, Some(80.0)).unwrap();
        p.apply_dab(&dab(Tool::Smooth, 1.0)).unwrap();
        let spike = p.height(0, 0).unwrap().unwrap();
        assert!(spike < 70.0, "{spike}");

        let mut p = flat(64.0);
        let mut d = dab(Tool::Flatten, 1.0);
        d.target = 70.0;
        p.apply_dab(&d).unwrap();
        // Column 0 0 is centred half a block from the dab's middle, so it gets almost all
        // of the way.
        let middle = p.height(0, 0).unwrap().unwrap();
        assert!(middle > 69.8 && middle <= 70.0, "{middle}");
        assert!(p.height(6, 0).unwrap().unwrap() < 69.0);
    }

    #[test]
    fn noise_makes_bumps_and_void_stays_void() {
        let mut p = flat(64.0);
        p.set_height(1, 1, None).unwrap();
        p.apply_dab(&dab(Tool::Noise, 4.0)).unwrap();
        assert_eq!(p.height(1, 1).unwrap(), None);
        let values: Vec<f32> = (-3..3).map(|x| p.height(x, 0).unwrap().unwrap()).collect();
        assert!(values.iter().any(|&v| (v - 64.0).abs() > 0.1), "{values:?}");
    }

    #[test]
    fn a_stroke_undoes_as_one_step() {
        let mut p = flat(64.0);
        p.begin_edit("Raise");
        for i in 0..5 {
            let mut d = dab(Tool::Raise, 1.0);
            d.x = i as f32 * 3.0;
            p.apply_dab(&d).unwrap();
        }
        p.end_edit();
        p.undo().unwrap();
        for x in -10..20 {
            assert_eq!(p.height(x, 0).unwrap(), Some(64.0));
        }
    }
}
