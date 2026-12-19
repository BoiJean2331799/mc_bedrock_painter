//! Map pictures for the app: one RGBA image per tile, coloured by height and shaded as if
//! lit from the north-west, so slopes stand out. Water is blue, darker where deeper; land
//! goes from sand through green and brown to grey rock and white snow.

use terrain::caves::Cave;
use terrain::paint::{BIOMES, Feature};

use crate::paint::{BIOME_LAYER, TERRAIN_LAYER};
use crate::tile::{TILE, split};
use crate::{LayerId, Project, Result};

/// Colours of land, by height above the sea, as (blocks above sea level, r, g, b).
const LAND: [(f32, [f32; 3]); 5] = [
    (0.0, [219.0, 207.0, 157.0]),
    (3.0, [104.0, 160.0, 72.0]),
    (30.0, [72.0, 124.0, 52.0]),
    (55.0, [128.0, 112.0, 90.0]),
    (80.0, [150.0, 150.0, 150.0]),
];

/// Which painted layers stand out on the map while their tool is picked: the rest of the
/// map turns grey and the painted areas show in a strong colour with a light edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Highlight {
    #[default]
    None,
    /// Trees, grass and flowers, and your own trees.
    Trees,
    /// Scattered objects and patches, and your own objects.
    Scatter,
    Caves,
    Resources,
}

impl Highlight {
    /// From the paint tool's name: "trees", "scatter", "caves" or "resources"; anything
    /// else is none.
    pub fn from_tool(name: &str) -> Highlight {
        match name {
            "trees" => Highlight::Trees,
            "scatter" => Highlight::Scatter,
            "caves" => Highlight::Caves,
            "resources" => Highlight::Resources,
            _ => Highlight::None,
        }
    }

    fn colour(self) -> [f32; 3] {
        match self {
            Highlight::Trees => [40.0, 215.0, 75.0],
            Highlight::Scatter => [255.0, 140.0, 30.0],
            Highlight::Caves => [205.0, 70.0, 235.0],
            Highlight::Resources | Highlight::None => [255.0, 205.0, 30.0],
        }
    }
}

