//! Resources under the ground: ores, pockets of dirt, gravel and other stone, deepslate and
//! amethyst geodes, placed when a world is exported, the way the game has placed them since
//! 1.18 (Caves & Cliffs).
//!
//! Each chunk is a cell. A cell gets a set number of tries for each kind of resource, each
//! at a random place in the cell and at a height picked the way the game picks it: evenly
//! between two heights, or more often near the middle of the two. Each try is a vein: a
//! short line of blobs, like the game's own ore veins. A vein can reach into the next
//! chunk, so every chunk looks at the veins of the cells around it, and every try is seeded
//! from the pattern number, its cell and its number, so a project always gives the same
//! resources, wherever the export cuts the world into pieces.
//!
//! Ores only go into stone (or deepslate, as deepslate ores), so caves, lakes and the soil
//! on top stay as they are. Below y 0 stone becomes deepslate, mixed with stone up to y 8.
//! How much of each kind there is can be set for the whole map, and a painted layer makes
//! one place richer or poorer (see [`richness`]).

use bedrock::nbt::Tag;
use bedrock::world::{MAX_Y, MIN_Y};
use bedrock::{Block, Chunk, World};

/// A kind of resource the export places.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resource {
    Coal,
    Copper,
    Iron,
    Gold,
    Redstone,
    Lapis,
    Diamond,
    Emerald,
    Dirt,
    Gravel,
    Granite,
    Diorite,
    Andesite,
    Tuff,
    Geodes,
}

impl Resource {
    pub const ALL: [Resource; 15] = [
        Resource::Coal,
        Resource::Copper,
        Resource::Iron,
        Resource::Gold,
        Resource::Redstone,
        Resource::Lapis,
        Resource::Diamond,
        Resource::Emerald,
        Resource::Dirt,
        Resource::Gravel,
        Resource::Granite,
        Resource::Diorite,
        Resource::Andesite,
        Resource::Tuff,
        Resource::Geodes,
    ];

    /// The name shown to people.
    pub fn name(self) -> &'static str {
        match self {
            Resource::Coal => "Coal",
            Resource::Copper => "Copper",
            Resource::Iron => "Iron",
            Resource::Gold => "Gold",
            Resource::Redstone => "Redstone",
            Resource::Lapis => "Lapis lazuli",
            Resource::Diamond => "Diamonds",
            Resource::Emerald => "Emeralds",
            Resource::Dirt => "Dirt",
            Resource::Gravel => "Gravel",
            Resource::Granite => "Granite",
            Resource::Diorite => "Diorite",
            Resource::Andesite => "Andesite",
            Resource::Tuff => "Tuff",
            Resource::Geodes => "Amethyst geodes",
        }
    }

    /// The short name kept in project files.
    pub fn key(self) -> &'static str {
        match self {
            Resource::Coal => "coal",
            Resource::Copper => "copper",
            Resource::Iron => "iron",
            Resource::Gold => "gold",
            Resource::Redstone => "redstone",
            Resource::Lapis => "lapis",
            Resource::Diamond => "diamond",
            Resource::Emerald => "emerald",
            Resource::Dirt => "dirt",
            Resource::Gravel => "gravel",
            Resource::Granite => "granite",
            Resource::Diorite => "diorite",
            Resource::Andesite => "andesite",
            Resource::Tuff => "tuff",
            Resource::Geodes => "geodes",
        }
    }

    pub fn from_key(key: &str) -> Option<Resource> {
        Resource::ALL.into_iter().find(|r| r.key() == key)
    }

    /// Where the game puts it, in a few words, for the settings dialog.
    pub fn depth(self) -> &'static str {
        match self {
            Resource::Coal => "y 0 to 320, most near y 95",
            Resource::Copper => "y -16 to 112, most near y 48",
            Resource::Iron => "deep down near y 16, and a lot in mountains",
            Resource::Gold => "y -64 to 32, most near y -16",
            Resource::Redstone => "y -64 to 15",
            Resource::Lapis => "y -64 to 64, most near y 0",
            Resource::Diamond => "y -64 to 16, most near the bottom",
            Resource::Emerald => "only inside mountains",
            Resource::Dirt => "y 0 to 160",
            Resource::Gravel => "everywhere",
            Resource::Granite | Resource::Diorite | Resource::Andesite => "big pockets, y 0 to 128",
            Resource::Tuff => "big pockets in deepslate",
            Resource::Geodes => "y -58 to 30, about one in 24 chunks",
        }
    }

    fn is_ore(self) -> bool {
        (self as usize) < (Resource::Emerald as usize) + 1
    }
}

