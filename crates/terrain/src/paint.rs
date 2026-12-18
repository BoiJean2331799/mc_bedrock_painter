//! Painted layers: ground types, biomes, trees and plants that override or add to what the
//! surface rules make. Each is one byte per column:
//!
//! - ground type: 0 leaves the surface rules in charge, `n` is [`TERRAINS`]`[n - 1]`;
//! - biome: 0 leaves the automatic biome, `n` is [`BIOMES`]`[n - 1]`;
//! - each kind of tree, plants, and each kind of scattered object (stones, boulders, fallen
//!   logs, bushes, moss and rocky patches): how thickly they grow, 0 to 255.
//!
//! Where trees, plants and scattered objects go depends only on the column and the density,
//! so the map can show exactly the trees an export will place.

use bedrock::nbt::Tag;
use bedrock::{Block, World};

/// A ground type you can paint: the top block and the blocks under it.
#[derive(Clone, Copy, Debug)]
pub struct Terrain {
    pub name: &'static str,
    /// Block name of the top block, without `minecraft:`.
    pub top: &'static str,
    /// Block name of the soil under the top block.
    pub under: &'static str,
    /// Map colour.
    pub colour: [u8; 3],
    /// Grass and flowers can grow on it.
    pub plants: bool,
}

const fn t(
    name: &'static str,
    top: &'static str,
    under: &'static str,
    colour: [u8; 3],
    plants: bool,
) -> Terrain {
    Terrain {
        name,
        top,
        under,
        colour,
        plants,
    }
}

/// Every ground type, in the order the app lists them. Painted values are 1-based.
pub const TERRAINS: [Terrain; 20] = [
    t("Grass", "grass_block", "dirt", [104, 160, 72], true),
    t("Dirt", "dirt", "dirt", [134, 96, 67], true),
    t("Coarse dirt", "coarse_dirt", "dirt", [119, 85, 59], false),
    t("Podzol", "podzol", "dirt", [91, 63, 24], true),
    t("Mycelium", "mycelium", "dirt", [111, 99, 107], false),
    t("Moss", "moss_block", "dirt", [89, 109, 45], true),
    t("Mud", "mud", "mud", [60, 57, 61], false),
    t("Sand", "sand", "sand", [219, 207, 157], false),
    t("Red sand", "red_sand", "red_sand", [190, 102, 33], false),
    t("Gravel", "gravel", "gravel", [136, 126, 126], false),
    t("Clay", "clay", "clay", [160, 166, 179], false),
    t("Stone", "stone", "stone", [125, 125, 125], false),
    t(
        "Cobblestone",
        "cobblestone",
        "stone",
        [110, 110, 110],
        false,
    ),
    t(
        "Mossy cobblestone",
        "mossy_cobblestone",
        "stone",
        [100, 118, 92],
        false,
    ),
    t("Andesite", "andesite", "andesite", [136, 136, 137], false),
    t("Granite", "granite", "granite", [149, 103, 85], false),
    t("Diorite", "diorite", "diorite", [188, 188, 188], false),
    t(
        "Terracotta",
        "hardened_clay",
        "hardened_clay",
        [152, 94, 67],
        false,
    ),
    t("Snow", "snow", "dirt", [240, 244, 248], false),
    t(
        "Packed ice",
        "packed_ice",
        "packed_ice",
        [141, 180, 250],
        false,
    ),
];

/// A biome you can paint, with Bedrock's number for it.
#[derive(Clone, Copy, Debug)]
pub struct Biome {
    pub name: &'static str,
    pub id: i32,
    /// Map tint.
    pub colour: [u8; 3],
}

const fn b(name: &'static str, id: i32, colour: [u8; 3]) -> Biome {
    Biome { name, id, colour }
}

