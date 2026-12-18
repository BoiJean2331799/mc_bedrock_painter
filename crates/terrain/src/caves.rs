//! Caves carved under painted ground when a world is built, like WorldPainter's Caves,
//! Caverns and Chasms layers, plus overhangs sculpted by hand.
//!
//! Each kind is a painted layer, 0 to 255 per column: how much of it there is. Where
//! a layer is painted, 3D noise decides which blocks are hollow, so the same project and
//! pattern number always give the same caves, and caves cross chunk edges cleanly.
//!
//! - Caves: winding tunnels, where two noise fields are both near zero.
//! - Caverns: big open rooms, where a slow noise field is high.
//! - Chasms: long, deep cracks open to the sky, narrowing towards the bottom.
//! - Overhangs: a hollow under the surface, a few blocks below it, as deep as the brush
//!   is strong. Painted at a cliff's foot or edge it leaves a roof sticking out over open
//!   air; painted inland it makes a hidden room.
//!
//! Caves and caverns stay `cover` blocks under the surface (0 lets them break through),
//! never reach the bedrock floor, and turn to lava at or below `lava_below`, like the
//! game's deepest caves. Tunnels are wide and wind up and down; caverns are big rooms
//! with the odd stone pillar.
//!
//! Now and then a cave ends in an underground lake, as in the game: the map is split into
//! squares of [`LAKE_CELL`] blocks, and `lakes` says how many of them get one. A lake sits
//! at the bottom of a cave found near the middle of its square, in a basin with a stone
//! rim, so it can't run out into the caves around it. Deep lakes are mostly lava, higher
//! ones mostly water. Water stays lower than every neighbouring column's top, so it can't
//! run out of a hillside, and nothing opens to the sky where the column or a neighbour is
//! under the sea, so the sea can't drain in.

use bedrock::world::MIN_Y;

/// The kinds of cave, each painted as its own layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cave {
    Tunnels,
    Caverns,
    Chasms,
    Overhangs,
}

impl Cave {
    pub const ALL: [Cave; 4] = [Cave::Tunnels, Cave::Caverns, Cave::Chasms, Cave::Overhangs];

    /// The name of the layer it is painted on.
    pub fn name(self) -> &'static str {
        match self {
            Cave::Tunnels => "Caves",
            Cave::Caverns => "Caverns",
            Cave::Chasms => "Chasms",
            Cave::Overhangs => "Overhangs",
        }
    }

    pub fn from_name(name: &str) -> Option<Cave> {
        Cave::ALL.into_iter().find(|c| c.name() == name)
    }

    /// The colour painted columns are tinted with on the map.
    pub fn colour(self) -> [u8; 3] {
        match self {
            Cave::Tunnels => [96, 64, 140],
            Cave::Caverns => [60, 40, 110],
            Cave::Chasms => [30, 24, 40],
            Cave::Overhangs => [150, 90, 60],
        }
    }
}

/// Settings shared by all cave layers.
#[derive(Clone, Debug, PartialEq)]
pub struct CaveSettings {
    /// Picks the pattern; a new number gives different caves in the same places.
    pub seed: u32,
    /// Caves and caverns go no deeper than this y.
    pub lowest: i32,
    /// Blocks of ground kept over caves and caverns. 0 lets them break through the surface.
    pub cover: i32,
    /// Hollow blocks at or below this y are lava, like deep caves in the game.
    /// At or below the bedrock floor, there is none.
    pub lava_below: i32,
    /// How many of the map's [`LAKE_CELL`] squares get an underground lake, 0 to 100 (%).
    pub lakes: u8,
    /// How much of each kind the whole map gets where nothing is painted, 0 to 255, in
    /// [`Cave::ALL`] order. Overhangs are always painted, so their value is not used.
    pub everywhere: [u8; 4],
}

impl Default for CaveSettings {
    fn default() -> Self {
        CaveSettings {
            seed: 1,
            lowest: -58,
            cover: 8,
            lava_below: -55,
            lakes: 35,
            everywhere: [0; 4],
        }
    }
}

/// What a hollow block is filled with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Air,
    Lava,
    Water,
}

/// Overhangs keep this many blocks of roof (give or take one).
pub const OVERHANG_ROOF: i32 = 4;
/// The deepest an overhang goes under its roof, at full strength.
pub const OVERHANG_DEPTH: i32 = 16;
/// The deepest a chasm goes, at full strength.
pub const CHASM_DEPTH: i32 = 48;