/// How resources are placed for the whole map.
#[derive(Clone, Debug, PartialEq)]
pub struct ResourceSettings {
    /// The pattern: another number puts the same amounts in other places.
    pub seed: u32,
    /// How much of each kind, in [`Resource::ALL`] order, as a percent of the game's
    /// amount: 100 is the game's own, 0 none, at most [`MOST`].
    pub amounts: [u16; 15],
    /// Stone below y 0 becomes deepslate, with deepslate ores.
    pub deepslate: bool,
}

/// The most of any kind, as a percent of the game's amount.
pub const MOST: u16 = 400;

impl Default for ResourceSettings {
    fn default() -> Self {
        ResourceSettings {
            seed: 1,
            amounts: [100; 15],
            deepslate: true,
        }
    }
}

impl ResourceSettings {
    pub fn amount(&self, r: Resource) -> f32 {
        self.amounts[r as usize].min(MOST) as f32 / 100.0
    }

    /// Whether anything at all is placed.
    pub fn any(&self) -> bool {
        self.deepslate || self.amounts.iter().any(|&a| a > 0)
    }
}

/// What a painted value on the resources layer does to the amounts there: 0 (not painted)
/// keeps the map's amounts, 1 means none, 128 the map's amounts again, and 255 four times
/// as much. Painting "more" moves a column towards 255, "fewer" towards 1.
pub fn richness(painted: u8) -> f32 {
    match painted {
        0 => 1.0,
        1..=128 => (painted - 1) as f32 / 127.0,
        _ => 1.0 + (painted - 128) as f32 / 127.0 * 3.0,
    }
}

/// The painted value that means "the map's own amounts".
pub const NORMAL: u8 = 128;

/// How the heights of one placement are picked.
#[derive(Clone, Copy, Debug)]
enum Spread {
    /// Any height from the first to the second, all as likely.
    Even(i32, i32),
    /// From the first to the second, most often half way; tries outside the world are lost,
    /// as in the game.
    Middle(i32, i32),
}

/// One of the game's placements: so many veins of this size per chunk, at these heights.
#[derive(Clone, Copy, Debug)]
struct Placement {
    what: Resource,
    /// Veins per chunk; a fraction is a chance.
    count: f32,
    /// About how many blocks a vein holds.
    size: u32,
    spread: Spread,
    /// The chance that a block of the vein next to air (a cave, a cliff) is left out, as in
    /// the game: 1 means the vein only shows where it is buried.
    discard: f32,
    /// Only under mountains, like the game's mountain biomes.
    mountains: bool,
}

const fn p(what: Resource, count: f32, size: u32, spread: Spread) -> Placement {
    Placement {
        what,
        count,
        size,
        spread,
        discard: 0.0,
        mountains: false,
    }
}

impl Placement {
    /// Left out where it touches air this often.
    const fn hidden(self, discard: f32) -> Placement {
        Placement { discard, ..self }
    }

    const fn in_mountains(self) -> Placement {
        Placement {
            mountains: true,
            ..self
        }
    }
}

