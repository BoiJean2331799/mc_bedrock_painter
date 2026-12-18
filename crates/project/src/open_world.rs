//! Opening a Bedrock world as a project, like WorldPainter's "Import existing map": the
//! shape of its land, the ground on top, its biomes and its sea become a project to paint.
//!
//! The world can be a `.mcworld`, a `.zip` holding a world folder (as the app's own zip
//! export makes), a world folder, or that folder's `level.dat`. Only the overworld is read.
//! The ground is the highest natural block in each column: trees, plants, snow layers and
//! anything built (planks, glass, wool and the like) are looked through, so a house leaves
//! the ground under it. Buildings, trees, caves and what lies underground are not brought in.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bedrock_world::chunk::parse_subchunk;
use bedrock_world::{NbtTag, SubChunk, SubChunkFormat};
use bytes::Bytes;
use rayon::prelude::*;

use crate::{Error, Project, Result, Settings, paint};

/// What opening a world found.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Opened {
    /// The world's name, from its level.dat.
    pub name: String,
    /// Chunks read, and columns that got ground.
    pub chunks: usize,
    pub columns: usize,
    /// Columns under water, and the sea level picked from them.
    pub water_columns: usize,
    pub sea_level: i32,
    /// Columns whose ground and biome became painted ground types and biomes.
    pub ground_painted: usize,
    pub biomes_painted: usize,
    /// Columns with trees or something built on them, which the project leaves out.
    pub covered_columns: usize,
}

/// The widest world that opens, in blocks, the same as the largest project.
const MOST: i32 = 16384;
/// Bedrock's overworld, in subchunks.
const LOWEST_SUBCHUNK: i8 = -4;
const HIGHEST_SUBCHUNK: i8 = 19;

/// Opens the world at `path` as a new, unsaved project.
pub fn open_world(path: &Path) -> Result<(Project, Opened)> {
    let unpacked = Unpacked::new(path)?;
    let found = find_world(unpacked.dir())
        .ok_or_else(|| Error::Format("no Minecraft world in there (no level.dat)".into()))?;
    // Reading a database can tidy its files, so a world folder is read from a copy and
    // stays exactly as it was.
    let copy = match unpacked {
        Unpacked::Folder(_) => Some(Unpacked::copy_of(&found)?),
        Unpacked::Temporary(_) => None,
    };
    let dir = copy
        .as_ref()
        .map_or(found.clone(), |c| c.dir().to_path_buf());
    let name = world_name(&dir).unwrap_or_else(|| "Opened world".into());

    // The database is read once, in key order, where each chunk's records lie together.
    // Chunks are gathered in batches and their columns worked out side by side.
    let pool = rayon::ThreadPoolBuilder::new()
        .stack_size(32 << 20)
        .build()
        .map_err(|e| Error::Format(format!("can't start reading: {e}")))?;
    let mut columns: Vec<Column> = Vec::new();
    let mut chunks = 0usize;
    let mut batch: Vec<RawChunk> = Vec::new();
    let mut current: Option<RawChunk> = None;
    let flush = |batch: &mut Vec<RawChunk>, columns: &mut Vec<Column>, chunks: &mut usize| {
        let read: Vec<Vec<Column>> =
            pool.install(|| batch.par_drain(..).map(|c| c.columns()).collect());
        for c in read {
            if !c.is_empty() {
                *chunks += 1;
                columns.extend(c);
            }
        }
    };
    bedrock::db::read_all(&dir.join("db"), |key, value| {
        let Some((x, z, record)) = overworld_record(key) else {
            return;
        };
        if current.as_ref().is_none_or(|c| (c.x, c.z) != (x, z)) {
            if let Some(done) = current.take() {
                batch.push(done);
                if batch.len() >= 256 {
                    flush(&mut batch, &mut columns, &mut chunks);
                }
            }
            current = Some(RawChunk {
                x,
                z,
                subs: Vec::new(),
                data3d: None,
            });
        }
        let chunk = current.as_mut().expect("just set");
        match record {
            Record::SubChunk(y) => chunk.subs.push((y, Bytes::copy_from_slice(value))),
            Record::Data3D => chunk.data3d = Some(value.to_vec()),
        }
    })
    .map_err(|e| Error::Format(format!("can't read the world: {e}")))?;
    batch.extend(current.take());
    flush(&mut batch, &mut columns, &mut chunks);

    let mut opened = Opened {
        name: name.clone(),
        chunks,
        ..Opened::default()
    };
    if columns.is_empty() {
        return Err(Error::Format(
            "found no ground in the world's overworld".into(),
        ));
    }
    let span = |v: &dyn Fn(&Column) -> i32| {
        let lo = columns.iter().map(v).min().unwrap_or(0);
        let hi = columns.iter().map(v).max().unwrap_or(0);
        hi - lo + 1
    };
    let (width, length) = (span(&|c| c.x), span(&|c| c.z));
    if width > MOST || length > MOST {
        return Err(Error::Format(format!(
            "the world's land is {width} x {length} blocks, more than the {MOST} a project can hold"
        )));
    }

    let sea_level = pick_sea_level(&columns);
    let highest = columns.iter().map(|c| c.y).max().unwrap_or(sea_level);
    let mut project = Project::new(Settings {
        name,
        sea_level,
        // Snow only where the world had it: the ground types below carry it.
        snow_line: Some(highest + 1),
        // Past the edge of the opened land, the game goes on making its own.
        beyond: bedrock::Beyond::Normal,
        ..Settings::default()
    });
    let ground_layer = project.add_layer(paint::TERRAIN_LAYER);
    let biome_layer = project.add_layer(paint::BIOME_LAYER);
    for c in &columns {
        project.set_height(c.x, c.z, Some(c.y as f32))?;
        if let Some(t) = ground_type(&c.top, c.snow) {
            project.set_layer(c.x, c.z, ground_layer, t)?;
            opened.ground_painted += 1;
        }
        if let Some(b) = c.biome.and_then(biome_value) {
            project.set_layer(c.x, c.z, biome_layer, b)?;
            opened.biomes_painted += 1;
        }
        if c.water.is_some() {
            opened.water_columns += 1;
        }
        if c.covered {
            opened.covered_columns += 1;
        }
    }
    opened.columns = columns.len();
    opened.sea_level = sea_level;
    project.unsaved = true;
    Ok((project, opened))
}

