//! Made-up landscapes: a height for every column from a kind of land, a seed and a few
//! numbers, so a new project can start from something that looks natural.
//!
//! Two sizes of noise work together. The big shapes (where land and sea go) are measured
//! against the map, so an island fills the map whatever its size. The small shapes (hills,
//! ridges, bumps) are measured in blocks, so a hill is the same size on any map. A preview
//! asks for the same heights on a coarser grid, so it shows what the full map will get.

use rayon::prelude::*;

/// The kind of land to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One big island with mountains in the middle and sea all round.
    Island,
    /// Many islands of all sizes in a shallow sea.
    Islands,
    /// Land almost everywhere, with sea along the edges and a few bays and lakes.
    Continent,
    /// High ridges and deep valleys, some with lakes.
    Mountains,
    /// Low rolling hills, with a few ponds.
    Hills,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::Island,
        Kind::Islands,
        Kind::Continent,
        Kind::Mountains,
        Kind::Hills,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Island => "island",
            Kind::Islands => "islands",
            Kind::Continent => "continent",
            Kind::Mountains => "mountains",
            Kind::Hills => "hills",
        }
    }

    pub fn from_name(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// What to make. Heights come out between `min_y` and `max_y`, with the coast at
/// `sea_level`.
#[derive(Clone, Debug)]
pub struct Landscape {
    pub kind: Kind,
    pub seed: u32,
    pub width: usize,
    pub length: usize,
    /// The bottom of the deepest sea.
    pub min_y: i32,
    /// The top of the highest peak.
    pub max_y: i32,
    pub sea_level: i32,
    /// How bumpy the ground is, 0 (smooth) to 1 (rough).
    pub roughness: f32,
    /// How much of the land rises into mountains and how close their peaks come to
    /// `max_y`, 0 (low hills only) to 1 (big ranges).
    pub mountains: f32,
    /// How wide each mountain is, 0 (small and steepest, about 170 blocks) through 0.5
    /// (about 230) to 1 (huge, about 400). Whole ranges grow with the map whatever this is.
    pub mountain_size: f32,
    /// The mountains' shape, 0 (round, gentle tops) through 0.5 (sharp ridges) to 1 (jagged
    /// peaks with steep crags).
    pub mountain_shape: f32,
}

impl Default for Landscape {
    fn default() -> Self {
        Landscape {
            kind: Kind::Island,
            seed: 1,
            width: 1024,
            length: 1024,
            min_y: 30,
            max_y: 256,
            sea_level: 62,
            roughness: 0.5,
            mountains: 0.6,
            mountain_size: 0.5,
            mountain_shape: 0.5,
        }
    }
}

/// Blocks across the smallest hills.
const DETAIL: f32 = 256.0;
/// Blocks across a mountain range at the middle size: about half the map, from 400
/// blocks on small maps up to 1000 on big ones, so big maps get bigger ranges but their
/// sides stay steep.
fn usual_range(side: f32) -> f32 {
    (side * 0.45).clamp(400.0, 1000.0)
}

/// Blocks across one mountain at the middle mountain size.
const PEAK: f32 = 230.0;
/// How sharp ridges are: above 1 the sides get steeper towards the top.
const RIDGE_POWER: f32 = 1.4;
const RIDGE_LIFT: f32 = 1.25;
/// Ledges from the sea to the highest peak, and how strongly heights bend into them.
const BANDS: f32 = 11.0;
const CLIFFS: f32 = 0.75;

impl Landscape {
    pub fn check(&self) -> Result<(), String> {
        if !(16..=16384).contains(&self.width) || !(16..=16384).contains(&self.length) {
            return Err("the width and length must be 16 to 16384 blocks".into());
        }
        if !(self.min_y < self.sea_level && self.sea_level < self.max_y) {
            return Err("the sea level must be above the lowest y and below the highest y".into());
        }
        if !(0.0..=1.0).contains(&self.mountain_size) || !(0.0..=1.0).contains(&self.mountain_shape)
        {
            return Err("the mountain size and shape must be 0 to 1".into());
        }
        if self.min_y < -63 || self.max_y > 319 {
            return Err("heights must stay between y -63 and y 319".into());
        }
        Ok(())
    }

    /// Where snow starts unless the user picks another height: three quarters of the way
    /// from the sea up to the highest peaks, as for an imported heightmap.
    pub fn snow_line(&self) -> i32 {
        self.sea_level + (self.max_y - self.sea_level) * 3 / 4
    }

    /// The ground height at a column, `x` and `z` counted from the map's corner.
    pub fn height(&self, x: f32, z: f32) -> f32 {
        let e = self.elevation(x, z);
        let sea = self.sea_level as f32;
        let y = if e >= 0.0 {
            sea + soft_top(e) * (self.max_y as f32 - sea)
        } else {
            sea + e.max(-1.0) * (sea - self.min_y as f32)
        };
        y.clamp(self.min_y as f32, self.max_y as f32)
    }

    /// Blocks across a mountain range, from the map's size and `mountain_size`.
    pub fn range_size(&self) -> f32 {
        let side = self.width.max(self.length) as f32;
        usual_range(side) * 2f32.powf((self.mountain_size.clamp(0.0, 1.0) - 0.5) * 3.0)
    }

    /// Blocks across one mountain, from `mountain_size`: about 300 at the middle size,
    /// whatever the map's size, so mountain sides stay steep on big maps too.
    pub fn peak_size(&self) -> f32 {
        PEAK * 2f32.powf((self.mountain_size.clamp(0.0, 1.0) - 0.5) * 1.6)
    }

    /// Mountains: 0 in the valleys, about 1 on the highest peaks, in the shape that
    /// `mountain_shape` asks for. `size` is how far apart whole ranges are; each peak is
    /// [`Landscape::peak_size`] across.
    fn ranges(&self, x: f32, z: f32, size: f32) -> f32 {
        let seed = self.seed;
        let p = self.peak_size();
        // Bent a little, so ridges wander instead of running straight.
        let bx = x + 0.35 * p * fbm(x / p * 0.6, z / p * 0.6, seed ^ 0xa1, 3);
        let bz = z + 0.35 * p * fbm(x / p * 0.6, z / p * 0.6, seed ^ 0xa2, 3);
        let r = sharp(bx / p, bz / p, seed ^ 0x99);
        let ridges = r.powf(RIDGE_POWER) * RIDGE_LIFT;
        let shape = self.mountain_shape.clamp(0.0, 1.0) * 2.0;
        let body = if shape < 1.0 {
            // Round mountains: broad domes with soft tops, from smooth noise.
            let n = fbm(x / p * 0.8, z / p * 0.8, seed ^ 0x9a, 5);
            let domes = smoothstep(-0.3, 0.6, n).powf(1.4) * 1.1;
            domes + (ridges - domes) * shape
        } else {
            // Jagged: higher, narrower peaks, with crags a quarter the size on top.
            let crags = ridged(bx * 4.0 / p, bz * 4.0 / p, seed ^ 0x9c);
            let jagged = r.powf(RIDGE_POWER + 0.4) * (RIDGE_LIFT + 0.05) + 0.2 * crags * r;
            ridges + (jagged - ridges) * (shape - 1.0)
        };
        // Some peaks stand taller than others, in groups as far apart as whole ranges.
        let tall = 0.5 + 0.35 * smoothstep(-0.4, 0.4, fbm(x / size, z / size, seed ^ 0x9f, 3));
        body * tall
    }

    /// Bends heights inside the mountains into ledges and steep faces between them,
    /// stronger the more jagged the shape: `e` is the height, `m` how much of it is
    /// mountain, 0 to 1.
    fn cliffs(&self, x: f32, z: f32, e: f32, m: f32) -> f32 {
        let shape = self.mountain_shape.clamp(0.0, 1.0);
        let k = m.clamp(0.0, 1.0) * CLIFFS * smoothstep(0.5, 1.0, shape);
        if k <= 0.0 || e <= 0.0 {
            return e;
        }
        // Ledges wander up and down a little so they don't follow the contours exactly.
        let t = e * BANDS + 0.7 * fbm(x / 90.0, z / 90.0, self.seed ^ 0xc1, 3);
        let f = t - t.floor();
        let stepped = (t.floor() + 0.35 * f + 0.65 * smoothstep(0.15, 0.75, f)) / BANDS;
        let shifted = stepped - 0.7 * fbm(x / 90.0, z / 90.0, self.seed ^ 0xc1, 3) / BANDS;
        e + (shifted - e) * k
    }

    /// Land is above 0 (1 is the highest peak), sea below it (-1 is the deepest sea).
    fn elevation(&self, x: f32, z: f32) -> f32 {
        let seed = self.seed;
        let (w, l) = (self.width as f32, self.length as f32);
        let side = w.max(l);
        // The map's own coordinates, bent a little so coasts aren't round.
        let (mx, mz) = (x / side, z / side);
        let bend = 0.08;
        let wx = mx + bend * fbm(mx * 3.0, mz * 3.0, seed ^ 0x51, 4);
        let wz = mz + bend * fbm(mx * 3.0, mz * 3.0, seed ^ 0x52, 4);
        // From the middle: 0 there, 1 at the middle of each edge. `square` grows towards
        // the edges and corners alike, with rounded corners so it leaves no creases.
        let dx = (wx * side / w - 0.5) * 2.0;
        let dz = (wz * side / l - 0.5) * 2.0;
        let round = (dx * dx + dz * dz).sqrt();
        let square = (dx.powi(6) + dz.powi(6)).powf(1.0 / 6.0);

        let big = |freq: f32, s: u32| fbm(wx * freq, wz * freq, seed ^ s, 5);
        let layers = (DETAIL.log2() - 1.0) as u32;
        let rough = 0.03 + 0.2 * self.roughness.clamp(0.0, 1.0);
        let bumps = fbm(x / DETAIL, z / DETAIL, seed ^ 0x77, layers) * rough;
        let peaks = self.mountains.clamp(0.0, 1.0);
        let size = self.range_size();
        let range = self.ranges(x, z, size);
        // Mountains stand on raised ground, so the land between two ridges stays high
        // instead of dropping back to the plains; this matters most on big maps, where
        // ranges are far apart.
        let massif = smoothstep(
            -0.3,
            0.5,
            fbm(x / (size * 2.5), z / (size * 2.5), seed ^ 0x9b, 3),
        );
        // Land a little way in from the coast: low plains and hills near the sea, and
        // mountains further in where `zone` allows them.
        let land = |inland: f32, zone: f32| {
            let low = inland.min(0.5) * 0.3;
            let rise = smoothstep(0.02, 0.35, inland) * zone;
            let base = 0.04 + 0.22 * peaks * massif;
            let e = low + rise * (base + (0.15 + 0.95 * peaks) * range) + bumps * 0.5;
            self.cliffs(x, z, e, rise * range * 2.0)
        };

        match self.kind {
            Kind::Island => {
                let e = 0.85 - 1.2 * round + 0.8 * big(3.0, 0x11) + bumps;
                let e = self.fade_at_edges(x, z, e);
                if e > 0.0 {
                    let zone = smoothstep(-0.35, 0.25, big(1.5, 0x21) + 0.5 - round);
                    land(e, zone)
                } else {
                    e
                }
            }
            Kind::Islands => {
                let e = 1.4 * big(6.0, 0x12) - 0.12 - 1.0 * (square - 0.85).max(0.0) + bumps;
                let e = self.fade_at_edges(x, z, e);
                if e > 0.0 {
                    let zone = smoothstep(-0.3, 0.3, big(4.0, 0x22));
                    land(e * 1.3, zone * 0.8)
                } else {
                    e * 0.6
                }
            }
            Kind::Continent => {
                let e = 0.35 + 1.0 * big(2.5, 0x13) - 4.5 * (square - 0.8).max(0.0) + bumps;
                let e = self.fade_at_edges(x, z, e);
                if e > 0.0 {
                    let zone = smoothstep(-0.25, 0.3, big(1.8, 0x23));
                    land(e, zone)
                } else {
                    e
                }
            }
            Kind::Mountains => {
                let valleys = 0.03 + 0.12 * big(2.0, 0x14) + 0.2 * peaks * massif;
                let e = valleys + (0.3 + 0.95 * peaks) * range + bumps * 1.3;
                self.cliffs(x, z, e, range * 2.0)
            }
            Kind::Hills => {
                let e = 0.12
                    + 0.22 * big(4.0, 0x15)
                    + 0.5 * fbm(x / 300.0, z / 300.0, seed ^ 0x16, 4).abs()
                    + bumps * 0.8;
                if e > 0.0 {
                    e * (0.35 + 0.35 * peaks)
                } else {
                    e
                }
            }
        }
    }

    /// Pushes land down into shallow sea over the last stretch before the map's edge, so
    /// no island is cut off by the border and every coast ends on a beach. The stretch
    /// wobbles a little so coasts near the edge don't run straight along it.
    fn fade_at_edges(&self, x: f32, z: f32, e: f32) -> f32 {
        let (w, l) = (self.width as f32, self.length as f32);
        let margin = (w.min(l) * 0.12).clamp(8.0, 320.0);
        let d = x.min(w - x).min(z).min(l - z).max(0.0);
        let near = (d / margin).min(1.0);
        let wobble =
            0.4 * near * (1.0 - near) * 4.0 * fbm(x / margin, z / margin, self.seed ^ 0x5e, 3);
        let t = 1.0 - smoothstep(0.0, 1.0, (near + wobble).clamp(0.0, 1.0));
        e - t * (e + 0.2).max(0.0)
    }

    /// Every column's height, in row order (x first).
    pub fn heights(&self) -> Vec<f32> {
        self.rows(0, self.length)
    }

    /// The heights of `count` rows from row `first`, in row order (x first).
    pub fn rows(&self, first: usize, count: usize) -> Vec<f32> {
        let w = self.width;
        (0..w * count)
            .into_par_iter()
            .map(|i| self.height((i % w) as f32 + 0.5, (first + i / w) as f32 + 0.5))
            .collect()
    }

    /// The heights on a grid at most `size` cells across, for a quick look: each cell is
    /// the height at its middle column. Gives the grid's width, length and heights.
    pub fn preview(&self, size: usize) -> (usize, usize, Vec<f32>) {
        let step = (self.width.max(self.length) as f32 / size.max(1) as f32).max(1.0);
        let pw = ((self.width as f32 / step).round() as usize).max(1);
        let pl = ((self.length as f32 / step).round() as usize).max(1);
        let heights = (0..pw * pl)
            .into_par_iter()
            .map(|i| {
                let x = ((i % pw) as f32 + 0.5) * self.width as f32 / pw as f32;
                let z = ((i / pw) as f32 + 0.5) * self.length as f32 / pl as f32;
                self.height(x, z)
            })
            .collect();
        (pw, pl, heights)
    }
}

/// Layers of gradient noise, each twice as fine and half as strong, and turned a little
/// so the layers' grids don't line up. About -1 to 1.
fn fbm(x: f32, z: f32, seed: u32, layers: u32) -> f32 {
    let (mut sum, mut amp, mut total) = (0.0, 1.0, 0.0);
    let (mut x, mut z) = (x, z);
    for layer in 0..layers {
        sum += amp * gradient(x, z, seed.wrapping_add(layer * 1013));
        total += amp;
        amp *= 0.5;
        (x, z) = turn(x * 2.0, z * 2.0);
    }
    sum / total * 1.6
}

/// Sharp-topped ridges with smooth valleys between them, 0 to about 1.
fn ridged(x: f32, z: f32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut total, mut weight) = (0.0, 0.5, 0.0, 1.0f32);
    let (mut x, mut z) = (x, z);
    for layer in 0..6 {
        let n = gradient(x, z, seed.wrapping_add(layer * 7919)) * 1.4;
        let r = (1.0 - n.abs()).max(0.0).powi(2) * weight;
        // Finer ridges show mostly on top of bigger ones.
        weight = (r * 1.6).clamp(0.0, 1.0);
        sum += r * amp;
        total += amp;
        amp *= 0.5;
        (x, z) = turn(x * 2.0, z * 2.0);
    }
    sum / total
}