/// The game's own placements (1.18 and later, Bedrock's where it differs from Java), stone
/// pockets first so ores go into them. Numbers from the Minecraft Wiki's ore tables.
const PLACEMENTS: [Placement; 27] = {
    use Resource::*;
    use Spread::*;
    [
        p(Dirt, 7.0, 33, Even(0, 160)),
        p(Gravel, 14.0, 33, Even(MIN_Y, 320)),
        p(Granite, 2.0, 64, Even(0, 60)),
        p(Granite, 1.0 / 6.0, 64, Even(64, 128)),
        p(Diorite, 2.0, 64, Even(0, 60)),
        p(Diorite, 1.0 / 6.0, 64, Even(64, 128)),
        p(Andesite, 2.0, 64, Even(0, 60)),
        p(Andesite, 1.0 / 6.0, 64, Even(64, 128)),
        p(Tuff, 2.0, 64, Even(MIN_Y, 0)),
        p(Coal, 30.0, 17, Even(136, 320)),
        p(Coal, 20.0, 17, Middle(0, 192)).hidden(0.5),
        // Bedrock only: more coal high up in mountains.
        p(Coal, 20.0, 17, Even(128, 156)).in_mountains(),
        p(Iron, 90.0, 9, Middle(80, 384)),
        p(Iron, 10.0, 10, Middle(-24, 56)),
        p(Iron, 10.0, 4, Even(MIN_Y, 72)),
        p(Copper, 16.0, 10, Middle(-16, 112)),
        p(Gold, 4.0, 9, Middle(-64, 32)).hidden(0.5),
        p(Gold, 0.5, 9, Even(-64, -48)).hidden(0.5),
        p(Redstone, 4.0, 8, Even(MIN_Y, 15)),
        p(Redstone, 8.0, 8, Middle(-96, -32)),
        p(Lapis, 2.0, 7, Middle(-32, 32)),
        p(Lapis, 4.0, 7, Even(MIN_Y, 64)).hidden(1.0),
        p(Diamond, 7.0, 4, Middle(-144, 16)).hidden(0.5),
        p(Diamond, 1.0 / 9.0, 12, Middle(-144, 16)).hidden(0.7),
        p(Diamond, 4.0, 8, Middle(-144, 16)).hidden(1.0),
        p(Diamond, 2.0, 8, Even(MIN_Y, -4)).hidden(0.5),
        p(Emerald, 100.0, 3, Middle(-16, 480)).in_mountains(),
    ]
};

/// Emeralds only grow under ground at least this far above the sea, like the game's
/// mountain biomes.
pub const EMERALD_ABOVE_SEA: i32 = 48;

/// How far a vein or geode can reach from its own cell; less than a chunk, so the cells
/// around a chunk hold everything that reaches it.
const REACH: i32 = 14;

/// The block ids resources use, registered in one world.
#[derive(Clone, Debug)]
pub struct Ids {
    stone: u16,
    deepslate: u16,
    granite: u16,
    diorite: u16,
    andesite: u16,
    tuff: u16,
    dirt: u16,
    gravel: u16,
    /// Each ore in stone and in deepslate, in [`Resource::ALL`] order.
    ores: [(u16, u16); 8],
    amethyst: u16,
    budding: u16,
    calcite: u16,
    basalt: u16,
    cluster: u16,
    bedrock: u16,
    water: u16,
    lava: u16,
}

impl Ids {
    pub fn register(world: &mut World) -> Ids {
        let mut id = |name: &str| world.id(&Block::new(name));
        let ore = |id: &mut dyn FnMut(&str) -> u16, name: &str| {
            (
                id(&format!("{name}_ore")),
                id(&format!("deepslate_{name}_ore")),
            )
        };
        let ores = [
            ore(&mut id, "coal"),
            ore(&mut id, "copper"),
            ore(&mut id, "iron"),
            ore(&mut id, "gold"),
            ore(&mut id, "redstone"),
            ore(&mut id, "lapis"),
            ore(&mut id, "diamond"),
            ore(&mut id, "emerald"),
        ];
        let (stone, granite, diorite, andesite, tuff, dirt, gravel) = (
            id("stone"),
            id("granite"),
            id("diorite"),
            id("andesite"),
            id("tuff"),
            id("dirt"),
            id("gravel"),
        );
        let (amethyst, budding, calcite, basalt) = (
            id("amethyst_block"),
            id("budding_amethyst"),
            id("calcite"),
            id("smooth_basalt"),
        );
        Ids {
            stone,
            deepslate: world.id(&Block::new("deepslate").with("pillar_axis", Tag::string("y"))),
            granite,
            diorite,
            andesite,
            tuff,
            dirt,
            gravel,
            ores,
            amethyst,
            budding,
            calcite,
            basalt,
            cluster:
                world
                    .id(&Block::new("amethyst_cluster")
                        .with("minecraft:block_face", Tag::string("up"))),
            bedrock: world.id(&bedrock::blocks::bedrock()),
            water: world.id(&bedrock::blocks::water()),
            lava: world.id(&bedrock::blocks::lava()),
        }
    }

    /// The block a pocket of this kind is made of.
    fn pocket(&self, r: Resource) -> u16 {
        match r {
            Resource::Dirt => self.dirt,
            Resource::Gravel => self.gravel,
            Resource::Granite => self.granite,
            Resource::Diorite => self.diorite,
            Resource::Andesite => self.andesite,
            _ => self.tuff,
        }
    }

