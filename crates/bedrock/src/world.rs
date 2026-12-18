//! An in-memory world that can be saved as a Bedrock world folder or `.mcworld` file.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::block::Block;
use crate::keys::{self, Dimension, Tag as KeyTag};
use crate::level_dat::{Beyond, GameMode, LevelSettings};
use crate::nbt::{Compound, Tag as NbtTag};
use crate::subchunk::{self, Layer};

/// The Overworld's lowest and highest block.
pub const MIN_Y: i32 = -64;
pub const MAX_Y: i32 = 319;
const MIN_SUBCHUNK: i32 = MIN_Y >> 4; // -4
const MAX_SUBCHUNK: i32 = MAX_Y >> 4; // 19

/// Chunk format 42, used since 1.21.120.
pub const CHUNK_VERSION: u8 = 42;

/// Biome ids used by this crate. Bedrock stores biomes as numbers.
pub mod biomes {
    pub const OCEAN: i32 = 0;
    pub const PLAINS: i32 = 1;
    pub const FOREST: i32 = 4;
    pub const BEACH: i32 = 16;
}

/// One subchunk: 16 x 16 x 16 block ids in Bedrock's x, z, y order. 0 is always air.
/// A subchunk that holds one block everywhere (solid stone, open air) keeps one id
/// instead of 4096, which keeps large worlds small in memory.
#[derive(Clone)]
enum Section {
    Uniform(u16),
    Full(Box<[u16; 4096]>),
}

impl Section {
    fn get(&self, index: usize) -> u16 {
        match self {
            Section::Uniform(id) => *id,
            Section::Full(ids) => ids[index],
        }
    }

    fn set(&mut self, index: usize, id: u16) {
        match self {
            Section::Uniform(current) if *current == id => {}
            Section::Uniform(current) => {
                let mut ids = Box::new([*current; 4096]);
                ids[index] = id;
                *self = Section::Full(ids);
            }
            Section::Full(ids) => ids[index] = id,
        }
    }

    /// Turns a full section that holds a single id back into a uniform one.
    fn compact(&mut self) {
        if let Section::Full(ids) = self {
            let first = ids[0];
            if ids.iter().all(|&id| id == first) {
                *self = Section::Uniform(first);
            }
        }
    }

    fn is_air(&self) -> bool {
        match self {
            Section::Uniform(id) => *id == 0,
            Section::Full(ids) => ids.iter().all(|&id| id == 0),
        }
    }

    /// The highest non-air y (0 to 15) in one column of this section.
    fn top_in_column(&self, x: usize, z: usize) -> Option<usize> {
        match self {
            Section::Uniform(0) => None,
            Section::Uniform(_) => Some(15),
            Section::Full(ids) => (0..16).rev().find(|&y| ids[subchunk::index(x, y, z)] != 0),
        }
    }
}

/// One chunk (16 x 16 columns) that can be built on its own, for example on another
/// thread, and then added to a [`World`] with [`World::insert_chunk`].
/// Coordinates inside a chunk run from 0 to 15; block ids come from [`World::id`].
#[derive(Clone, Default)]
pub struct Chunk {
    sections: BTreeMap<i8, Section>,
    biome: Option<i32>,
    /// Biome of each column, x + z * 16, when columns differ.
    column_biomes: Option<Box<[i32; 256]>>,
    /// The second storage layer: water inside waterlogged blocks. Most chunks have none.
    water: BTreeMap<i8, Section>,
    /// Block entities (chest contents, sign text), each with its x, y and z set.
    block_entities: Vec<Compound>,
}

impl Chunk {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets one block. `x` and `z` are 0 to 15; blocks outside the build limits are ignored.
    pub fn set(&mut self, x: usize, y: i32, z: usize, id: u16) {
        if !(MIN_Y..=MAX_Y).contains(&y) {
            return;
        }
        let section_y = (y >> 4) as i8;
        let index = subchunk::index(x, (y & 15) as usize, z);
        match self.sections.get_mut(&section_y) {
            Some(section) => section.set(index, id),
            None if id == 0 => {}
            None => {
                let mut section = Section::Uniform(0);
                section.set(index, id);
                self.sections.insert(section_y, section);
            }
        }
    }

    pub fn get(&self, x: usize, y: i32, z: usize) -> u16 {
        if !(MIN_Y..=MAX_Y).contains(&y) {
            return 0;
        }
        self.sections
            .get(&((y >> 4) as i8))
            .map_or(0, |s| s.get(subchunk::index(x, (y & 15) as usize, z)))
    }

    /// Fills one column from `from_y` to `to_y`, both included.
    pub fn fill_column(&mut self, x: usize, z: usize, from_y: i32, to_y: i32, id: u16) {
        for y in from_y.max(MIN_Y)..=to_y.min(MAX_Y) {
            self.set(x, y, z, id);
        }
    }

