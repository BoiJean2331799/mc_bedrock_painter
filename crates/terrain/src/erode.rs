//! Erosion: rain that carves valleys and leaves sediment in them ([`hydraulic`]), and steep
//! slopes that crumble until they settle ([`thermal`]).
//!
//! Both work on a [`Field`] of heights in blocks, one value per column. Columns without
//! ground are `NaN`: water never flows through them and nothing is moved into them. A mask
//! of 0 to 1 per column says how much of the change each column takes, so a brush can erode
//! with a soft edge and a dialog can erode only part of the map.

/// Heights in blocks, `width` by `height`, row by row. `NaN` is a column without ground.
#[derive(Clone, Debug)]
pub struct Field {
    pub width: usize,
    pub height: usize,
    pub heights: Vec<f32>,
}

impl Field {
    pub fn new(width: usize, height: usize, heights: Vec<f32>) -> Self {
        assert_eq!(
            heights.len(),
            width * height,
            "a field needs width x height values"
        );
        Self {
            width,
            height,
            heights,
        }
    }

    fn at(&self, x: usize, z: usize) -> f32 {
        self.heights[z * self.width + x]
    }

    /// The height and slope at a point between columns, from the four columns around it.
    /// `None` when any of them has no ground.
    fn sample(&self, x: f32, z: f32) -> Option<(f32, f32, f32)> {
        let (cx, cz) = (x.floor() as usize, z.floor() as usize);
        let (u, v) = (x - cx as f32, z - cz as f32);
        let nw = self.at(cx, cz);
        let ne = self.at(cx + 1, cz);
        let sw = self.at(cx, cz + 1);
        let se = self.at(cx + 1, cz + 1);
        if nw.is_nan() || ne.is_nan() || sw.is_nan() || se.is_nan() {
            return None;
        }
        let gx = (ne - nw) * (1.0 - v) + (se - sw) * v;
        let gz = (sw - nw) * (1.0 - u) + (se - ne) * u;
        let h = nw * (1.0 - u) * (1.0 - v) + ne * u * (1.0 - v) + sw * (1.0 - u) * v + se * u * v;
        Some((h, gx, gz))
    }
}

/// Rain, as many single droplets that each run downhill, pick up ground where they speed
/// up and drop it where they slow down or climb.
#[derive(Clone, Copy, Debug)]
pub struct Hydraulic {
    /// How many droplets fall, in total.
    pub droplets: usize,
    /// How much ground a droplet can carry, relative to its speed, water and slope. Heights
    /// are in blocks, so this is far below the 4 often used for heights from 0 to 1.
    pub capacity: f32,
    /// How fast a droplet digs, 0 to 1.
    pub erode: f32,
    /// How fast a droplet drops what it carries when it is over capacity, 0 to 1.
    pub deposit: f32,
    /// How much a droplet keeps its direction instead of following the slope, 0 to 1.
    pub inertia: f32,
    /// Share of a droplet's water lost each step.
    pub evaporate: f32,
    /// How wide a droplet digs, in blocks. Wider makes smoother valleys.
    pub radius: f32,
    /// Steps before a droplet stops.
    pub lifetime: usize,
    pub seed: u32,
}

impl Default for Hydraulic {
    fn default() -> Self {
        Self {
            droplets: 0,
            capacity: 0.3,
            erode: 0.3,
            deposit: 0.3,
            inertia: 0.05,
            evaporate: 0.02,
            radius: 3.0,
            lifetime: 48,
            seed: 1,
        }
    }
}

/// Steep slopes crumble: where the ground drops more than `talus` blocks from one column to
/// the next, part of the difference slides down.
#[derive(Clone, Copy, Debug)]
pub struct Thermal {
    /// The steepest drop that stays, in blocks per block (1 is 45°).
    pub talus: f32,
    /// Share of the extra drop that slides each pass, 0 to 1.
    pub amount: f32,
    pub passes: usize,
}

impl Default for Thermal {
    fn default() -> Self {
        Self {
            talus: 1.2,
            amount: 0.5,
            passes: 20,
        }
    }
}

/// The steepest drop for an angle in degrees, as [`Thermal::talus`] takes it.
pub fn talus_for_angle(degrees: f32) -> f32 {
    degrees.clamp(5.0, 85.0).to_radians().tan()
}

