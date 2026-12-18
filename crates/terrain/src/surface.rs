//! Surface rules: what each column is made of, from its height, its slope and the sea level.
//!
//! From the bottom up every column is bedrock, then stone, then a few blocks of soil that
//! depend on the kind of ground, then water up to the sea level where the ground is lower.

use bedrock::world::MIN_Y;
use bedrock::{Chunk, World, blocks};

/// How many blocks of soil (dirt, sand or gravel) sit on the stone.
pub const SOIL_DEPTH: i32 = 3;

/// The kind of ground at one column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// Under deep water: gravel.
    DeepSeabed,
    /// Under shallow water: sand.
    Seabed,
    /// Just above the sea, not steep and near water: sand.
    Beach,
    /// Grass on dirt.
    Grass,
    /// Too steep for soil: bare stone.
    Cliff,
    /// Above the snow line: a snow block on stone.
    Snow,
}

/// The numbers the rules use. Heights are block y values.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    /// Water fills every column up to this y.
    pub sea_level: i32,
    /// Ground at or above this y is snow, unless it is a cliff.
    pub snow_line: i32,
    /// Ground this many blocks or more above or below a neighbour is a cliff.
    pub cliff_slope: i32,
    /// Ground up to this many blocks above the sea is beach, when water is near.
    pub beach_height: i32,
    /// How many blocks from water a beach reaches. Low land farther away stays grass.
    pub beach_reach: i32,
    /// Water at least this deep has gravel under it instead of sand.
    pub deep_water: i32,
}

impl Rules {
    pub fn new(sea_level: i32, snow_line: i32) -> Self {
        Rules {
            sea_level,
            snow_line,
            cliff_slope: 3,
            beach_height: 2,
            beach_reach: 6,
            deep_water: 12,
        }
    }

    /// The kind of ground for a column whose top block is at `top`, where `slope` is the
    /// largest height difference to the four neighbouring columns and `near_water` says
    /// whether a column under the sea lies within [`Rules::beach_reach`] blocks.
    pub fn ground(&self, top: i32, slope: i32, near_water: bool) -> Ground {
        if top < self.sea_level {
            if self.sea_level - top >= self.deep_water {
                Ground::DeepSeabed
            } else {
                Ground::Seabed
            }
        } else if slope >= self.cliff_slope {
            Ground::Cliff
        } else if near_water && top <= self.sea_level + self.beach_height {
            Ground::Beach
        } else if top >= self.snow_line {
            Ground::Snow
        } else {
            Ground::Grass
        }
    }

    /// Whether this column could be beach, so [`Rules::near_water`] is worth asking.
    pub fn low(&self, top: i32) -> bool {
        top >= self.sea_level && top <= self.sea_level + self.beach_height
    }

    /// Whether a column within [`Rules::beach_reach`] blocks of (`x`, `z`) is under the sea.
    /// `top` gives a column's top block, or `None` where there is no ground.
    pub fn near_water(&self, x: i32, z: i32, top: impl Fn(i32, i32) -> Option<i32>) -> bool {
        let r = self.beach_reach;
        (-r..=r).any(|dz| {
            (-r..=r).any(|dx| {
                dx * dx + dz * dz <= r * r
                    && top(x + dx, z + dz).is_some_and(|t| t < self.sea_level)
            })
        })
    }
}

/// The block ids the rules place, registered in one world.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bedrock: u16,
    pub stone: u16,
    pub dirt: u16,
    pub grass: u16,
    pub sand: u16,
    pub gravel: u16,
    pub snow: u16,
    pub water: u16,
}

impl Palette {
    pub fn register(world: &mut World) -> Self {
        Palette {
            bedrock: world.id(&blocks::bedrock()),
            stone: world.id(&blocks::stone()),
            dirt: world.id(&blocks::dirt()),
            grass: world.id(&blocks::grass_block()),
            sand: world.id(&blocks::sand()),
            gravel: world.id(&blocks::gravel()),
            snow: world.id(&blocks::snow_block()),
            water: world.id(&blocks::water()),
        }
    }
}