/// How much of each kind a column has, 0 to 255, in [`Cave::ALL`] order.
pub type Amounts = [u8; 4];

/// The size of the squares the map is split into for underground lakes, in blocks.
pub const LAKE_CELL: i32 = 64;
/// Lakes sit no higher than this y.
const LAKE_TOP: i32 = 40;

/// One underground lake: its surface, how far it reaches, and what it holds.
#[derive(Clone, Copy, Debug)]
struct Lake {
    level: i32,
    x: f32,
    z: f32,
    radius: f32,
    lava: bool,
}

/// How a column meets a lake: inside it (`d` below 1, 0 at the middle), on its rim, or not.
struct Shore {
    lake: Lake,
    d: f32,
}

impl CaveSettings {
    /// What is painted at a column, raised to the whole-map amounts.
    pub fn amounts(&self, painted: Amounts) -> Amounts {
        let mut out = painted;
        for (o, e) in out.iter_mut().zip(self.everywhere).take(3) {
            *o = (*o).max(e);
        }
        out
    }

    /// Calls `carve` for every block of the column at `x`, `z` (top block at `top`) that
    /// becomes hollow. `wet` says the column or a neighbour is under the sea: then nothing
    /// opens to the sky there. `lowest_around` is the lowest top of the four columns
    /// around it: water stays below it.
    #[allow(clippy::too_many_arguments)]
    pub fn carve_column(
        &self,
        x: i32,
        z: i32,
        top: i32,
        lowest_around: i32,
        amounts: Amounts,
        wet: bool,
        mut carve: impl FnMut(i32, Fill),
    ) {
        if amounts == [0; 4] {
            return;
        }
        let s = self.seed;
        let floor = self.lowest.max(MIN_Y + 2);
        let lava = |y: i32| y <= self.lava_below && self.lava_below > MIN_Y + 1;
        let fill = |y: i32| if lava(y) { Fill::Lava } else { Fill::Air };
        // Caves and caverns, from the floor up to under the cover (or the top).
        let cover = if wet {
            self.cover.max(1)
        } else {
            self.cover.max(0)
        };
        let roof = top - cover;
        let [tunnels, caverns, chasms, overhangs] = amounts.map(|a| f32::from(a) / 255.0);
        let shore = self.shore(x, z, floor, tunnels, caverns);
        // Lakes hold their water in a basin: no other hollow cuts through it.
        let basin = shore.as_ref().map(|sh| {
            let l = sh.lake;
            let rim = sh.d >= 1.0;
            let depth = if rim {
                0
            } else {
                2 + (5.0 * (1.0 - sh.d * sh.d)).round() as i32
            };
            let head = if rim {
                0
            } else {
                2 + (4.0 * (1.0 - sh.d * sh.d)).round() as i32
            };
            // Solid from under the lake's bed (or the rim's foot) up to its surface.
            (l.level - depth, l.level, head, rim, l.lava)
        });
        let in_basin =
            |y: i32| basin.is_some_and(|(bed, level, _, _, _)| (bed - 3..=level).contains(&y));
        if tunnels > 0.0 || caverns > 0.0 {
            for y in floor..=roof {
                if !in_basin(y) && self.hollow(x, y, z, tunnels, caverns) {
                    carve(y, fill(y));
                }
            }
        }
        if let Some((bed, level, head, false, hot)) = basin {
            let edge = lowest_around.min(top).saturating_sub(1);
            for y in bed..=(level + head).min(roof) {
                let liquid = if y > level {
                    Fill::Air
                } else if hot || lava(y) {
                    Fill::Lava
                } else if y < edge {
                    Fill::Water
                } else {
                    continue;
                };
                carve(y, liquid);
            }
        }
        // Chasms: a crack along the noise field's zero line, from the top down.
        if chasms > 0.0 && !wet {
            let (fx, fz) = (x as f32, z as f32);
            let ridge = noise3(fx / 52.0, 0.5, fz / 52.0, s.wrapping_add(4)).abs();
            let width = 0.018 + 0.03 * chasms;
            if ridge < width {
                let deep = 0.6 + 0.4 * noise3(fx / 31.0, 7.5, fz / 31.0, s.wrapping_add(5));
                let depth = (CHASM_DEPTH as f32 * chasms * deep).max(6.0);
                for d in 0..depth as i32 {
                    let y = top - d;
                    if y < floor {
                        break;
                    }
                    // Narrower further down, so the walls lean in.
                    if ridge < width * (1.0 - d as f32 / depth) && !in_basin(y) {
                        carve(y, fill(y));
                    }
                }
            }
        }
        // Overhangs: a hollow under a roof, its ceiling and floor gently uneven.
        if overhangs > 0.0 {
            let (fx, fz) = (x as f32, z as f32);
            let depth = (OVERHANG_DEPTH as f32 * overhangs).round() as i32;
            if depth >= 2 {
                let wobble = |salt: u32| {
                    (noise3(fx / 7.0, 3.5, fz / 7.0, s.wrapping_add(salt)) * 1.6).round() as i32
                };
                let ceiling = top - OVERHANG_ROOF + wobble(6);
                let bottom = (ceiling - depth + 1 + wobble(7)).max(floor);
                for y in bottom..=ceiling {
                    if !in_basin(y) {
                        carve(y, Fill::Air);
                    }
                }
            }
        }
    }