/// One column of the world: its ground and what was over it.
#[derive(Clone, Debug, Default)]
struct Column {
    x: i32,
    z: i32,
    /// The top ground block's y and name (without `minecraft:`).
    y: i32,
    top: String,
    /// The top of the water over the ground, if any.
    water: Option<i32>,
    /// A snow layer lay on the ground.
    snow: bool,
    /// Trees or something built stood on the ground.
    covered: bool,
    biome: Option<u32>,
}

/// The records of one overworld chunk that the land is read from.
struct RawChunk {
    x: i32,
    z: i32,
    subs: Vec<(i8, Bytes)>,
    data3d: Option<Vec<u8>>,
}

enum Record {
    SubChunk(i8),
    Data3D,
}

/// The chunk and record a database key stands for, when it is an overworld subchunk or
/// its Data3D (heights and biomes). Other dimensions have four more bytes in their keys.
fn overworld_record(key: &[u8]) -> Option<(i32, i32, Record)> {
    let xz = |k: &[u8]| {
        (
            i32::from_le_bytes(k[0..4].try_into().unwrap()),
            i32::from_le_bytes(k[4..8].try_into().unwrap()),
        )
    };
    match key.len() {
        10 if key[8] == 0x2f => {
            let (x, z) = xz(key);
            Some((x, z, Record::SubChunk(key[9] as i8)))
        }
        9 if key[8] == 0x2b => {
            let (x, z) = xz(key);
            Some((x, z, Record::Data3D))
        }
        _ => None,
    }
}

impl RawChunk {
    /// The columns of the chunk that have ground.
    fn columns(self) -> Vec<Column> {
        let mut subs: Vec<SubChunk> = self
            .subs
            .into_iter()
            .filter(|(y, _)| (LOWEST_SUBCHUNK..=HIGHEST_SUBCHUNK).contains(y))
            .filter_map(|(y, bytes)| parse_subchunk(y, bytes).ok())
            .collect();
        subs.sort_by_key(|s| std::cmp::Reverse(s.y));
        if subs.is_empty() {
            return Vec::new();
        }
        let biomes = self.data3d.as_deref().map(Biomes::read);
        let mut columns = Vec::with_capacity(256);
        for lz in 0..16u8 {
            for lx in 0..16u8 {
                let Some(mut column) = read_column(&subs, lx, lz) else {
                    continue;
                };
                column.x = self.x * 16 + i32::from(lx);
                column.z = self.z * 16 + i32::from(lz);
                column.biome = biomes.as_ref().and_then(|b| b.at(lx, column.y, lz));
                columns.push(column);
            }
        }
        columns
    }
}

