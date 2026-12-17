//! Brush shapes. A shape says how much of a dab reaches each column: round or square with a
//! choice of edge fade, or a greyscale picture (white paints fully, black not at all), like
//! WorldPainter's custom brushes. Every tool, height and paint, uses the same shape.

use std::path::Path;
use std::sync::Arc;

use crate::{Error, Result};

/// How a round or square brush fades from its middle to its edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fade {
    /// Soft all the way out; the brush the app started with.
    #[default]
    Smooth,
    /// Straight down from the middle to the edge.
    Linear,
    /// Full strength right to the edge.
    Hard,
    /// Round on top with a quick drop at the edge.
    Dome,
    /// A sharp point in the middle.
    Spike,
}

impl Fade {
    pub const ALL: [Fade; 5] = [
        Fade::Smooth,
        Fade::Linear,
        Fade::Hard,
        Fade::Dome,
        Fade::Spike,
    ];

    /// The weight at `t`, the distance from the middle as a share of the radius.
    pub fn at(self, t: f32) -> f32 {
        if !(0.0..1.0).contains(&t) {
            return 0.0;
        }
        match self {
            Fade::Smooth => {
                let u = 1.0 - t * t;
                u * u
            }
            Fade::Linear => 1.0 - t,
            Fade::Hard => 1.0,
            Fade::Dome => (1.0 - t * t).sqrt(),
            Fade::Spike => (1.0 - t).powi(3),
        }
    }
}

/// The largest side a picture brush is kept at; bigger pictures are shrunk to this.
pub const MASK_SIZE: usize = 256;

/// A square greyscale picture, 0 to 1 per pixel, row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    pub name: String,
    pub size: usize,
    pub values: Vec<f32>,
}

impl Mask {
    /// A mask from any grey or colour PNG (colours are averaged to grey). A picture that
    /// isn't square is centred on a black square; one bigger than [`MASK_SIZE`] is shrunk.
    pub fn read_png(name: &str, bytes: &[u8]) -> Result<Mask> {
        let map = terrain::Heightmap::read_png(std::io::Cursor::new(bytes))
            .map_err(|e| Error::Format(format!("{name} isn't a picture the app can read: {e}")))?;
        let (w, h) = (map.width, map.height);
        let side = w.max(h);
        let size = side.min(MASK_SIZE);
        let scale = side as f32 / size as f32;
        let (ox, oz) = ((side - w) as f32 / 2.0, (side - h) as f32 / 2.0);
        let mut values = vec![0.0; size * size];
        // Average the picture's pixels that fall in each mask pixel.
        for (i, v) in values.iter_mut().enumerate() {
            let (mx, mz) = ((i % size) as f32 * scale, (i / size) as f32 * scale);
            let (mut sum, mut n) = (0.0f32, 0.0f32);
            let steps = scale.ceil().max(1.0) as usize;
            for sz in 0..steps {
                for sx in 0..steps {
                    let px = mx + (sx as f32 + 0.5) * scale / steps as f32 - ox;
                    let pz = mz + (sz as f32 + 0.5) * scale / steps as f32 - oz;
                    n += 1.0;
                    if px < 0.0 || pz < 0.0 || px >= w as f32 || pz >= h as f32 {
                        continue;
                    }
                    sum += map.values()[pz as usize * w + px as usize] / map.max_value;
                }
            }
            *v = (sum / n).clamp(0.0, 1.0);
        }
        Ok(Mask {
            name: name.to_string(),
            size,
            values,
        })
    }

    pub fn load_png(path: &Path) -> Result<Mask> {
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Brush".into());
        Mask::read_png(&name, &std::fs::read(path)?)
    }

