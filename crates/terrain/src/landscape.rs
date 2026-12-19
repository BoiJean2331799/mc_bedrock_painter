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
    /// A ring of low reef islands round a shallow lagoon.
    Atoll,
    /// One island that rises to a single tall cone with a crater.
    Volcano,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Island,
        Kind::Islands,
        Kind::Continent,
        Kind::Mountains,
        Kind::Hills,
        Kind::Atoll,
        Kind::Volcano,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Island => "island",
            Kind::Islands => "islands",
            Kind::Continent => "continent",
            Kind::Mountains => "mountains",
            Kind::Hills => "hills",
            Kind::Atoll => "atoll",
            Kind::Volcano => "volcano",
        }
    }

    pub fn from_name(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// Where the mountains go on the land.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// Away from the coast, in the middle of the land.
    #[default]
    Middle,
    /// Close to the sea, rising out of it.
    Coast,
    /// In patches anywhere.
    Scattered,
    /// Along one long line across the land.
    Spine,
}

impl Place {
    pub const ALL: [Place; 4] = [Place::Middle, Place::Coast, Place::Scattered, Place::Spine];

    pub fn name(self) -> &'static str {
        match self {
            Place::Middle => "middle",
            Place::Coast => "coast",
            Place::Scattered => "scattered",
            Place::Spine => "spine",
        }
    }

    pub fn from_name(name: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|k| k.name() == name)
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
    /// How much of the map is land, 0 (mostly sea) to 1 (mostly land); 0.5 is the kind's own.
    pub land: f32,
    /// Islands of each size. One big island is the main island of an island or volcano;
    /// the rest go into the sea round it. Mountains and hills have none.
    pub big_islands: u32,
    pub medium_islands: u32,
    pub small_islands: u32,
    /// Where islands go: 0 in one curving chain, 1 spread over the whole map.
    pub spread: f32,
    /// The coast, 0 (smooth) to 1 (ragged, with bays, inlets and fjords).
    pub coast: f32,
    /// How wide and flat the shore is, 0 to 1.
    pub beach: f32,
    /// How many lakes, 0 (none) to 1 (many), and how big, 0 to 1.
    pub lakes: f32,
    pub lake_size: f32,
    /// How many rivers, 0 (none) to 1 (many), and how wide, 0 to 1.
    pub rivers: f32,
    pub river_width: f32,
    /// The sea floor, 0 (shallow lagoons far out) to 1 (a quick drop to deep water).
    pub sea_floor: f32,
    /// How much land stays flat between hills, 0 (little) to 1 (wide plains).
    pub flat: f32,
    /// Flat-topped hills with cliff sides, like badlands mesas, 0 (none) to 1 (many).
    pub plateaus: f32,
    /// Where the mountains go.
    pub place: Place,
    /// How deep the land cuts between mountains, 0 (shallow) to 1 (deep).
    pub valleys: f32,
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
            land: 0.5,
            big_islands: 1,
            medium_islands: 2,
            small_islands: 6,
            spread: 0.6,
            coast: 0.35,
            beach: 0.3,
            lakes: 0.0,
            lake_size: 0.4,
            rivers: 0.0,
            river_width: 0.4,
            sea_floor: 0.5,
            flat: 0.5,
            plateaus: 0.0,
            place: Place::Middle,
            valleys: 0.5,
        }
    }
}

/// The most islands of each size.
pub const MOST_ISLANDS: [u32; 3] = [12, 40, 150];

/// An island placed in the sea: its middle, radius in blocks and how high it rises.
#[derive(Clone, Copy, Debug)]
struct Isle {
    x: f32,
    z: f32,
    r: f32,
    lift: f32,
    seed: u32,
}

/// A lake: its middle, radius in blocks, the y of its water and how deep it gets.
#[derive(Clone, Copy, Debug)]
struct Lake {
    x: f32,
    z: f32,
    r: f32,
    surface: f32,
    depth: f32,
    seed: u32,
}

/// Things that cover part of the map, sorted into square cells so each column looks only
/// at the few near it.
#[derive(Debug, Default)]
struct Buckets<T> {
    items: Vec<T>,
    cell: f32,
    cols: i32,
    cells: Vec<Vec<u32>>,
}

const CELL: f32 = 128.0;