    /// Sets the second-layer block at a position: water in a waterlogged block, or 0 for none.
    pub fn set_water(&mut self, x: usize, y: i32, z: usize, id: u16) {
        if !(MIN_Y..=MAX_Y).contains(&y) {
            return;
        }
        let section_y = (y >> 4) as i8;
        let index = subchunk::index(x, (y & 15) as usize, z);
        match self.water.get_mut(&section_y) {
            Some(section) => section.set(index, id),
            None if id == 0 => {}
            None => {
                let mut section = Section::Uniform(0);
                section.set(index, id);
                self.water.insert(section_y, section);
            }
        }
    }

    /// The second-layer block at a position (0 when there is none).
    pub fn get_water(&self, x: usize, y: i32, z: usize) -> u16 {
        if !(MIN_Y..=MAX_Y).contains(&y) {
            return 0;
        }
        self.water
            .get(&((y >> 4) as i8))
            .map_or(0, |s| s.get(subchunk::index(x, (y & 15) as usize, z)))
    }

    /// Adds a block entity, replacing any other at the same place. Its `x`, `y` and `z`
    /// entries must hold the block's world position.
    pub fn add_block_entity(&mut self, entity: Compound) {
        let at = block_entity_position(&entity);
        if at.is_some() {
            self.block_entities
                .retain(|e| block_entity_position(e) != at);
        }
        self.block_entities.push(entity);
    }

    /// Removes the block entity at a world position, if there is one.
    pub fn remove_block_entity(&mut self, x: i32, y: i32, z: i32) {
        self.block_entities
            .retain(|e| block_entity_position(e) != Some((x, y, z)));
    }

    pub fn block_entities(&self) -> &[Compound] {
        &self.block_entities
    }

    /// Sets the biome of the whole chunk, every column included.
    pub fn set_biome(&mut self, biome: i32) {
        self.biome = Some(biome);
        self.column_biomes = None;
    }

    /// Sets the biome of one column, from the bottom of the world to the top.
    pub fn set_column_biome(&mut self, x: usize, z: usize, biome: i32) {
        let all = self.biome.unwrap_or(biomes::PLAINS);
        self.column_biomes
            .get_or_insert_with(|| Box::new([all; 256]))[x + z * 16] = biome;
    }

    /// The biome of one column.
    pub fn biome_at(&self, x: usize, z: usize) -> i32 {
        match &self.column_biomes {
            Some(c) => c[x + z * 16],
            None => self.biome.unwrap_or(biomes::PLAINS),
        }
    }

    /// The highest non-air block of one column.
    pub fn top_y(&self, x: usize, z: usize) -> Option<i32> {
        self.sections.iter().rev().find_map(|(&sy, section)| {
            section
                .top_in_column(x, z)
                .map(|y| i32::from(sy) * 16 + y as i32)
        })
    }

    /// Stores sections that hold one block everywhere as a single id. Call this once a
    /// chunk is built; [`World::insert_chunk`] does it for you.
    pub fn compact(&mut self) {
        for sections in [&mut self.sections, &mut self.water] {
            for section in sections.values_mut() {
                section.compact();
            }
            sections.retain(|_, s| !matches!(s, Section::Uniform(0)));
        }
    }
}

/// The x, y and z entries of a block entity.
fn block_entity_position(entity: &Compound) -> Option<(i32, i32, i32)> {
    let get = |k: &str| {
        entity.iter().find_map(|(n, v)| match v {
            NbtTag::Int(i) if n == k => Some(*i),
            _ => None,
        })
    };
    Some((get("x")?, get("y")?, get("z")?))
}

/// Why a world could not be saved.
#[derive(Debug)]
pub enum SaveError {
    Io(std::io::Error),
    Database(String),
    /// The target already exists; we never write over something.
    Exists(PathBuf),
    Empty,
    /// The folder to update isn't a Bedrock world (no `level.dat` and `db`).
    NotAWorld(PathBuf),
    /// The world is open in the game or on a server, which holds its database.
    InUse(PathBuf),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::Io(e) => write!(f, "file error: {e}"),
            SaveError::Database(e) => write!(f, "LevelDB error: {e}"),
            SaveError::Exists(p) => write!(f, "{} already exists; pick a new name", p.display()),
            SaveError::Empty => write!(f, "the world has no blocks"),
            SaveError::NotAWorld(p) => write!(
                f,
                "{} isn't a Bedrock world folder (it needs level.dat and a db folder)",
                p.display()
            ),
            SaveError::InUse(p) => write!(
                f,
                "{} is open in the game or on a server; close the world or stop the server first",
                p.display()
            ),
        }
    }
}

impl std::error::Error for SaveError {}

impl From<std::io::Error> for SaveError {
    fn from(e: std::io::Error) -> Self {
        SaveError::Io(e)
    }
}

impl From<zip::result::ZipError> for SaveError {
    fn from(e: zip::result::ZipError) -> Self {
        SaveError::Io(std::io::Error::other(e))
    }
}

/// A world being built. Blocks are set by id; ids come from [`World::id`].
pub struct World {
    pub name: String,
    pub game_mode: GameMode,
    pub seed: i64,
    /// What the game makes past the chunks this world holds.
    pub beyond: Beyond,
    /// The sea level the endless ocean and the plain past the map follow.
    pub sea_level: i32,
    /// Where players appear. When unset, the middle of the world, on top of the ground.
    pub spawn: Option<(i32, i32, i32)>,
    /// Add-on packs written into the world's own pack folders and turned on for it.
    pub packs: Vec<crate::pack::WorldPack>,
    registry: Vec<Block>,
    ids: HashMap<String, u16>,
    pub(crate) chunks: BTreeMap<(i32, i32), Chunk>,
}