    /// The value at `u`, `v` (0 to 1 across the picture), blended between pixels.
    pub fn sample(&self, u: f32, v: f32) -> f32 {
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return 0.0;
        }
        let n = self.size;
        let (fx, fz) = (u * n as f32 - 0.5, v * n as f32 - 0.5);
        let (x0, z0) = (fx.floor(), fz.floor());
        let (tx, tz) = (fx - x0, fz - z0);
        let at = |x: f32, z: f32| {
            let (x, z) = (x.clamp(0.0, (n - 1) as f32), z.clamp(0.0, (n - 1) as f32));
            self.values[z as usize * n + x as usize]
        };
        let top = at(x0, z0) * (1.0 - tx) + at(x0 + 1.0, z0) * tx;
        let bottom = at(x0, z0 + 1.0) * (1.0 - tx) + at(x0 + 1.0, z0 + 1.0) * tx;
        top * (1.0 - tz) + bottom * tz
    }

    fn generate(name: &str, f: impl Fn(f32, f32) -> f32) -> Mask {
        let size = 128;
        let values = (0..size * size)
            .map(|i| {
                // -1 to 1 across the picture.
                let x = ((i % size) as f32 + 0.5) / size as f32 * 2.0 - 1.0;
                let z = ((i / size) as f32 + 0.5) / size as f32 * 2.0 - 1.0;
                f(x, z).clamp(0.0, 1.0)
            })
            .collect();
        Mask {
            name: name.into(),
            size,
            values,
        }
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Noise from 0 to 1 with sharp ridges where it crosses the middle.
fn ridged(x: f32, z: f32, seed: u32) -> f32 {
    let r = 1.0 - (terrain::island::fbm(x, z, seed) * 2.0 - 1.0).abs() * 2.5;
    r.clamp(0.0, 1.0).powi(2)
}

/// The picture brushes that come with the app.
pub fn built_in() -> Vec<Mask> {
    use terrain::island::fbm;
    vec![
        Mask::generate("Mountain", |x, z| {
            let d = (x * x + z * z).sqrt();
            let base = (1.0 - d).max(0.0);
            base.powf(1.8) * 0.75 + base * 0.25 * ridged(x * 2.0 + 7.0, z * 2.0 + 3.0, 11)
        }),
        Mask::generate("Mountain range", |x, z| {
            // A long ridge that bends a little, with peaks along it.
            let bend = (x * 2.2).sin() * 0.12;
            let across = ((z - bend) / 0.4).powi(2);
            let along = 1.0 - x.abs().powi(4);
            let base = (-across).exp() * along.max(0.0);
            let peaks = 0.7 + 0.3 * ((x * 9.0).sin() * 0.5 + 0.5);
            base.powf(1.5) * peaks * (0.7 + 0.3 * ridged(x * 3.0 + 1.0, z * 3.0 + 9.0, 23))
        }),
        Mask::generate("Crater", |x, z| {
            let d = (x * x + z * z).sqrt();
            let wobble = (fbm(x * 3.0 + 5.0, z * 3.0, 31) - 0.5) * 0.12;
            let rim = (-((d + wobble - 0.62) / 0.14).powi(2)).exp();
            let floor = 0.15 * smoothstep(0.62, 0.3, d);
            (rim + floor) * smoothstep(1.0, 0.85, d)
        }),
        Mask::generate("Hills", |x, z| {
            let d = (x * x + z * z).sqrt();
            let edge = smoothstep(1.0, 0.55, d);
            // Rolling bumps that never quite drop to nothing.
            let n = fbm(x * 1.3 + 4.0, z * 1.3 + 4.0, 47);
            (0.25 + 0.75 * smoothstep(0.3, 0.75, n)) * edge
        }),
        Mask::generate("Plateau", |x, z| {
            let d = (x * x + z * z).sqrt();
            let wobble = (fbm(x * 2.5 + 2.0, z * 2.5 + 6.0, 59) - 0.5) * 0.35;
            smoothstep(0.85, 0.7, d + wobble)
        }),
        Mask::generate("Rocks", |x, z| {
            // A few boulders of different sizes scattered over the brush.
            let rocks = [
                (-0.35, -0.3, 0.3),
                (0.3, -0.4, 0.22),
                (0.4, 0.25, 0.32),
                (-0.3, 0.42, 0.24),
                (0.0, 0.0, 0.2),
                (-0.62, 0.05, 0.16),
            ];
            let mut v: f32 = 0.0;
            for (cx, cz, r) in rocks {
                let d = ((x - cx).powi(2) + (z - cz).powi(2)).sqrt() / r;
                let bump = (1.0 - d * d).max(0.0).sqrt();
                v = v.max(bump * (0.8 + 0.2 * fbm(x * 6.0, z * 6.0, 71)));
            }
            v
        }),
        Mask::generate("Dunes", |x, z| {
            let d = (x * x + z * z).sqrt();
            let warp = fbm(x * 1.5 + 8.0, z * 1.5, 83) * 2.0;
            let waves = ((x * 0.4 + z) * 9.0 + warp * 3.0).sin() * 0.5 + 0.5;
            waves.powf(1.6) * smoothstep(1.0, 0.6, d)
        }),
        Mask::generate("Spots", |x, z| {
            let d = (x * x + z * z).sqrt();
            smoothstep(0.55, 0.7, fbm(x * 4.0 + 3.0, z * 4.0 + 1.0, 97)) * smoothstep(1.0, 0.8, d)
        }),
    ]
}

/// The outline of a brush.
#[derive(Clone, Debug, PartialEq)]
pub enum Outline {
    Round,
    Square,
    Picture(Arc<Mask>),
}

/// A brush shape: its outline, its fade (for round and square brushes) and how far it is
/// turned.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub outline: Outline,
    pub fade: Fade,
    /// Clockwise on the map, in degrees.
    pub angle: f32,
}

impl Default for Shape {
    fn default() -> Self {
        Shape {
            outline: Outline::Round,
            fade: Fade::Smooth,
            angle: 0.0,
        }
    }
}

