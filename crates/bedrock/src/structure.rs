//! `.mcstructure` files: what a Bedrock structure block or `/structure save` writes.
//!
//! The file is one little-endian NBT compound:
//!
//! ```text
//! format_version  int 1
//! size            list of 3 ints: x, y, z
//! structure_world_origin  list of 3 ints, where it was saved
//! structure
//!   block_indices  list of 2 int lists, one entry per block, -1 for structure void:
//!                  [0] the block, [1] a second block in the same place (water in a
//!                  waterlogged block), -1 when there is none
//!   entities       list of compounds (mobs, item frames, armor stands)
//!   palette.default
//!     block_palette        list of block states (name, states, version)
//!     block_position_data  compound keyed by block index, holding block_entity_data
//!                          for chests, signs, banners and the like
//! ```
//!
//! Blocks are ordered with z changing fastest, then y, then x:
//! index = (x * size_y + y) * size_z + z.

use std::collections::BTreeMap;

use crate::block::Block;
use crate::nbt::{self, Compound, Tag};

/// A structure read from a `.mcstructure` file.
#[derive(Clone, Debug, PartialEq)]
pub struct Structure {
    /// Size in blocks: x, y, z.
    pub size: [i32; 3],
    /// Where the structure was saved in its world; chest pairs are stored in that world's
    /// coordinates, so they need it to be moved.
    pub origin: [i32; 3],
    pub palette: Vec<Block>,
    /// Palette index of each block, -1 for structure void (the world's block stays).
    pub blocks: Vec<i32>,
    /// Second layer, the same length: water in waterlogged blocks, or -1.
    pub water: Vec<i32>,
    /// Block entity data by block index.
    pub block_entities: BTreeMap<usize, Compound>,
    /// Entities in the structure. Kept, but not written into exported worlds yet.
    pub entities: Vec<Compound>,
}

/// Why a structure could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureError(pub String);

impl std::fmt::Display for StructureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StructureError {}

fn bad(text: impl Into<String>) -> StructureError {
    StructureError(text.into())
}

/// The largest structure read, in blocks. A structure block saves at most 64 x 384 x 64;
/// `/structure save` and other tools can go further, so this leaves room.
pub const MAX_BLOCKS: usize = 16 * 1024 * 1024;

fn ints(tag: Option<&Tag>, what: &str) -> Result<Vec<i32>, StructureError> {
    match tag {
        Some(Tag::List(items)) => items
            .iter()
            .map(|t| match t {
                Tag::Int(v) => Ok(*v),
                _ => Err(bad(format!("{what} holds something other than numbers"))),
            })
            .collect(),
        Some(Tag::IntArray(v)) => Ok(v.clone()),
        None => Ok(Vec::new()),
        _ => Err(bad(format!("{what} is not a list"))),
    }
}

