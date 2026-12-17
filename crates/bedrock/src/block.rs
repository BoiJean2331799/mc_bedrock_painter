//! Bedrock block states: a name such as `minecraft:stone` plus named state values.

use crate::nbt::{Compound, Tag};

/// The block state version written into palettes. The game upgrades older versions on load,
/// so one fixed version is enough. This is 1.21.60.33, the value Arnis writes.
pub const BLOCK_STATE_VERSION: i32 = (1 << 24) | (21 << 16) | (60 << 8) | 33;

/// One block state, as a palette entry stores it.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub name: String,
    pub states: Vec<(String, Tag)>,
}

impl Block {
    /// A block with no states. A name without a namespace gets `minecraft:`.
    pub fn new(name: &str) -> Self {
        let name = if name.contains(':') {
            name.to_string()
        } else {
            format!("minecraft:{name}")
        };
        Block {
            name,
            states: Vec::new(),
        }
    }

    /// Adds one state value.
    pub fn with(mut self, key: &str, value: Tag) -> Self {
        self.states.push((key.to_string(), value));
        self
    }

    pub fn air() -> Self {
        Block::new("air")
    }

    pub fn is_air(&self) -> bool {
        self.name == "minecraft:air"
    }

    /// The palette entry: `name`, `states` and `version`.
    pub fn to_nbt(&self) -> Compound {
        vec![
            ("name".into(), Tag::String(self.name.clone())),
            ("states".into(), Tag::Compound(self.states.clone())),
            ("version".into(), Tag::Int(BLOCK_STATE_VERSION)),
        ]
    }

    /// Reads a palette entry back.
    pub fn from_nbt(entries: &Compound) -> Option<Self> {
        let root = Tag::Compound(entries.clone());
        let Some(Tag::String(name)) = root.get("name") else {
            return None;
        };
        let states = match root.get("states") {
            Some(Tag::Compound(s)) => s.clone(),
            _ => Vec::new(),
        };
        Some(Block {
            name: name.clone(),
            states,
        })
    }

    /// A text key that tells two states apart, used to give each distinct state one id.
    pub fn key(&self) -> String {
        format!("{}{:?}", self.name, self.states)
    }
}

/// Common blocks, with the states current Bedrock versions expect.
pub mod blocks {
    use super::Block;
    use crate::nbt::Tag;

    pub fn stone() -> Block {
        Block::new("stone")
    }
    pub fn dirt() -> Block {
        Block::new("dirt")
    }
    pub fn grass_block() -> Block {
        Block::new("grass_block")
    }
    pub fn sand() -> Block {
        Block::new("sand")
    }
    pub fn gravel() -> Block {
        Block::new("gravel")
    }
    pub fn snow_block() -> Block {
        Block::new("snow")
    }
    pub fn bedrock() -> Block {
        Block::new("bedrock").with("infiniburn_bit", Tag::bool(false))
    }
    /// Still water.
    pub fn water() -> Block {
        Block::new("water").with("liquid_depth", Tag::Int(0))
    }
}