impl World {
    pub fn new(name: &str) -> Self {
        let air = Block::air();
        let mut ids = HashMap::new();
        ids.insert(air.key(), 0);
        World {
            name: name.to_string(),
            game_mode: GameMode::Creative,
            seed: 0,
            beyond: Beyond::Void,
            sea_level: 62,
            spawn: None,
            packs: Vec::new(),
            registry: vec![air],
            ids,
            chunks: BTreeMap::new(),
        }
    }

    /// The id of a block state, adding it when new.
    pub fn id(&mut self, block: &Block) -> u16 {
        let key = block.key();
        if let Some(&id) = self.ids.get(&key) {
            return id;
        }
        let id = u16::try_from(self.registry.len()).expect("at most 65536 distinct block states");
        self.registry.push(block.clone());
        self.ids.insert(key, id);
        id
    }

    pub fn block(&self, id: u16) -> &Block {
        &self.registry[usize::from(id)]
    }

    /// The id of a block state that is already known.
    pub fn existing_id(&self, block: &Block) -> Option<u16> {
        self.ids.get(&block.key()).copied()
    }

    /// Sets one block. Blocks above or below the build limits are ignored.
    pub fn set(&mut self, x: i32, y: i32, z: i32, id: u16) {
        if id == 0 && !self.chunks.contains_key(&(x >> 4, z >> 4)) {
            return;
        }
        self.chunks.entry((x >> 4, z >> 4)).or_default().set(
            (x & 15) as usize,
            y,
            (z & 15) as usize,
            id,
        );
    }