    /// Whether the block is in a tunnel or a cavern, for the given amounts of each.
    fn hollow(&self, x: i32, y: i32, z: i32, tunnels: f32, caverns: f32) -> bool {
        let s = self.seed;
        let (fx, fy, fz) = (x as f32, y as f32, z as f32);
        // Tunnels: where two slow noise fields are both near zero. They wind for hundreds
        // of blocks, wider in some stretches than others, and climb and dip as they go.
        let tunnel = tunnels > 0.0 && {
            let wide = 0.75 + 0.6 * gradient3(fx / 110.0, fy / 50.0, fz / 110.0, s.wrapping_add(8));
            let r = (0.06 + 0.07 * tunnels) * wide;
            // The second field is turned, so the two never line up.
            let (tx, tz) = (fx * 0.8 - fz * 0.6, fx * 0.6 + fz * 0.8);
            gradient3(fx / 72.0, fy / 52.0, fz / 72.0, s).abs() < r
                && gradient3(tx / 72.0, fy / 52.0, tz / 72.0, s.wrapping_add(1)).abs() < r
        };
        // Caverns: big rooms where a slow noise field is high, with rough walls and the
        // odd pillar from floor to ceiling.
        let cavern = caverns > 0.0 && {
            let c = 0.75 * gradient3(fx / 90.0, fy / 34.0, fz / 90.0, s.wrapping_add(2))
                + 0.25 * gradient3(fx / 20.0, fy / 12.0, fz / 20.0, s.wrapping_add(3));
            let pillar = gradient3(fx / 11.0, fy / 60.0, fz / 11.0, s.wrapping_add(9)) > 0.55;
            c > 0.38 - 0.22 * caverns && !pillar
        };
        tunnel || cavern
    }

    /// The lake of square `cx`, `cz`, if it has one: a random place near the square's
    /// middle, whose surface is a few blocks over the bottom of a cave there. It is the
    /// same for every column of the square, whatever is painted, so its water is level.
    fn lake(&self, cx: i32, cz: i32, floor: i32) -> Option<Lake> {
        type Key = (u32, u8, i32, i32, i32);
        thread_local! {
            static LAKES: std::cell::RefCell<std::collections::HashMap<Key, Option<Lake>>> =
                Default::default();
        }
        let key = (self.seed, self.lakes, floor, cx, cz);
        if let Some(found) = LAKES.with(|l| l.borrow().get(&key).copied()) {
            return found;
        }
        let lake = self.find_lake(cx, cz, floor);
        LAKES.with(|l| {
            let mut l = l.borrow_mut();
            if l.len() > 4096 {
                l.clear();
            }
            l.insert(key, lake);
        });
        lake
    }