/// The colour as grey, keeping how light it is.
fn grey(c: [f32; 3]) -> [f32; 3] {
    let l = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
    [l, l, l]
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// The colour of a column before shading.
pub fn colour(height: f32, sea_level: f32, snow_line: f32) -> [f32; 3] {
    if height < sea_level {
        let depth = ((sea_level - height) / 30.0).min(1.0);
        return lerp([64.0, 140.0, 214.0], [18.0, 44.0, 110.0], depth);
    }
    if height >= snow_line {
        return [240.0, 244.0, 248.0];
    }
    let above = height - sea_level;
    for pair in LAND.windows(2) {
        let ((h0, c0), (h1, c1)) = (pair[0], pair[1]);
        if above < h1 {
            return lerp(c0, c1, (above - h0) / (h1 - h0));
        }
    }
    LAND[LAND.len() - 1].1
}

impl Project {
    /// The tile's picture: (128 >> `lod`) pixels a side, RGBA, row by row. Each pixel shows
    /// one column out of every 2^`lod`, so far-out zoom levels stay quick. Columns without
    /// ground are see-through. Painted ground types show in their own colour and trees as
    /// dark crowns; with `biomes`, painted biomes are tinted in, and `highlight` makes one kind
    /// of paint stand out. `None` when there is no tile.
    pub fn tile_image(
        &mut self,
        key: (i32, i32),
        lod: u32,
        biomes: bool,
        highlight: Highlight,
    ) -> Result<Option<Vec<u8>>> {
        if self.tile(key)?.is_none() {
            return Ok(None);
        }
        let lod = lod.min(7);
        let step = 1i32 << lod;
        let size = TILE >> lod;
        let sea = self.settings.sea_level as f32;
        let snow = self.snow_line() as f32;
        let (bx, bz) = (key.0 * TILE as i32, key.1 * TILE as i32);

        // Heights with one sample of border on each side, for shading across tile edges.
        let n = size + 2;
        let mut heights = vec![None; n * n];
        for sz in 0..n {
            for sx in 0..n {
                let x = bx + (sx as i32 - 1) * step;
                let z = bz + (sz as i32 - 1) * step;
                let (k, (lx, lz)) = split(x, z);
                heights[sz * n + sx] = if k == key {
                    self.tile(key)?.and_then(|t| t.height(lx, lz))
                } else {
                    self.height(x, z)?
                };
            }
        }

        // Painted layers, sampled like the heights (without the border).
        let sample = |p: &mut Self, id: Option<LayerId>| -> Result<Option<Vec<u8>>> {
            let Some(id) = id else { return Ok(None) };
            let mut v = vec![0u8; size * size];
            for pz in 0..size {
                for px in 0..size {
                    let (x, z) = (bx + px as i32 * step, bz + pz as i32 * step);
                    v[pz * size + px] = p.layer(x, z, id)?;
                }
            }
            Ok(Some(v))
        };
        let terrain = sample(self, self.layer_id(TERRAIN_LAYER))?;
        let biome = if biomes {
            sample(self, self.layer_id(BIOME_LAYER))?
        } else {
            None
        };
        let plants = sample(self, self.layer_id(Feature::Plants.name()))?;
        let resources = sample(self, self.layer_id(crate::paint::RESOURCES_LAYER))?;
        let lakes = sample(self, self.layer_id(crate::paint::LAKE_LAYER))?;
        let mut caves = Vec::new();
        for c in Cave::ALL {
            if let Some(v) = sample(self, self.layer_id(c.name()))? {
                caves.push((c, v));
            }
        }
        // Scattered objects tint the ground by how thickly they are painted; close up, the
        // columns where an export puts one show in its colour.
        let mut scatter = vec![None::<(Feature, u8, bool)>; size * size];
        for f in Feature::SCATTER {
            let Some(id) = self.layer_id(f.name()) else {
                continue;
            };
            for pz in 0..size {
                for px in 0..size {
                    let (x, z) = (bx + px as i32 * step, bz + pz as i32 * step);
                    let d = self.layer(x, z, id)?;
                    let j = pz * size + px;
                    if d == 0 || scatter[j].is_some_and(|(_, best, _)| best >= d) {
                        continue;
                    }
                    let exact = lod == 0 && terrain::paint::scatter_at(f, x, z, d);
                    scatter[j] = Some((f, d, exact));
                }
            }
        }
        // Your own trees and objects, the same way: a tint by density, and close up the
        // exact columns an export puts one on.
        let own_sets: Vec<(crate::ObjectSet, LayerId)> = self
            .object_layers()
            .into_iter()
            .map(|(s, id)| (s.clone(), id))
            .collect();
        let mut own = vec![None::<([u8; 3], u8, bool)>; size * size];
        for (set, id) in &own_sets {
            let placeable = set.variants.iter().any(|v| v.chance > 0.0);
            for pz in 0..size {
                for px in 0..size {
                    let (x, z) = (bx + px as i32 * step, bz + pz as i32 * step);
                    let d = self.layer(x, z, *id)?;
                    let j = pz * size + px;
                    if d == 0 || own[j].is_some_and(|(_, best, _)| best >= d) {
                        continue;
                    }
                    let exact = lod == 0 && placeable && set.starts_at(x, z, d);
                    own[j] = Some((set.colour(), d, exact));
                }
            }
        }
        let tree_layers: Vec<(Feature, LayerId)> = Feature::ALL
            .into_iter()
            .filter(|f| f.is_tree())
            .filter_map(|f| self.layer_id(f.name()).map(|id| (f, id)))
            .collect();
        // Close up, each tree an export grows shows as a crown; further out, tree layers
        // tint the ground by how thickly they are painted.
        let mut crowns = vec![None::<(Feature, bool)>; size * size];
        if !tree_layers.is_empty() {
            if lod == 0 {
                let reach = 2;
                for z in bz - reach..bz + TILE as i32 + reach {
                    for x in bx - reach..bx + TILE as i32 + reach {
                        for &(f, id) in &tree_layers {
                            if !terrain::paint::tree_at(f, x, z, self.layer(x, z, id)?) {
                                continue;
                            }
                            let r = if f == Feature::DarkOak || f == Feature::Cherry {
                                2
                            } else {
                                1
                            };
                            for dz in -r..=r {
                                for dx in -r..=r {
                                    if dx * dx + dz * dz > r * r + 1 {
                                        continue;
                                    }
                                    let (px, pz) = (x + dx - bx, z + dz - bz);
                                    if (0..TILE as i32).contains(&px)
                                        && (0..TILE as i32).contains(&pz)
                                    {
                                        crowns[pz as usize * size + px as usize] =
                                            Some((f, dx == 0 && dz == 0));
                                    }
                                }
                            }
                            break;
                        }
                    }
                }
            } else {
                for pz in 0..size {
                    for px in 0..size {
                        let (x, z) = (bx + px as i32 * step, bz + pz as i32 * step);
                        let mut best = (0u8, Feature::Oak);
                        for &(f, id) in &tree_layers {
                            let d = self.layer(x, z, id)?;
                            if d > best.0 {
                                best = (d, f);
                            }
                        }
                        if best.0 > 0 {
                            crowns[pz * size + px] = Some((best.1, best.0 >= 128));
                        }
                    }
                }
            }
        }

        // How thickly the highlighted kind is painted at each pixel, and in which colour.
        let mut focus = vec![0u8; size * size];
        let mut focus_colour = vec![highlight.colour(); size * size];
        match highlight {
            Highlight::None => {}
            Highlight::Trees => {
                let mut ids: Vec<LayerId> = tree_layers.iter().map(|&(_, id)| id).collect();
                ids.extend(self.layer_id(Feature::Plants.name()));
                ids.extend(
                    own_sets
                        .iter()
                        .filter(|(s, _)| s.kind == crate::ObjectKind::Tree)
                        .map(|&(_, id)| id),
                );
                for id in ids {
                    if let Some(v) = sample(self, Some(id))? {
                        for (f, d) in focus.iter_mut().zip(v) {
                            *f = (*f).max(d);
                        }
                    }
                }
            }
            Highlight::Scatter => {
                for (f, s) in focus.iter_mut().zip(&scatter) {
                    *f = s.map_or(0, |(_, d, _)| d);
                }
                for (set, id) in &own_sets {
                    if set.kind == crate::ObjectKind::Scatter
                        && let Some(v) = sample(self, Some(*id))?
                    {
                        for (f, d) in focus.iter_mut().zip(v) {
                            *f = (*f).max(d);
                        }
                    }
                }
            }
            Highlight::Caves => {
                for (_, v) in &caves {
                    for (f, &d) in focus.iter_mut().zip(v) {
                        *f = (*f).max(d);
                    }
                }
            }
            Highlight::Resources => {
                if let Some(r) = &resources {
                    let normal = terrain::resources::NORMAL as f32;
                    for ((f, fc), &v) in focus.iter_mut().zip(&mut focus_colour).zip(r) {
                        if v == 0 {
                            continue;
                        }
                        let off = (v as f32 - normal) / (normal - 1.0);
                        *f = (off.abs().min(1.0) * 255.0).round() as u8;
                        if off < 0.0 {
                            *fc = [110.0, 70.0, 210.0];
                        }
                    }
                }
            }
        }
        let focused = highlight != Highlight::None;
        // Close up, the exact trees and objects keep their own colour over the highlight.
        let mut marked = vec![false; size * size];

        let mut out = vec![0u8; size * size * 4];
        for pz in 0..size {
            for px in 0..size {
                let at = |dx: isize, dz: isize| {
                    heights[(pz as isize + 1 + dz) as usize * n + (px as isize + 1 + dx) as usize]
                };
                let Some(h) = at(0, 0) else { continue };
                // Light from the north-west: ground rising towards it is darker.
                let nw = at(-1, -1).unwrap_or(h);
                let se = at(1, 1).unwrap_or(h);
                let slope = (se - nw) / (2.0 * step as f32);
                let j = pz * size + px;
                // Lakes above the sea show as water at their own level.
                let sea = match lakes.as_ref().map_or(0, |l| l[j]) {
                    0 => sea,
                    v => sea.max((terrain::generate::LAKE_BASE + i32::from(v)) as f32),
                };
                let shade = if h < sea {
                    1.0
                } else {
                    (1.0 + slope * 0.9).clamp(0.45, 1.35)
                };
                let mut c = colour(h, sea, snow);
                let painted = terrain.as_ref().map_or(0, |t| t[j]);
                if let Some(own) = self.ground_colour(painted) {
                    let own = own.map(f32::from);
                    // Under water the painted ground shows through the water's colour.
                    c = if h < sea { lerp(c, own, 0.35) } else { own };
                }
                // With a highlight, the rest of the map turns mostly grey.
                if focused {
                    c = lerp(grey(c), c, 0.45);
                }
                if let Some(p) = plants
                    .as_ref()
                    .map(|p| p[j])
                    .filter(|&p| p > 0 && h >= sea && !focused)
                {
                    c = lerp(
                        c,
                        Feature::Plants.colour().map(f32::from),
                        p as f32 / 255.0 * 0.35,
                    );
                }
                if let Some((f, d, exact)) = scatter[j].filter(|_| h >= sea) {
                    let own = f.colour().map(f32::from);
                    if exact {
                        c = lerp(c, own, 0.9);
                        marked[j] = true;
                    } else if highlight != Highlight::Scatter {
                        c = lerp(c, own, d as f32 / 255.0 * 0.4);
                    }
                }
                if let Some((colour, d, exact)) = own[j].filter(|_| h >= sea) {
                    let colour = colour.map(f32::from);
                    if exact {
                        c = lerp(colour, [20.0, 15.0, 10.0], 0.3);
                        marked[j] = true;
                    } else if !focused {
                        c = lerp(c, colour, 0.15 + d as f32 / 255.0 * 0.4);
                    }
                }
                if let Some((f, flag)) = crowns[j]
                    && h >= sea
                {
                    let crown = f.colour().map(f32::from);
                    if lod == 0 {
                        c = if flag {
                            lerp(crown, [40.0, 30.0, 20.0], 0.4)
                        } else {
                            crown
                        };
                        marked[j] = true;
                    } else if highlight != Highlight::Trees {
                        c = lerp(c, crown, if flag { 0.7 } else { 0.4 });
                    }
                }
                // Caves show as a dark tint of their own colour, in a diagonal hatch so
                // they read as under the ground; the most painted kind wins.
                if let Some((cave, amount)) = caves
                    .iter()
                    .map(|(k, v)| (*k, v[j]))
                    .max_by_key(|&(_, a)| a)
                    .filter(|&(_, a)| a > 0 && highlight != Highlight::Caves)
                {
                    let (wx, wz) = (bx + px as i32 * step, bz + pz as i32 * step);
                    let stripe = (wx + wz).rem_euclid(6 * step) < 3 * step;
                    let k = amount as f32 / 255.0 * if stripe { 0.65 } else { 0.3 };
                    c = lerp(c, cave.colour().map(f32::from), k);
                }
                if let Some(b) = biome
                    .as_ref()
                    .map(|b| b[j] as usize)
                    .and_then(|b| b.checked_sub(1))
                    .and_then(|b| BIOMES.get(b))
                {
                    c = lerp(c, b.colour.map(f32::from), 0.55);
                }
                // Painted resources tint the ground: gold where there are more, dark where
                // there are fewer, stronger the further from the map's own amount.
                if let Some(v) = resources
                    .as_ref()
                    .map(|r| r[j])
                    .filter(|&v| v > 0 && highlight != Highlight::Resources)
                {
                    let normal = terrain::resources::NORMAL as f32;
                    let off = (v as f32 - normal) / (normal - 1.0);
                    if off != 0.0 {
                        let colour = if off > 0.0 {
                            [255.0, 205.0, 40.0]
                        } else {
                            [35.0, 32.0, 45.0]
                        };
                        c = lerp(c, colour, 0.25 + 0.4 * off.abs().min(1.0));
                    }
                }
                // The highlighted kind: strong where it is thick, with a light edge round
                // what is painted so even thin paint shows.
                let amount = focus[j];
                if amount > 0 && !marked[j] {
                    let edge = [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dz)| {
                        let (x, z) = (px as i32 + dx, pz as i32 + dz);
                        (0..size as i32).contains(&x)
                            && (0..size as i32).contains(&z)
                            && focus[z as usize * size + x as usize] == 0
                    });
                    c = if edge {
                        [255.0, 255.0, 240.0]
                    } else {
                        let mut k = 0.45 + 0.5 * amount as f32 / 255.0;
                        if highlight == Highlight::Caves {
                            // Caves keep their stripes, so they read as under the ground.
                            let (wx, wz) = (bx + px as i32 * step, bz + pz as i32 * step);
                            if (wx + wz).rem_euclid(6 * step) >= 3 * step {
                                k *= 0.7;
                            }
                        }
                        lerp(c, focus_colour[j], k)
                    };
                }
                let i = j * 4;
                for ch in 0..3 {
                    out[i + ch] = (c[ch] * shade).clamp(0.0, 255.0) as u8;
                }
                out[i + 3] = 255;
            }
        }
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn colours_follow_height() {
        let water = colour(50.0, 62.0, 120.0);
        assert!(water[2] > water[0], "water is blue");
        let deep = colour(20.0, 62.0, 120.0);
        assert!(deep[2] < water[2], "deeper water is darker");
        assert_eq!(colour(130.0, 62.0, 120.0), [240.0, 244.0, 248.0]);
        let grass = colour(70.0, 62.0, 120.0);
        assert!(
            grass[1] > grass[0] && grass[1] > grass[2],
            "low land is green"
        );
    }

    #[test]
    fn tile_images_have_the_right_size_and_see_through_void() {
        let mut p = Project::new(Settings::default());
        for x in 0..64 {
            for z in 0..128 {
                p.set_height(x, z, Some(70.0 + x as f32 * 0.1)).unwrap();
            }
        }
        assert!(
            p.tile_image((5, 5), 0, false, Highlight::None)
                .unwrap()
                .is_none()
        );
        let full = p
            .tile_image((0, 0), 0, false, Highlight::None)
            .unwrap()
            .unwrap();
        assert_eq!(full.len(), 128 * 128 * 4);
        assert_eq!(full[3], 255, "ground is solid");
        assert_eq!(full[(100 * 4) + 3], 0, "void is see-through");
        let small = p
            .tile_image((0, 0), 2, false, Highlight::None)
            .unwrap()
            .unwrap();
        assert_eq!(small.len(), 32 * 32 * 4);
    }

    #[test]
    fn the_picked_tool_s_paint_stands_out_and_the_rest_turns_grey() {
        let mut p = Project::new(Settings::default());
        for x in 0..128 {
            for z in 0..128 {
                p.set_height(x, z, Some(75.0)).unwrap();
            }
        }
        let caves = p.add_layer(Cave::Caverns.name());
        for x in 40..90 {
            for z in 40..90 {
                p.set_layer(x, z, caves, 60).unwrap();
            }
        }
        let px = |img: &[u8], x: usize, z: usize| {
            let i = (z * 128 + x) * 4;
            [img[i] as i32, img[i + 1] as i32, img[i + 2] as i32]
        };
        let spread = |c: [i32; 3]| c.iter().max().unwrap() - c.iter().min().unwrap();
        let plain = p
            .tile_image((0, 0), 0, false, Highlight::None)
            .unwrap()
            .unwrap();
        let lit = p
            .tile_image((0, 0), 1, false, Highlight::Caves)
            .unwrap()
            .unwrap();
        let lit0 = p
            .tile_image((0, 0), 0, false, Highlight::Caves)
            .unwrap()
            .unwrap();
        // Outside the paint, the map is greyer than usual.
        assert!(spread(px(&lit0, 10, 10)) < spread(px(&plain, 10, 10)));
        // Even thin paint shows strongly, in purple, and its edge is light.
        let inside = px(&lit0, 64, 64);
        assert!(
            inside[0] > inside[1] + 40 && inside[2] > inside[1] + 40,
            "{inside:?}"
        );
        assert!(
            px(&lit0, 40, 64).iter().all(|&v| v > 220),
            "{:?}",
            px(&lit0, 40, 64)
        );
        assert_eq!(lit.len(), 64 * 64 * 4);
    }

    #[test]
    fn painted_ground_trees_and_biomes_show() {
        use crate::{Paint, PaintDab};
        let mut p = Project::new(Settings::default());
        for x in 0..128 {
            for z in 0..128 {
                p.set_height(x, z, Some(70.0)).unwrap();
            }
        }
        let dab = |paint, x: f32| PaintDab {
            paint,
            x,
            z: 64.0,
            radius: 20.0,
            strength: 1.0,
            density: 1.0,
            erase: false,
        };
        p.apply_paint_dab(&dab(Paint::Terrain(8), 30.0)).unwrap();
        for _ in 0..5 {
            p.apply_paint_dab(&dab(Paint::Feature(Feature::Spruce), 90.0))
                .unwrap();
        }
        p.apply_paint_dab(&dab(Paint::Biome(18), 30.0)).unwrap();
        let img = p
            .tile_image((0, 0), 0, false, Highlight::None)
            .unwrap()
            .unwrap();
        let px = |img: &[u8], x: usize, z: usize| {
            [
                img[(z * 128 + x) * 4],
                img[(z * 128 + x) * 4 + 1],
                img[(z * 128 + x) * 4 + 2],
            ]
        };
        assert_eq!(
            px(&img, 30, 64),
            [219, 207, 157],
            "painted sand on flat ground"
        );
        let crown = Feature::Spruce.colour();
        let crowns = (50..128)
            .flat_map(|z| (70..110).map(move |x| (x, z)))
            .filter(|&(x, z)| px(&img, x, z) == crown)
            .count();
        let trees = p.trees_in(0, 0, 128, 128).unwrap().len();
        assert!(
            trees > 5 && crowns >= trees * 3,
            "{trees} trees, {crowns} crown pixels"
        );
        let tinted = p
            .tile_image((0, 0), 0, true, Highlight::None)
            .unwrap()
            .unwrap();
        assert_ne!(px(&tinted, 30, 64), px(&img, 30, 64), "biome tint");
        assert_eq!(px(&tinted, 5, 5), px(&img, 5, 5), "no biome painted there");
    }
}