/// The 3D biomes of a Data3D record: after 512 bytes of heights, one section for each 16
/// blocks up from y -64. A section is a palette of biome numbers with packed indices, or
/// 0xFF for "the same as the section below".
struct Biomes {
    sections: Vec<Option<Section>>,
}

struct Section {
    bits: usize,
    words: Vec<u32>,
    palette: Vec<u32>,
}

impl Biomes {
    fn read(data: &[u8]) -> Biomes {
        let mut sections = Vec::new();
        let mut at = 512;
        let int = |at: usize| {
            data.get(at..at + 4)
                .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
        };
        while let Some(&header) = data.get(at) {
            at += 1;
            if header == 0xFF {
                sections.push(None);
                continue;
            }
            let bits = usize::from(header >> 1);
            if bits == 0 {
                let Some(v) = int(at) else { break };
                at += 4;
                sections.push(Some(Section {
                    bits,
                    words: Vec::new(),
                    palette: vec![v],
                }));
                continue;
            }
            if bits > 16 {
                break;
            }
            let per_word = 32 / bits;
            let count = 4096usize.div_ceil(per_word);
            let words: Option<Vec<u32>> = (0..count).map(|i| int(at + i * 4)).collect();
            let Some(words) = words else { break };
            at += count * 4;
            let Some(len) = int(at) else { break };
            at += 4;
            let palette: Option<Vec<u32>> = (0..len as usize).map(|i| int(at + i * 4)).collect();
            let Some(palette) = palette else { break };
            at += len as usize * 4;
            sections.push(Some(Section {
                bits,
                words,
                palette,
            }));
        }
        Biomes { sections }
    }

    /// The biome number at a block, looking down past sections that copy the one below.
    fn at(&self, lx: u8, y: i32, lz: u8) -> Option<u32> {
        let mut i = usize::try_from((y + 64).div_euclid(16)).ok()?;
        let mut ly = (y + 64).rem_euclid(16) as usize;
        i = i.min(self.sections.len().checked_sub(1)?);
        loop {
            match &self.sections[i] {
                Some(s) => {
                    if s.bits == 0 {
                        return s.palette.first().copied();
                    }
                    let index = (usize::from(lx) * 16 + usize::from(lz)) * 16 + ly;
                    let per_word = 32 / s.bits;
                    let word = *s.words.get(index / per_word)?;
                    let v = (word >> (s.bits * (index % per_word))) & ((1u32 << s.bits) - 1);
                    return s.palette.get(v as usize).copied();
                }
                None if i > 0 => {
                    i -= 1;
                    ly = 15;
                }
                None => return None,
            }
        }
    }
}

/// Looks down a column, from the top of the world, for its ground.
fn read_column(subs: &[SubChunk], lx: u8, lz: u8) -> Option<Column> {
    let mut column = Column::default();
    let mut above_ground: Option<String> = None;
    for sub in subs {
        let SubChunkFormat::Paletted { storages, .. } = &sub.format else {
            continue;
        };
        for ly in (0..16u8).rev() {
            let y = i32::from(sub.y) * 16 + i32::from(ly);
            let Some(block) = storages.first().and_then(|s| s.block_state_at(lx, ly, lz)) else {
                continue;
            };
            let name = block.name.strip_prefix("minecraft:").unwrap_or(&block.name);
            if is_air(name) {
                continue;
            }
            let waterlogged = storages.iter().skip(1).any(|s| {
                s.block_state_at(lx, ly, lz)
                    .is_some_and(|b| is_water(b.name.strip_prefix("minecraft:").unwrap_or(&b.name)))
            });
            if is_water(name) || waterlogged {
                column.water.get_or_insert(y);
                if is_water(name) {
                    continue;
                }
            }
            if is_ground(name) {
                column.y = y;
                column.top = normal_name(name).to_string();
                column.snow = above_ground.as_deref() == Some("snow_layer");
                return Some(column);
            }
            if !is_plant(name) && name != "snow_layer" && name != "lava" && name != "flowing_lava" {
                column.covered = true;
            }
            above_ground = Some(name.to_string());
        }
    }
    None
}

fn is_air(name: &str) -> bool {
    matches!(
        name,
        "air" | "cave_air" | "void_air" | "structure_void" | "light_block" | "light"
    ) || name.starts_with("light_block")
}

fn is_water(name: &str) -> bool {
    matches!(name, "water" | "flowing_water")
}

