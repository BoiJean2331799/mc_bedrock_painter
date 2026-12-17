//! LevelDB keys for chunk records.
//!
//! An Overworld chunk key is the chunk x and z as little-endian i32s, then a tag byte,
//! then (for subchunks only) the subchunk y index. Other dimensions put a little-endian
//! i32 dimension id between the position and the tag.

/// The chunk record types this crate writes, by the tag byte of their key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Tag {
    /// Heightmap and 3D biomes.
    Data3D = 43,
    /// The chunk format version.
    Version = 44,
    /// One 16 x 16 x 16 subchunk; its y index follows the tag.
    SubChunkPrefix = 47,
    /// Block entities (chests, signs...), as concatenated little-endian NBT compounds.
    BlockEntity = 49,
    /// How far generation got; 2 means finished, so the game won't generate over it.
    FinalizedState = 54,
}

/// The dimension a chunk belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Dimension {
    #[default]
    Overworld,
    Nether,
    End,
}

/// Builds the key of one chunk record.
pub fn chunk_key(x: i32, z: i32, dimension: Dimension, tag: Tag, y_index: Option<i8>) -> Vec<u8> {
    let mut key = Vec::with_capacity(14);
    key.extend_from_slice(&x.to_le_bytes());
    key.extend_from_slice(&z.to_le_bytes());
    match dimension {
        Dimension::Overworld => {}
        Dimension::Nether => key.extend_from_slice(&1i32.to_le_bytes()),
        Dimension::End => key.extend_from_slice(&2i32.to_le_bytes()),
    }
    key.push(tag as u8);
    if let Some(y) = y_index {
        key.push(y as u8);
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overworld_subchunk_key() {
        let key = chunk_key(-1, 2, Dimension::Overworld, Tag::SubChunkPrefix, Some(-4));
        assert_eq!(key, vec![0xff, 0xff, 0xff, 0xff, 2, 0, 0, 0, 47, 0xfc]);
    }

    #[test]
    fn nether_version_key() {
        let key = chunk_key(0, 0, Dimension::Nether, Tag::Version, None);
        assert_eq!(key, vec![0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 44]);
    }
}