    fn find_lake(&self, cx: i32, cz: i32, floor: i32) -> Option<Lake> {
        let r = |salt: u32| lake_hash(cx, cz, self.seed.wrapping_add(salt));
        if self.lakes == 0 || r(0) * 100.0 >= f32::from(self.lakes.min(100)) {
            return None;
        }
        let radius = 8.0 + 16.0 * r(1);
        let room = LAKE_CELL as f32 / 2.0 - radius - 4.0;
        let x = (cx * LAKE_CELL) as f32 + LAKE_CELL as f32 / 2.0 + room * (r(2) * 2.0 - 1.0);
        let z = (cz * LAKE_CELL) as f32 + LAKE_CELL as f32 / 2.0 + room * (r(3) * 2.0 - 1.0);
        // Look for a cave in the middle, starting at a random height so lakes come at
        // all depths.
        let (mx, mz) = (x as i32, z as i32);
        let start = floor + 6 + ((LAKE_TOP - floor - 6) as f32 * r(4) * r(4)) as i32;
        let bottom = (start..=LAKE_TOP)
            .chain(floor + 6..start)
            .find(|&y| self.hollow(mx, y, mz, 1.0, 1.0))?;
        let level = bottom + 2 + (3.0 * r(5)) as i32;
        let lava = if level < 0 { r(6) < 0.7 } else { r(6) < 0.1 };
        Some(Lake {
            level,
            x,
            z,
            radius,
            lava,
        })
    }

    /// How the column at `x`, `z` meets the lake of its square, if at all.
    fn shore(&self, x: i32, z: i32, floor: i32, tunnels: f32, caverns: f32) -> Option<Shore> {
        if self.lakes == 0 || (tunnels <= 0.0 && caverns <= 0.0) {
            return None;
        }
        let lake = self.lake(x.div_euclid(LAKE_CELL), z.div_euclid(LAKE_CELL), floor)?;
        let (dx, dz) = (x as f32 + 0.5 - lake.x, z as f32 + 0.5 - lake.z);
        // A wobbly shore, so lakes aren't round.
        let wobble = 1.0 + 0.25 * noise3(x as f32 / 9.0, 0.5, z as f32 / 9.0, self.seed ^ 0x1a6e);
        let d = (dx * dx + dz * dz).sqrt() / (lake.radius * wobble);
        // Two blocks of rim around it.
        (d < 1.0 + 2.0 / lake.radius).then_some(Shore { lake, d })
    }

    /// Whether the column's top block is carved away, so nothing should grow on it.
    pub fn opens_top(&self, x: i32, z: i32, top: i32, amounts: Amounts, wet: bool) -> bool {
        let mut open = false;
        self.carve_column(x, z, top, top, amounts, wet, |y, _| open |= y == top);
        open
    }
}

/// Value noise in 3D: smooth, from about -1 to 1, the same for the same input everywhere.
pub fn noise3(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (tx, ty, tz) = (x - x0, y - y0, z - z0);
    let (ix, iy, iz) = (x0 as i32, y0 as i32, z0 as i32);
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy, sz) = (smooth(tx), smooth(ty), smooth(tz));
    let corner = |dx: i32, dy: i32, dz: i32| lattice(ix + dx, iy + dy, iz + dz, seed);
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), sx);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), sx);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), sx);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), sx);
    lerp(lerp(x00, x10, sy), lerp(x01, x11, sy), sz)
}

/// Gradient noise in 3D: smooth, about -1 to 1, with no lattice showing through, so caves
/// wind freely instead of following a grid.
pub fn gradient3(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let (x0, y0, z0) = (x.floor(), y.floor(), z.floor());
    let (tx, ty, tz) = (x - x0, y - y0, z - z0);
    let (ix, iy, iz) = (x0 as i32, y0 as i32, z0 as i32);
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v, w) = (fade(tx), fade(ty), fade(tz));
    // The 12 directions to the middles of a cube's edges.
    const DIRS: [[f32; 3]; 12] = [
        [1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
        [1.0, -1.0, 0.0],
        [-1.0, -1.0, 0.0],
        [1.0, 0.0, 1.0],
        [-1.0, 0.0, 1.0],
        [1.0, 0.0, -1.0],
        [-1.0, 0.0, -1.0],
        [0.0, 1.0, 1.0],
        [0.0, -1.0, 1.0],
        [0.0, 1.0, -1.0],
        [0.0, -1.0, -1.0],
    ];
    let corner = |dx: i32, dy: i32, dz: i32| {
        let h = ((lattice(ix + dx, iy + dy, iz + dz, seed) + 1.0) * 6.0) as usize;
        let g = DIRS[h.min(11)];
        g[0] * (tx - dx as f32) + g[1] * (ty - dy as f32) + g[2] * (tz - dz as f32)
    };
    let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = lerp(corner(0, 0, 0), corner(1, 0, 0), u);
    let x10 = lerp(corner(0, 1, 0), corner(1, 1, 0), u);
    let x01 = lerp(corner(0, 0, 1), corner(1, 0, 1), u);
    let x11 = lerp(corner(0, 1, 1), corner(1, 1, 1), u);
    lerp(lerp(x00, x10, v), lerp(x01, x11, v), w)
}