    /// The block id at a position (0, air, where nothing was set).
    pub fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        self.chunks
            .get(&(x >> 4, z >> 4))
            .map_or(0, |c| c.get((x & 15) as usize, y, (z & 15) as usize))
    }

    /// Fills a column from `from_y` to `to_y`, both included.
    pub fn fill_column(&mut self, x: i32, z: i32, from_y: i32, to_y: i32, id: u16) {
        for y in from_y.max(MIN_Y)..=to_y.min(MAX_Y) {
            self.set(x, y, z, id);
        }
    }

    /// Sets the second-layer block at a position: water inside a waterlogged block, or 0.
    pub fn set_water(&mut self, x: i32, y: i32, z: i32, id: u16) {
        if id == 0 && !self.chunks.contains_key(&(x >> 4, z >> 4)) {
            return;
        }
        self.chunks.entry((x >> 4, z >> 4)).or_default().set_water(
            (x & 15) as usize,
            y,
            (z & 15) as usize,
            id,
        );
    }

    /// The second-layer block at a position (0 when there is none).
    pub fn get_water(&self, x: i32, y: i32, z: i32) -> u16 {
        self.chunks
            .get(&(x >> 4, z >> 4))
            .map_or(0, |c| c.get_water((x & 15) as usize, y, (z & 15) as usize))
    }

    /// Adds a block entity at a world position, replacing any other there. The entity's
    /// `x`, `y` and `z` entries are set to that position.
    pub fn add_block_entity(&mut self, x: i32, y: i32, z: i32, mut entity: Compound) {
        entity.retain(|(k, _)| !matches!(k.as_str(), "x" | "y" | "z"));
        entity.push(("x".into(), NbtTag::Int(x)));
        entity.push(("y".into(), NbtTag::Int(y)));
        entity.push(("z".into(), NbtTag::Int(z)));
        self.chunks
            .entry((x >> 4, z >> 4))
            .or_default()
            .add_block_entity(entity);
    }

    /// Removes the block entity at a world position, if there is one.
    pub fn remove_block_entity(&mut self, x: i32, y: i32, z: i32) {
        if let Some(c) = self.chunks.get_mut(&(x >> 4, z >> 4)) {
            c.remove_block_entity(x, y, z);
        }
    }

    /// Every block entity of the chunk that holds a column.
    pub fn block_entities_near(&self, x: i32, z: i32) -> &[Compound] {
        self.chunks
            .get(&(x >> 4, z >> 4))
            .map_or(&[], |c| c.block_entities())
    }

    /// Sets the biome of a whole chunk.
    pub fn set_chunk_biome(&mut self, chunk_x: i32, chunk_z: i32, biome: i32) {
        self.chunks.entry((chunk_x, chunk_z)).or_default().biome = Some(biome);
    }

    /// Adds a chunk built on its own, replacing any chunk already at that place.
    /// Every id in it must come from this world's [`World::id`].
    pub fn insert_chunk(&mut self, chunk_x: i32, chunk_z: i32, mut chunk: Chunk) {
        chunk.compact();
        self.chunks.insert((chunk_x, chunk_z), chunk);
    }

    /// The highest non-air block of a column.
    pub fn top_y(&self, x: i32, z: i32) -> Option<i32> {
        self.chunks
            .get(&(x >> 4, z >> 4))?
            .top_y((x & 15) as usize, (z & 15) as usize)
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    /// Smallest and largest block x and z of all chunks.
    pub fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let (min_x, max_x, min_z, max_z) = self.chunks.keys().fold(
            (i32::MAX, i32::MIN, i32::MAX, i32::MIN),
            |(a, b, c, d), &(cx, cz)| (a.min(cx), b.max(cx), c.min(cz), d.max(cz)),
        );
        (min_x <= max_x).then(|| (min_x * 16, max_x * 16 + 15, min_z * 16, max_z * 16 + 15))
    }

    fn spawn_point(&self) -> (i32, i32, i32) {
        if let Some(spawn) = self.spawn {
            return spawn;
        }
        let (x0, x1, z0, z1) = self.bounds().unwrap_or((0, 15, 0, 15));
        let (x, z) = ((x0 + x1) / 2, (z0 + z1) / 2);
        let y = self.top_y(x, z).map_or(64, |y| y + 1);
        (x, y, z)
    }

    /// Every LevelDB record of one chunk.
    pub(crate) fn chunk_records(&self, cx: i32, cz: i32, chunk: &Chunk) -> Vec<(Vec<u8>, Vec<u8>)> {
        let ow = Dimension::Overworld;
        let mut records = vec![
            (
                keys::chunk_key(cx, cz, ow, KeyTag::Version, None),
                vec![CHUNK_VERSION],
            ),
            (
                keys::chunk_key(cx, cz, ow, KeyTag::FinalizedState, None),
                2i32.to_le_bytes().to_vec(),
            ),
            (
                keys::chunk_key(cx, cz, ow, KeyTag::Data3D, None),
                Self::data3d(chunk),
            ),
        ];
        let ys: std::collections::BTreeSet<i8> = chunk
            .sections
            .keys()
            .chain(chunk.water.keys())
            .copied()
            .collect();
        for sy in ys {
            let blocks = chunk.sections.get(&sy).filter(|s| !s.is_air());
            let water = chunk.water.get(&sy).filter(|s| !s.is_air());
            if blocks.is_none() && water.is_none() {
                continue;
            }
            let mut layers = vec![self.layer(blocks)];
            if water.is_some() {
                layers.push(self.layer(water));
            }
            let bytes = subchunk::encode_layers(sy, &layers);
            records.push((
                keys::chunk_key(cx, cz, ow, KeyTag::SubChunkPrefix, Some(sy)),
                bytes,
            ));
        }
        if !chunk.block_entities.is_empty() {
            let mut bytes = Vec::new();
            for entity in &chunk.block_entities {
                crate::nbt::write_root(&mut bytes, "", entity);
            }
            records.push((
                keys::chunk_key(cx, cz, ow, KeyTag::BlockEntity, None),
                bytes,
            ));
        }
        records
    }

    /// One storage layer: the world's ids become a small palette local to the subchunk,
    /// air first. No section means all air.
    fn layer(&self, section: Option<&Section>) -> Layer {
        let mut palette = vec![Block::air()];
        let indices = match section {
            None | Some(Section::Uniform(0)) => vec![0; 4096],
            Some(Section::Uniform(id)) => {
                palette.push(self.registry[usize::from(*id)].clone());
                vec![1; 4096]
            }
            Some(Section::Full(ids)) => {
                let mut local: HashMap<u16, u16> = HashMap::from([(0, 0)]);
                ids.iter()
                    .map(|&id| {
                        *local.entry(id).or_insert_with(|| {
                            palette.push(self.registry[usize::from(id)].clone());
                            (palette.len() - 1) as u16
                        })
                    })
                    .collect()
            }
        };
        Layer { palette, indices }
    }

    /// Data3D: 256 heights (one per column, x + z * 16, counted from the bottom of the world),
    /// then one biome storage per subchunk from the bottom up.
    fn data3d(chunk: &Chunk) -> Vec<u8> {
        let mut out = Vec::with_capacity(512 + 32);
        for z in 0..16 {
            for x in 0..16 {
                let height = chunk.top_y(x, z).map_or(0, |top| top + 1 - MIN_Y);
                out.extend_from_slice(&(height as i16).to_le_bytes());
            }
        }
        let columns: Vec<i32> = (0..256).map(|i| chunk.biome_at(i % 16, i / 16)).collect();
        let mut palette: Vec<i32> = columns.clone();
        palette.sort_unstable();
        palette.dedup();
        if palette.len() == 1 {
            // First subchunk: one biome everywhere, written as a 0-bit storage with the
            // runtime flag set, then the biome id.
            out.push(1);
            out.extend_from_slice(&palette[0].to_le_bytes());
        } else {
            // A packed storage like a block layer's, in the same x, z, y order, with every
            // y of a column the same; the palette is plain biome numbers.
            let bits = subchunk::bits_per_block(palette.len());
            out.push((bits << 1) | 1);
            let per_word = 32 / usize::from(bits);
            let at = |i: usize| {
                let (x, z) = (i >> 8, (i >> 4) & 15);
                palette.binary_search(&columns[x + z * 16]).unwrap() as u32
            };
            for start in (0..4096).step_by(per_word) {
                let mut word = 0u32;
                for (slot, i) in (start..(start + per_word).min(4096)).enumerate() {
                    word |= at(i) << (u32::from(bits) * slot as u32);
                }
                out.extend_from_slice(&word.to_le_bytes());
            }
            out.extend_from_slice(&(palette.len() as u32).to_le_bytes());
            for id in &palette {
                out.extend_from_slice(&id.to_le_bytes());
            }
        }
        // Every subchunk above it: 0xFF means "same as the one below".
        out.extend(std::iter::repeat_n(
            0xFF,
            (MAX_SUBCHUNK - MIN_SUBCHUNK) as usize,
        ));
        out
    }

    /// The biome of every column of the bottom subchunk of a Data3D record, x + z * 16.
    /// Used by tests and tools that check an exported world.
    pub fn read_biomes(data3d: &[u8]) -> Result<Vec<i32>, String> {
        let s = data3d.get(512..).ok_or("Data3D is too short")?;
        let header = *s.first().ok_or("no biome storage")?;
        let bits = usize::from(header >> 1);
        let int = |at: usize| -> Result<i32, String> {
            s.get(at..at + 4)
                .map(|b| i32::from_le_bytes(b.try_into().unwrap()))
                .ok_or_else(|| "biome storage is cut short".to_string())
        };
        if bits == 0 {
            return Ok(vec![int(1)?; 256]);
        }
        let per_word = 32 / bits;
        let words = 4096usize.div_ceil(per_word);
        let palette_at = 1 + words * 4;
        let len = int(palette_at)? as usize;
        let palette: Vec<i32> = (0..len)
            .map(|i| int(palette_at + 4 + i * 4))
            .collect::<Result<_, _>>()?;
        let mut out = vec![0; 256];
        for z in 0..16 {
            for x in 0..16 {
                let i = subchunk::index(x, 0, z);
                let word = int(1 + i / per_word * 4)? as u32;
                let v = (word >> (bits * (i % per_word))) & ((1u32 << bits) - 1);
                out[x + z * 16] = *palette.get(v as usize).ok_or("biome index past palette")?;
            }
        }
        Ok(out)
    }

    /// The Data3D record a chunk is saved with.
    pub fn data3d_of(&self, chunk_x: i32, chunk_z: i32) -> Option<Vec<u8>> {
        self.chunks.get(&(chunk_x, chunk_z)).map(Self::data3d)
    }

    pub(crate) fn settings(&self) -> LevelSettings {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        LevelSettings {
            name: self.name.clone(),
            spawn: self.spawn_point(),
            game_mode: self.game_mode,
            seed: self.seed,
            last_played: now,
            beyond: self.beyond,
            sea_level: self.sea_level,
        }
    }

    /// Saves the world as a folder: `level.dat`, `levelname.txt` and `db/`.
    /// This folder can go straight into a Bedrock Dedicated Server's `worlds` folder.
    pub fn save_folder(&self, dir: &Path) -> Result<(), SaveError> {
        self.export(crate::stream::Target::Folder(dir.to_path_buf()))
            .map(|_| ())
    }

    /// Writes the add-on packs and the files that turn them on, and returns the folders
    /// written. Two packs that would get the same folder name get a number after it.
    /// `forget` lists pack uuids written by an earlier export: their entries leave the list
    /// files. Entries for any other pack already turned on in the world stay.
    pub(crate) fn write_packs(
        &self,
        dir: &Path,
        forget: &[String],
    ) -> Result<Vec<crate::update::PackFolder>, SaveError> {
        use crate::pack::{PackKind, folder_name, list_json, safe_path};
        let mut written = Vec::new();
        for kind in [PackKind::Behavior, PackKind::Resource] {
            let packs: Vec<&crate::pack::WorldPack> =
                self.packs.iter().filter(|p| p.kind == kind).collect();
            let list = dir.join(kind.list_file());
            // Packs someone turned on for this world in the game or by hand.
            let ours: Vec<&str> = packs
                .iter()
                .map(|p| p.uuid.as_str())
                .chain(forget.iter().map(String::as_str))
                .collect();
            let others: Vec<String> = fs::read_to_string(&list)
                .map(|text| crate::pack::list_entries(&text))
                .unwrap_or_default()
                .into_iter()
                .filter(|(uuid, _)| !ours.iter().any(|o| o.eq_ignore_ascii_case(uuid)))
                .map(|(_, raw)| raw)
                .collect();
            if packs.is_empty() && others.is_empty() {
                if list.exists() {
                    fs::remove_file(&list)?;
                }
                continue;
            }
            let mut used = std::collections::HashSet::new();
            for pack in &packs {
                let base = folder_name(&format!(
                    "{}_{}",
                    pack.uuid.split('-').next().unwrap_or("pack"),
                    pack.version.map(|v| v.to_string()).join("_")
                ));
                let mut name = base.clone();
                let mut n = 2;
                while !used.insert(name.clone()) || dir.join(kind.folder()).join(&name).exists() {
                    name = format!("{base}_{n}");
                    n += 1;
                }
                let root = dir.join(kind.folder()).join(&name);
                for (path, bytes) in &pack.files {
                    let Some(path) = safe_path(path) else {
                        continue;
                    };
                    let target = root.join(&path);
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(target, bytes)?;
                }
                written.push(crate::update::PackFolder {
                    kind,
                    folder: name,
                    uuid: pack.uuid.clone(),
                });
            }
            fs::write(&list, list_json(&packs, &others))?;
        }
        Ok(written)
    }

    /// Saves the world as a `.mcworld` file, which the game imports when opened.
    pub fn save_mcworld(&self, file: &Path) -> Result<(), SaveError> {
        self.export(crate::stream::Target::Mcworld(file.to_path_buf()))
            .map(|_| ())
    }
}

