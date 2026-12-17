//! Brushes: each mouse position along a stroke is a dab that changes the heights in a
//! circle. Changes are strongest in the middle and fade to nothing at the edge.

use crate::{Project, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Adds `strength` blocks in the middle of each dab.
    Raise,
    /// Removes `strength` blocks in the middle of each dab.
    Lower,
    /// Moves each column towards the average of its neighbours; `strength` is 0 to 1.
    Smooth,
    /// Moves each column towards `target`; `strength` is 0 to 1.
    Flatten,
    /// Adds bumps up to `strength` blocks high, from a fixed noise pattern.
    Noise,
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

impl Project {
    /// Applies one dab and returns the tiles it changed. Columns without ground are left
    /// alone; brushes shape ground, they don't make it.
    pub fn apply_dab(&mut self, dab: &Dab) -> Result<Vec<(i32, i32)>> {
        let r = dab.radius.max(0.5);
        let x0 = (dab.x - r).floor() as i32;
        let z0 = (dab.z - r).floor() as i32;
        let x1 = (dab.x + r).ceil() as i32;
        let z1 = (dab.z + r).ceil() as i32;
        // Smoothing reads one column past the edge.
        let (rx0, rz0) = (x0 - 1, z0 - 1);
        let (w, h) = ((x1 - x0 + 3) as usize, (z1 - z0 + 3) as usize);
        let mut before = Vec::with_capacity(w * h);
        for z in rz0..rz0 + h as i32 {
            for x in rx0..rx0 + w as i32 {
                before.push(self.height(x, z)?);
            }
        }
        let at = |x: i32, z: i32| before[(z - rz0) as usize * w + (x - rx0) as usize];

        let mut changed = std::collections::BTreeSet::new();
        for z in z0..=z1 {
            for x in x0..=x1 {
                let Some(current) = at(x, z) else { continue };
                let d =
                    ((x as f32 + 0.5 - dab.x).powi(2) + (z as f32 + 0.5 - dab.z).powi(2)).sqrt();
                let weight = falloff(d, r);
                if weight <= 0.0 {
                    continue;
                }
                let new = match dab.tool {
                    Tool::Raise => current + dab.strength * weight,
                    Tool::Lower => current - dab.strength * weight,
                    Tool::Smooth => {
                        let mut sum = 0.0;
                        let mut n = 0.0;
                        for dz in -1..=1 {
                            for dx in -1..=1 {
                                if let Some(v) = at(x + dx, z + dz) {
                                    sum += v;
                                    n += 1.0;
                                }
                            }
                        }
                        let k = (dab.strength * weight).clamp(0.0, 1.0);
                        current + (sum / n - current) * k
                    }
                    Tool::Flatten => {
                        let k = (dab.strength * weight).clamp(0.0, 1.0);
                        current + (dab.target - current) * k
                    }
                    Tool::Noise => {
                        let n = terrain::island::fbm(x as f32 / 24.0, z as f32 / 24.0, dab.seed);
                        current + (n - 0.5) * 2.0 * dab.strength * weight
                    }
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
