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
//! never reach the bedrock floor, and turn to lava at or below `lava_below`. Above the lava
//! and at or below `water_below` they hold water, but only lower than every neighbouring
//! column's top, so it can't run out of a hillside. Nothing opens to the sky where the
//! column or a neighbour is under the sea, so the sea can't drain in.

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
    /// Hollow blocks above the lava and at or below this y are water, like the game's
    /// underground lakes. At or below the bedrock floor, there is none.
    pub water_below: i32,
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
            water_below: MIN_Y,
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
        let floor = self.lowest.max(MIN_Y + 2);
        let fill = |y: i32| {
            if y <= self.lava_below && self.lava_below > MIN_Y + 1 {
                Fill::Lava
            } else if y <= self.water_below && y < lowest_around.min(top) {
                Fill::Water
            } else {
                Fill::Air
            }
        };
        let s = self.seed;
        // Caves and caverns, from the floor up to under the cover (or the top).
        let cover = if wet {
            self.cover.max(1)
        } else {
            self.cover.max(0)
        };
        let roof = top - cover;
        let [tunnels, caverns, chasms, overhangs] = amounts.map(|a| f32::from(a) / 255.0);
        if tunnels > 0.0 || caverns > 0.0 {
            let r = 0.05 + 0.08 * tunnels;
            for y in floor..=roof {
                let (fx, fy, fz) = (x as f32, y as f32, z as f32);
                let tunnel = tunnels > 0.0
                    && noise3(fx / 30.0, fy / 13.0, fz / 30.0, s).abs() < r
                    && noise3(fx / 30.0, fy / 13.0, fz / 30.0, s.wrapping_add(1)).abs() < r;
                let cavern = caverns > 0.0 && {
                    let c = 0.65 * noise3(fx / 44.0, fy / 20.0, fz / 44.0, s.wrapping_add(2))
                        + 0.35 * noise3(fx / 15.0, fy / 9.0, fz / 15.0, s.wrapping_add(3));
                    c > 0.62 - 0.32 * caverns
                };
                if tunnel || cavern {
                    carve(y, fill(y));
                }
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
                    if ridge < width * (1.0 - d as f32 / depth) {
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
                    carve(y, Fill::Air);
                }
            }
        }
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
            lots < column / 5,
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
    fn water_fills_low_caves_above_the_lava_and_under_the_neighbours() {
        let s = CaveSettings {
            lowest: -40,
            cover: 4,
            lava_below: -30,
            water_below: 10,
            ..CaveSettings::default()
        };
        let (mut air, mut lava, mut water) = (0, 0, 0);
        for x in 0..64 {
            for z in 0..64 {
                s.carve_column(x, z, 60, 60, [255, 255, 0, 0], false, |y, f| match f {
                    Fill::Air => {
                        assert!(y > 10 || y <= -30);
                        air += 1
                    }
                    Fill::Lava => {
                        assert!(y <= -30);
                        lava += 1
                    }
                    Fill::Water => {
                        assert!(y > -30 && y <= 10);
                        water += 1
                    }
                });
            }
        }
        assert!(air > 0 && lava > 0 && water > 0, "{air} {lava} {water}");
        // Next to a column whose top is at y 0, water stays under y 0.
        for x in 0..64 {
            for z in 0..64 {
                s.carve_column(x, z, 60, 0, [255, 255, 0, 0], false, |y, f| {
                    if f == Fill::Water {
                        assert!(y < 0);
                    }
                });
            }
        }
        // By default there is none.
        let (_, _) = hollow(&CaveSettings::default(), [255, 255, 0, 0], 70);
        for x in 0..32 {
            for z in 0..32 {
                CaveSettings::default().carve_column(
                    x,
                    z,
                    70,
                    70,
                    [255, 255, 255, 0],
                    false,
                    |_, f| assert_ne!(f, Fill::Water),
                );
            }
        }
    }
}