impl<T> Buckets<T> {
    fn new(
        width: usize,
        length: usize,
        items: Vec<T>,
        reach: impl Fn(&T) -> (f32, f32, f32),
    ) -> Self {
        let cols = (width as f32 / CELL).ceil() as i32 + 1;
        let rows = (length as f32 / CELL).ceil() as i32 + 1;
        let mut cells = vec![Vec::new(); (cols * rows) as usize];
        for (i, item) in items.iter().enumerate() {
            let (x, z, r) = reach(item);
            let cell = |v: f32, n: i32| ((v / CELL).floor() as i32).clamp(0, n - 1);
            for cz in cell(z - r, rows)..=cell(z + r, rows) {
                for cx in cell(x - r, cols)..=cell(x + r, cols) {
                    cells[(cz * cols + cx) as usize].push(i as u32);
                }
            }
        }
        Buckets {
            items,
            cell: CELL,
            cols,
            cells,
        }
    }

    fn near(&self, x: f32, z: f32) -> impl Iterator<Item = &T> {
        let (cx, cz) = (
            (x / self.cell).floor() as i32,
            (z / self.cell).floor() as i32,
        );
        let rows = self.cells.len() as i32 / self.cols.max(1);
        let ids: &[u32] = if cx < 0 || cz < 0 || cx >= self.cols || cz >= rows {
            &[]
        } else {
            &self.cells[(cz * self.cols + cx) as usize]
        };
        ids.iter().map(|&i| &self.items[i as usize])
    }
}

/// What a landscape lays out once for the whole map, its islands and lakes; heights are
/// read from it.
pub struct Plan<'a> {
    land: &'a Landscape,
    isles: Buckets<Isle>,
    lakes: Buckets<Lake>,
}

impl Plan<'_> {
    /// The ground height at a column, `x` and `z` counted from the map's corner.
    pub fn height(&self, x: f32, z: f32) -> f32 {
        self.sample(x, z).0
    }

    /// The ground height at a column, and the y of a lake's water over it when it is in a
    /// lake above the sea.
    pub fn sample(&self, x: f32, z: f32) -> (f32, Option<i32>) {
        let h = self
            .land
            .height_from(self.land.elevation(x, z, Some(&self.isles)));
        lake_at(&self.lakes, x, z, h)
    }
}

/// How far in from its coast a column is on one placed island: up to its lift in the
/// middle, below 0 past its shore.
fn isle_height(isle: &Isle, x: f32, z: f32, coast: f32) -> f32 {
    let wobble = isle.r * (0.25 + 0.35 * coast);
    let wx = x + wobble * fbm(x / isle.r, z / isle.r, isle.seed, 4);
    let wz = z + wobble * fbm(x / isle.r, z / isle.r, isle.seed ^ 0x77, 4);
    let d = (wx - isle.x).hypot(wz - isle.z) / isle.r;
    isle.lift * (1.0 - d.powf(1.6)) - 0.04
}