/// A small fast random number generator, so a seed always gives the same erosion.
struct Rng(u64);

impl Rng {
    fn new(seed: u32) -> Self {
        Self(seed as u64 ^ 0x9E37_79B9_7F4A_7C15)
    }
    fn next(&mut self) -> f32 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Runs rain over the field. Droplets start only where `mask` is above 0, more often where
/// it is higher; each column keeps `mask` of its change. `mask` is `width * height` long.
pub fn hydraulic(field: &mut Field, mask: &[f32], rain: &Hydraulic) {
    let (w, h) = (field.width, field.height);
    assert_eq!(mask.len(), w * h, "the mask needs one value per column");
    if w < 3 || h < 3 || rain.droplets == 0 {
        return;
    }
    let before = field.heights.clone();

    // The columns a droplet digs from, around the column it is over, with their shares.
    let r = rain.radius.max(1.0);
    let reach = r.ceil() as i32;
    let mut brush = Vec::new();
    for dz in -reach..=reach {
        for dx in -reach..=reach {
            let d = ((dx * dx + dz * dz) as f32).sqrt();
            if d < r {
                brush.push((dx, dz, r - d));
            }
        }
    }
    let total: f32 = brush.iter().map(|b| b.2).sum();
    for b in &mut brush {
        b.2 /= total;
    }

    let mut rng = Rng::new(rain.seed);
    let gravity = 4.0;
    let min_capacity = 0.01;
    // Give up on finding a start for a droplet after this many tries in a row, for a mask
    // that is nearly all zero.
    let mut misses = 0;
    let mut fallen = 0;
    while fallen < rain.droplets {
        let mut x = rng.next() * (w - 1) as f32;
        let mut z = rng.next() * (h - 1) as f32;
        let m = mask[z as usize * w + x as usize];
        if m <= 0.0 || rng.next() > m {
            misses += 1;
            if misses > 10_000 {
                break;
            }
            continue;
        }
        misses = 0;
        fallen += 1;

        let (mut dx, mut dz) = (0.0f32, 0.0f32);
        let (mut speed, mut water, mut sediment) = (1.0f32, 1.0f32, 0.0f32);
        for _ in 0..rain.lifetime {
            let Some((height, gx, gz)) = field.sample(x, z) else {
                break;
            };
            let (cx, cz) = (x.floor() as usize, z.floor() as usize);
            let (u, v) = (x - cx as f32, z - cz as f32);

            dx = dx * rain.inertia - gx * (1.0 - rain.inertia);
            dz = dz * rain.inertia - gz * (1.0 - rain.inertia);
            let len = (dx * dx + dz * dz).sqrt();
            if len < 1e-6 {
                break;
            }
            dx /= len;
            dz /= len;
            let (nx, nz) = (x + dx, z + dz);
            if nx < 0.0 || nz < 0.0 || nx >= (w - 1) as f32 || nz >= (h - 1) as f32 {
                break;
            }
            let Some((new_height, _, _)) = field.sample(nx, nz) else {
                break;
            };
            let drop = new_height - height;
            let capacity = (-drop * speed * water * rain.capacity).max(min_capacity);

            if sediment > capacity || drop > 0.0 {
                // Fill the dip it climbs out of, or drop what it can't carry.
                let amount = if drop > 0.0 {
                    drop.min(sediment)
                } else {
                    (sediment - capacity) * rain.deposit
                };
                sediment -= amount;
                let i = cz * w + cx;
                for (j, share) in [
                    (i, (1.0 - u) * (1.0 - v)),
                    (i + 1, u * (1.0 - v)),
                    (i + w, (1.0 - u) * v),
                    (i + w + 1, u * v),
                ] {
                    field.heights[j] += amount * share;
                }
            } else {
                // Dig, but never deeper than the drop, so it can't dig a hole.
                let amount = ((capacity - sediment) * rain.erode).min(-drop);
                let mut dug = 0.0;
                for &(bx, bz, share) in &brush {
                    let (px, pz) = (cx as i32 + bx, cz as i32 + bz);
                    if px < 0 || pz < 0 || px >= w as i32 || pz >= h as i32 {
                        continue;
                    }
                    let j = pz as usize * w + px as usize;
                    if field.heights[j].is_nan() {
                        continue;
                    }
                    field.heights[j] -= amount * share;
                    dug += amount * share;
                }
                sediment += dug;
            }

            speed = (speed * speed - drop * gravity).max(0.0).sqrt();
            water *= 1.0 - rain.evaporate;
            x = nx;
            z = nz;
        }
        // Where it stops, it leaves what it still carries, spread out like it digs, so no
        // ground is lost and no spike is left.
        if sediment > 0.0 {
            let (cx, cz) = (x.floor() as i32, z.floor() as i32);
            let spots: Vec<(usize, f32)> = brush
                .iter()
                .filter_map(|&(bx, bz, share)| {
                    let (px, pz) = (cx + bx, cz + bz);
                    if px < 0 || pz < 0 || px >= w as i32 || pz >= h as i32 {
                        return None;
                    }
                    let j = pz as usize * w + px as usize;
                    (!field.heights[j].is_nan()).then_some((j, share))
                })
                .collect();
            let total: f32 = spots.iter().map(|s| s.1).sum();
            for (j, share) in spots {
                field.heights[j] += sediment * share / total;
            }
        }
    }
    blend(field, &before, mask);
}

/// Lets steep slopes crumble. Each column keeps `mask` of its change.
pub fn thermal(field: &mut Field, mask: &[f32], slide: &Thermal) {
    let (w, h) = (field.width, field.height);
    assert_eq!(mask.len(), w * h, "the mask needs one value per column");
    let before = field.heights.clone();
    const NEIGHBOURS: [(i32, i32, f32); 8] = [
        (-1, 0, 1.0),
        (1, 0, 1.0),
        (0, -1, 1.0),
        (0, 1, 1.0),
        (-1, -1, std::f32::consts::SQRT_2),
        (1, -1, std::f32::consts::SQRT_2),
        (-1, 1, std::f32::consts::SQRT_2),
        (1, 1, std::f32::consts::SQRT_2),
    ];
    let mut delta = vec![0.0f32; w * h];
    for _ in 0..slide.passes {
        delta.iter_mut().for_each(|d| *d = 0.0);
        let mut moved = false;
        for z in 0..h {
            for x in 0..w {
                let i = z * w + x;
                let here = field.heights[i];
                if here.is_nan() || mask[i] <= 0.0 {
                    continue;
                }
                // How far past the steepest allowed drop each lower neighbour is.
                let mut over = [0.0f32; 8];
                let (mut sum, mut most) = (0.0f32, 0.0f32);
                for (k, &(ox, oz, dist)) in NEIGHBOURS.iter().enumerate() {
                    let (px, pz) = (x as i32 + ox, z as i32 + oz);
                    if px < 0 || pz < 0 || px >= w as i32 || pz >= h as i32 {
                        continue;
                    }
                    let there = field.heights[pz as usize * w + px as usize];
                    if there.is_nan() {
                        continue;
                    }
                    let extra = (here - there) - slide.talus * dist;
                    if extra > 0.0 {
                        over[k] = extra;
                        sum += extra;
                        most = most.max(extra);
                    }
                }
                if sum <= 0.0 {
                    continue;
                }
                // Half the largest extra drop evens it out; `amount` of that slides.
                let slid = most * 0.5 * slide.amount;
                delta[i] -= slid;
                for (k, &(ox, oz, _)) in NEIGHBOURS.iter().enumerate() {
                    if over[k] > 0.0 {
                        let j = (z as i32 + oz) as usize * w + (x as i32 + ox) as usize;
                        delta[j] += slid * over[k] / sum;
                    }
                }
                moved = true;
            }
        }
        if !moved {
            break;
        }
        for (v, d) in field.heights.iter_mut().zip(&delta) {
            *v += d;
        }
    }
    blend(field, &before, mask);
}

/// Each column keeps `mask` of its change from `before`.
fn blend(field: &mut Field, before: &[f32], mask: &[f32]) {
    for ((v, &b), &m) in field.heights.iter_mut().zip(before).zip(mask) {
        if b.is_nan() {
            *v = b;
        } else {
            *v = b + (*v - b) * m.clamp(0.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cone 40 blocks high in the middle of a 64 x 64 field, on a base at 60.
    fn cone() -> Field {
        let mut heights = Vec::new();
        for z in 0..64 {
            for x in 0..64 {
                let d = (((x as f32 - 31.5).powi(2) + (z as f32 - 31.5).powi(2)).sqrt()) / 28.0;
                heights.push(60.0 + 40.0 * (1.0 - d).max(0.0));
            }
        }
        Field::new(64, 64, heights)
    }

    fn sum(f: &Field) -> f32 {
        f.heights.iter().filter(|v| !v.is_nan()).sum()
    }

    #[test]
    fn rain_carves_the_cone_and_keeps_most_of_the_ground() {
        let mut f = cone();
        let before = f.clone();
        let rain = Hydraulic {
            droplets: 4000,
            ..Default::default()
        };
        hydraulic(&mut f, &vec![1.0; 64 * 64], &rain);
        let changed = f
            .heights
            .iter()
            .zip(&before.heights)
            .filter(|(a, b)| (*a - *b).abs() > 0.05)
            .count();
        assert!(changed > 500, "only {changed} columns changed");
        // Ground is moved, not made or lost.
        let lost = sum(&before) - sum(&f);
        assert!(
            lost.abs() < sum(&before) * 0.0005,
            "rain made or lost {lost} blocks"
        );
        // The top is lower and nothing got higher than it was.
        assert!(f.at(32, 32) < before.at(32, 32));
        assert!(f.heights.iter().all(|v| *v <= 100.5));
    }

    #[test]
    fn the_same_seed_gives_the_same_rain() {
        let rain = Hydraulic {
            droplets: 500,
            ..Default::default()
        };
        let (mut a, mut b) = (cone(), cone());
        hydraulic(&mut a, &vec![1.0; 64 * 64], &rain);
        hydraulic(&mut b, &vec![1.0; 64 * 64], &rain);
        assert_eq!(a.heights, b.heights);
    }

    #[test]
    fn the_mask_keeps_columns_as_they_were() {
        let mut f = cone();
        let before = f.clone();
        // Only the left half may change.
        let mask: Vec<f32> = (0..64 * 64)
            .map(|i| if i % 64 < 32 { 1.0 } else { 0.0 })
            .collect();
        hydraulic(
            &mut f,
            &mask,
            &Hydraulic {
                droplets: 2000,
                ..Default::default()
            },
        );
        thermal(&mut f, &mask, &Thermal::default());
        for i in 0..64 * 64 {
            if i % 64 >= 32 {
                assert_eq!(f.heights[i], before.heights[i]);
            }
        }
    }

    #[test]
    fn a_cliff_crumbles_to_the_slope_it_allows() {
        // A wall 30 blocks high down the middle.
        let heights: Vec<f32> = (0..32 * 32)
            .map(|i| if i % 32 < 16 { 90.0 } else { 60.0 })
            .collect();
        let mut f = Field::new(32, 32, heights);
        let before = sum(&f);
        thermal(
            &mut f,
            &vec![1.0; 32 * 32],
            &Thermal {
                talus: 1.0,
                amount: 0.5,
                passes: 400,
            },
        );
        assert!(
            (sum(&f) - before).abs() < 0.5,
            "crumbling made or lost ground"
        );
        let steepest = (0..31)
            .map(|x| (f.at(x, 16) - f.at(x + 1, 16)).abs())
            .fold(0.0, f32::max);
        assert!(steepest < 1.3, "still a drop of {steepest} blocks");
    }

    #[test]
    fn nothing_moves_into_columns_without_ground() {
        let mut f = cone();
        for z in 0..64 {
            f.heights[z * 64 + 40] = f32::NAN;
        }
        hydraulic(
            &mut f,
            &vec![1.0; 64 * 64],
            &Hydraulic {
                droplets: 2000,
                ..Default::default()
            },
        );
        thermal(&mut f, &vec![1.0; 64 * 64], &Thermal::default());
        for z in 0..64 {
            assert!(f.heights[z * 64 + 40].is_nan());
        }
        assert!(
            f.heights
                .iter()
                .enumerate()
                .all(|(i, v)| i % 64 == 40 || !v.is_nan())
        );
    }

    #[test]
    fn angle_to_talus() {
        assert!((talus_for_angle(45.0) - 1.0).abs() < 1e-5);
        assert!(talus_for_angle(60.0) > 1.7);
    }
}
