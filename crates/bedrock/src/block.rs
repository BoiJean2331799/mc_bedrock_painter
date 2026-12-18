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
    /// The block state version this was saved with, when it isn't
    /// [`BLOCK_STATE_VERSION`]. Structures saved by older games hold old names such as
    /// `minecraft:log` with an `old_log_type` state; the game upgrades them on load only
    /// when they keep their old version.
    pub version: Option<i32>,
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
            version: None,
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
            (
                "version".into(),
                Tag::Int(self.version.unwrap_or(BLOCK_STATE_VERSION)),
            ),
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
        let version = match root.get("version") {
            Some(Tag::Int(v)) if *v != BLOCK_STATE_VERSION => Some(*v),
            _ => None,
        };
        Some(Block {
            name: name.clone(),
            states,
            version,
        })
    }

    /// A text key that tells two states apart, used to give each distinct state one id.
    pub fn key(&self) -> String {
        match self.version {
            Some(v) => format!("{}{:?}@{v}", self.name, self.states),
            None => format!("{}{:?}", self.name, self.states),
        }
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
    /// Still lava.
    pub fn lava() -> Block {
        Block::new("lava").with("liquid_depth", Tag::Int(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_versions_are_kept_and_the_current_one_is_left_out() {
        // A 1.18 structure's planks: the game upgrades the name only if the version stays.
        let mut old = Block::new("planks").with("wood_type", Tag::String("spruce".into()));
        old.version = Some(0x0112_0001);
        let back = Block::from_nbt(&old.to_nbt()).unwrap();
        assert_eq!(back, old);
        assert_ne!(
            back.key(),
            Block::new("planks")
                .with("wood_type", Tag::String("spruce".into()))
                .key()
        );

        let now = blocks::stone();
        assert_eq!(Block::from_nbt(&now.to_nbt()).unwrap(), now);
    }
}