    /// What an ore of kind `r` turns `here` into, if it goes there: stone-like blocks get the
    /// stone ore, deepslate and tuff the deepslate one.
    fn ore_for(&self, r: Resource, here: u16) -> Option<u16> {
        let (in_stone, in_deepslate) = self.ores[r as usize];
        if here == self.stone
            || here == self.granite
            || here == self.diorite
            || here == self.andesite
        {
            Some(in_stone)
        } else if here == self.deepslate || here == self.tuff {
            Some(in_deepslate)
        } else {
            None
        }
    }

    fn is_stone(&self, here: u16) -> bool {
        here == self.stone || here == self.deepslate
    }
}

/// How many blocks of each kind one chunk got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Placed {
    /// Ore blocks of all kinds.
    pub ores: usize,
    /// Diamond ore blocks, as one of the ores.
    pub diamonds: usize,
    pub geodes: usize,
}

/// Places the resources of the chunk at chunk position (`cx`, `cz`), whose columns are
/// already built and carved. `top(x, z)` gives a column's top block by world x and z,
/// `None` off the map; `rich(x, z)` the painted value of the resources layer there.
pub fn place(
    settings: &ResourceSettings,
    sea_level: i32,
    ids: &Ids,
    chunk: &mut Chunk,
    (cx, cz): (i32, i32),
    top: impl Fn(i32, i32) -> Option<i32>,
    rich: impl Fn(i32, i32) -> u8,
) -> Placed {
    let mut placed = Placed::default();
    let (bx, bz) = (cx * 16, cz * 16);
    // The highest ground in and around the chunk: veins above it fall in the air.
    let mut highest = i32::MIN;
    for z in bz - REACH..bz + 16 + REACH {
        for x in bx - REACH..bx + 16 + REACH {
            if let Some(t) = top(x, z) {
                highest = highest.max(t);
            }
        }
    }
    if highest == i32::MIN {
        return placed;
    }

    if settings.deepslate {
        for lz in 0..16usize {
            for lx in 0..16usize {
                let (x, z) = (bx + lx as i32, bz + lz as i32);
                for y in MIN_Y + 1..=8 {
                    // Deepslate under y 0, mixing into stone up to y 8, as in the game.
                    if (y > 0 && unit(settings.seed ^ 0xD5, x, y, z) >= (8 - y) as f32 / 8.0)
                        || chunk.get(lx, y, lz) != ids.stone
                    {
                        continue;
                    }
                    chunk.set(lx, y, lz, ids.deepslate);
                }
            }
        }
    }

    for ccz in cz - 1..=cz + 1 {
        for ccx in cx - 1..=cx + 1 {
            let richness = richness(rich(ccx * 16 + 8, ccz * 16 + 8));
            for (n, pl) in PLACEMENTS.iter().enumerate() {
                let amount = settings.amount(pl.what) * richness;
                if amount <= 0.0 {
                    continue;
                }
                let mut rng = Rng::new(settings.seed, ccx, ccz, n as u32);
                let wanted = pl.count * amount;
                let tries = wanted.floor() as u32 + u32::from(rng.unit() < wanted.fract());
                for t in 0..tries {
                    let mut rng = Rng::new(settings.seed, ccx, ccz, (n as u32) << 16 | t);
                    let x = ccx * 16 + rng.below(16) as i32;
                    let z = ccz * 16 + rng.below(16) as i32;
                    let y = match pl.spread {
                        Spread::Even(a, b) => a + rng.below((b - a + 1) as u32) as i32,
                        Spread::Middle(a, b) => {
                            let half = (b - a) / 2;
                            a + rng.below(half as u32 + 1) as i32
                                + rng.below((b - a - half) as u32 + 1) as i32
                        }
                    };
                    let reach = pl.size as i32 / 8 + pl.size as i32 / 16 + 2;
                    if y <= MIN_Y
                        || y > MAX_Y
                        || y - reach > highest
                        || x + reach < bx
                        || x - reach >= bx + 16
                        || z + reach < bz
                        || z - reach >= bz + 16
                    {
                        continue;
                    }
                    let Some(ground) = top(x, z) else {
                        continue;
                    };
                    if pl.mountains && ground < sea_level + EMERALD_ABOVE_SEA {
                        continue;
                    }
                    vein(&mut rng, (x, y, z), pl.size, (bx, bz), |vx, vy, vz| {
                        if vy <= MIN_Y || vy > MAX_Y {
                            return;
                        }
                        let (lx, lz) = ((vx - bx) as usize, (vz - bz) as usize);
                        let here = chunk.get(lx, vy, lz);
                        // Ores next to air are left out this often, so cave walls and
                        // cliffs show as few as in the game. Neighbours outside the chunk
                        // count as stone.
                        if pl.discard > 0.0
                            && (pl.discard >= 1.0
                                || unit(settings.seed ^ 0xA1, vx, vy, vz) < pl.discard)
                            && touches_air(chunk, lx, vy, lz)
                        {
                            return;
                        }
                        let new = if pl.what.is_ore() {
                            ids.ore_for(pl.what, here)
                        } else {
                            ids.is_stone(here).then(|| ids.pocket(pl.what))
                        };
                        if let Some(new) = new
                            && new != here
                        {
                            chunk.set(lx, vy, lz, new);
                            if pl.what.is_ore() {
                                placed.ores += 1;
                                placed.diamonds += usize::from(pl.what == Resource::Diamond);
                            }
                        }
                    });
                }
            }

            // Geodes: about one in 24 chunks, deep enough to sit under the ground.
            let amount = settings.amount(Resource::Geodes) * richness;
            let mut rng = Rng::new(settings.seed ^ 0x6E0, ccx, ccz, 0);
            if amount > 0.0 && rng.unit() < amount / 24.0 {
                let x = ccx * 16 + rng.below(16) as i32;
                let z = ccz * 16 + rng.below(16) as i32;
                let y = -58 + rng.below(89) as i32;
                let radius = 4.5 + rng.unit() * 2.0;
                let covered = top(x, z).is_some_and(|t| t >= y + radius as i32 + 3);
                if covered {
                    placed.geodes += geode(ids, chunk, (bx, bz), (x, y, z), radius, &mut rng);
                }
            }
        }
    }
    placed
}