/// Every biome the app lists, by Bedrock's biome numbers. Painted values are 1-based.
pub const BIOMES: [Biome; 36] = [
    b("Plains", 1, [141, 179, 96]),
    b("Sunflower plains", 129, [181, 219, 96]),
    b("Forest", 4, [5, 102, 33]),
    b("Flower forest", 132, [45, 142, 73]),
    b("Birch forest", 27, [48, 116, 68]),
    b("Old growth birch forest", 155, [88, 156, 108]),
    b("Dark forest", 29, [64, 81, 26]),
    b("Taiga", 5, [11, 102, 89]),
    b("Snowy taiga", 30, [49, 85, 74]),
    b("Old growth pine taiga", 32, [89, 102, 81]),
    b("Old growth spruce taiga", 160, [129, 142, 121]),
    b("Jungle", 21, [83, 123, 9]),
    b("Sparse jungle", 23, [98, 139, 23]),
    b("Bamboo jungle", 48, [118, 142, 20]),
    b("Savanna", 35, [189, 178, 95]),
    b("Savanna plateau", 36, [167, 157, 100]),
    b("Windswept savanna", 163, [229, 218, 135]),
    b("Desert", 2, [250, 148, 24]),
    b("Badlands", 37, [217, 69, 21]),
    b("Wooded badlands", 38, [176, 151, 101]),
    b("Eroded badlands", 165, [255, 109, 61]),
    b("Swamp", 6, [7, 249, 178]),
    b("Mangrove swamp", 191, [103, 112, 46]),
    b("Mushroom fields", 14, [255, 0, 255]),
    b("Meadow", 186, [96, 164, 69]),
    b("Cherry grove", 192, [255, 145, 200]),
    b("Grove", 185, [71, 114, 108]),
    b("Snowy plains", 12, [255, 255, 255]),
    b("Ice spikes", 140, [180, 220, 220]),
    b("Snowy slopes", 184, [196, 196, 196]),
    b("Jagged peaks", 182, [220, 220, 200]),
    b("Frozen peaks", 183, [176, 179, 206]),
    b("Stony peaks", 189, [123, 143, 116]),
    b("Windswept hills", 3, [96, 96, 96]),
    b("Windswept forest", 34, [80, 112, 80]),
    b("Beach", 16, [250, 222, 85]),
];

/// Something that grows on the ground, painted with a density.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Feature {
    Oak,
    Birch,
    Spruce,
    Jungle,
    Acacia,
    DarkOak,
    Cherry,
    /// Grass and flowers.
    Plants,
    /// Single rocks of cobblestone, stone or andesite.
    Stones,
    /// Round piles of stone two to five blocks across, some mossy.
    Boulders,
    /// Logs lying on the ground.
    FallenLogs,
    /// Small clumps of leaves.
    Bushes,
    /// Patches of moss on the ground.
    MossPatches,
    /// Patches of cobblestone, gravel and andesite in the ground.
    RockyPatches,
}

impl Feature {
    pub const ALL: [Feature; 14] = [
        Feature::Oak,
        Feature::Birch,
        Feature::Spruce,
        Feature::Jungle,
        Feature::Acacia,
        Feature::DarkOak,
        Feature::Cherry,
        Feature::Plants,
        Feature::Stones,
        Feature::Boulders,
        Feature::FallenLogs,
        Feature::Bushes,
        Feature::MossPatches,
        Feature::RockyPatches,
    ];

    /// The kinds the Scatter tool paints.
    pub const SCATTER: [Feature; 6] = [
        Feature::Stones,
        Feature::Boulders,
        Feature::FallenLogs,
        Feature::Bushes,
        Feature::MossPatches,
        Feature::RockyPatches,
    ];

    pub fn is_tree(self) -> bool {
        (self as u8) < Feature::Plants as u8
    }

    pub fn is_scatter(self) -> bool {
        (self as u8) > Feature::Plants as u8
    }

    /// The share of columns that start one where it is painted at full strength.
    pub fn chance(self) -> f32 {
        match self {
            // Jungles grow thicker than other woods.
            Feature::Jungle => 0.07,
            Feature::Plants => PLANT_CHANCE,
            Feature::Stones => 0.03,
            Feature::Boulders => 0.006,
            Feature::FallenLogs => 0.004,
            Feature::Bushes => 0.03,
            Feature::MossPatches | Feature::RockyPatches => 0.01,
            _ => TREE_CHANCE,
        }
    }