/// Builds one column of a chunk. `x` and `z` are 0 to 15.
pub fn build_column(
    chunk: &mut Chunk,
    x: usize,
    z: usize,
    top: i32,
    ground: Ground,
    ids: &Palette,
    sea_level: i32,
) {
    chunk.set(x, MIN_Y, z, ids.bedrock);
    let soil_top = SOIL_DEPTH - 1;
    match ground {
        Ground::Grass => {
            chunk.fill_column(x, z, MIN_Y + 1, top - SOIL_DEPTH - 1, ids.stone);
            chunk.fill_column(x, z, top - SOIL_DEPTH, top - 1, ids.dirt);
            chunk.set(x, top, z, ids.grass);
        }
        Ground::Beach | Ground::Seabed => {
            chunk.fill_column(x, z, MIN_Y + 1, top - soil_top - 1, ids.stone);
            chunk.fill_column(x, z, top - soil_top, top, ids.sand);
        }
        Ground::DeepSeabed => {
            chunk.fill_column(x, z, MIN_Y + 1, top - soil_top - 1, ids.stone);
            chunk.fill_column(x, z, top - soil_top, top, ids.gravel);
        }
        Ground::Cliff => chunk.fill_column(x, z, MIN_Y + 1, top, ids.stone),
        Ground::Snow => {
            chunk.fill_column(x, z, MIN_Y + 1, top - 1, ids.stone);
            chunk.set(x, top, z, ids.snow);
        }
    }
    if top < sea_level {
        chunk.fill_column(x, z, top + 1, sea_level, ids.water);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_pick_the_ground() {
        let r = Rules::new(62, 120);
        assert_eq!(r.ground(40, 0, true), Ground::DeepSeabed);
        assert_eq!(r.ground(55, 0, true), Ground::Seabed);
        assert_eq!(
            r.ground(61, 5, true),
            Ground::Seabed,
            "underwater slopes stay sand"
        );
        assert_eq!(r.ground(62, 0, true), Ground::Beach);
        assert_eq!(r.ground(64, 1, true), Ground::Beach);
        assert_eq!(
            r.ground(64, 1, false),
            Ground::Grass,
            "no water near: grass"
        );
        assert_eq!(r.ground(65, 2, true), Ground::Grass);
        assert_eq!(r.ground(80, 3, true), Ground::Cliff);
        assert_eq!(r.ground(130, 0, true), Ground::Snow);
        assert_eq!(r.ground(130, 6, true), Ground::Cliff);
    }

    #[test]
    fn columns_have_the_right_layers() {
        let mut w = World::new("t");
        let ids = Palette::register(&mut w);
        let mut c = Chunk::new();
        build_column(&mut c, 0, 0, 70, Ground::Grass, &ids, 62);
        assert_eq!(c.get(0, MIN_Y, 0), ids.bedrock);
        assert_eq!(c.get(0, 66, 0), ids.stone);
        assert_eq!(c.get(0, 67, 0), ids.dirt);
        assert_eq!(c.get(0, 69, 0), ids.dirt);
        assert_eq!(c.get(0, 70, 0), ids.grass);
        assert_eq!(c.get(0, 71, 0), 0);

        build_column(&mut c, 1, 0, 50, Ground::Seabed, &ids, 62);
        assert_eq!(c.get(1, 47, 0), ids.stone);
        assert_eq!(c.get(1, 48, 0), ids.sand);
        assert_eq!(c.get(1, 50, 0), ids.sand);
        assert_eq!(c.get(1, 51, 0), ids.water);
        assert_eq!(c.get(1, 62, 0), ids.water);
        assert_eq!(c.get(1, 63, 0), 0);
        assert_eq!(c.top_y(1, 0), Some(62));

        build_column(&mut c, 2, 0, 130, Ground::Snow, &ids, 62);
        assert_eq!(c.get(2, 129, 0), ids.stone);
        assert_eq!(c.get(2, 130, 0), ids.snow);
    }
}