/// Whether a block of the chunk has air on any of its six sides.
fn touches_air(chunk: &Chunk, x: usize, y: i32, z: usize) -> bool {
    let side = |dx: i32, dy: i32, dz: i32| {
        let (nx, ny, nz) = (x as i32 + dx, y + dy, z as i32 + dz);
        (0..16).contains(&nx)
            && (0..16).contains(&nz)
            && ny > MIN_Y
            && ny <= MAX_Y
            && chunk.get(nx as usize, ny, nz as usize) == 0
    };
    side(1, 0, 0)
        || side(-1, 0, 0)
        || side(0, 1, 0)
        || side(0, -1, 0)
        || side(0, 0, 1)
        || side(0, 0, -1)
}

/// One of the game's ore veins: a short line through `at`, turned at random, of blobs
/// that are biggest in the middle. `put` gets each of its blocks inside the chunk whose
/// first block is at (`bx`, `bz`), some more than once.
fn vein(
    rng: &mut Rng,
    (x, y, z): (i32, i32, i32),
    size: u32,
    (cx0, cz0): (i32, i32),
    mut put: impl FnMut(i32, i32, i32),
) {
    let angle = rng.unit() * std::f32::consts::PI;
    let half = size as f32 / 8.0;
    let (sx, sz) = (angle.sin() * half, angle.cos() * half);
    let (x, y, z) = (x as f32 + 0.5, y as f32, z as f32 + 0.5);
    let (y1, y2) = (y + rng.below(3) as f32 - 2.0, y + rng.below(3) as f32 - 2.0);
    for i in 0..size {
        let t = i as f32 / size as f32;
        let (px, py, pz) = (
            x + sx - 2.0 * sx * t,
            y1 + (y2 - y1) * t,
            z + sz - 2.0 * sz * t,
        );
        let spread = rng.unit() * size as f32 / 16.0;
        let r = (((std::f32::consts::PI * t).sin() + 1.0) * spread + 1.0) / 2.0;
        let (lo, hi) = (
            |c: f32| (c - r).floor() as i32,
            |c: f32| (c + r).floor() as i32,
        );
        let (x0, x1) = (lo(px).max(cx0), hi(px).min(cx0 + 15));
        let (z0, z1) = (lo(pz).max(cz0), hi(pz).min(cz0 + 15));
        if x0 > x1 || z0 > z1 {
            continue;
        }
        for by in lo(py)..=hi(py) {
            for bz in z0..=z1 {
                for bx in x0..=x1 {
                    let d = |b: i32, c: f32| (b as f32 + 0.5 - c) / r;
                    if d(bx, px).powi(2) + d(by, py).powi(2) + d(bz, pz).powi(2) < 1.0 {
                        put(bx, by, bz);
                    }
                }
            }
        }
    }
}