    /// The name shown in the app and used for the layer in project files.
    pub fn name(self) -> &'static str {
        match self {
            Feature::Oak => "Oak trees",
            Feature::Birch => "Birch trees",
            Feature::Spruce => "Spruce trees",
            Feature::Jungle => "Jungle trees",
            Feature::Acacia => "Acacia trees",
            Feature::DarkOak => "Dark oak trees",
            Feature::Cherry => "Cherry trees",
            Feature::Plants => "Grass and flowers",
            Feature::Stones => "Stones",
            Feature::Boulders => "Boulders",
            Feature::FallenLogs => "Fallen logs",
            Feature::Bushes => "Bushes",
            Feature::MossPatches => "Moss patches",
            Feature::RockyPatches => "Rocky patches",
        }
    }

    pub fn from_name(name: &str) -> Option<Feature> {
        Feature::ALL.into_iter().find(|f| f.name() == name)
    }

    /// Map colour of a tree's crown, or of plants.
    pub fn colour(self) -> [u8; 3] {
        match self {
            Feature::Oak => [38, 92, 28],
            Feature::Birch => [92, 128, 58],
            Feature::Spruce => [32, 66, 46],
            Feature::Jungle => [40, 110, 20],
            Feature::Acacia => [100, 120, 30],
            Feature::DarkOak => [26, 58, 18],
            Feature::Cherry => [240, 170, 210],
            Feature::Plants => [120, 180, 80],
            Feature::Stones => [128, 128, 128],
            Feature::Boulders => [104, 104, 110],
            Feature::FallenLogs => [110, 82, 50],
            Feature::Bushes => [56, 120, 40],
            Feature::MossPatches => [90, 120, 45],
            Feature::RockyPatches => [150, 145, 135],
        }
    }

    fn salt(self) -> u64 {
        self as u64 + 1
    }

    fn wood(self) -> &'static str {
        match self {
            Feature::Oak => "oak",
            Feature::Birch => "birch",
            Feature::Spruce => "spruce",
            Feature::Jungle => "jungle",
            Feature::Acacia => "acacia",
            Feature::DarkOak => "dark_oak",
            Feature::Cherry => "cherry",
            // Plants and scattered objects have no wood of their own.
            _ => "oak",
        }
    }
}

/// The share of columns that start a tree where a tree layer is painted at full strength.
pub const TREE_CHANCE: f32 = 0.035;
/// The share of columns that get a plant where plants are painted at full strength.
pub const PLANT_CHANCE: f32 = 0.45;
/// How far a tree reaches from the column it grows from, so builders know how far to look.
pub const TREE_REACH: i32 = 5;