/// Mountain ridges: straight, steep sides up to a sharp crest, with smaller ridges and
/// gullies on them. 0 in the valleys to about 1 on the crests.
fn sharp(x: f32, z: f32, seed: u32) -> f32 {
    let n = gradient(x, z, seed) * 1.5;
    let first = (1.0 - n.abs()).max(0.0);
    let (mut sum, mut amp, mut total, mut weight) = (first, 0.45, 1.0, first);
    let (mut x, mut z) = turn(x * 2.1, z * 2.1);
    for layer in 1..6 {
        let n = gradient(x, z, seed.wrapping_add(layer * 7919)) * 1.4;
        let r = (1.0 - n.abs()).max(0.0).powi(2) * weight;
        weight = (r * 1.6).clamp(0.0, 1.0);
        sum += r * amp;
        total += amp;
        amp *= 0.45;
        (x, z) = turn(x * 2.1, z * 2.1);
    }
    sum / total * 1.25
}

/// A turn of about 37 degrees.
fn turn(x: f32, z: f32) -> (f32, f32) {
    const C: f32 = 0.8;
    const S: f32 = 0.6;
    (x * C - z * S + 3.7, x * S + z * C + 1.3)
}

/// Gradient noise: smooth, about -0.7 to 0.7, crossing 0 at every whole number.
fn gradient(x: f32, z: f32, seed: u32) -> f32 {
    let (xi, zi) = (x.floor() as i32, z.floor() as i32);
    let (fx, fz) = (x - xi as f32, z - zi as f32);
    let dot = |cx: i32, cz: i32, px: f32, pz: f32| {
        let a = hash(cx, cz, seed) * std::f32::consts::TAU;
        a.cos() * px + a.sin() * pz
    };
    let (u, v) = (fade(fx), fade(fz));
    let a = dot(xi, zi, fx, fz);
    let b = dot(xi + 1, zi, fx - 1.0, fz);
    let c = dot(xi, zi + 1, fx, fz - 1.0);
    let d = dot(xi + 1, zi + 1, fx - 1.0, fz - 1.0);
    let top = a + (b - a) * u;
    let bottom = c + (d - c) * u;
    top + (bottom - top) * v
}

