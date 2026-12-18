//! Writes Minecraft Bedrock Edition worlds.
//!
//! The pieces, from the bottom up:
//! - [`nbt`]: little-endian NBT, used by level.dat and block palettes
//! - [`block`]: block states (name and states)
//! - [`subchunk`]: 16 x 16 x 16 cubes of blocks, palette and packed indices
//! - [`keys`]: LevelDB keys of chunk records
//! - [`db`]: LevelDB with Bedrock's compressors
//! - [`level_dat`]: world settings
//! - [`world`]: an in-memory world you fill with blocks and save
//! - [`structure`]: `.mcstructure` files, read, turned and mirrored
//! - [`pack`]: add-on packs written into a world
//! - [`update`]: re-exporting into a world, rewriting only the chunks that changed
//!
//! The format details follow the Minecraft Wiki's "Bedrock Edition level format" page and
//! Arnis (Apache-2.0, github.com/louis-e/arnis), whose Bedrock writer is tested in game.

pub mod block;
pub mod db;
pub mod keys;
pub mod level_dat;
pub mod nbt;
pub mod pack;
pub mod stream;
pub mod structure;
pub mod subchunk;
pub mod update;
pub mod world;

pub use block::{Block, blocks};
pub use level_dat::{Beyond, GameMode};
pub use pack::{PackKind, WorldPack};
pub use stream::{Export, Target, safe_folder_name};
pub use structure::Structure;
pub use update::UpdateReport;
pub use world::{Chunk, SaveError, World};