impl Shape {
    /// How much of a dab of `radius` reaches a column `dx`, `dz` blocks from its middle, 0
    /// to 1.
    pub fn weight(&self, dx: f32, dz: f32, radius: f32) -> f32 {
        // Turn the offset back by the brush's angle, so the shape turns on the map.
        let (s, c) = (-self.angle).to_radians().sin_cos();
        let (rx, rz) = (dx * c - dz * s, dx * s + dz * c);
        match &self.outline {
            Outline::Round => self.fade.at((dx * dx + dz * dz).sqrt() / radius),
            Outline::Square => self.fade.at(rx.abs().max(rz.abs()) / radius),
            Outline::Picture(mask) => {
                mask.sample((rx / radius + 1.0) / 2.0, (rz / radius + 1.0) / 2.0)
            }
        }
    }

    /// How far from the middle a dab of `radius` can reach.
    pub fn reach(&self, radius: f32) -> f32 {
        match self.outline {
            Outline::Round => radius,
            _ if self.angle.rem_euclid(90.0) == 0.0 => radius,
            _ => radius * std::f32::consts::SQRT_2,
        }
    }

    /// A small picture of the shape, `size` by `size`, 0 to 255 per pixel, unturned.
    pub fn thumbnail(&self, size: usize) -> Vec<u8> {
        let flat = Shape {
            angle: 0.0,
            ..self.clone()
        };
        let r = size as f32 / 2.0;
        (0..size * size)
            .map(|i| {
                let dx = (i % size) as f32 + 0.5 - r;
                let dz = (i / size) as f32 + 0.5 - r;
                (flat.weight(dx, dz, r) * 255.0).round() as u8
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fades_start_full_and_end_at_nothing() {
        for fade in Fade::ALL {
            assert_eq!(fade.at(0.0), 1.0, "{fade:?}");
            assert_eq!(fade.at(1.0), 0.0, "{fade:?}");
            assert!(fade.at(0.5) <= 1.0 && fade.at(0.5) > 0.0, "{fade:?}");
        }
        assert!(Fade::Spike.at(0.3) < Fade::Linear.at(0.3));
        assert!(Fade::Dome.at(0.8) > Fade::Linear.at(0.8));
    }

    #[test]
    fn a_square_reaches_its_corners_and_turns() {
        let square = Shape {
            outline: Outline::Square,
            fade: Fade::Hard,
            angle: 0.0,
        };
        assert_eq!(square.weight(7.0, 7.0, 8.0), 1.0, "corner");
        assert_eq!(
            Shape::default().weight(7.0, 7.0, 8.0),
            0.0,
            "round misses it"
        );
        let turned = Shape {
            angle: 45.0,
            ..square
        };
        assert_eq!(turned.weight(7.0, 7.0, 8.0), 0.0, "a diamond now");
        assert_eq!(turned.weight(10.0, 0.0, 8.0), 1.0, "its point sticks out");
        assert!(turned.reach(8.0) > 11.0);
    }

    #[test]
    fn pictures_load_shrink_and_turn() {
        // A 300 x 100 picture, white on its left half, black on its right.
        let (w, h) = (300u32, 100u32);
        let mut data = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                data.push(if x < w / 2 { 255 } else { 0 });
            }
        }
        let mut bytes = Vec::new();
        {
            let mut e = png::Encoder::new(&mut bytes, w, h);
            e.set_color(png::ColorType::Grayscale);
            e.set_depth(png::BitDepth::Eight);
            e.write_header().unwrap().write_image_data(&data).unwrap();
        }
        let mask = Mask::read_png("half", &bytes).unwrap();
        assert_eq!(mask.size, MASK_SIZE);
        let shape = Shape {
            outline: Outline::Picture(Arc::new(mask)),
            fade: Fade::Smooth,
            angle: 0.0,
        };
        assert!(shape.weight(-5.0, 0.0, 10.0) > 0.99, "white side");
        assert!(shape.weight(5.0, 0.0, 10.0) < 0.01, "black side");
        assert_eq!(shape.weight(-5.0, -8.0, 10.0), 0.0, "above the picture");
        // Turned half a turn, the white side is on the right.
        let turned = Shape {
            angle: 180.0,
            ..shape
        };
        assert!(turned.weight(5.0, 0.0, 10.0) > 0.99);
        assert!(Mask::read_png("bad", b"not a png").is_err());
    }

    #[test]
    fn built_in_brushes_have_something_in_them() {
        let all = built_in();
        assert!(all.len() >= 6);
        for mask in &all {
            let max = mask.values.iter().cloned().fold(0.0, f32::max);
            let edge = mask.values[0];
            assert!(max > 0.5, "{} is too faint", mask.name);
            assert!(edge < 0.05, "{} doesn't fade at the corner", mask.name);
        }
    }
}