/// A number from 0 to 1 that depends only on the column and `salt`.
pub fn hash01(x: i32, z: i32, salt: u64) -> f32 {
    let mut h = (x as u32 as u64) << 32 | z as u32 as u64;
    h = h.wrapping_add(salt.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// Whether a tree of this kind starts at the column, given how thickly it is painted there.
pub fn tree_at(feature: Feature, x: i32, z: i32, density: u8) -> bool {
    density > 0 && hash01(x, z, feature.salt()) < density as f32 / 255.0 * feature.chance()
}

/// Whether a scattered object of this kind sits at the column. The same test as for trees.
pub fn scatter_at(feature: Feature, x: i32, z: i32, density: u8) -> bool {
    tree_at(feature, x, z, density)
}

/// How far a scattered object reaches from the column it sits on.
pub const SCATTER_REACH: i32 = 3;

/// Whether a plant grows on the column.
pub fn plant_at(x: i32, z: i32, density: u8) -> bool {
    density > 0 && hash01(x, z, 99) < density as f32 / 255.0 * PLANT_CHANCE
}

/// The block ids painted layers place, registered in one world.
#[derive(Clone, Debug)]
pub struct Blocks {
    /// Top and under block of each ground type, in [`TERRAINS`] order.
    pub terrains: Vec<(u16, u16)>,
    /// Log and leaves of each tree kind, in [`Feature::ALL`] order (plants included, unused).
    pub trees: Vec<(u16, u16)>,
    pub plants: Vec<u16>,
    pub tall_grass: (u16, u16),
    pub dirt: u16,
    /// The blocks scattered objects use, in [`Stuff::ALL`] order.
    pub stuff: Vec<u16>,
}

fn leaves(wood: &str) -> Block {
    Block::new(&format!("{wood}_leaves"))
        .with("persistent_bit", Tag::bool(false))
        .with("update_bit", Tag::bool(false))
}

fn log(wood: &str) -> Block {
    Block::new(&format!("{wood}_log")).with("pillar_axis", Tag::string("y"))
}

impl Blocks {
    pub fn register(world: &mut World) -> Self {
        let terrains = TERRAINS
            .iter()
            .map(|t| (world.id(&Block::new(t.top)), world.id(&Block::new(t.under))))
            .collect();
        let trees = Feature::ALL
            .iter()
            .map(|f| (world.id(&log(f.wood())), world.id(&leaves(f.wood()))))
            .collect();
        let plants = [
            "short_grass",
            "short_grass",
            "short_grass",
            "short_grass",
            "short_grass",
            "short_grass",
            "fern",
            "dandelion",
            "poppy",
            "cornflower",
            "azure_bluet",
            "oxeye_daisy",
        ]
        .iter()
        .map(|n| world.id(&Block::new(n)))
        .collect();
        let tall = |upper: bool| Block::new("tall_grass").with("upper_block_bit", Tag::bool(upper));
        Blocks {
            terrains,
            trees,
            plants,
            tall_grass: (world.id(&tall(false)), world.id(&tall(true))),
            dirt: world.id(&Block::new("dirt")),
            stuff: Stuff::ALL.iter().map(|b| world.id(&b.block())).collect(),
        }
    }

    /// The id of one of the blocks scattered objects use.
    pub fn stuff(&self, b: Stuff) -> u16 {
        self.stuff[b as usize]
    }

    pub fn log_and_leaves(&self, feature: Feature) -> (u16, u16) {
        self.trees[feature as usize]
    }

    /// The plant for a column: mostly short grass, some tall grass and flowers. Returns the
    /// lower block and, for tall grass, the upper one.
    pub fn plant(&self, x: i32, z: i32) -> (u16, Option<u16>) {
        let r = hash01(x, z, 1234);
        if r < 0.12 {
            return (self.tall_grass.0, Some(self.tall_grass.1));
        }
        let i = (hash01(x, z, 4321) * self.plants.len() as f32) as usize;
        (self.plants[i.min(self.plants.len() - 1)], None)
    }
}

/// The blocks scattered objects are made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stuff {
    Stone,
    Cobblestone,
    MossyCobblestone,
    Andesite,
    Gravel,
    MossBlock,
    MossCarpet,
    OakLeaves,
    AzaleaLeaves,
    OakLogX,
    OakLogZ,
    SpruceLogX,
    SpruceLogZ,
    BirchLogX,
    BirchLogZ,
}

impl Stuff {
    pub const ALL: [Stuff; 15] = [
        Stuff::Stone,
        Stuff::Cobblestone,
        Stuff::MossyCobblestone,
        Stuff::Andesite,
        Stuff::Gravel,
        Stuff::MossBlock,
        Stuff::MossCarpet,
        Stuff::OakLeaves,
        Stuff::AzaleaLeaves,
        Stuff::OakLogX,
        Stuff::OakLogZ,
        Stuff::SpruceLogX,
        Stuff::SpruceLogZ,
        Stuff::BirchLogX,
        Stuff::BirchLogZ,
    ];

    fn block(self) -> Block {
        let lying = |wood: &str, axis: &str| {
            Block::new(&format!("{wood}_log")).with("pillar_axis", Tag::string(axis))
        };
        // Leaves with no log near them stay because they are marked as placed.
        let kept = |name: &str| {
            Block::new(name)
                .with("persistent_bit", Tag::bool(true))
                .with("update_bit", Tag::bool(false))
        };
        match self {
            Stuff::Stone => Block::new("stone"),
            Stuff::Cobblestone => Block::new("cobblestone"),
            Stuff::MossyCobblestone => Block::new("mossy_cobblestone"),
            Stuff::Andesite => Block::new("andesite"),
            Stuff::Gravel => Block::new("gravel"),
            Stuff::MossBlock => Block::new("moss_block"),
            Stuff::MossCarpet => Block::new("moss_carpet"),
            Stuff::OakLeaves => kept("oak_leaves"),
            Stuff::AzaleaLeaves => kept("azalea_leaves"),
            Stuff::OakLogX => lying("oak", "x"),
            Stuff::OakLogZ => lying("oak", "z"),
            Stuff::SpruceLogX => lying("spruce", "x"),
            Stuff::SpruceLogZ => lying("spruce", "z"),
            Stuff::BirchLogX => lying("birch", "x"),
            Stuff::BirchLogZ => lying("birch", "z"),
        }
    }
}

/// One block of a scattered object, relative to the top of the ground at its centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub dx: i32,
    /// 0 takes the place of the top ground block of its own column; 1 and up stand on the
    /// centre column's ground.
    pub dy: i32,
    pub dz: i32,
    pub block: Stuff,
}

