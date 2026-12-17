//! A made-up island heightmap, for trying the tool without a heightmap of your own.
//! It layers smooth noise at several sizes and lowers it towards the edges, so the
//! middle rises from the sea and the corners are open water.

use rayon::prelude::*;

use crate::heightmap::Heightmap;

/// A `size` x `size` island as a 16-bit heightmap. The same seed always gives the same island.
pub fn island(size: usize, seed: u32) -> Heightmap {
    let half = size as f32 / 2.0;
    let values: Vec<f32> = (0..size * size)
        .into_par_iter()
        .map(|i| {
            let (x, y) = ((i % size) as f32, (i / size) as f32);
            // Distance from the middle: 0 there, 1 at the middle of each edge.
            let d = (((x - half) / half).powi(2) + ((y - half) / half).powi(2)).sqrt();
            let n = fbm(x / size as f32 * 5.0, y / size as f32 * 5.0, seed);
            let e = (0.5 * n + (1.0 - d) - 0.2).clamp(0.0, 1.0);
            // Flatter lowlands, sharper peaks.
            e.powf(1.2) * 65535.0
        })
        .collect();
    Heightmap::from_values(size, size, 65535.0, values)
}

/// Six layers of value noise, each twice as fine and half as strong. About 0 to 1.
pub fn fbm(x: f32, y: f32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut total) = (0.0, 0.5, 1.0, 0.0);
    for octave in 0..6 {
        sum += amp * value_noise(x * freq, y * freq, seed.wrapping_add(octave * 1013));
        total += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / total
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (tx, ty) = (smooth(x - xi as f32), smooth(y - yi as f32));
    let a = hash(xi, yi, seed);
    let b = hash(xi + 1, yi, seed);
    let c = hash(xi, yi + 1, seed);
    let d = hash(xi + 1, yi + 1, seed);
    let top = a + (b - a) * tx;
    let bottom = c + (d - c) * tx;
    top + (bottom - top) * ty
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// A number from 0 to 1 that depends only on the grid point and the seed.
fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_island_and_water_at_the_corners() {
        let a = island(64, 7);
        assert_eq!(a.values(), island(64, 7).values());
        assert_ne!(a.values(), island(64, 8).values());
        assert_eq!(a.get(0, 0), 0.0);
        assert!(a.get(32, 32) > 20000.0, "{}", a.get(32, 32));
    }
}