/// Grass, flowers, vines, crops and the like, which grow on the ground.
fn is_plant(name: &str) -> bool {
    const PLANTS: [&str; 30] = [
        "short_grass",
        "tallgrass",
        "tall_grass",
        "fern",
        "large_fern",
        "double_plant",
        "deadbush",
        "dead_bush",
        "seagrass",
        "kelp",
        "sugar_cane",
        "reeds",
        "cactus",
        "bamboo",
        "sweet_berry_bush",
        "waterlily",
        "lily_pad",
        "pink_petals",
        "glow_lichen",
        "hanging_roots",
        "moss_carpet",
        "azalea",
        "flowering_azalea",
        "big_dripleaf",
        "small_dripleaf_block",
        "spore_blossom",
        "cocoa",
        "wheat",
        "carrots",
        "potatoes",
    ];
    PLANTS.contains(&name)
        || name.contains("flower")
        || name.contains("sapling")
        || name.contains("vine")
        || name.contains("mushroom") && !name.contains("block")
        || name.contains("coral")
        || matches!(
            name,
            "poppy"
                | "dandelion"
                | "blue_orchid"
                | "allium"
                | "azure_bluet"
                | "oxeye_daisy"
                | "cornflower"
                | "lily_of_the_valley"
                | "wither_rose"
                | "red_flower"
                | "yellow_flower"
                | "torchflower"
                | "beetroot"
                | "melon_stem"
                | "pumpkin_stem"
        )
}

/// The blocks the land itself is made of. Everything else above them (trees, plants and
/// anything built) is looked through.
fn is_ground(name: &str) -> bool {
    const GROUND: [&str; 42] = [
        "grass",
        "grass_block",
        "dirt",
        "coarse_dirt",
        "rooted_dirt",
        "dirt_with_roots",
        "podzol",
        "mycelium",
        "moss_block",
        "mud",
        "muddy_mangrove_roots",
        "sand",
        "red_sand",
        "gravel",
        "clay",
        "stone",
        "cobblestone",
        "mossy_cobblestone",
        "andesite",
        "granite",
        "diorite",
        "deepslate",
        "tuff",
        "calcite",
        "dripstone_block",
        "smooth_basalt",
        "basalt",
        "sandstone",
        "red_sandstone",
        "hardened_clay",
        "stained_hardened_clay",
        "snow",
        "ice",
        "packed_ice",
        "blue_ice",
        "powder_snow",
        "grass_path",
        "dirt_path",
        "farmland",
        "obsidian",
        "magma",
        "bedrock",
    ];
    GROUND.contains(&name)
        || name.ends_with("_ore")
        || name.ends_with("_terracotta") && !name.contains("glazed")
}

/// Old and new names for the same block, as [`terrain::paint::TERRAINS`] spells them.
fn normal_name(name: &str) -> &str {
    match name {
        "grass" => "grass_block",
        "dirt_path" | "grass_path" | "farmland" => "dirt",
        "stained_hardened_clay" => "hardened_clay",
        n if n.ends_with("_terracotta") => "hardened_clay",
        n => n,
    }
}

/// The painted ground type (1-based) that gives back this top block, if one does.
fn ground_type(top: &str, snow: bool) -> Option<u8> {
    let top = if snow { "snow" } else { top };
    terrain::paint::TERRAINS
        .iter()
        .position(|t| t.top == top)
        .map(|i| i as u8 + 1)
}

/// The painted biome (1-based) for Bedrock's biome number, if the app lists it.
fn biome_value(id: u32) -> Option<u8> {
    terrain::paint::BIOMES
        .iter()
        .position(|b| b.id == id as i32)
        .map(|i| i as u8 + 1)
}

/// The sea level: the most common water top over open water, when enough of the world is
/// water. A world with little or no water (a flat world, a desert) gets its sea below all
/// of its ground, so nothing floods when it's exported again.
fn pick_sea_level(columns: &[Column]) -> i32 {
    let mut tops: HashMap<i32, usize> = HashMap::new();
    for c in columns {
        if let Some(w) = c.water {
            *tops.entry(w).or_default() += 1;
        }
    }
    let lowest = columns.iter().map(|c| c.y).min().unwrap_or(62);
    match tops.into_iter().max_by_key(|&(y, n)| (n, -y)) {
        Some((y, n)) if n * 50 >= columns.len() => y,
        _ => (lowest - 1).max(bedrock::world::MIN_Y),
    }
}

