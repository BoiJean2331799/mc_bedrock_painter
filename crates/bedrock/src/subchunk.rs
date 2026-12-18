//! Bedrock subchunks: one 16 x 16 x 16 cube of blocks, stored as a palette and packed indices.
//!
//! Layout of format version 9, the one current games write:
//!
//! ```text
//! u8  version (9)
//! u8  number of storage layers (1, or 2 when the second holds water in waterlogged blocks)
//! i8  y index of this subchunk (-4 is the bottom of the Overworld)
//! per layer:
//!   u8   (bits per block << 1) | runtime flag (0 on disk)
//!   u32  words, little-endian, 32 / bits indices per word, none split across two words
//!   u32  palette length, little-endian
//!   NBT  one little-endian compound per palette entry: name, states, version
//! ```
//!
//! Indices go in X, Z, Y order with Y changing fastest: index = x * 256 + z * 16 + y.

use crate::block::Block;
use crate::nbt;

/// Index of a block inside a subchunk, in Bedrock's order.
#[inline]
pub fn index(x: usize, y: usize, z: usize) -> usize {
    (x << 8) | (z << 4) | y
}

/// The bit widths Bedrock accepts for packed indices.
const VALID_BITS: [u8; 8] = [1, 2, 3, 4, 5, 6, 8, 16];

/// The smallest valid width that can count `palette_len` entries.
pub fn bits_per_block(palette_len: usize) -> u8 {
    VALID_BITS
        .into_iter()
        .find(|&bits| palette_len <= 1usize << bits)
        .unwrap_or(16)
}

/// One storage layer: its palette and 4096 indices into it.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub palette: Vec<Block>,
    pub indices: Vec<u16>,
}

/// Encodes a subchunk with one storage layer.
pub fn encode(y_index: i8, layer: &Layer) -> Vec<u8> {
    encode_layers(y_index, std::slice::from_ref(layer))
}

/// Encodes a subchunk with one or more storage layers. The second layer holds water
/// inside waterlogged blocks.
pub fn encode_layers(y_index: i8, layers: &[Layer]) -> Vec<u8> {
    assert!(
        !layers.is_empty() && layers.len() < 256,
        "a subchunk holds 1 to 255 layers"
    );
    let mut out = Vec::with_capacity(2048 * layers.len());
    out.extend_from_slice(&[9, layers.len() as u8, y_index as u8]);
    for layer in layers {
        write_layer(&mut out, layer);
    }
    out
}

fn write_layer(out: &mut Vec<u8>, layer: &Layer) {
    assert_eq!(layer.indices.len(), 4096, "a layer holds 4096 blocks");
    let bits = bits_per_block(layer.palette.len());
    out.push(bits << 1);
    let per_word = 32 / usize::from(bits);
    let mask = (1u32 << bits) - 1;
    for start in (0..4096).step_by(per_word) {
        let mut word = 0u32;
        for (slot, &i) in layer.indices[start..(start + per_word).min(4096)]
            .iter()
            .enumerate()
        {
            word |= (u32::from(i) & mask) << (u32::from(bits) * slot as u32);
        }
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&(layer.palette.len() as u32).to_le_bytes());
    for block in &layer.palette {
        nbt::write_root(out, "", &block.to_nbt());
    }
}

/// Decodes a subchunk written in format 8 or 9. Returns its y index (if stored) and its layers.
/// Used by tests and by tools that check an exported world.
pub fn decode(bytes: &[u8]) -> Result<(Option<i8>, Vec<Layer>), String> {
    let mut pos = 0usize;
    let take = |pos: &mut usize, n: usize| -> Result<&[u8], String> {
        let end = *pos + n;
        if end > bytes.len() {
            return Err(format!("subchunk ends early at byte {}", *pos));
        }
        let s = &bytes[*pos..end];
        *pos = end;
        Ok(s)
    };
    let version = take(&mut pos, 1)?[0];
    if version != 8 && version != 9 {
        return Err(format!("subchunk format {version} is not 8 or 9"));
    }
    let layer_count = take(&mut pos, 1)?[0];
    let y_index = if version == 9 {
        Some(take(&mut pos, 1)?[0] as i8)
    } else {
        None
    };
    let mut layers = Vec::new();
    for _ in 0..layer_count {
        let header = take(&mut pos, 1)?[0];
        if header & 1 == 1 {
            return Err("runtime palette ids are not used on disk".into());
        }
        let bits = header >> 1;
        let mut indices = vec![0u16; 4096];
        if bits != 0 {
            let per_word = 32 / usize::from(bits);
            let words = 4096usize.div_ceil(per_word);
            let mask = (1u32 << bits) - 1;
            for w in 0..words {
                let word = u32::from_le_bytes(take(&mut pos, 4)?.try_into().unwrap());
                for slot in 0..per_word {
                    let i = w * per_word + slot;
                    if i < 4096 {
                        indices[i] = ((word >> (u32::from(bits) * slot as u32)) & mask) as u16;
                    }
                }
            }
        }
        let palette_len = if bits == 0 {
            1
        } else {
            u32::from_le_bytes(take(&mut pos, 4)?.try_into().unwrap()) as usize
        };
        let mut palette = Vec::with_capacity(palette_len);
        for _ in 0..palette_len {
            let (_, entries, used) = nbt::read_root(&bytes[pos..]).map_err(|e| e.to_string())?;
            pos += used;
            palette.push(Block::from_nbt(&entries).ok_or("palette entry has no name")?);
        }
        if let Some(&bad) = indices.iter().find(|&&i| usize::from(i) >= palette.len()) {
            return Err(format!(
                "index {bad} is past the palette of {}",
                palette.len()
            ));
        }
        layers.push(Layer { palette, indices });
    }
    Ok((y_index, layers))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::blocks;

    #[test]
    fn bit_widths() {
        assert_eq!(bits_per_block(1), 1);
        assert_eq!(bits_per_block(2), 1);
        assert_eq!(bits_per_block(3), 2);
        assert_eq!(bits_per_block(17), 5);
        assert_eq!(bits_per_block(65), 8);
        assert_eq!(bits_per_block(300), 16);
    }

    #[test]
    fn round_trip_with_three_bit_words() {
        // 5 blocks need 3 bits: 10 per word, with 2 bits left over in each word.
        let palette = vec![
            Block::air(),
            blocks::stone(),
            blocks::dirt(),
            blocks::grass_block(),
            blocks::bedrock(),
        ];
        let indices: Vec<u16> = (0..4096).map(|i| ((i * 7 + i / 13) % 5) as u16).collect();
        let layer = Layer { palette, indices };
        let bytes = encode(-4, &layer);
        let (y, layers) = decode(&bytes).unwrap();
        assert_eq!(y, Some(-4));
        assert_eq!(layers, vec![layer]);
    }

    #[test]
    fn header_bytes() {
        let layer = Layer {
            palette: vec![blocks::stone()],
            indices: vec![0; 4096],
        };
        let bytes = encode(2, &layer);
        assert_eq!(&bytes[..4], &[9, 1, 2, 1 << 1]);
        // 1 bit per block: 32 per word, 128 words.
        let palette_len_at = 4 + 128 * 4;
        assert_eq!(
            &bytes[palette_len_at..palette_len_at + 4],
            &1u32.to_le_bytes()
        );
    }

    #[test]
    fn index_order_is_xzy() {
        assert_eq!(index(0, 1, 0), 1);
        assert_eq!(index(0, 0, 1), 16);
        assert_eq!(index(1, 0, 0), 256);
        assert_eq!(index(15, 15, 15), 4095);
    }
}
