//! A tile: 128 x 128 columns, each with a height and a strength for every paint layer.
//!
//! Heights are fixed-point: 256 steps per block, so brushes can raise ground by a fraction
//! of a block and many small strokes still add up. A column can also be void (no ground).

use std::collections::BTreeMap;

/// Columns along each side of a tile.
pub const TILE: usize = 128;
/// Columns in a tile.
pub const AREA: usize = TILE * TILE;
/// Height steps per block.
pub const STEPS: i32 = terrain::generate::HEIGHT_STEPS;
/// The stored height of a column with no ground.
pub const VOID: i32 = i32::MIN;

/// A paint layer's id inside a project. Names live in the project file.
pub type LayerId = u16;

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// Fixed-point heights, `x + z * TILE`, or [`VOID`].
    heights: Box<[i32; AREA]>,
    /// One strength (0 to 255) per column for each layer painted in this tile.
    layers: BTreeMap<LayerId, Box<[u8; AREA]>>,
}

impl Default for Tile {
    fn default() -> Self {
        Self::void()
    }
}

impl Tile {
    /// A tile with no ground in it.
    pub fn void() -> Self {
        Tile {
            heights: Box::new([VOID; AREA]),
            layers: BTreeMap::new(),
        }
    }

    fn index(x: usize, z: usize) -> usize {
        debug_assert!(x < TILE && z < TILE);
        x + z * TILE
    }

    /// The height in blocks, or `None` for void.
    pub fn height(&self, x: usize, z: usize) -> Option<f32> {
        let raw = self.heights[Self::index(x, z)];
        (raw != VOID).then(|| raw as f32 / STEPS as f32)
    }

    /// The raw fixed-point height, [`VOID`] included.
    pub fn raw_height(&self, x: usize, z: usize) -> i32 {
        self.heights[Self::index(x, z)]
    }

    /// Sets the height in blocks, rounded to the nearest step; `None` makes the column void.
    pub fn set_height(&mut self, x: usize, z: usize, height: Option<f32>) {
        self.heights[Self::index(x, z)] = match height {
            Some(h) => terrain::generate::to_steps(h),
            None => VOID,
        };
    }

    pub fn layer(&self, layer: LayerId, x: usize, z: usize) -> u8 {
        self.layers
            .get(&layer)
            .map_or(0, |mask| mask[Self::index(x, z)])
    }

    pub fn set_layer(&mut self, layer: LayerId, x: usize, z: usize, strength: u8) {
        let index = Self::index(x, z);
        match self.layers.get_mut(&layer) {
            Some(mask) => {
                mask[index] = strength;
                if strength == 0 && mask.iter().all(|&s| s == 0) {
                    self.layers.remove(&layer);
                }
            }
            None if strength == 0 => {}
            None => {
                let mut mask = Box::new([0; AREA]);
                mask[index] = strength;
                self.layers.insert(layer, mask);
            }
        }
    }

    /// The layers painted somewhere in this tile.
    pub fn painted_layers(&self) -> impl Iterator<Item = LayerId> + '_ {
        self.layers.keys().copied()
    }

    pub fn remove_layer(&mut self, layer: LayerId) {
        self.layers.remove(&layer);
    }

    /// True when every column is void and nothing is painted.
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty() && self.heights.iter().all(|&h| h == VOID)
    }

    /// Memory used, roughly, in bytes; undo history uses it to stay inside its budget.
    pub fn size(&self) -> usize {
        AREA * 4 + self.layers.len() * AREA
    }

    /// The tile as bytes: "BPT1", the heights as little-endian i32, a u16 layer count,
    /// then each layer's u16 id and one byte per column.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + AREA * 4 + 2 + self.layers.len() * (2 + AREA));
        out.extend_from_slice(b"BPT1");
        for h in self.heights.iter() {
            out.extend_from_slice(&h.to_le_bytes());
        }
        out.extend_from_slice(&(self.layers.len() as u16).to_le_bytes());
        for (id, mask) in &self.layers {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&mask[..]);
        }
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let take = |at: &mut usize, n: usize| -> Result<&[u8], String> {
            let part = bytes.get(*at..*at + n).ok_or("tile data is cut short")?;
            *at += n;
            Ok(part)
        };
        let mut at = 0;
        if take(&mut at, 4)? != b"BPT1" {
            return Err("not a tile (wrong magic)".into());
        }
        let mut tile = Tile::void();
        for (h, raw) in tile
            .heights
            .iter_mut()
            .zip(take(&mut at, AREA * 4)?.chunks_exact(4))
        {
            *h = i32::from_le_bytes(raw.try_into().unwrap());
        }
        let count = u16::from_le_bytes(take(&mut at, 2)?.try_into().unwrap());
        for _ in 0..count {
            let id = u16::from_le_bytes(take(&mut at, 2)?.try_into().unwrap());
            let mut mask = Box::new([0; AREA]);
            mask.copy_from_slice(take(&mut at, AREA)?);
            tile.layers.insert(id, mask);
        }
        if at != bytes.len() {
            return Err("tile data has extra bytes at the end".into());
        }
        Ok(tile)
    }
}

/// The tile holding a world column, and the column's place inside it.
pub fn split(x: i32, z: i32) -> ((i32, i32), (usize, usize)) {
    let t = TILE as i32;
    (
        (x.div_euclid(t), z.div_euclid(t)),
        (x.rem_euclid(t) as usize, z.rem_euclid(t) as usize),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heights_are_fixed_point_and_void_by_default() {
        let mut t = Tile::void();
        assert!(t.is_empty());
        assert_eq!(t.height(5, 5), None);
        t.set_height(5, 5, Some(70.3));
        assert_eq!(t.raw_height(5, 5), 17997);
        assert!((t.height(5, 5).unwrap() - 70.3).abs() < 1.0 / 256.0);
        t.set_height(1, 2, Some(-10.5));
        assert_eq!(t.height(1, 2), Some(-10.5));
        t.set_height(5, 5, None);
        t.set_height(1, 2, None);
        assert!(t.is_empty());
    }

    #[test]
    fn layers_are_created_and_dropped_as_needed() {
        let mut t = Tile::void();
        t.set_layer(3, 0, 0, 0);
        assert_eq!(t.painted_layers().count(), 0);
        t.set_layer(3, 127, 127, 200);
        assert_eq!(t.layer(3, 127, 127), 200);
        assert_eq!(t.layer(4, 127, 127), 0);
        assert_eq!(t.painted_layers().collect::<Vec<_>>(), vec![3]);
        t.set_layer(3, 127, 127, 0);
        assert_eq!(t.painted_layers().count(), 0);
    }

    #[test]
    fn bytes_round_trip_and_bad_bytes_are_refused() {
        let mut t = Tile::void();
        t.set_height(0, 0, Some(64.0));
        t.set_height(127, 3, Some(-63.25));
        t.set_layer(7, 9, 9, 255);
        let bytes = t.to_bytes();
        assert_eq!(Tile::from_bytes(&bytes).unwrap(), t);
        assert!(Tile::from_bytes(&bytes[..bytes.len() - 1]).is_err());
        assert!(Tile::from_bytes(b"XXXX").is_err());
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(Tile::from_bytes(&extra).is_err());
    }

    #[test]
    fn split_handles_negative_positions() {
        assert_eq!(split(0, 0), ((0, 0), (0, 0)));
        assert_eq!(split(127, 128), ((0, 1), (127, 0)));
        assert_eq!(split(-1, -128), ((-1, -1), (127, 0)));
        assert_eq!(split(-129, 5), ((-2, 0), (127, 5)));
    }
}