/// The world's name from its level.dat.
fn world_name(dir: &Path) -> Option<String> {
    let doc = bedrock_world::read_level_dat_document(&dir.join("level.dat")).ok()?;
    let NbtTag::Compound(root) = doc.root else {
        return None;
    };
    match root.get("LevelName") {
        Some(NbtTag::String(name)) if !name.trim().is_empty() => Some(name.clone()),
        _ => None,
    }
}

/// Finds the world folder: `dir` itself or a folder up to two levels down that holds a
/// level.dat and a db folder.
fn find_world(dir: &Path) -> Option<PathBuf> {
    let is_world = |d: &Path| d.join("level.dat").is_file() && d.join("db").is_dir();
    if is_world(dir) {
        return Some(dir.to_path_buf());
    }
    let mut level = vec![dir.to_path_buf()];
    for _ in 0..2 {
        let mut next = Vec::new();
        for d in &level {
            let Ok(entries) = fs::read_dir(d) else {
                continue;
            };
            let mut subs: Vec<PathBuf> = entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.is_dir() && !p.ends_with("__MACOSX"))
                .collect();
            subs.sort();
            if let Some(found) = subs.iter().find(|d| is_world(d)) {
                return Some(found.clone());
            }
            next.extend(subs);
        }
        level = next;
    }
    None
}

/// The world's folder: a world folder or level.dat as it is, a `.mcworld` or `.zip`
/// unpacked into a folder of its own that is deleted again afterwards.
enum Unpacked {
    Folder(PathBuf),
    Temporary(PathBuf),
}

impl Unpacked {
    fn new(path: &Path) -> Result<Self> {
        if path.is_dir() {
            return Ok(Unpacked::Folder(path.to_path_buf()));
        }
        if path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("level.dat"))
        {
            let dir = path.parent().unwrap_or(Path::new("."));
            return Ok(Unpacked::Folder(dir.to_path_buf()));
        }
        let file = fs::File::open(path)?;
        let mut zip = zip::ZipArchive::new(io::BufReader::new(file)).map_err(|_| {
            Error::Format("this isn't a world: pick a .mcworld, a .zip or a world folder".into())
        })?;
        let unpacked = Unpacked::temporary()?;
        let dir = unpacked.dir().to_path_buf();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            // Only paths that stay inside the folder.
            let Some(rel) = entry.enclosed_name() else {
                continue;
            };
            let out = dir.join(rel);
            if entry.is_dir() {
                fs::create_dir_all(&out)?;
                continue;
            }
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent)?;
            }
            io::copy(&mut entry, &mut fs::File::create(&out)?)?;
        }
        Ok(unpacked)
    }

    /// A new, empty folder of our own.
    fn temporary() -> Result<Self> {
        let dir = std::env::temp_dir().join(format!(
            "bedrock-painter-open-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir)?;
        Ok(Unpacked::Temporary(dir))
    }

    /// A copy of a world folder's level.dat and database.
    fn copy_of(world: &Path) -> Result<Self> {
        let copy = Unpacked::temporary()?;
        fs::copy(world.join("level.dat"), copy.dir().join("level.dat"))?;
        let db = copy.dir().join("db");
        fs::create_dir_all(&db)?;
        for entry in fs::read_dir(world.join("db"))? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                fs::copy(entry.path(), db.join(entry.file_name()))?;
            }
        }
        Ok(copy)
    }

    fn dir(&self) -> &Path {
        match self {
            Unpacked::Folder(d) | Unpacked::Temporary(d) => d,
        }
    }
}

impl Drop for Unpacked {
    fn drop(&mut self) {
        if let Unpacked::Temporary(dir) = self {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_sort_into_ground_plants_and_the_rest() {
        for g in [
            "grass_block",
            "grass",
            "stone",
            "iron_ore",
            "white_terracotta",
            "sand",
        ] {
            assert!(is_ground(g), "{g}");
        }
        for n in [
            "oak_leaves",
            "oak_log",
            "oak_planks",
            "glass",
            "white_glazed_terracotta",
        ] {
            assert!(!is_ground(n), "{n}");
        }
        assert!(is_plant("short_grass") && is_plant("poppy") && is_plant("oak_sapling"));
        assert!(!is_plant("brown_mushroom_block"));
        assert_eq!(ground_type("grass_block", false), Some(1));
        assert_eq!(
            ground_type("grass_block", true).map(|t| terrain::paint::TERRAINS[t as usize - 1].top),
            Some("snow")
        );
        assert_eq!(ground_type("oak_planks", false), None);
        assert_eq!(biome_value(1), Some(1));
    }
}