/// A number from 0 to 1 for one lake square.
fn lake_hash(x: i32, z: i32, seed: u32) -> f32 {
    (lattice(x, 7, z, seed ^ 0x6c61_6b65) + 1.0) / 2.0
}

/// A number from -1 to 1 for one point of the noise lattice.
fn lattice(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8DA6_B343)
        ^ (y as u32).wrapping_mul(0xD816_3841)
        ^ (z as u32).wrapping_mul(0xCB1A_B31F)
        ^ seed.wrapping_mul(0x9E37_79B9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h >> 8) as f32 / (1u32 << 23) as f32 - 1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hollow(settings: &CaveSettings, amounts: Amounts, top: i32) -> (usize, usize) {
        let (mut air, mut lava) = (0, 0);
        for x in 0..64 {
            for z in 0..64 {
                settings.carve_column(x, z, top, top, amounts, false, |_, f| match f {
                    Fill::Air => air += 1,
                    Fill::Lava => lava += 1,
                    Fill::Water => {}
                });
            }
        }
        (air, lava)
    }

    #[test]
    fn noise_is_smooth_and_in_range() {
        let mut lo: f32 = 0.0;
        let mut hi: f32 = 0.0;
        for i in 0..5000 {
            let v = noise3(i as f32 * 0.37, i as f32 * 0.11, i as f32 * 0.23, 9);
            lo = lo.min(v);
            hi = hi.max(v);
            let next = noise3(i as f32 * 0.37 + 0.01, i as f32 * 0.11, i as f32 * 0.23, 9);
            assert!((next - v).abs() < 0.05, "no jumps");
        }
        assert!(
            lo > -1.01 && hi < 1.01 && lo < -0.6 && hi > 0.6,
            "{lo} {hi}"
        );
        assert_eq!(noise3(1.5, 2.5, 3.5, 4), noise3(1.5, 2.5, 3.5, 4));
        assert_ne!(noise3(1.5, 2.5, 3.5, 4), noise3(1.5, 2.5, 3.5, 5));
    }

    #[test]
    fn more_paint_makes_more_cave_and_cover_is_kept() {
        let s = CaveSettings::default();
        let column = 64 * 64 * (70 - 8 + 58 + 1) as usize;
        let (little, _) = hollow(&s, [60, 0, 0, 0], 70);
        let (lots, _) = hollow(&s, [255, 0, 0, 0], 70);
        eprintln!("tunnels {little} {lots} of {column}");
        assert!(little > 0 && lots > little * 2, "{little} {lots}");
        assert!(
            lots < column / 3,
            "tunnels stay tunnels: {lots} of {column}"
        );
        let (rooms, _) = hollow(&s, [0, 255, 0, 0], 70);
        eprintln!("caverns {rooms}");
        assert!(rooms > lots, "caverns are bigger: {rooms} {lots}");
        let mut highest = i32::MIN;
        let mut lowest = i32::MAX;
        for x in 0..64 {
            for z in 0..64 {
                s.carve_column(x, z, 70, 70, [255, 255, 0, 0], false, |y, _| {
                    highest = highest.max(y);
                    lowest = lowest.min(y);
                });
            }
        }
        assert_eq!(highest, 70 - 8, "cover kept");
        assert!(lowest >= -58);
        let (_, lava) = hollow(&s, [255, 255, 0, 0], 70);
        assert!(lava > 0, "deep caves have lava");
        let dry = CaveSettings {
            lava_below: MIN_Y,
            ..s.clone()
        };
        assert_eq!(hollow(&dry, [255, 255, 0, 0], 70).1, 0);
        assert_eq!(hollow(&s, [0; 4], 70), (0, 0));
    }

    #[test]
    fn chasms_open_to_the_sky_but_not_by_the_sea() {
        let s = CaveSettings::default();
        let mut open = 0;
        for x in 0..200 {
            for z in 0..200 {
                if s.opens_top(x, z, 80, [0, 0, 255, 0], false) {
                    open += 1;
                    assert!(!s.opens_top(x, z, 80, [0, 0, 255, 0], true));
                }
            }
        }
        eprintln!("chasm open {open}");
        assert!(open > 100, "{open}");
        assert!(open < 200 * 200 / 4, "cracks, not a pit: {open}");
    }

    #[test]
    fn overhangs_keep_a_roof_and_grow_with_the_brush() {
        let s = CaveSettings::default();
        let mut ys = Vec::new();
        s.carve_column(5, 5, 90, 90, [0, 0, 0, 255], false, |y, f| {
            assert_eq!(f, Fill::Air);
            ys.push(y);
        });
        assert!(ys.iter().all(|&y| y <= 90 - OVERHANG_ROOF + 2));
        assert!(ys.len() >= 12, "{}", ys.len());
        let mut half = 0;
        s.carve_column(5, 5, 90, 90, [0, 0, 0, 128], false, |_, _| half += 1);
        assert!(half < ys.len() && half > 4);
        assert!(!s.opens_top(5, 5, 90, [0, 0, 0, 255], false));
        assert_eq!(s.amounts([0, 0, 0, 9]), [0, 0, 0, 9]);
        let everywhere = CaveSettings {
            everywhere: [40, 0, 0, 200],
            ..s
        };
        assert_eq!(everywhere.amounts([10, 0, 0, 9]), [40, 0, 0, 9]);
    }

    #[test]
    fn some_caves_end_in_lakes_of_water_or_lava() {
        let s = CaveSettings {
            lakes: 100,
            lava_below: MIN_Y,
            ..CaveSettings::default()
        };
        let (mut water, mut lava, mut highest) = (0, 0, i32::MIN);
        for x in 0..256 {
            for z in 0..256 {
                s.carve_column(x, z, 90, 90, [255, 128, 0, 0], false, |y, f| match f {
                    Fill::Water => {
                        water += 1;
                        highest = highest.max(y);
                    }
                    Fill::Lava => lava += 1,
                    Fill::Air => {}
                });
            }
        }
        eprintln!("lakes: water {water} lava {lava}, highest {highest}");
        assert!(water > 500 && lava > 500, "{water} {lava}");
        assert!(highest <= LAKE_TOP + 5, "{highest}");
        // Water stays under every neighbour's top, and none comes when lakes are off.
        for x in 0..128 {
            for z in 0..128 {
                s.carve_column(x, z, 90, -20, [255, 128, 0, 0], false, |y, f| {
                    if f == Fill::Water {
                        assert!(y < -20);
                    }
                });
                let dry = CaveSettings {
                    lakes: 0,
                    ..s.clone()
                };
                dry.carve_column(x, z, 90, 90, [255, 255, 255, 0], false, |_, f| {
                    assert_eq!(f, Fill::Air)
                });
            }
        }
    }

    #[test]
    fn a_lake_keeps_its_water_in_a_basin() {
        // Every water block has water, stone or lake-edge air at its sides and below:
        // never a cave it could run into.
        let s = CaveSettings {
            lakes: 100,
            lava_below: MIN_Y,
            ..CaveSettings::default()
        };
        let n = 192;
        let (y0, h) = (MIN_Y, 160usize);
        let mut grid = vec![Fill::Air; 0];
        let mut solid = vec![true; (n * n) as usize * h];
        grid.resize((n * n) as usize * h, Fill::Air);
        let at = |x: i32, y: i32, z: i32| ((x * n + z) as usize) * h + (y - y0) as usize;
        for x in 0..n {
            for z in 0..n {
                s.carve_column(x, z, 90, 90, [255, 128, 0, 0], false, |y, f| {
                    solid[at(x, y, z)] = false;
                    grid[at(x, y, z)] = f;
                });
            }
        }
        let mut checked = 0;
        for x in 1..n - 1 {
            for z in 1..n - 1 {
                for y in y0 + 1..y0 + h as i32 - 1 {
                    let i = at(x, y, z);
                    if solid[i] || grid[i] == Fill::Air {
                        continue;
                    }
                    checked += 1;
                    for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1), (0, -1, 0)] {
                        let j = at(x + dx, y + dy, z + dz);
                        assert!(
                            solid[j] || grid[j] != Fill::Air,
                            "liquid at {x} {y} {z} runs out to {dx} {dy} {dz}"
                        );
                    }
                }
            }
        }
        assert!(checked > 100, "{checked}");
    }
}