impl Structure {
    /// An empty structure of a given size: every block is structure void.
    pub fn new(size: [i32; 3]) -> Self {
        let n = (size[0] * size[1] * size[2]).max(0) as usize;
        Structure {
            size,
            origin: [0; 3],
            palette: Vec::new(),
            blocks: vec![-1; n],
            water: vec![-1; n],
            block_entities: BTreeMap::new(),
            entities: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// The index of a block from its position inside the structure.
    pub fn index(&self, x: i32, y: i32, z: i32) -> usize {
        ((x * self.size[1] + y) * self.size[2] + z) as usize
    }

    /// The position inside the structure of a block index.
    pub fn position(&self, index: usize) -> [i32; 3] {
        let i = index as i32;
        let [_, sy, sz] = self.size;
        [i / (sy * sz), (i / sz) % sy, i % sz]
    }

    /// The palette index used for a block, adding it when new.
    pub fn palette_id(&mut self, block: &Block) -> i32 {
        let key = block.key();
        match self.palette.iter().position(|b| b.key() == key) {
            Some(i) => i as i32,
            None => {
                self.palette.push(block.clone());
                (self.palette.len() - 1) as i32
            }
        }
    }

    /// Sets one block, by its palette index (-1: structure void).
    pub fn set(&mut self, x: i32, y: i32, z: i32, id: i32) {
        let i = self.index(x, y, z);
        self.blocks[i] = id;
    }

    /// The block at a position, or `None` for structure void.
    pub fn block(&self, x: i32, y: i32, z: i32) -> Option<&Block> {
        let id = self.blocks[self.index(x, y, z)];
        usize::try_from(id).ok().map(|i| &self.palette[i])
    }

    /// Reads a `.mcstructure` file.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, StructureError> {
        let (_, root, _) = nbt::read_root(bytes)
            .map_err(|e| bad(format!("this is not a .mcstructure file ({e})")))?;
        let root = Tag::Compound(root);
        let size = ints(root.get("size"), "size")?;
        let [sx, sy, sz] = <[i32; 3]>::try_from(size)
            .map_err(|_| bad("the structure has no size; this is not a .mcstructure file"))?;
        if sx <= 0 || sy <= 0 || sz <= 0 {
            return Err(bad(format!(
                "the structure's size {sx} x {sy} x {sz} is empty"
            )));
        }
        let n = (sx as usize)
            .checked_mul(sy as usize)
            .and_then(|v| v.checked_mul(sz as usize))
            .filter(|&n| n <= MAX_BLOCKS)
            .ok_or_else(|| {
                bad(format!(
                    "the structure is {sx} x {sy} x {sz} blocks, more than this app reads ({MAX_BLOCKS} blocks)"
                ))
            })?;
        let origin = ints(root.get("structure_world_origin"), "structure_world_origin")?;
        let origin = <[i32; 3]>::try_from(origin).unwrap_or([0; 3]);
        let structure = root
            .get("structure")
            .ok_or_else(|| bad("the file has no structure in it"))?;
        let layers = match structure.get("block_indices") {
            Some(Tag::List(l)) => l,
            _ => return Err(bad("the structure has no block list")),
        };
        let mut blocks = ints(layers.first(), "block_indices")?;
        let mut water = ints(layers.get(1), "block_indices")?;
        if blocks.len() != n {
            return Err(bad(format!(
                "the structure says it is {n} blocks but lists {}",
                blocks.len()
            )));
        }
        if water.len() != n {
            water = vec![-1; n];
        }
        let palette_tag = structure.get("palette").and_then(|p| p.get("default"));
        let palette: Vec<Block> = match palette_tag.and_then(|p| p.get("block_palette")) {
            Some(Tag::List(entries)) => entries
                .iter()
                .map(|e| match e {
                    Tag::Compound(c) => {
                        Block::from_nbt(c).ok_or_else(|| bad("a block in the palette has no name"))
                    }
                    _ => Err(bad("the palette holds something other than blocks")),
                })
                .collect::<Result<_, _>>()?,
            None => Vec::new(),
            _ => return Err(bad("the palette is not a list")),
        };
        for layer in [&mut blocks, &mut water] {
            for id in layer.iter_mut() {
                if *id >= palette.len() as i32 || *id < -1 {
                    *id = -1;
                }
            }
        }
        let mut block_entities = BTreeMap::new();
        if let Some(Tag::Compound(data)) = palette_tag.and_then(|p| p.get("block_position_data")) {
            for (key, value) in data {
                let (Ok(index), Some(Tag::Compound(entity))) =
                    (key.parse::<usize>(), value.get("block_entity_data"))
                else {
                    continue;
                };
                if index < n {
                    block_entities.insert(index, entity.clone());
                }
            }
        }
        let entities = match structure.get("entities") {
            Some(Tag::List(items)) => items
                .iter()
                .filter_map(|t| match t {
                    Tag::Compound(c) => Some(c.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        Ok(Structure {
            size: [sx, sy, sz],
            origin,
            palette,
            blocks,
            water,
            block_entities,
            entities,
        })
    }

    /// Writes the structure as a `.mcstructure` file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let int_list = |v: &[i32]| Tag::List(v.iter().map(|&i| Tag::Int(i)).collect());
        let position_data: Compound = self
            .block_entities
            .iter()
            .map(|(i, e)| {
                (
                    i.to_string(),
                    Tag::Compound(vec![("block_entity_data".into(), Tag::Compound(e.clone()))]),
                )
            })
            .collect();
        let root: Compound = vec![
            ("format_version".into(), Tag::Int(1)),
            ("size".into(), int_list(&self.size)),
            (
                "structure".into(),
                Tag::Compound(vec![
                    (
                        "block_indices".into(),
                        Tag::List(vec![int_list(&self.blocks), int_list(&self.water)]),
                    ),
                    (
                        "entities".into(),
                        Tag::List(
                            self.entities
                                .iter()
                                .map(|e| Tag::Compound(e.clone()))
                                .collect(),
                        ),
                    ),
                    (
                        "palette".into(),
                        Tag::Compound(vec![(
                            "default".into(),
                            Tag::Compound(vec![
                                (
                                    "block_palette".into(),
                                    Tag::List(
                                        self.palette
                                            .iter()
                                            .map(|b| Tag::Compound(b.to_nbt()))
                                            .collect(),
                                    ),
                                ),
                                ("block_position_data".into(), Tag::Compound(position_data)),
                            ]),
                        )]),
                    ),
                ]),
            ),
            ("structure_world_origin".into(), int_list(&self.origin)),
        ];
        nbt::to_bytes(&root)
    }

    /// Counts the blocks that are not air or structure void.
    pub fn solid_count(&self) -> usize {
        self.blocks
            .iter()
            .filter(|&&id| id >= 0 && !self.palette[id as usize].is_air())
            .count()
    }

    /// The structure turned and mirrored: first mirrored east to west when `mirror` is set,
    /// then turned clockwise (seen from above) by `quarter_turns` x 90 degrees. Block
    /// states that face a direction turn with it, and chest pairs follow.
    pub fn transformed(&self, quarter_turns: u8, mirror: bool) -> Structure {
        let turn = quarter_turns % 4;
        if turn == 0 && !mirror {
            return self.clone();
        }
        let [sx, sy, sz] = self.size;
        let size = if turn % 2 == 1 {
            [sz, sy, sx]
        } else {
            [sx, sy, sz]
        };
        let mut out = Structure::new(size);
        out.origin = self.origin;
        out.entities = self.entities.clone();
        let spin = Spin { turn, mirror };
        out.palette = self.palette.iter().map(|b| spin.block(b)).collect();
        let place = |x: i32, z: i32| spin.position(x, z, sx, sz);
        for index in 0..self.len() {
            let [x, y, z] = self.position(index);
            let (nx, nz) = place(x, z);
            let to = out.index(nx, y, nz);
            out.blocks[to] = self.blocks[index];
            out.water[to] = self.water[index];
            if let Some(entity) = self.block_entities.get(&index) {
                let mut entity = entity.clone();
                // A chest's other half is stored where it stood when saved.
                let pair = |k: &str| match Tag::Compound(entity.clone()).get(k) {
                    Some(Tag::Int(v)) => Some(*v),
                    _ => None,
                };
                if let (Some(px), Some(pz)) = (pair("pairx"), pair("pairz")) {
                    let (qx, qz) = place(px - self.origin[0], pz - self.origin[2]);
                    for (k, v) in entity.iter_mut() {
                        match k.as_str() {
                            "pairx" => *v = Tag::Int(qx + self.origin[0]),
                            "pairz" => *v = Tag::Int(qz + self.origin[2]),
                            _ => {}
                        }
                    }
                }
                out.block_entities.insert(to, entity);
            }
        }
        out
    }
}

/// The four compass directions, clockwise from north.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Compass {
    North,
    East,
    South,
    West,
}

impl Compass {
    const ALL: [Compass; 4] = [Compass::North, Compass::East, Compass::South, Compass::West];

    fn name(self) -> &'static str {
        match self {
            Compass::North => "north",
            Compass::East => "east",
            Compass::South => "south",
            Compass::West => "west",
        }
    }

    fn from_name(name: &str) -> Option<Compass> {
        Compass::ALL.into_iter().find(|c| c.name() == name)
    }

    fn quarter(self) -> u8 {
        self as u8
    }

    fn from_quarter(q: u8) -> Compass {
        Compass::ALL[usize::from(q % 4)]
    }
}

/// A mirror (east to west) followed by a clockwise turn.
#[derive(Clone, Copy)]
struct Spin {
    turn: u8,
    mirror: bool,
}

/// `direction` on doors counts east, south, west, north.
const DOOR: [Compass; 4] = [Compass::East, Compass::South, Compass::West, Compass::North];
/// `direction` on most blocks (beds, fence gates, pumpkins, repeaters) counts south, west,
/// north, east.
const SWNE: [Compass; 4] = [Compass::South, Compass::West, Compass::North, Compass::East];
/// `weirdo_direction` (stairs) and `direction` on trapdoors count east, west, south, north.
const EWSN: [Compass; 4] = [Compass::East, Compass::West, Compass::South, Compass::North];
/// `facing_direction` counts down, up, north, south, west, east.
const FACING: [Option<Compass>; 6] = [
    None,
    None,
    Some(Compass::North),
    Some(Compass::South),
    Some(Compass::West),
    Some(Compass::East),
];

impl Spin {
    fn compass(self, c: Compass) -> Compass {
        let c = match (self.mirror, c) {
            (true, Compass::East) => Compass::West,
            (true, Compass::West) => Compass::East,
            (_, c) => c,
        };
        Compass::from_quarter(c.quarter() + self.turn)
    }

    /// Where a column ends up, for a structure `sx` by `sz` columns.
    fn position(self, x: i32, z: i32, sx: i32, sz: i32) -> (i32, i32) {
        let x = if self.mirror { sx - 1 - x } else { x };
        match self.turn {
            0 => (x, z),
            1 => (sz - 1 - z, x),
            2 => (sx - 1 - x, sz - 1 - z),
            _ => (z, sx - 1 - x),
        }
    }

    fn table(self, table: &[Compass; 4], value: i32) -> Option<i32> {
        let c = table.get(usize::try_from(value).ok()?)?;
        let to = self.compass(*c);
        table.iter().position(|&t| t == to).map(|i| i as i32)
    }

    fn name(self, value: &str) -> Option<String> {
        Compass::from_name(value).map(|c| self.compass(c).name().to_string())
    }

    /// A block state turned and mirrored.
    fn block(self, block: &Block) -> Block {
        let name = block.name.as_str();
        let is_door = name.ends_with("_door") && !name.ends_with("trapdoor");
        let is_trapdoor = name.ends_with("trapdoor");
        let mut out = block.clone();
        for (key, value) in out.states.iter_mut() {
            let turned = match (key.as_str(), &*value) {
                ("direction", Tag::Int(v)) => {
                    let table = if is_door {
                        &DOOR
                    } else if is_trapdoor {
                        &EWSN
                    } else {
                        &SWNE
                    };
                    self.table(table, *v).map(Tag::Int)
                }
                ("weirdo_direction", Tag::Int(v)) => self.table(&EWSN, *v).map(Tag::Int),
                ("facing_direction", Tag::Int(v)) => FACING
                    .get(usize::try_from(*v).unwrap_or(9))
                    .copied()
                    .flatten()
                    .and_then(|c| {
                        let to = self.compass(c);
                        FACING.iter().position(|&f| f == Some(to))
                    })
                    .map(|i| Tag::Int(i as i32)),
                (
                    "minecraft:cardinal_direction"
                    | "minecraft:facing_direction"
                    | "minecraft:block_face"
                    | "torch_facing_direction"
                    | "coral_direction_name",
                    Tag::String(s),
                ) => self.name(s).map(Tag::String),
                ("pillar_axis", Tag::String(s)) if self.turn % 2 == 1 => match s.as_str() {
                    "x" => Some(Tag::string("z")),
                    "z" => Some(Tag::string("x")),
                    _ => None,
                },
                ("ground_sign_direction", Tag::Int(v)) => {
                    // 16 steps clockwise from south; mirroring east to west flips it.
                    let v = if self.mirror { (16 - v) % 16 } else { *v };
                    Some(Tag::Int((v + 4 * i32::from(self.turn)).rem_euclid(16)))
                }
                ("rail_direction", Tag::Int(v)) => self.rail(*v).map(Tag::Int),
                ("vine_direction_bits", Tag::Int(v)) => {
                    // 1 south, 2 west, 4 north, 8 east.
                    let mut bits = 0;
                    for (i, c) in SWNE.iter().enumerate() {
                        if v & (1 << i) != 0 {
                            let to = self.compass(*c);
                            bits |= 1 << SWNE.iter().position(|&t| t == to).unwrap();
                        }
                    }
                    Some(Tag::Int(bits))
                }
                ("lever_direction", Tag::String(s)) => self.lever(s).map(Tag::String),
                ("door_hinge_bit", Tag::Byte(b)) if self.mirror && is_door => {
                    Some(Tag::Byte(1 - b))
                }
                _ => None,
            };
            if let Some(t) = turned {
                *value = t;
            }
        }
        out
    }

    /// Rails: 0 north-south, 1 east-west, 2 to 5 sloped up to the east, west, north and
    /// south, 6 to 9 curves joining south-east, south-west, north-west and north-east.
    fn rail(self, v: i32) -> Option<i32> {
        use Compass::*;
        let ends: &[(Compass, Compass)] = &[
            (North, South),
            (East, West),
            (East, East),
            (West, West),
            (North, North),
            (South, South),
            (South, East),
            (South, West),
            (North, West),
            (North, East),
        ];
        let &(a, b) = ends.get(usize::try_from(v).ok()?)?;
        let (a, b) = (self.compass(a), self.compass(b));
        ends.iter()
            .position(|&(p, q)| (p, q) == (a, b) || (p, q) == (b, a))
            .map(|i| i as i32)
    }

    fn lever(self, s: &str) -> Option<String> {
        if let Some(c) = Compass::from_name(s) {
            return Some(self.compass(c).name().to_string());
        }
        // "up_north_south" and "up_east_west" swap on a quarter turn; so do the "down_" ones.
        let (end, axis) = s.split_once('_')?;
        if self.turn.is_multiple_of(2) {
            return None;
        }
        let other = match axis {
            "north_south" => "east_west",
            "east_west" => "north_south",
            _ => return None,
        };
        Some(format!("{end}_{other}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::blocks;

    fn sample() -> Structure {
        let mut s = Structure::new([3, 2, 2]);
        let stone = s.palette_id(&blocks::stone());
        let air = s.palette_id(&Block::air());
        let stairs = s.palette_id(
            &Block::new("oak_stairs")
                .with("weirdo_direction", Tag::Int(0))
                .with("upside_down_bit", Tag::bool(false)),
        );
        let chest = s.palette_id(
            &Block::new("chest").with("minecraft:cardinal_direction", Tag::string("north")),
        );
        s.set(0, 0, 0, stone);
        s.set(1, 0, 0, stairs);
        s.set(2, 0, 1, chest);
        s.set(0, 1, 1, air);
        let i = s.index(1, 0, 0);
        s.water[i] = s.palette_id(&blocks::water());
        s.block_entities.insert(
            s.index(2, 0, 1),
            vec![
                ("id".into(), Tag::string("Chest")),
                ("x".into(), Tag::Int(102)),
                ("y".into(), Tag::Int(60)),
                ("z".into(), Tag::Int(201)),
            ],
        );
        s.origin = [100, 60, 200];
        s
    }

    #[test]
    fn index_runs_z_then_y_then_x() {
        let s = Structure::new([3, 4, 5]);
        assert_eq!(s.index(0, 0, 1), 1);
        assert_eq!(s.index(0, 1, 0), 5);
        assert_eq!(s.index(1, 0, 0), 20);
        assert_eq!(s.position(s.index(2, 3, 4)), [2, 3, 4]);
    }

    #[test]
    fn round_trip() {
        let s = sample();
        let back = Structure::from_bytes(&s.to_bytes()).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.solid_count(), 3);
        assert_eq!(back.block(0, 0, 0), Some(&blocks::stone()));
        assert_eq!(back.block(0, 0, 1), None);
    }

    #[test]
    fn reads_a_file_written_elsewhere() {
        // Entries in another order, an int array for the size and no second layer, as some
        // tools write them.
        let root: Compound = vec![
            (
                "structure".into(),
                Tag::Compound(vec![
                    (
                        "palette".into(),
                        Tag::Compound(vec![(
                            "default".into(),
                            Tag::Compound(vec![(
                                "block_palette".into(),
                                Tag::List(vec![Tag::Compound(blocks::dirt().to_nbt())]),
                            )]),
                        )]),
                    ),
                    (
                        "block_indices".into(),
                        Tag::List(vec![Tag::List(vec![Tag::Int(0), Tag::Int(-1)])]),
                    ),
                ]),
            ),
            ("size".into(), Tag::IntArray(vec![1, 1, 2])),
            ("format_version".into(), Tag::Int(1)),
        ];
        let s = Structure::from_bytes(&nbt::to_bytes(&root)).unwrap();
        assert_eq!(s.size, [1, 1, 2]);
        assert_eq!(s.blocks, vec![0, -1]);
        assert_eq!(s.water, vec![-1, -1]);
    }

    #[test]
    fn bad_files_are_errors() {
        assert!(Structure::from_bytes(b"not nbt").is_err());
        let root: Compound = vec![("size".into(), Tag::IntArray(vec![2, 2, 2]))];
        let e = Structure::from_bytes(&nbt::to_bytes(&root)).unwrap_err();
        assert!(e.0.contains("no structure"), "{e}");
        let huge: Compound = vec![("size".into(), Tag::IntArray(vec![10000, 384, 10000]))];
        assert!(Structure::from_bytes(&nbt::to_bytes(&huge)).is_err());
    }

    #[test]
    fn a_quarter_turn_moves_blocks_and_turns_states() {
        let s = sample();
        let t = s.transformed(1, false);
        assert_eq!(t.size, [2, 2, 3]);
        // (x, z) -> (size_z - 1 - z, x)
        assert_eq!(t.block(1, 0, 0), Some(&blocks::stone()));
        let stairs = t.block(1, 0, 1).unwrap();
        // Stairs going up to the east now go up to the south.
        assert_eq!(
            Tag::Compound(stairs.states.clone()).get("weirdo_direction"),
            Some(&Tag::Int(2))
        );
        let chest = t.block(0, 0, 2).unwrap();
        assert_eq!(
            Tag::Compound(chest.states.clone()).get("minecraft:cardinal_direction"),
            Some(&Tag::string("east"))
        );
        // Water stays with its block, and so does the chest's data.
        assert!(t.water[t.index(1, 0, 1)] >= 0);
        assert!(t.block_entities.contains_key(&t.index(0, 0, 2)));
        // Four quarter turns give the structure back.
        let back = t.transformed(1, false).transformed(2, false);
        assert_eq!(back, s);
    }

    #[test]
    fn mirroring_twice_gives_the_structure_back() {
        let s = sample();
        let m = s.transformed(0, true);
        assert_eq!(m.block(2, 0, 0), Some(&blocks::stone()));
        let stairs = m.block(1, 0, 0).unwrap();
        assert_eq!(
            Tag::Compound(stairs.states.clone()).get("weirdo_direction"),
            Some(&Tag::Int(1))
        );
        assert_eq!(m.transformed(0, true), s);
    }

    #[test]
    fn every_direction_table_turns_round() {
        let spin = Spin {
            turn: 1,
            mirror: false,
        };
        for table in [&DOOR, &SWNE, &EWSN] {
            for v in 0..4 {
                let mut w = v;
                for _ in 0..4 {
                    w = spin.table(table, w).unwrap();
                }
                assert_eq!(w, v);
                assert_ne!(spin.table(table, v), Some(v));
            }
        }
        for v in 0..10 {
            let mut w = v;
            for _ in 0..4 {
                w = spin.rail(w).unwrap();
            }
            assert_eq!(w, v, "rail {v}");
        }
        // A north-south rail becomes east-west; an east slope becomes a south slope.
        assert_eq!(spin.rail(0), Some(1));
        assert_eq!(spin.rail(2), Some(5));
        // Vines on the south face move to the west face.
        let vine = Block::new("vine").with("vine_direction_bits", Tag::Int(1));
        assert_eq!(
            spin.block(&vine).states[0].1,
            Tag::Int(2),
            "south turns to west"
        );
        let sign = Block::new("standing_sign").with("ground_sign_direction", Tag::Int(14));
        assert_eq!(spin.block(&sign).states[0].1, Tag::Int(2));
    }
}