/// A lake's bed and the low ring of ground that holds its water in.
fn lake_at(lakes: &Buckets<Lake>, x: f32, z: f32, h: f32) -> (f32, Option<i32>) {
    let mut h = h;
    let mut water = None;
    for lake in lakes.near(x, z) {
        // Bent coordinates give the lake bays and points rather than a round outline.
        let (u, v) = (x / (lake.r * 0.8), z / (lake.r * 0.8));
        let wx = x + 0.45 * lake.r * fbm(u, v, lake.seed, 3);
        let wz = z + 0.45 * lake.r * fbm(u, v, lake.seed ^ 0x5a, 3);
        let d = (wx - lake.x).hypot(wz - lake.z) / lake.r;
        if d < 1.0 {
            // The bed is a bowl in the middle that blends back into the land towards the
            // edge, so the shore follows the land's own shape instead of a circle cut into
            // the hillside. A river through the lake is filled in to the bed.
            let bed = lake.surface - lake.depth * (1.0 - d * d);
            let land = smoothstep(0.35, 1.0, d);
            h = bed + (h.max(bed) - bed) * land;
            if h < lake.surface {
                water = Some(lake.surface as i32);
            }
        } else if d < 1.4 && h < lake.surface + 1.0 {
            let rim = lake.surface + 1.0;
            h = h.max(rim + (h - rim) * smoothstep(1.0, 1.4, d));
        }
    }
    (h, water)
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
        let shares = [
            self.land,
            self.spread,
            self.coast,
            self.beach,
            self.lakes,
            self.lake_size,
            self.rivers,
            self.river_width,
            self.sea_floor,
            self.flat,
            self.plateaus,
            self.valleys,
        ];
        if shares.iter().any(|v| !(0.0..=1.0).contains(v)) {
            return Err("the land settings must be 0 to 1".into());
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

    /// The ground height at a column, `x` and `z` counted from the map's corner. Lays the
    /// map out each time: to read many columns, use [`Landscape::plan`] once.
    pub fn height(&self, x: f32, z: f32) -> f32 {
        self.plan().height(x, z)
    }

    /// Lays out the islands and lakes once, to read heights from.
    pub fn plan(&self) -> Plan<'_> {
        let isles = Buckets::new(self.width, self.length, self.isles(), |i| {
            (i.x, i.z, i.r * 1.8)
        });
        let lakes = Buckets::new(self.width, self.length, self.lake_list(&isles), |l| {
            (l.x, l.z, l.r * 2.2)
        });
        Plan {
            land: self,
            isles,
            lakes,
        }
    }

    /// A height from an elevation: land above 0, up to 1 at `max_y`; sea below.
    fn height_from(&self, e: f32) -> f32 {
        let sea = self.sea_level as f32;
        let y = if e >= 0.0 {
            sea + soft_top(e) * (self.max_y as f32 - sea)
        } else {
            sea + e.max(-1.0) * (sea - self.min_y as f32)
        };
        y.clamp(self.min_y as f32, self.max_y as f32)
    }

    /// The islands in the sea, from their counts and spread.
    fn isles(&self) -> Vec<Isle> {
        let (w, l) = (self.width as f32, self.length as f32);
        let side = w.max(l);
        let extra = match self.kind {
            Kind::Mountains | Kind::Hills => return Vec::new(),
            Kind::Islands => 0,
            _ => 1,
        };
        let counts = [
            self.big_islands.min(MOST_ISLANDS[0]).saturating_sub(extra),
            self.medium_islands.min(MOST_ISLANDS[1]),
            self.small_islands.min(MOST_ISLANDS[2]),
        ];
        let sizes = [
            ((side * 0.17).clamp(80.0, 1800.0), 0.9),
            ((side * 0.07).clamp(30.0, 260.0), 0.6),
            ((side * 0.028).clamp(10.0, 70.0), 0.35),
        ];
        let margin = (w.min(l) * 0.12).clamp(8.0, 320.0);
        let spread = self.spread.clamp(0.0, 1.0);
        // The chain islands follow: a gentle curve through the middle of the map.
        let seed = self.seed ^ 0x15_1e;
        let angle = hash(1, 2, seed) * std::f32::consts::PI;
        let (dx, dz) = (angle.cos(), angle.sin());
        let phase = hash(3, 4, seed) * std::f32::consts::TAU;
        let chain = |s: f32| {
            let bend = 0.12 * side * (s * std::f32::consts::TAU + phase).sin();
            (
                w / 2.0 + dx * s * side - dz * bend,
                l / 2.0 + dz * s * side + dx * bend,
            )
        };
        let mut out = Vec::new();
        let mut n = 0u32;
        for (size, (&count, &(radius, lift))) in counts.iter().zip(&sizes).enumerate() {
            for _ in 0..count {
                // A few tries for a spot in open sea, so islands round a main island
                // don't fall on its land.
                for t in 0..12 {
                    n += 1;
                    let u = |k: i32| hash(n as i32, k, seed ^ (size as u32 + 1));
                    let r = radius * (0.7 + 0.6 * u(1));
                    let (cx, cz) = chain(u(2) * 0.9 - 0.45);
                    let jitter = 0.08 * side;
                    let (cx, cz) = (cx + (u(3) - 0.5) * jitter, cz + (u(4) - 0.5) * jitter);
                    let (ux, uz) = (u(5) * w, u(6) * l);
                    let keep = r * 0.5 + margin;
                    let x = (cx + (ux - cx) * spread).clamp(keep, (w - keep).max(keep));
                    let z = (cz + (uz - cz) * spread).clamp(keep, (l - keep).max(keep));
                    let at_sea = extra == 0 || self.elevation(x, z, None) < -0.08;
                    if at_sea || t == 11 {
                        if at_sea {
                            out.push(Isle {
                                x,
                                z,
                                r,
                                lift: lift * (0.8 + 0.4 * u(7)),
                                seed: seed ^ n.wrapping_mul(0x9e37),
                            });
                        }
                        break;
                    }
                }
            }
        }
        out
    }

    /// The lakes, from how many and how big: each sits in a hollow on fairly gentle land
    /// above the sea, its water a block under the lowest ground round it.
    fn lake_list(&self, isles: &Buckets<Isle>) -> Vec<Lake> {
        let amount = self.lakes.clamp(0.0, 1.0);
        if amount <= 0.0 {
            return Vec::new();
        }
        let (w, l) = (self.width as f32, self.length as f32);
        let cell = 1100.0 + (170.0 - 1100.0) * amount;
        let seed = self.seed ^ 0x1a_4e;
        let sea = self.sea_level as f32;
        let margin = (w.min(l) * 0.12).clamp(8.0, 320.0);
        let base = |x: f32, z: f32| self.height_from(self.elevation(x, z, Some(isles)));
        let mut out = Vec::new();
        for cz in 0..(l / cell).ceil() as i32 {
            for cx in 0..(w / cell).ceil() as i32 {
                let u = |k: i32| hash(cx * 7 + k, cz, seed);
                if u(0) > 0.3 + 0.7 * amount {
                    continue;
                }
                let x = (cx as f32 + 0.15 + 0.7 * u(1)) * cell;
                let z = (cz as f32 + 0.15 + 0.7 * u(2)) * cell;
                let r = (12.0 + 76.0 * self.lake_size.clamp(0.0, 1.0)) * (0.6 + 0.8 * u(3));
                if x < margin + r || z < margin + r || x > w - margin - r || z > l - margin - r {
                    continue;
                }
                let centre = base(x, z);
                if centre < sea + 3.0 {
                    continue;
                }
                let rim: Vec<f32> = (0..6)
                    .map(|k| {
                        let a = k as f32 * std::f32::consts::TAU / 6.0;
                        base(x + a.cos() * r * 1.25, z + a.sin() * r * 1.25)
                    })
                    .collect();
                let (low, high) = rim
                    .iter()
                    .fold((f32::MAX, f32::MIN), |(a, b), &h| (a.min(h), b.max(h)));
                // Too steep a slope would need a dam higher than the land round it.
                if high - low > r * 1.6 + 6.0 {
                    continue;
                }
                let surface = (low.min(centre) - 1.0).floor();
                if surface < sea + 1.0 || surface > self.max_y as f32 - 2.0 {
                    continue;
                }
                out.push(Lake {
                    x,
                    z,
                    r,
                    surface,
                    depth: (r * 0.3).clamp(2.0, 14.0),
                    seed: seed ^ ((cx as u32) << 16 | cz as u32),
                });
            }
        }
        out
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
    /// `isles` adds the islands placed in the sea; without it, only the kind's own land.
    fn elevation(&self, x: f32, z: f32, isles: Option<&Buckets<Isle>>) -> f32 {
        let seed = self.seed;
        let (w, l) = (self.width as f32, self.length as f32);
        let side = w.max(l);
        let coast = self.coast.clamp(0.0, 1.0);
        // The map's own coordinates, bent a little so coasts aren't round; more for a
        // ragged coast.
        let (mx, mz) = (x / side, z / side);
        let bend = 0.03 + 0.14 * coast;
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
        let flat = self.flat.clamp(0.0, 1.0);
        let bumps = fbm(x / DETAIL, z / DETAIL, seed ^ 0x77, layers) * rough * (1.4 - 0.8 * flat);
        let peaks = self.mountains.clamp(0.0, 1.0);
        let size = self.range_size();
        let range = self.ranges(x, z, size);
        let valley = 1.6 - 1.2 * self.valleys.clamp(0.0, 1.0);
        // How much more or less land than the kind's own.
        let more = (self.land.clamp(0.0, 1.0) - 0.5) * 0.45;
        // Small bays and points along a ragged coast, and fjords cut into it.
        let shore = |e: f32| {
            let mut e = e + (coast - 0.35).max(0.0) * 0.3 * fbm(x / 70.0, z / 70.0, seed ^ 0xd1, 4);
            let fjords = smoothstep(0.55, 1.0, coast);
            if fjords > 0.0 && e > -0.05 {
                let (fx, fz) = (
                    x / 260.0 + 0.4 * fbm(x / 400.0, z / 400.0, seed ^ 0xd4, 3),
                    z / 260.0 + 0.4 * fbm(x / 400.0, z / 400.0, seed ^ 0xd5, 3),
                );
                let channel = (1.0 - (gradient(fx, fz, seed ^ 0xd3) * 1.5).abs())
                    .max(0.0)
                    .powi(12);
                e -= fjords * 0.7 * channel * (1.0 - smoothstep(0.05, 0.5, e));
            }
            e
        };
        // Mountains stand on raised ground, so the land between two ridges stays high
        // instead of dropping back to the plains; this matters most on big maps, where
        // ranges are far apart.
        let massif = smoothstep(
            -0.3,
            0.5,
            fbm(x / (size * 2.5), z / (size * 2.5), seed ^ 0x9b, 3),
        );
        // Land a little way in from the coast: low plains and hills near the sea, and
        // mountains where `zone` and the place picked allow them.
        let land = |inland: f32, zone: f32| {
            let low = inland.min(0.5) * 0.3 * (1.25 - 0.5 * flat);
            let rise = self.rise(x, z, inland, zone, size);
            let base = (0.04 + 0.22 * peaks * massif) * valley;
            let e = low + rise * (base + (0.15 + 0.95 * peaks) * range) + bumps * 0.5;
            let e = self.mesas(x, z, e, rise);
            self.cliffs(x, z, e, rise * range * 2.0)
        };
        // The islands placed in the sea, as land a little way in from their coast.
        let isle = |e: f32| match isles {
            Some(isles) => isles
                .near(x, z)
                .map(|i| isle_height(i, x, z, coast) + more)
                .fold(e, f32::max),
            None => e,
        };

        let e = match self.kind {
            Kind::Island => {
                let e = 0.85 - 1.2 * round + 0.8 * big(3.0, 0x11) + bumps + more;
                let e = self.fade_at_edges(x, z, isle(shore(e)));
                if e > 0.0 {
                    let zone = smoothstep(-0.35, 0.25, big(1.5, 0x21) + 0.5 - round);
                    land(e, zone)
                } else {
                    e
                }
            }
            Kind::Islands => {
                let e = -0.28 + 0.1 * big(6.0, 0x12) + bumps * 0.3 + more;
                let e = self.fade_at_edges(x, z, isle(shore(e)));
                if e > 0.0 {
                    let zone = smoothstep(-0.3, 0.3, big(4.0, 0x22));
                    land(e * 1.3, zone * 0.8)
                } else {
                    e * 0.6
                }
            }
            Kind::Continent => {
                let e = 0.35 + 1.0 * big(2.5, 0x13) - 4.5 * (square - 0.8).max(0.0) + bumps + more;
                let e = self.fade_at_edges(x, z, isle(shore(e)));
                if e > 0.0 {
                    let zone = smoothstep(-0.25, 0.3, big(1.8, 0x23));
                    land(e, zone)
                } else {
                    e
                }
            }
            Kind::Mountains => {
                let valleys = 0.03 + 0.12 * big(2.0, 0x14) + 0.2 * peaks * massif * valley;
                let e = valleys + (0.3 + 0.95 * peaks) * range + bumps * 1.3;
                let e = self.mesas(x, z, e, range);
                self.cliffs(x, z, e, range * 2.0)
            }
            Kind::Hills => {
                let e = 0.12
                    + 0.22 * big(4.0, 0x15)
                    + 0.5 * fbm(x / 300.0, z / 300.0, seed ^ 0x16, 4).abs()
                    + bumps * 0.8
                    + more;
                if e > 0.0 {
                    self.mesas(x, z, e * (0.35 + 0.35 * peaks), 0.0)
                } else {
                    e
                }
            }
            Kind::Atoll => {
                // A ring of reef islands round a lagoon, low all round.
                let ring = (round - 0.55).abs();
                let reef = 0.08 - ring * 1.6 + 0.35 * big(5.0, 0x17) + more * 0.5;
                let lagoon = if round < 0.55 { -0.04 } else { -0.5 };
                let e = self.fade_at_edges(x, z, isle(shore(reef.max(lagoon))));
                if e > 0.0 { e * 0.25 + bumps * 0.1 } else { e }
            }
            Kind::Volcano => {
                let e = 0.7 - 1.3 * round + 0.5 * big(3.0, 0x18) + bumps + more;
                let e = self.fade_at_edges(x, z, isle(shore(e)));
                if e > 0.0 {
                    // One cone in the middle, with gullies down its sides and a crater.
                    let cone = (1.0 - round / 0.75).max(0.0).powf(2.0);
                    let gullies = 0.1 * cone * (ridged(x / 90.0, z / 90.0, seed ^ 0x19) - 0.4);
                    let crater = 1.0 - smoothstep(0.03, 0.07, round);
                    let lowland = land(e * 0.5, 0.2);
                    lowland * (1.0 - cone) + (0.3 + 0.6 * peaks) * (cone - 0.35 * crater) + gullies
                } else {
                    e
                }
            }
        };
        let e = self.rivers_at(x, z, e);
        if e >= 0.0 {
            // A wide beach is a flatter shore.
            let b = self.beach.clamp(0.0, 1.0) * 0.08;
            if b > 0.0 {
                e * (0.25 + 0.75 * smoothstep(0.0, b, e))
            } else {
                e
            }
        } else {
            // A shallow sea floor stays near the surface far out; a deep one drops away.
            let p = 2f32.powf((0.5 - self.sea_floor.clamp(0.0, 1.0)) * 2.4);
            -(-e).min(1.0).powf(p)
        }
    }

    /// How much mountains rise at a column, from where they should go.
    fn rise(&self, x: f32, z: f32, inland: f32, zone: f32, size: f32) -> f32 {
        let seed = self.seed;
        match self.place {
            Place::Middle => smoothstep(0.02, 0.35, inland) * zone,
            Place::Coast => {
                smoothstep(0.0, 0.06, inland)
                    * (1.0 - 0.85 * smoothstep(0.25, 0.6, inland))
                    * zone.max(0.6)
            }
            Place::Scattered => {
                let patches = fbm(x / (size * 1.3), z / (size * 1.3), seed ^ 0xb1, 3);
                smoothstep(0.02, 0.2, inland) * smoothstep(0.05, 0.45, patches)
            }
            Place::Spine => {
                let (w, l) = (self.width as f32, self.length as f32);
                let side = w.max(l);
                let angle = hash(5, 6, seed ^ 0x5b) * std::f32::consts::PI;
                let (dx, dz) = (angle.cos(), angle.sin());
                let (rx, rz) = (x - w / 2.0, z - l / 2.0);
                let along = (rx * dx + rz * dz) / side;
                let across = (-rx * dz + rz * dx) / side;
                let wave = 0.1 * (along * 7.0 + hash(7, 8, seed) * 6.0).sin()
                    + 0.04 * fbm(along * 6.0, 0.5, seed ^ 0x5c, 3);
                let d = (across - wave).abs();
                smoothstep(0.02, 0.2, inland) * (1.0 - smoothstep(0.04, 0.17, d))
            }
        }
    }

    /// Flat-topped hills with cliff sides on the land outside the mountains.
    fn mesas(&self, x: f32, z: f32, e: f32, rise: f32) -> f32 {
        let amount = self.plateaus.clamp(0.0, 1.0);
        if amount <= 0.0 || e <= 0.03 {
            return e;
        }
        let mask = smoothstep(-0.15, 0.25, fbm(x / 700.0, z / 700.0, self.seed ^ 0xc5, 3))
            * (1.0 - rise.min(1.0));
        // Raise blocks of land, then cut the heights into flat tops with steep sides.
        let blocks = smoothstep(-0.05, 0.35, fbm(x / 260.0, z / 260.0, self.seed ^ 0xc6, 4));
        let e = e + amount * mask * 0.3 * blocks;
        let step = 0.06;
        let t = e / step;
        let stepped = (t.floor() + smoothstep(0.6, 0.9, t.fract())) * step;
        e + (stepped - e) * (0.4 + 0.6 * amount) * mask
    }

    /// Rivers: winding channels cut down to the sea through the land, in shallow valleys.
    fn rivers_at(&self, x: f32, z: f32, e: f32) -> f32 {
        let amount = self.rivers.clamp(0.0, 1.0);
        if amount <= 0.0 || e <= 0.0 {
            return e;
        }
        let seed = self.seed ^ 0xe1;
        let scale = 1600.0 + (380.0 - 1600.0) * amount;
        let (wx, wz) = (
            x + 0.3 * scale * fbm(x / scale * 2.0, z / scale * 2.0, seed ^ 1, 3),
            z + 0.3 * scale * fbm(x / scale * 2.0, z / scale * 2.0, seed ^ 2, 3),
        );
        let n = fbm(wx / scale, wz / scale, seed, 3).abs();
        let width = 4.0 + 14.0 * self.river_width.clamp(0.0, 1.0);
        let w = width / scale * 0.9;
        // The channel, cut a little under the sea, and the low valley round it.
        let bed = -0.02;
        // Through high land the banks widen, so the river runs in a valley rather than a
        // narrow slot with sheer walls.
        let channel = smoothstep(w * 0.5, w * (1.6 + 6.0 * e.min(1.0)), n);
        let valley = 0.55 + 0.45 * smoothstep(w, w * 7.0, n);
        bed + (e * valley - bed) * channel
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
        self.rows_with_water(first, count).0
    }

    /// Like [`Landscape::rows`], with the y of each column's lake water above the sea, or
    /// `None` where there is none.
    pub fn rows_with_water(&self, first: usize, count: usize) -> (Vec<f32>, Vec<Option<i32>>) {
        let plan = self.plan();
        let w = self.width;
        (0..w * count)
            .into_par_iter()
            .map(|i| plan.sample((i % w) as f32 + 0.5, (first + i / w) as f32 + 0.5))
            .unzip()
    }

    /// The heights on a grid at most `size` cells across, for a quick look: each cell is
    /// the height at its middle column. Gives the grid's width, length and heights.
    pub fn preview(&self, size: usize) -> (usize, usize, Vec<f32>) {
        let (pw, pl, heights, _) = self.preview_with_water(size);
        (pw, pl, heights)
    }

    /// Like [`Landscape::preview`], with the y of lake water in each cell, NaN where there
    /// is none.
    pub fn preview_with_water(&self, size: usize) -> (usize, usize, Vec<f32>, Vec<f32>) {
        let plan = self.plan();
        let step = (self.width.max(self.length) as f32 / size.max(1) as f32).max(1.0);
        let pw = ((self.width as f32 / step).round() as usize).max(1);
        let pl = ((self.length as f32 / step).round() as usize).max(1);
        let (heights, water) = (0..pw * pl)
            .into_par_iter()
            .map(|i| {
                let x = ((i % pw) as f32 + 0.5) * self.width as f32 / pw as f32;
                let z = ((i / pw) as f32 + 0.5) * self.length as f32 / pl as f32;
                let (h, w) = plan.sample(x, z);
                (h, w.map_or(f32::NAN, |w| w as f32))
            })
            .unzip();
        (pw, pl, heights, water)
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

/// Patches for painting, such as where forests grow: about -1 to 1, changing over
/// `scale` blocks.
pub fn patches(x: f32, z: f32, scale: f32, seed: u32) -> f32 {
    fbm(x / scale, z / scale, seed, 3)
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
        let plan = l.plan();
        let step = (l.width / 160).max(1);
        let (mut slopes, mut high) = (Vec::new(), 0);
        for z in (2..l.length - 2).step_by(step) {
            for x in (2..l.width - 2).step_by(step) {
                let (fx, fz) = (x as f32 + 0.5, z as f32 + 0.5);
                let y = plan.height(fx, fz);
                if y < 110.0 {
                    continue;
                }
                let gx = (plan.height(fx + 1.0, fz) - plan.height(fx - 1.0, fz)) / 2.0;
                let gz = (plan.height(fx, fz + 1.0) - plan.height(fx, fz - 1.0)) / 2.0;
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