/// An amethyst geode: smooth basalt outside, then calcite, then amethyst (some of it
/// budding, so crystals keep growing in the game), hollow inside with crystals on its floor.
/// Returns 1 when its middle is in this chunk, so each geode is counted once.
fn geode(
    ids: &Ids,
    chunk: &mut Chunk,
    (bx, bz): (i32, i32),
    (x, y, z): (i32, i32, i32),
    radius: f32,
    rng: &mut Rng,
) -> usize {
    let r = radius.ceil() as i32 + 1;
    if x + r < bx || x - r >= bx + 16 || z + r < bz || z - r >= bz + 16 {
        return 0;
    }
    let seed = rng.below(u32::MAX);
    let mut any = false;
    for gy in y - r..=y + r {
        if gy <= MIN_Y || gy > MAX_Y {
            continue;
        }
        for gz in (z - r).max(bz)..=(z + r).min(bz + 15) {
            for gx in (x - r).max(bx)..=(x + r).min(bx + 15) {
                let (dx, dy, dz) = ((gx - x) as f32, (gy - y) as f32, (gz - z) as f32);
                // A lumpy ball, not a perfect one.
                let d = (dx * dx + dy * dy + dz * dz).sqrt() / radius
                    + (unit(seed, gx, gy, gz) - 0.5) * 0.12;
                if d >= 1.0 {
                    continue;
                }
                let (lx, lz) = ((gx - bx) as usize, (gz - bz) as usize);
                let here = chunk.get(lx, gy, lz);
                // Caves and lakes the geode meets stay open; the bottom of the world stays.
                if here == 0 || here == ids.water || here == ids.lava || here == ids.bedrock {
                    continue;
                }
                let block = if d < 0.42 {
                    0
                } else if d < 0.56 {
                    if unit(seed ^ 0xB0D, gx, gy, gz) < 0.083 {
                        ids.budding
                    } else {
                        ids.amethyst
                    }
                } else if d < 0.76 {
                    ids.calcite
                } else {
                    ids.basalt
                };
                chunk.set(lx, gy, lz, block);
                any = true;
            }
        }
    }
    // Crystals stand on the budding amethyst of the floor.
    for gz in (z - r).max(bz)..=(z + r).min(bz + 15) {
        for gx in (x - r).max(bx)..=(x + r).min(bx + 15) {
            let (lx, lz) = ((gx - bx) as usize, (gz - bz) as usize);
            for gy in (y - r).max(MIN_Y + 1)..(y + r).min(MAX_Y) {
                if chunk.get(lx, gy, lz) == ids.budding
                    && chunk.get(lx, gy + 1, lz) == 0
                    && (gy + 1 - y).abs() < r - 1
                    && unit(seed ^ 0xC1, gx, gy, gz) < 0.6
                {
                    chunk.set(lx, gy + 1, lz, ids.cluster);
                }
            }
        }
    }
    let middle = (bx..bx + 16).contains(&x) && (bz..bz + 16).contains(&z);
    usize::from(any && middle)
}

