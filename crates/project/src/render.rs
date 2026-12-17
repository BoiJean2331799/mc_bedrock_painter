//! Map pictures for the app: one RGBA image per tile, coloured by height and shaded as if
//! lit from the north-west, so slopes stand out. Water is blue, darker where deeper; land
//! goes from sand through green and brown to grey rock and white snow.

use crate::tile::{TILE, split};
use crate::{Project, Result};

/// Colours of land, by height above the sea, as (blocks above sea level, r, g, b).
const LAND: [(f32, [f32; 3]); 5] = [
    (0.0, [219.0, 207.0, 157.0]),
    (3.0, [104.0, 160.0, 72.0]),
    (30.0, [72.0, 124.0, 52.0]),
    (55.0, [128.0, 112.0, 90.0]),
    (80.0, [150.0, 150.0, 150.0]),
];

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// The colour of a column before shading.
pub fn colour(height: f32, sea_level: f32, snow_line: f32) -> [f32; 3] {
    if height < sea_level {
        let depth = ((sea_level - height) / 30.0).min(1.0);
        return lerp([64.0, 140.0, 214.0], [18.0, 44.0, 110.0], depth);
    }
    if height >= snow_line {
        return [240.0, 244.0, 248.0];
    }
    let above = height - sea_level;
    for pair in LAND.windows(2) {
        let ((h0, c0), (h1, c1)) = (pair[0], pair[1]);
        if above < h1 {
            return lerp(c0, c1, (above - h0) / (h1 - h0));
        }
    }
    LAND[LAND.len() - 1].1
}

impl Project {
    /// The tile's picture: (128 >> `lod`) pixels a side, RGBA, row by row. Each pixel shows
    /// one column out of every 2^`lod`, so far-out zoom levels stay quick. Columns without
    /// ground are see-through. `None` when there is no tile.
    pub fn tile_image(&mut self, key: (i32, i32), lod: u32) -> Result<Option<Vec<u8>>> {
        if self.tile(key)?.is_none() {
            return Ok(None);
        }
        let lod = lod.min(7);
        let step = 1i32 << lod;
        let size = TILE >> lod;
        let sea = self.settings.sea_level as f32;
        let snow = self
            .settings
            .snow_line
            .unwrap_or(self.settings.sea_level + 58) as f32;
        let (bx, bz) = (key.0 * TILE as i32, key.1 * TILE as i32);

        // Heights with one sample of border on each side, for shading across tile edges.
        let n = size + 2;
        let mut heights = vec![None; n * n];
        for sz in 0..n {
            for sx in 0..n {
                let x = bx + (sx as i32 - 1) * step;
                let z = bz + (sz as i32 - 1) * step;
                let (k, (lx, lz)) = split(x, z);
                heights[sz * n + sx] = if k == key {
                    self.tile(key)?.and_then(|t| t.height(lx, lz))
                } else {
                    self.height(x, z)?
                };
            }
        }

        let mut out = vec![0u8; size * size * 4];
        for pz in 0..size {
            for px in 0..size {
                let at = |dx: isize, dz: isize| {
                    heights[(pz as isize + 1 + dz) as usize * n + (px as isize + 1 + dx) as usize]
                };
                let Some(h) = at(0, 0) else { continue };
                // Light from the north-west: ground rising towards it is darker.
                let nw = at(-1, -1).unwrap_or(h);
                let se = at(1, 1).unwrap_or(h);
                let slope = (se - nw) / (2.0 * step as f32);
                let shade = if h < sea {
                    1.0
                } else {
                    (1.0 + slope * 0.9).clamp(0.45, 1.35)
                };
                let c = colour(h, sea, snow);
                let i = (pz * size + px) * 4;
                for ch in 0..3 {
                    out[i + ch] = (c[ch] * shade).clamp(0.0, 255.0) as u8;
                }
                out[i + 3] = 255;
            }
        }
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn colours_follow_height() {
        let water = colour(50.0, 62.0, 120.0);
        assert!(water[2] > water[0], "water is blue");
        let deep = colour(20.0, 62.0, 120.0);
        assert!(deep[2] < water[2], "deeper water is darker");
        assert_eq!(colour(130.0, 62.0, 120.0), [240.0, 244.0, 248.0]);
        let grass = colour(70.0, 62.0, 120.0);
        assert!(
            grass[1] > grass[0] && grass[1] > grass[2],
            "low land is green"
        );
    }

    #[test]
    fn tile_images_have_the_right_size_and_see_through_void() {
        let mut p = Project::new(Settings::default());
        for x in 0..64 {
            for z in 0..128 {
                p.set_height(x, z, Some(70.0 + x as f32 * 0.1)).unwrap();
            }
        }
        assert!(p.tile_image((5, 5), 0).unwrap().is_none());
        let full = p.tile_image((0, 0), 0).unwrap().unwrap();
        assert_eq!(full.len(), 128 * 128 * 4);
        assert_eq!(full[3], 255, "ground is solid");
        assert_eq!(full[(100 * 4) + 3], 0, "void is see-through");
        let small = p.tile_image((0, 0), 2).unwrap().unwrap();
        assert_eq!(small.len(), 32 * 32 * 4);
    }
}