/// 0 below `a`, 1 above `b`, and a smooth S between them.
fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Leaves heights up to 0.8 alone and bends the rest so they come close to 1 without
/// piling up flat against it.
fn soft_top(e: f32) -> f32 {
    if e <= 0.9 {
        e
    } else {
        0.9 + 0.1 * ((e - 0.9) / 0.1).tanh()
    }
}

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// A number from 0 to 1 that depends only on the grid point and the seed.
fn hash(x: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (z as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(kind: Kind) -> Landscape {
        Landscape {
            kind,
            seed: 5,
            width: 512,
            length: 384,
            ..Landscape::default()
        }
    }

    fn land_share(l: &Landscape) -> f32 {
        let (_, _, h) = l.preview(128);
        h.iter().filter(|&&y| y > l.sea_level as f32).count() as f32 / h.len() as f32
    }

    #[test]
    fn heights_stay_in_range_and_the_same_seed_gives_the_same_land() {
        for kind in Kind::ALL {
            let l = make(kind);
            let h = l.heights();
            assert_eq!(h.len(), 512 * 384);
            assert!(h.iter().all(|&y| (30.0..=256.0).contains(&y)), "{kind:?}");
            assert_eq!(h, l.heights());
            let other = Landscape {
                seed: 6,
                ..l.clone()
            };
            assert_ne!(h, other.heights());
        }
    }

    #[test]
    fn each_kind_has_its_own_mix_of_land_and_sea() {
        let island = make(Kind::Island);
        // Sea at the corners, land in the middle.
        assert!(island.height(1.0, 1.0) < 62.0);
        assert!(island.height(256.0, 192.0) > 62.0);
        let share = |k| land_share(&make(k));
        let (i, s, c, m, h) = (
            share(Kind::Island),
            share(Kind::Islands),
            share(Kind::Continent),
            share(Kind::Mountains),
            share(Kind::Hills),
        );
        assert!((0.2..0.7).contains(&i), "island {i}");
        assert!((0.1..0.6).contains(&s), "islands {s}");
        assert!(c > 0.55, "continent {c}");
        assert!(m > 0.8, "mountains {m}");
        assert!(h > 0.8, "hills {h}");
    }

    #[test]
    fn islands_never_touch_the_edge_of_the_map() {
        for kind in [Kind::Island, Kind::Islands, Kind::Continent] {
            for seed in 1..6 {
                let l = Landscape {
                    kind,
                    seed,
                    width: 600,
                    length: 400,
                    ..Landscape::default()
                };
                let (pw, pl, h) = l.preview(150);
                for i in 0..pw {
                    for j in 0..pl {
                        if i == 0 || j == 0 || i == pw - 1 || j == pl - 1 {
                            assert!(h[j * pw + i] < 62.0, "{kind:?} seed {seed} at {i},{j}");
                        }
                    }
                }
            }
        }
    }

    fn land_heights(l: &Landscape) -> Vec<f32> {
        let (_, _, h) = l.preview(200);
        let mut land: Vec<f32> = h.into_iter().filter(|&y| y > 62.0).collect();
        land.sort_by(f32::total_cmp);
        land
    }

    #[test]
    fn mountains_rise_high_and_the_mountains_setting_sets_how_high() {
        let at = |v: &[f32], q: f32| v[((v.len() - 1) as f32 * q) as usize];
        let big = Landscape {
            kind: Kind::Mountains,
            width: 1024,
            length: 1024,
            ..Landscape::default()
        };
        let land = land_heights(&big);
        assert!(at(&land, 0.5) > 100.0, "median {}", at(&land, 0.5));
        assert!(at(&land, 0.99) > 200.0, "highest {}", at(&land, 0.99));
        for kind in [Kind::Island, Kind::Continent, Kind::Mountains] {
            let low = Landscape {
                kind,
                mountains: 0.0,
                ..big.clone()
            };
            let high = Landscape {
                kind,
                mountains: 1.0,
                ..big.clone()
            };
            let (low, high) = (land_heights(&low), land_heights(&high));
            assert!(at(&high, 0.95) > at(&low, 0.95) + 30.0, "{kind:?}");
        }
    }

    #[test]
    fn the_preview_matches_the_full_map() {
        let l = make(Kind::Continent);
        let (pw, pl, p) = l.preview(64);
        assert_eq!((pw, pl), (64, 48));
        // A preview cell is the height at the middle of its 8 x 8 columns.
        assert_eq!(p[0], l.height(4.0, 4.0));
    }

    #[test]
    fn kinds_go_by_their_names() {
        for kind in Kind::ALL {
            assert_eq!(Kind::from_name(kind.name()), Some(kind));
        }
        assert_eq!(Kind::from_name("moon"), None);
    }

    /// Over the mountains (land above y 110): the middle slope in degrees, the share
    /// steeper than 60 degrees and the share above y 180.
    fn steepness(l: &Landscape) -> (f32, f32, f32) {
        let step = (l.width / 160).max(1);
        let (mut slopes, mut high) = (Vec::new(), 0);
        for z in (2..l.length - 2).step_by(step) {
            for x in (2..l.width - 2).step_by(step) {
                let (fx, fz) = (x as f32 + 0.5, z as f32 + 0.5);
                let y = l.height(fx, fz);
                if y < 110.0 {
                    continue;
                }
                let gx = (l.height(fx + 1.0, fz) - l.height(fx - 1.0, fz)) / 2.0;
                let gz = (l.height(fx, fz + 1.0) - l.height(fx, fz - 1.0)) / 2.0;
                slopes.push(gx.hypot(gz).atan().to_degrees());
                high += usize::from(y > 180.0);
            }
        }
        slopes.sort_by(f32::total_cmp);
        let n = slopes.len() as f32;
        let cliffs = slopes.iter().filter(|&&d| d > 60.0).count() as f32;
        (slopes[slopes.len() / 2], cliffs / n, high as f32 / n)
    }

    #[test]
    fn mountains_are_steep_on_any_map_and_the_sliders_change_them() {
        let big = Landscape {
            width: 4096,
            length: 4096,
            ..Landscape::default()
        };
        // Mountain sides are about 45 degrees on small and big maps alike, with cliffs.
        let usual = Landscape::default();
        for l in [&usual, &big] {
            let (middle, cliffs, high) = steepness(l);
            assert!(middle > 40.0, "{} middle {middle}", l.width);
            assert!(cliffs > 0.15, "{} cliffs {cliffs}", l.width);
            assert!(high > 0.15, "{} high {high}", l.width);
        }
        // Ranges grow with the map, up to a limit; single mountains don't.
        assert!(big.range_size() > make(Kind::Island).range_size() * 1.8);
        assert_eq!(big.peak_size(), make(Kind::Island).peak_size());
        let small = Landscape {
            mountain_size: 0.1,
            ..big.clone()
        };
        let huge = Landscape {
            mountain_size: 0.9,
            ..big.clone()
        };
        assert!(small.peak_size() < big.peak_size() * 0.7);
        assert!(steepness(&small).0 > steepness(&huge).0 + 5.0);
        // Round mountains are gentler, jagged ones have the most cliffs.
        let at = |shape: f32| {
            steepness(&Landscape {
                mountain_shape: shape,
                ..big.clone()
            })
        };
        let (round, sharp, jagged) = (at(0.0), at(0.5), at(1.0));
        assert!(round.0 + 10.0 < sharp.0, "{round:?} {sharp:?}");
        assert!(jagged.1 > sharp.1 + 0.03, "{sharp:?} {jagged:?}");
        assert!(
            Landscape {
                mountain_shape: 1.5,
                ..big
            }
            .check()
            .is_err()
        );
    }
}