/// The blocks of a scattered object at (`x`, `z`). Like trees, the shape depends only on
/// the kind and the column, so neighbouring chunks agree on it.
pub fn scatter_shape(feature: Feature, x: i32, z: i32) -> Vec<Piece> {
    let r = |salt: u64| hash01(x, z, 2000 + salt);
    let pick =
        |salt: u64, from: &[Stuff]| from[(r(salt) * from.len() as f32) as usize % from.len()];
    let mut out = Vec::new();
    let mut put = |dx: i32, dy: i32, dz: i32, block: Stuff| out.push(Piece { dx, dy, dz, block });
    // A rough disc of radius `rad`: whether (dx, dz) is in it.
    let disc = |dx: i32, dz: i32, rad: f32, salt: u64| {
        let d = ((dx * dx + dz * dz) as f32).sqrt();
        d <= rad - 0.6 || (d <= rad + 0.4 && hash01(x + dx, z + dz, 2100 + salt) < 0.55)
    };
    let rocks = [
        Stuff::Stone,
        Stuff::Cobblestone,
        Stuff::Andesite,
        Stuff::Cobblestone,
    ];
    match feature {
        Feature::Stones => {
            put(
                0,
                1,
                0,
                pick(
                    1,
                    &[
                        Stuff::Cobblestone,
                        Stuff::Stone,
                        Stuff::Andesite,
                        Stuff::MossyCobblestone,
                    ],
                ),
            );
            if r(2) < 0.35 {
                let (dx, dz) = [(1, 0), (0, 1), (-1, 0), (0, -1)][(r(3) * 4.0) as usize % 4];
                put(dx, 1, dz, pick(4, &rocks));
            }
        }
        Feature::Boulders => {
            let rad: f32 = if r(1) < 0.5 { 1.4 } else { 2.3 };
            let reach = rad.ceil() as i32;
            for dy in 0..=reach {
                for dz in -reach..=reach {
                    for dx in -reach..=reach {
                        // A dome: narrower towards the top, sunk one block into the ground.
                        let flat = ((dx * dx + dz * dz) as f32).sqrt();
                        let d = (flat * flat + (dy as f32 * 1.3).powi(2)).sqrt();
                        if d > rad + 0.3
                            || (d > rad - 0.5 && hash01(x + dx, z + dz, 2200 + dy as u64) < 0.4)
                        {
                            continue;
                        }
                        let top = dy == reach || d > rad - 1.2;
                        let block = if top && hash01(x + dx, z + dz, 2300 + dy as u64) < 0.3 {
                            Stuff::MossyCobblestone
                        } else {
                            rocks[(hash01(x + dx, z + dz, 2400 + dy as u64) * 4.0) as usize % 4]
                        };
                        put(dx, dy + 1, dz, block);
                    }
                }
            }
        }
        Feature::FallenLogs => {
            let len = 3 + (r(1) * 4.0) as i32;
            let along_x = r(2) < 0.5;
            let wood = (r(3) * 3.0) as usize % 3;
            let block = [
                [Stuff::OakLogX, Stuff::OakLogZ],
                [Stuff::SpruceLogX, Stuff::SpruceLogZ],
                [Stuff::BirchLogX, Stuff::BirchLogZ],
            ][wood][if along_x { 0 } else { 1 }];
            for i in -(len / 2)..len - len / 2 {
                let (dx, dz) = if along_x { (i, 0) } else { (0, i) };
                put(dx, 1, dz, block);
                if hash01(x + dx, z + dz, 2500) < 0.3 {
                    put(dx, 2, dz, Stuff::MossCarpet);
                }
            }
        }
        Feature::Bushes => {
            let leaves = if r(1) < 0.3 {
                Stuff::AzaleaLeaves
            } else {
                Stuff::OakLeaves
            };
            let big = r(2) < 0.4;
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let corner = dx != 0 && dz != 0;
                    if corner && hash01(x + dx, z + dz, 2600) < 0.7 {
                        continue;
                    }
                    put(dx, 1, dz, leaves);
                }
            }
            if big {
                put(0, 2, 0, leaves);
            }
        }
        Feature::MossPatches => {
            let rad = 1.5 + r(1) * 1.6;
            for dz in -3..=3 {
                for dx in -3..=3 {
                    if !disc(dx, dz, rad, 1) {
                        continue;
                    }
                    put(dx, 0, dz, Stuff::MossBlock);
                    if hash01(x + dx, z + dz, 2700) < 0.3 {
                        put(dx, 1, dz, Stuff::MossCarpet);
                    }
                }
            }
        }
        Feature::RockyPatches => {
            let rad = 1.5 + r(1) * 1.6;
            let mix = [
                Stuff::Cobblestone,
                Stuff::Gravel,
                Stuff::Andesite,
                Stuff::Stone,
                Stuff::Gravel,
            ];
            for dz in -3..=3 {
                for dx in -3..=3 {
                    if disc(dx, dz, rad, 2) {
                        let i = (hash01(x + dx, z + dz, 2800) * 5.0) as usize % 5;
                        put(dx, 0, dz, mix[i]);
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// One block of a tree, relative to the top of the ground it grows from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub dx: i32,
    pub dy: i32,
    pub dz: i32,
    /// A log; otherwise leaves.
    pub log: bool,
}

/// The blocks of a tree growing at (`x`, `z`). `dy` 1 is the block above the ground. The
/// shape depends only on the kind and the column, so neighbouring chunks agree on it.
pub fn tree_shape(feature: Feature, x: i32, z: i32) -> Vec<Part> {
    let r = |salt: u64| hash01(x, z, 1000 + salt);
    let mut parts = Vec::new();
    let trunk = |parts: &mut Vec<Part>, dx: i32, dz: i32, from: i32, to: i32| {
        for dy in from..=to {
            parts.push(Part {
                dx,
                dy,
                dz,
                log: true,
            });
        }
    };
    // A square layer of leaves with the corners left out, some at random.
    let layer = |parts: &mut Vec<Part>, cx: i32, cz: i32, dy: i32, rad: i32, salt: u64| {
        for dz in -rad..=rad {
            for dx in -rad..=rad {
                let corner = dx.abs() == rad && dz.abs() == rad;
                if corner && (rad == 1 || hash01(x + dx, z + dz, salt + dy as u64) < 0.6) {
                    continue;
                }
                if rad >= 3 && dx.abs() + dz.abs() > rad + 1 {
                    continue;
                }
                parts.push(Part {
                    dx: cx + dx,
                    dy,
                    dz: cz + dz,
                    log: false,
                });
            }
        }
    };
    match feature {
        Feature::Oak | Feature::Birch | Feature::Jungle => {
            let h = match feature {
                Feature::Oak => 4 + (r(1) * 3.0) as i32,
                Feature::Birch => 5 + (r(1) * 3.0) as i32,
                _ => 7 + (r(1) * 5.0) as i32,
            };
            let wide = if feature == Feature::Jungle { 3 } else { 2 };
            layer(&mut parts, 0, 0, h - 2, wide, 7);
            layer(&mut parts, 0, 0, h - 1, 2, 11);
            layer(&mut parts, 0, 0, h, 1, 13);
            layer(&mut parts, 0, 0, h + 1, 1, 17);
            trunk(&mut parts, 0, 0, 1, h);
        }
        Feature::Spruce => {
            let h = 6 + (r(1) * 4.0) as i32;
            let mut rad = 1;
            for dy in (2..=h).rev() {
                layer(&mut parts, 0, 0, dy, rad, 19);
                rad = if rad >= 2 || dy % 2 == 0 { 1 } else { rad + 1 };
                if dy < h - 2 && dy % 2 == 1 {
                    rad = 2;
                }
            }
            parts.push(Part {
                dx: 0,
                dy: h + 1,
                dz: 0,
                log: false,
            });
            trunk(&mut parts, 0, 0, 1, h - 1);
        }
        Feature::Acacia => {
            let h = 4 + (r(1) * 2.0) as i32;
            let dirs = [(1, 0), (-1, 0), (0, 1), (0, -1)];
            let (sx, sz) = dirs[(r(2) * 4.0) as usize % 4];
            trunk(&mut parts, 0, 0, 1, h);
            let (tx, tz) = (sx * 2, sz * 2);
            trunk(&mut parts, sx, sz, h + 1, h + 1);
            trunk(&mut parts, tx, tz, h + 2, h + 2);
            layer(&mut parts, tx, tz, h + 2, 2, 23);
            layer(&mut parts, tx, tz, h + 3, 1, 29);
        }
        Feature::DarkOak => {
            let h = 6 + (r(1) * 3.0) as i32;
            layer(&mut parts, 0, 0, h - 1, 3, 31);
            layer(&mut parts, 0, 0, h, 3, 37);
            layer(&mut parts, 0, 0, h + 1, 2, 41);
            for (dx, dz) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                trunk(&mut parts, dx, dz, 1, h);
            }
        }
        Feature::Cherry => {
            let h = 5 + (r(1) * 2.0) as i32;
            layer(&mut parts, 0, 0, h - 1, 3, 43);
            layer(&mut parts, 0, 0, h, 3, 47);
            layer(&mut parts, 0, 0, h + 1, 2, 53);
            trunk(&mut parts, 0, 0, 1, h);
        }
        _ => {}
    }
    // Leaves where a log goes are left out.
    let logs: Vec<(i32, i32, i32)> = parts
        .iter()
        .filter(|p| p.log)
        .map(|p| (p.dx, p.dy, p.dz))
        .collect();
    parts.retain(|p| p.log || !logs.contains(&(p.dx, p.dy, p.dz)));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_numbered_from_one_and_names_are_unique() {
        let mut names: Vec<_> = TERRAINS.iter().map(|t| t.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), TERRAINS.len());
        let mut ids: Vec<_> = BIOMES.iter().map(|b| b.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), BIOMES.len(), "each biome once");
        for f in Feature::ALL {
            assert_eq!(Feature::from_name(f.name()), Some(f));
        }
    }

    #[test]
    fn scattered_objects_stay_within_reach_and_only_patches_go_into_the_ground() {
        for f in Feature::SCATTER {
            let mut any = 0;
            for i in 0..300 {
                let shape = scatter_shape(f, i * 7, i * 13 - 900);
                assert!(!shape.is_empty(), "{f:?} at {i}");
                any += shape.len();
                for p in &shape {
                    assert!(
                        p.dx.abs() <= SCATTER_REACH && p.dz.abs() <= SCATTER_REACH,
                        "{f:?} {p:?}"
                    );
                    let patch = matches!(f, Feature::MossPatches | Feature::RockyPatches);
                    assert_eq!(
                        p.dy == 0,
                        patch && p.block != Stuff::MossCarpet,
                        "{f:?} {p:?}"
                    );
                    assert!(p.dy <= 4);
                }
            }
            assert!(any > 300);
            assert!(f.is_scatter() && !f.is_tree());
        }
        assert!(
            Feature::Cherry.is_tree()
                && !Feature::Plants.is_tree()
                && !Feature::Plants.is_scatter()
        );
    }

    #[test]
    fn hash_is_spread_out() {
        let n = 10_000;
        let below: usize = (0..n)
            .filter(|&i| hash01(i % 100, i / 100, 5) < 0.25)
            .count();
        assert!((2_000..3_000).contains(&below), "{below}");
    }

    #[test]
    fn tree_density_follows_the_paint() {
        let count = |d: u8| {
            (0..200)
                .flat_map(|z| (0..200).map(move |x| (x, z)))
                .filter(|&(x, z)| tree_at(Feature::Oak, x, z, d))
                .count()
        };
        assert_eq!(count(0), 0);
        let full = count(255);
        let expected = (40_000.0 * TREE_CHANCE) as usize;
        assert!(
            full > expected * 8 / 10 && full < expected * 12 / 10,
            "{full}"
        );
        assert!(count(64) < full / 2);
    }

    #[test]
    fn trees_have_a_trunk_on_the_ground_and_stay_within_reach() {
        for f in Feature::ALL.into_iter().filter(|f| f.is_tree()) {
            for i in 0..50 {
                let parts = tree_shape(f, i * 7, i * 13);
                assert!(
                    parts
                        .iter()
                        .any(|p| p.log && p.dy == 1 && p.dx == 0 && p.dz == 0)
                );
                assert!(parts.iter().any(|p| !p.log), "{f:?} has leaves");
                for p in &parts {
                    assert!(
                        p.dx.abs() <= TREE_REACH && p.dz.abs() <= TREE_REACH,
                        "{f:?}"
                    );
                    assert!(p.dy >= 1);
                }
            }
        }
    }
}