/// Zips the contents of `dir` (not the folder itself) into `file`.
pub(crate) fn zip_folder(dir: &Path, file: &Path, folder: Option<&str>) -> Result<(), SaveError> {
    let mut zip = zip::ZipWriter::new(fs::File::create(file)?);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut stack = vec![dir.to_path_buf()];
    let mut files = Vec::new();
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    for path in files {
        let name = path
            .strip_prefix(dir)
            .expect("inside the folder")
            .to_string_lossy()
            .replace('\\', "/");
        let name = match folder {
            Some(f) => format!("{f}/{name}"),
            None => name,
        };
        zip.start_file(name, options)?;
        zip.write_all(&fs::read(&path)?)?;
    }
    zip.finish()?;
    Ok(())
}

/// Reads a saved world folder back and describes it: settings, chunks and block counts.
/// Every subchunk is decoded, so a damaged one shows up as an error.
pub fn inspect(dir: &Path) -> Result<String, String> {
    use rusty_leveldb::LdbIterator;
    use std::fmt::Write as _;

    let level = fs::read(dir.join("level.dat")).map_err(|e| format!("level.dat: {e}"))?;
    if level.len() < 8 {
        return Err("level.dat is too short".into());
    }
    let (_, root, _) = crate::nbt::read_root(&level[8..]).map_err(|e| e.to_string())?;
    let root = crate::nbt::Tag::Compound(root);
    let mut out = String::new();
    let get_int = |k: &str| match root.get(k) {
        Some(crate::nbt::Tag::Int(v)) => *v,
        _ => 0,
    };
    if let Some(crate::nbt::Tag::String(name)) = root.get("LevelName") {
        let _ = writeln!(out, "Name: {name}");
    }
    let _ = writeln!(
        out,
        "Spawn: {} {} {}",
        get_int("SpawnX"),
        get_int("SpawnY"),
        get_int("SpawnZ")
    );

    let mut db = crate::db::open(&dir.join("db")).map_err(|e| e.to_string())?;
    let mut iter = db.new_iter().map_err(|e| e.to_string())?;
    let mut chunks = std::collections::BTreeSet::new();
    let mut subchunks = 0usize;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut second_layer = 0usize;
    let mut block_entities = 0usize;
    while let Some((key, value)) = iter.next() {
        if key.len() == 9 && key[8] == KeyTag::BlockEntity as u8 {
            let mut at = 0;
            while at < value.len() {
                let (_, _, used) = crate::nbt::read_root(&value[at..])
                    .map_err(|e| format!("block entities: {e}"))?;
                at += used;
                block_entities += 1;
            }
        }
        if key.len() == 10 && key[8] == KeyTag::SubChunkPrefix as u8 {
            let cx = i32::from_le_bytes(key[0..4].try_into().unwrap());
            let cz = i32::from_le_bytes(key[4..8].try_into().unwrap());
            let (stored_y, layers) = subchunk::decode(&value)
                .map_err(|e| format!("subchunk {cx},{cz},{}: {e}", key[9] as i8))?;
            if stored_y != Some(key[9] as i8) {
                return Err(format!(
                    "subchunk {cx},{cz} stores y {stored_y:?} under key y {}",
                    key[9] as i8
                ));
            }
            subchunks += 1;
            if let Some(water) = layers.get(1) {
                second_layer += water
                    .indices
                    .iter()
                    .filter(|&&i| !water.palette[usize::from(i)].is_air())
                    .count();
            }
            for i in &layers[0].indices {
                let block = &layers[0].palette[usize::from(*i)];
                if !block.is_air() {
                    let name = match block.version {
                        Some(v) => format!("{} (old version {v})", block.name),
                        None => block.name.clone(),
                    };
                    *counts.entry(name).or_default() += 1;
                }
            }
        }
        if key.len() == 9 && key[8] == KeyTag::Version as u8 {
            chunks.insert((
                i32::from_le_bytes(key[0..4].try_into().unwrap()),
                i32::from_le_bytes(key[4..8].try_into().unwrap()),
            ));
        }
    }
    let _ = writeln!(out, "Chunks: {}", chunks.len());
    let _ = writeln!(out, "Subchunks: {subchunks}");
    if second_layer > 0 {
        let _ = writeln!(out, "Waterlogged: {second_layer}");
    }
    if block_entities > 0 {
        let _ = writeln!(out, "Block entities: {block_entities}");
    }
    for (name, n) in counts {
        let _ = writeln!(out, "  {name}: {n}");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks;

    fn temp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("bpaint-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        let _ = fs::remove_file(&p);
        p
    }

    #[test]
    fn set_get_and_top() {
        let mut w = World::new("t");
        let stone = w.id(&blocks::stone());
        w.fill_column(-1, -17, -64, 70, stone);
        assert_eq!(w.get(-1, 70, -17), stone);
        assert_eq!(w.get(-1, 71, -17), 0);
        assert_eq!(w.top_y(-1, -17), Some(70));
        assert_eq!(w.id(&blocks::stone()), stone, "same state, same id");
    }

    #[test]
    fn built_chunks_are_compacted_and_saved() {
        let mut w = World::new("Chunks");
        let stone = w.id(&blocks::stone());
        let grass = w.id(&blocks::grass_block());
        let mut chunk = Chunk::new();
        for x in 0..16 {
            for z in 0..16 {
                chunk.fill_column(x, z, -64, 63, stone);
                chunk.set(x, 64, z, grass);
            }
        }
        chunk.set(3, 100, 3, 0); // air in an empty section creates nothing
        assert_eq!(chunk.sections.len(), 9);
        w.insert_chunk(-2, 5, chunk);
        let stored = &w.chunks[&(-2, 5)];
        assert!(
            stored
                .sections
                .values()
                .take(8)
                .all(|s| matches!(s, Section::Uniform(id) if *id == stone)),
            "solid stone sections are stored as one id"
        );
        assert_eq!(w.top_y(-32, 80), Some(64));
        assert_eq!(w.get(-20, 10, 83), stone);
        // Writing into a uniform section turns it back into a full one.
        w.set(-20, 10, 83, grass);
        assert_eq!(w.get(-20, 10, 83), grass);
        assert_eq!(w.get(-20, 11, 83), stone);

        let dir = temp("chunks");
        w.save_folder(&dir).unwrap();
        let report = inspect(&dir).unwrap();
        assert!(report.contains("minecraft:stone: 32767"), "{report}");
        assert!(report.contains("minecraft:grass_block: 257"), "{report}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_and_inspect() {
        let mut w = World::new("Saved");
        let grass = w.id(&blocks::grass_block());
        let dirt = w.id(&blocks::dirt());
        for x in 0..32 {
            for z in 0..32 {
                w.fill_column(x, z, -64, 63, dirt);
                w.set(x, 64, z, grass);
            }
        }
        let dir = temp("save");
        w.save_folder(&dir).unwrap();
        let report = inspect(&dir).unwrap();
        assert!(report.contains("Name: Saved"), "{report}");
        assert!(report.contains("Chunks: 4"), "{report}");
        assert!(report.contains("minecraft:grass_block: 1024"), "{report}");
        // 32 x 32 columns of 128 dirt blocks.
        assert!(report.contains("minecraft:dirt: 131072"), "{report}");
        // Saving again to the same place is refused.
        assert!(matches!(w.save_folder(&dir), Err(SaveError::Exists(_))));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn waterlogged_blocks_and_block_entities_are_saved() {
        let mut w = World::new("Layers");
        let stone = w.id(&blocks::stone());
        let water = w.id(&blocks::water());
        let chest = w.id(&Block::new("chest"));
        let slab = w.id(&Block::new("stone_block_slab"));
        for x in 0..16 {
            for z in 0..16 {
                w.fill_column(x, z, -64, 60, stone);
            }
        }
        w.set(3, 61, 4, slab);
        w.set_water(3, 61, 4, water);
        w.set(5, 61, 5, chest);
        let items = vec![("id".to_string(), NbtTag::string("Chest"))];
        w.add_block_entity(5, 61, 5, items.clone());
        w.add_block_entity(5, 61, 5, items.clone());
        assert_eq!(w.get_water(3, 61, 4), water);
        assert_eq!(w.get_water(3, 62, 4), 0);
        assert_eq!(w.block_entities_near(5, 5).len(), 1, "one entity a place");
        let dir = temp("layers");
        w.save_folder(&dir).unwrap();
        let report = inspect(&dir).unwrap();
        assert!(report.contains("Waterlogged: 1"), "{report}");
        assert!(report.contains("Block entities: 1"), "{report}");

        // The record holds the chest with its place.
        let mut db = crate::db::open(&dir.join("db")).unwrap();
        let key = keys::chunk_key(0, 0, Dimension::Overworld, KeyTag::BlockEntity, None);
        let bytes = db.get(&key).unwrap();
        let (_, entity, _) = crate::nbt::read_root(&bytes).unwrap();
        let entity = NbtTag::Compound(entity);
        assert_eq!(entity.get("x"), Some(&NbtTag::Int(5)));
        assert_eq!(entity.get("y"), Some(&NbtTag::Int(61)));
        assert_eq!(entity.get("id"), Some(&NbtTag::string("Chest")));
        // The subchunk with the slab has two layers; the others have one.
        let sub = keys::chunk_key(0, 0, Dimension::Overworld, KeyTag::SubChunkPrefix, Some(3));
        let (_, layers) = subchunk::decode(&db.get(&sub).unwrap()).unwrap();
        assert_eq!(layers.len(), 2);
        let i = subchunk::index(3, 61 & 15, 4);
        assert_eq!(
            layers[1].palette[usize::from(layers[1].indices[i])],
            blocks::water()
        );
        let sub = keys::chunk_key(0, 0, Dimension::Overworld, KeyTag::SubChunkPrefix, Some(2));
        assert_eq!(subchunk::decode(&db.get(&sub).unwrap()).unwrap().1.len(), 1);
        drop(db);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn mcworld_is_a_zip_with_the_world_files() {
        let mut w = World::new("Zip");
        let stone = w.id(&blocks::stone());
        w.set(0, 0, 0, stone);
        let file = temp("zip").with_extension("mcworld");
        w.save_mcworld(&file).unwrap();
        let mut zip = zip::ZipArchive::new(fs::File::open(&file).unwrap()).unwrap();
        let names: Vec<String> = (0..zip.len())
            .map(|i| zip.by_index(i).unwrap().name().unwrap().to_string())
            .collect();
        assert!(names.contains(&"level.dat".to_string()), "{names:?}");
        assert!(names.contains(&"levelname.txt".to_string()), "{names:?}");
        assert!(
            names.iter().any(|n| n.starts_with("db/CURRENT")),
            "{names:?}"
        );
        assert!(
            names
                .iter()
                .any(|n| n.starts_with("db/") && n.ends_with(".ldb")),
            "{names:?}"
        );
        assert!(!file.with_extension("mcworld-staging").exists());
        fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_zip_holds_the_same_world_as_a_mcworld_with_or_without_a_folder() {
        use crate::stream::Target;
        let mut w = World::new("Zip: test/world");
        let stone = w.id(&blocks::stone());
        w.set(0, 0, 0, stone);
        w.set(40, 3, -20, stone);
        // File names, with the bytes of the files that don't hold the time or the path
        // they were written at (level.dat's last played time, LevelDB's own log).
        let names = |file: &Path| -> Vec<(String, Vec<u8>)> {
            let mut zip = zip::ZipArchive::new(fs::File::open(file).unwrap()).unwrap();
            let mut out: Vec<(String, Vec<u8>)> = (0..zip.len())
                .map(|i| {
                    let mut f = zip.by_index(i).unwrap();
                    let name = f.name().unwrap().to_string();
                    let mut bytes = Vec::new();
                    if !name.ends_with("level.dat") && !name.ends_with("db/LOG") {
                        std::io::Read::read_to_end(&mut f, &mut bytes).unwrap();
                    }
                    (name, bytes)
                })
                .collect();
            out.sort();
            out
        };
        let mcworld = temp("zipsame").with_extension("mcworld");
        w.save_mcworld(&mcworld).unwrap();
        let plain = temp("zipplain").with_extension("zip");
        w.export(Target::Zip {
            file: plain.clone(),
            folder: None,
        })
        .unwrap();
        assert!(
            names(&plain) == names(&mcworld),
            "a plain zip is the .mcworld"
        );

        let nested = temp("zipnested").with_extension("zip");
        w.export(Target::Zip {
            file: nested.clone(),
            folder: Some("Zip: test/world".into()),
        })
        .unwrap();
        let inside = names(&nested);
        let expected: Vec<(String, Vec<u8>)> = names(&mcworld)
            .into_iter()
            .map(|(n, b)| (format!("Zip_ test_world/{n}"), b))
            .collect();
        assert!(inside == expected, "every file sits in the named folder");
        for f in [&mcworld, &plain, &nested] {
            let mut staging = f.file_name().unwrap().to_os_string();
            staging.push("-staging");
            assert!(!f.with_file_name(staging).exists());
            fs::remove_file(f).unwrap();
        }
    }

    #[test]
    fn folder_names_lose_characters_paths_trip_on() {
        assert_eq!(crate::safe_folder_name(" My: World? "), "My_ World_");
        assert_eq!(crate::safe_folder_name("../.."), "_");
        assert_eq!(crate::safe_folder_name(".."), "");
    }

    #[test]
    fn column_biomes_are_written_packed() {
        let mut c = Chunk::new();
        c.set_biome(biomes::PLAINS);
        assert_eq!(
            World::read_biomes(&World::data3d(&c)).unwrap(),
            vec![1; 256]
        );
        c.set_column_biome(3, 5, biomes::FOREST);
        c.set_column_biome(15, 15, 192);
        let read = World::read_biomes(&World::data3d(&c)).unwrap();
        assert_eq!(read[3 + 5 * 16], biomes::FOREST);
        assert_eq!(read[255], 192);
        assert_eq!(read[0], biomes::PLAINS);
        assert_eq!(read.iter().filter(|&&b| b == biomes::PLAINS).count(), 254);
        // Two bits a value, 16 values a word, 256 words, then 3 palette entries.
        assert_eq!(World::data3d(&c).len(), 512 + 1 + 256 * 4 + 4 + 3 * 4 + 23);
    }
}