/// A random number from 0 to 1 for one block.
fn unit(seed: u32, x: i32, y: i32, z: i32) -> f32 {
    let h = mix(seed as u64
        ^ (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (z as u64).wrapping_mul(0x1656_67B1_9E37_79F9));
    (h >> 40) as f32 / (1u64 << 24) as f32
}

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// A small random number maker, seeded from a cell and a number.
struct Rng(u64);

impl Rng {
    fn new(seed: u32, cx: i32, cz: i32, n: u32) -> Rng {
        Rng(mix(
            ((seed as u64) << 32 | n as u64) ^ mix((cx as u32 as u64) << 32 | cz as u32 as u64)
        ))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.0)
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// 0 up to (not including) `n`; 0 when `n` is 0.
    fn below(&mut self, n: u32) -> u32 {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as u32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chunk of stone from the bottom of the world up to `top`, with bedrock under it.
    fn stone_chunk(world: &mut World, top: i32) -> (Chunk, Ids) {
        let ids = Ids::register(world);
        let mut c = Chunk::new();
        for z in 0..16 {
            for x in 0..16 {
                c.set(x, MIN_Y, z, ids.bedrock);
                c.fill_column(x, z, MIN_Y + 1, top, ids.stone);
            }
        }
        (c, ids)
    }

    fn count(c: &Chunk, id: u16) -> usize {
        let mut n = 0;
        for z in 0..16 {
            for x in 0..16 {
                for y in MIN_Y..=MAX_Y {
                    n += usize::from(c.get(x, y, z) == id);
                }
            }
        }
        n
    }

    #[test]
    fn ores_next_to_caves_are_left_out_like_in_the_game() {
        let mut world = World::new("t");
        let (mut buried, mut open) = (0usize, 0usize);
        for cz in 0..8 {
            for cx in 0..8 {
                let (mut c, ids) = stone_chunk(&mut world, 100);
                // Thin flat caves every fourth layer, deep down where diamonds go.
                for y in (-60..16).step_by(4) {
                    for z in 0..16 {
                        for x in 0..16 {
                            c.set(x, y, z, 0);
                        }
                    }
                }
                place(
                    &ResourceSettings::default(),
                    62,
                    &ids,
                    &mut c,
                    (cx, cz),
                    |_, _| Some(100),
                    |_, _| 0,
                );
                let (stone, deep) = ids.ores[6];
                for z in 0..16 {
                    for x in 0..16 {
                        for y in -60..16 {
                            let b = c.get(x, y, z);
                            if b == stone || b == deep {
                                if touches_air(&c, x, y, z) {
                                    open += 1;
                                } else {
                                    buried += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
        // Without leaving any out, about two thirds would touch air (layers right above and
        // below each cave). The game leaves most of those out.
        let share = open as f32 / (open + buried) as f32;
        assert!(buried > 0 && share < 0.45, "{open} open, {buried} buried");
    }

    #[test]
    fn ores_go_where_the_game_puts_them() {
        let mut world = World::new("t");
        let (mut totals, mut deepest_coal, mut highest_diamond) = ([0usize; 8], i32::MAX, i32::MIN);
        let mut deepslate_ores = 0;
        for cz in 0..6 {
            for cx in 0..6 {
                let (mut c, ids) = stone_chunk(&mut world, 100);
                let placed = place(
                    &ResourceSettings::default(),
                    62,
                    &ids,
                    &mut c,
                    (cx, cz),
                    |_, _| Some(100),
                    |_, _| 0,
                );
                assert!(placed.ores > 0);
                for z in 0..16 {
                    for x in 0..16 {
                        for y in MIN_Y..=MAX_Y {
                            let b = c.get(x, y, z);
                            for (k, &(s, d)) in ids.ores.iter().enumerate() {
                                if b == s || b == d {
                                    totals[k] += 1;
                                    if k == 0 {
                                        deepest_coal = deepest_coal.min(y);
                                    }
                                    if k == 6 {
                                        highest_diamond = highest_diamond.max(y);
                                    }
                                }
                                if b == d {
                                    deepslate_ores += 1;
                                    assert!(y <= 8, "deepslate ores only in deepslate");
                                }
                            }
                        }
                    }
                }
                assert_eq!(c.get(0, MIN_Y, 0), ids.bedrock, "the bottom stays bedrock");
                assert_ne!(c.get(3, -30, 3), ids.stone, "deep stone is deepslate");
            }
        }
        let [coal, copper, iron, gold, redstone, lapis, diamond, emerald] = totals;
        // 36 chunks: lots of coal and iron, some of everything else, no emeralds on low land.
        assert!(coal > 2000 && iron > 1000, "coal {coal}, iron {iron}");
        assert!(
            copper > 300 && gold > 50 && redstone > 200,
            "{copper} {gold} {redstone}"
        );
        assert!(
            lapis > 50 && diamond > 30,
            "lapis {lapis}, diamonds {diamond}"
        );
        assert_eq!(emerald, 0, "no emeralds outside mountains");
        assert!(
            deepest_coal >= -2,
            "coal starts at y 0, found at {deepest_coal}"
        );
        assert!(
            highest_diamond <= 19,
            "diamonds stay deep, found at {highest_diamond}"
        );
        assert!(deepslate_ores > 100);
    }

    #[test]
    fn mountains_get_emeralds_and_painting_sets_how_much() {
        let mut world = World::new("t");
        let mut run = |top: i32, painted: u8| {
            let mut ores = 0;
            let mut emeralds = 0;
            for cz in 0..4 {
                for cx in 0..4 {
                    let (mut c, ids) = stone_chunk(&mut world, top);
                    ores += place(
                        &ResourceSettings::default(),
                        62,
                        &ids,
                        &mut c,
                        (cx, cz),
                        |_, _| Some(top),
                        |_, _| painted,
                    )
                    .ores;
                    emeralds += count(&c, ids.ores[7].0);
                }
            }
            (ores, emeralds)
        };
        let (normal, _) = run(100, 0);
        assert_eq!(run(100, NORMAL).0, normal, "128 is the map's own amount");
        assert_eq!(run(100, 1).0, 0, "painted 'none' leaves no ores");
        let rich = run(100, 255).0;
        assert!(
            rich > normal * 3,
            "four times the tries: {rich} vs {normal}"
        );
        let (_, emeralds) = run(200, 0);
        assert!(emeralds > 0, "mountains hold emeralds");
    }

    #[test]
    fn resources_never_fill_caves_or_lakes() {
        let mut world = World::new("t");
        let (mut c, ids) = stone_chunk(&mut world, 100);
        // A cave of air and a lake of water through the middle of the chunk.
        for z in 0..16 {
            for x in 0..16 {
                for y in -40..-20 {
                    c.set(x, y, z, 0);
                }
                for y in 10..30 {
                    c.set(x, y, z, ids.water);
                }
            }
        }
        let settings = ResourceSettings {
            amounts: [MOST; 15],
            ..ResourceSettings::default()
        };
        place(
            &settings,
            62,
            &ids,
            &mut c,
            (0, 0),
            |_, _| Some(100),
            |_, _| 255,
        );
        for z in 0..16 {
            for x in 0..16 {
                for y in -40..-20 {
                    assert_eq!(c.get(x, y, z), 0, "the cave stays open");
                }
                for y in 10..30 {
                    assert_eq!(c.get(x, y, z), ids.water, "the lake keeps its water");
                }
            }
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_resources_and_another_does_not() {
        let mut world = World::new("t");
        let make = |world: &mut World, seed: u32| {
            let (mut c, ids) = stone_chunk(world, 100);
            let settings = ResourceSettings {
                seed,
                ..ResourceSettings::default()
            };
            place(
                &settings,
                62,
                &ids,
                &mut c,
                (3, -2),
                |_, _| Some(100),
                |_, _| 0,
            );
            c
        };
        let (a, b, other) = (
            make(&mut world, 5),
            make(&mut world, 5),
            make(&mut world, 6),
        );
        let same = |p: &Chunk, q: &Chunk| {
            (0..16)
                .all(|z| (0..16).all(|x| (MIN_Y..=100).all(|y| p.get(x, y, z) == q.get(x, y, z))))
        };
        assert!(same(&a, &b));
        assert!(!same(&a, &other));
    }

    #[test]
    fn geodes_are_shells_of_basalt_calcite_and_amethyst() {
        let mut world = World::new("t");
        let settings = ResourceSettings {
            amounts: {
                let mut a = [0; 15];
                a[Resource::Geodes as usize] = MOST;
                a
            },
            deepslate: false,
            ..ResourceSettings::default()
        };
        let (mut found, mut amethyst, mut calcite, mut basalt, mut clusters) = (0, 0, 0, 0, 0);
        for cz in 0..8 {
            for cx in 0..8 {
                let (mut c, ids) = stone_chunk(&mut world, 120);
                found += place(
                    &settings,
                    62,
                    &ids,
                    &mut c,
                    (cx, cz),
                    |_, _| Some(120),
                    |_, _| 255,
                )
                .geodes;
                amethyst += count(&c, ids.amethyst) + count(&c, ids.budding);
                calcite += count(&c, ids.calcite);
                basalt += count(&c, ids.basalt);
                clusters += count(&c, ids.cluster);
            }
        }
        assert!(found > 3, "geodes {found}");
        assert!(basalt > calcite && calcite > 0 && amethyst > 0 && clusters > 0);
    }

    #[test]
    fn richness_runs_from_none_to_four_times() {
        assert_eq!(richness(0), 1.0);
        assert_eq!(richness(1), 0.0);
        assert_eq!(richness(NORMAL), 1.0);
        assert_eq!(richness(255), 4.0);
    }
}
