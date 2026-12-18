//! Structures in a project: `.mcstructure` files kept inside the project, and the places
//! they stand on the map.
//!
//! - A [`Placement`] says which structure, where its middle stands, how it is turned and
//!   mirrored, and how it meets the ground ([`Ground`]).
//! - The structure's bottom sits one block above the average ground under it, less
//!   `sink` blocks, so it follows the ground when the ground is painted again later.
//! - Trees and plants don't grow under a structure or within 2 blocks of it.
//! - On export each structure is written over the finished terrain: its blocks, the water
//!   inside waterlogged blocks, and chest and sign contents. Structure void leaves the
//!   ground as it is; air clears it unless [`Placement::clear`] is off.

use bedrock::nbt::Tag;
use bedrock::{Block, Structure, World};
use serde::{Deserialize, Serialize};
use terrain::Grid;

use crate::{Error, Project, Result};

/// How a structure meets the ground under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ground {
    /// Ground is added under the structure where the ground falls away, so it never floats.
    #[default]
    Fill,
    /// The map is levelled under the structure and blended into the ground around it.
    /// This changes the map's heights when the structure is placed or moved.
    Flatten,
    /// The structure is written as it is; it may float or sink into hills.
    AsIs,
}

/// One structure standing on the map.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    /// Set by the project when the structure is placed.
    #[serde(default)]
    pub id: u32,
    /// The structure's name in the project.
    pub structure: String,
    /// The middle of the structure, seen from above.
    pub x: i32,
    pub z: i32,
    /// Quarter turns clockwise, seen from above, 0 to 3.
    #[serde(default)]
    pub turn: u8,
    /// Mirrored east to west, before turning.
    #[serde(default)]
    pub mirror: bool,
    #[serde(default)]
    pub ground: Ground,
    /// How many blocks it sinks into the ground, for structures saved with a layer of their
    /// own ground under them. Negative values raise it.
    #[serde(default)]
    pub sink: i32,
    /// Whether air in the structure clears the ground and water it stands in.
    #[serde(default = "yes")]
    pub clear: bool,
}

fn yes() -> bool {
    true
}

/// The rectangle a placement covers on the map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Footprint {
    pub x0: i32,
    pub z0: i32,
    pub width: i32,
    pub depth: i32,
    pub height: i32,
}

impl Footprint {
    pub fn contains(&self, x: i32, z: i32) -> bool {
        (self.x0..self.x0 + self.width).contains(&x) && (self.z0..self.z0 + self.depth).contains(&z)
    }

    /// Every column under the footprint.
    pub fn columns(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        (self.z0..self.z0 + self.depth)
            .flat_map(move |z| (self.x0..self.x0 + self.width).map(move |x| (x, z)))
    }
}

/// A structure kept in the project: the file as imported, and what it holds.
pub(crate) struct Stored {
    pub name: String,
    pub bytes: Vec<u8>,
    pub structure: Structure,
}

impl Stored {
    pub fn new(name: String, bytes: Vec<u8>) -> Result<Self> {
        let structure =
            Structure::from_bytes(&bytes).map_err(|e| Error::Format(format!("{name}: {e}")))?;
        Ok(Stored {
            name,
            bytes,
            structure,
        })
    }
}

/// What the app shows about a structure in the project.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StructureInfo {
    pub name: String,
    pub size: [i32; 3],
    pub blocks: usize,
    /// Chests, signs, banners and the like whose contents come along.
    pub block_entities: usize,
    /// Mobs and item frames saved with it, which are not written into worlds yet.
    pub entities: usize,
    /// How many times it stands on the map.
    pub placed: usize,
}

/// How far around a structure trees and plants are kept away.
pub const CLEARING: i32 = 2;
/// How many columns the ground takes to blend back from a flattened area.
pub const BLEND: i32 = 6;

/// Blocks that stay behind when a structure is saved with a structure block; they are
/// left out when it is placed.
pub(crate) fn is_left_out(block: &Block) -> bool {
    matches!(
        block.name.as_str(),
        "minecraft:structure_block" | "minecraft:structure_void"
    )
}

/// The ground level a structure stands on: the average of the ground under it, rounded.
fn level_of(heights: impl Iterator<Item = i32>) -> Option<i32> {
    let (mut sum, mut n) = (0i64, 0i64);
    for h in heights {
        sum += i64::from(h);
        n += 1;
    }
    (n > 0).then(|| ((sum as f64) / (n as f64)).round() as i32)
}

/// A smooth step from 0 to 1.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Project {
    // ---- The structures kept in the project ----

    /// Adds a `.mcstructure` file to the project and returns the name it is kept under:
    /// `name`, or `name (2)` and so on when that name is taken.
    pub fn import_structure(&mut self, name: &str, bytes: Vec<u8>) -> Result<String> {
        let base = name.trim();
        let base = if base.is_empty() { "structure" } else { base };
        let mut name = base.to_string();
        let mut n = 2;
        while self.structures.iter().any(|s| s.name == name) {
            name = format!("{base} ({n})");
            n += 1;
        }
        let stored = Stored::new(name.clone(), bytes)?;
        self.structures.push(stored);
        self.unsaved = true;
        Ok(name)
    }

    /// The structures in the project, in the order they were added.
    pub fn structures(&self) -> Vec<StructureInfo> {
        self.structures
            .iter()
            .map(|s| StructureInfo {
                name: s.name.clone(),
                size: s.structure.size,
                blocks: s.structure.solid_count(),
                block_entities: s.structure.block_entities.len(),
                entities: s.structure.entities.len(),
                placed: self
                    .placements
                    .iter()
                    .filter(|p| p.structure == s.name)
                    .count(),
            })
            .collect()
    }

    /// A structure in the project, by name.
    pub fn structure(&self, name: &str) -> Option<&Structure> {
        self.structures
            .iter()
            .find(|s| s.name == name)
            .map(|s| &s.structure)
    }

    /// Removes a structure from the project. A structure that stands on the map can't be
    /// removed until every copy of it is taken off.
    pub fn remove_structure(&mut self, name: &str) -> Result<()> {
        let placed = self
            .placements
            .iter()
            .filter(|p| p.structure == name)
            .count();
        if placed > 0 {
            return Err(Error::Format(format!(
                "{name} stands on the map {placed} time(s); remove those first"
            )));
        }
        let sets = self.sets_using(name);
        if !sets.is_empty() {
            return Err(Error::Format(format!(
                "{name} is used by {}; take it out of there first",
                sets.join(", ")
            )));
        }
        let before = self.structures.len();
        self.structures.retain(|s| s.name != name);
        if self.structures.len() == before {
            return Err(Error::Format(format!(
                "there is no structure called {name}"
            )));
        }
        self.unsaved = true;
        Ok(())
    }

    // ---- Placements ----

    pub fn placements(&self) -> &[Placement] {
        &self.placements
    }

    /// The rectangle a placement covers, or `None` if its structure is missing.
    pub fn footprint(&self, p: &Placement) -> Option<Footprint> {
        let [sx, sy, sz] = self.structure(&p.structure)?.size;
        let (width, depth) = if p.turn % 2 == 1 { (sz, sx) } else { (sx, sz) };
        Some(Footprint {
            x0: p.x - width / 2,
            z0: p.z - depth / 2,
            width,
            depth,
            height: sy,
        })
    }

    /// The ground level under a placement: the average top block, rounded.
    pub fn ground_level(&mut self, p: &Placement) -> Result<Option<i32>> {
        let Some(f) = self.footprint(p) else {
            return Ok(None);
        };
        let mut tops = Vec::with_capacity((f.width * f.depth) as usize);
        for (x, z) in f.columns() {
            if let Some(h) = self.height(x, z)? {
                tops.push(terrain::generate::to_block(terrain::generate::to_steps(h)));
            }
        }
        Ok(level_of(tops.into_iter()))
    }

    /// Puts a structure on the map as one undo step and returns its id.
    pub fn place(&mut self, mut p: Placement) -> Result<u32> {
        if self.structure(&p.structure).is_none() {
            return Err(Error::Format(format!(
                "there is no structure called {}",
                p.structure
            )));
        }
        p.turn %= 4;
        p.id = self.placements.iter().map(|q| q.id + 1).max().unwrap_or(1);
        let id = p.id;
        self.begin_edit(&format!("Place {}", p.structure));
        self.keep_placements();
        if p.ground == Ground::Flatten {
            self.flatten(&p)?;
        }
        self.placements.push(p);
        self.unsaved = true;
        self.end_edit();
        Ok(id)
    }

    /// Changes a placement (moved, turned, another ground mode) as one undo step.
    /// Flattening happens again where it now stands.
    pub fn update_placement(&mut self, mut p: Placement) -> Result<()> {
        let Some(i) = self.placements.iter().position(|q| q.id == p.id) else {
            return Err(Error::Format(
                "that structure is no longer on the map".into(),
            ));
        };
        p.turn %= 4;
        if self.placements[i] == p {
            return Ok(());
        }
        let old = &self.placements[i];
        let name = if (old.x, old.z) != (p.x, p.z) {
            "Move"
        } else if (old.turn, old.mirror) != (p.turn, p.mirror) {
            "Turn"
        } else {
            "Change"
        };
        let reflatten = p.ground == Ground::Flatten
            && (old.ground != Ground::Flatten
                || (old.x, old.z, old.turn) != (p.x, p.z, p.turn)
                || old.sink != p.sink);
        self.begin_edit(&format!("{name} {}", p.structure));
        self.keep_placements();
        if reflatten {
            self.flatten(&p)?;
        }
        self.placements[i] = p;
        self.unsaved = true;
        self.end_edit();
        Ok(())
    }

    /// Takes a structure off the map as one undo step. Flattened ground stays flat.
    pub fn remove_placement(&mut self, id: u32) -> Result<()> {
        let Some(i) = self.placements.iter().position(|q| q.id == id) else {
            return Err(Error::Format(
                "that structure is no longer on the map".into(),
            ));
        };
        let name = format!("Remove {}", self.placements[i].structure);
        self.begin_edit(&name);
        self.keep_placements();
        self.placements.remove(i);
        self.unsaved = true;
        self.end_edit();
        Ok(())
    }

    /// The placement whose footprint holds a column, the last placed first.
    pub fn placement_at(&self, x: i32, z: i32) -> Option<&Placement> {
        self.placements
            .iter()
            .rev()
            .find(|p| self.footprint(p).is_some_and(|f| f.contains(x, z)))
    }

    /// Levels the ground under a placement and blends it into the ground around.
    fn flatten(&mut self, p: &Placement) -> Result<()> {
        let Some(f) = self.footprint(p) else {
            return Ok(());
        };
        let Some(level) = self.ground_level(p)? else {
            return Ok(());
        };
        let reach = BLEND + 1;
        for z in f.z0 - reach..f.z0 + f.depth + reach {
            for x in f.x0 - reach..f.x0 + f.width + reach {
                let Some(h) = self.height(x, z)? else {
                    continue;
                };
                // Distance outside the footprint, counting diagonals as one step.
                let dx = (f.x0 - x).max(x - (f.x0 + f.width - 1)).max(0);
                let dz = (f.z0 - z).max(z - (f.z0 + f.depth - 1)).max(0);
                let d = dx.max(dz);
                let t = smooth((d as f32 - 1.0) / BLEND as f32);
                let new = level as f32 + (h - level as f32) * t;
                if (new - h).abs() > f32::EPSILON {
                    self.set_height(x, z, Some(new))?;
                }
            }
        }
        Ok(())
    }

    /// Keeps the placements as they are now in the open undo step, once per step.
    fn keep_placements(&mut self) {
        if let Some((step, _)) = self.history.open.as_mut()
            && step.placements.is_none()
        {
            step.placements = Some(self.placements.clone());
        }
    }

    /// Clears trees and plants under every structure and within [`CLEARING`] blocks of it.
    pub(crate) fn clear_under_structures(&self, grid: &mut Grid) {
        for p in &self.placements {
            let Some(f) = self.footprint(p) else {
                continue;
            };
            for z in f.z0 - CLEARING..f.z0 + f.depth + CLEARING {
                for x in f.x0 - CLEARING..f.x0 + f.width + CLEARING {
                    let Some(i) = grid.index_at(x, z) else {
                        continue;
                    };
                    for (_, values) in grid.features.iter_mut() {
                        if let Some(v) = values.get_mut(i) {
                            *v = 0;
                        }
                    }
                }
            }
        }
    }

    /// Whether a column is under a structure or close enough that nothing grows there.
    pub fn near_structure(&self, x: i32, z: i32) -> bool {
        self.placements.iter().any(|p| {
            self.footprint(p).is_some_and(|f| {
                x >= f.x0 - CLEARING
                    && x < f.x0 + f.width + CLEARING
                    && z >= f.z0 - CLEARING
                    && z < f.z0 + f.depth + CLEARING
            })
        })
    }

    /// Writes every structure into a world built from `grid`. Returns how many structures
    /// and blocks were written.
    pub(crate) fn stamp_structures(&self, world: &mut World, grid: &Grid) -> (usize, usize) {
        self.stamp_structures_in(world, grid, None)
    }

    /// Like [`Project::stamp_structures`], for one strip of an export: only blocks whose x
    /// is in `strip` are written and counted, and a structure counts in the strip that holds
    /// its first column with ground under it (in row order). `grid` must hold every column
    /// of each structure that reaches the strip (see [`Project::structure_columns`]).
    pub(crate) fn stamp_structures_in(
        &self,
        world: &mut World,
        grid: &Grid,
        strip: Option<std::ops::Range<i32>>,
    ) -> (usize, usize) {
        let (mut count, mut blocks) = (0, 0);
        for p in &self.placements {
            let Some(stored) = self.structures.iter().find(|s| s.name == p.structure) else {
                continue;
            };
            let Some(f) = self.footprint(p) else {
                continue;
            };
            if let Some(r) = &strip
                && (f.x0 >= r.end || f.x0 + f.width <= r.start)
            {
                continue;
            }
            let Some(level) = level_of(f.columns().filter_map(|(x, z)| grid.top_at(x, z))) else {
                continue;
            };
            blocks += stamp(
                world,
                &stored.structure,
                p,
                f,
                level,
                strip.clone(),
                |x, z| grid.top_at(x, z),
            );
            // The first column of the structure, in row order, that has ground under it.
            let first = f.columns().find(|&(x, z)| grid.top_at(x, z).is_some());
            if strip
                .as_ref()
                .is_none_or(|r| first.is_some_and(|(x, _)| r.contains(&x)))
            {
                count += 1;
            }
        }
        (count, blocks)
    }

    /// The x columns from `from` up to (not including) `to`, widened to hold every
    /// structure that reaches into them, so a strip's grid can place them whole.
    pub(crate) fn structure_columns(&self, from: i32, to: i32) -> (i32, i32) {
        let (mut from, mut to) = (from, to);
        for p in &self.placements {
            if let Some(f) = self.footprint(p)
                && f.x0 < to
                && f.x0 + f.width > from
            {
                from = from.min(f.x0);
                to = to.max(f.x0 + f.width);
            }
        }
        (from, to)
    }

    /// A top view of a structure as turned and mirrored: width, depth, and one RGBA pixel
    /// per column (x first), the highest block's colour, clear where nothing is there.
    pub fn structure_top(&self, name: &str, turn: u8, mirror: bool) -> Option<(i32, i32, Vec<u8>)> {
        let s = self.structure(name)?.transformed(turn, mirror);
        let [sx, sy, sz] = s.size;
        let mut out = vec![0u8; (sx * sz * 4) as usize];
        for z in 0..sz {
            for x in 0..sx {
                let top = (0..sy).rev().find_map(|y| {
                    let id = usize::try_from(s.blocks[s.index(x, y, z)]).ok()?;
                    let b = &s.palette[id];
                    (!b.is_air() && !is_left_out(b)).then_some((y, b))
                });
                let Some((y, block)) = top else {
                    continue;
                };
                let (rgb, _) = self.block_colour(block);
                // Higher blocks a little lighter, so roofs and walls read apart.
                let lift = 0.75 + 0.25 * (y + 1) as f32 / sy as f32;
                let i = ((z * sx + x) * 4) as usize;
                for c in 0..3 {
                    out[i + c] = (f32::from(rgb[c]) * lift).min(255.0) as u8;
                }
                out[i + 3] = 255;
            }
        }
        Some((sx, sz, out))
    }

    /// The blocks of every structure in an area, for the 3D view: x, y, z and the block.
    pub fn structure_blocks_in(
        &mut self,
        x0: i32,
        z0: i32,
        w: usize,
        h: usize,
    ) -> Result<Vec<(i32, i32, i32, Block)>> {
        let mut out = Vec::new();
        let placements = self.placements.clone();
        for p in &placements {
            let Some(f) = self.footprint(p) else {
                continue;
            };
            if f.x0 >= x0 + w as i32
                || f.x0 + f.width <= x0
                || f.z0 >= z0 + h as i32
                || f.z0 + f.depth <= z0
            {
                continue;
            }
            let Some(level) = self.ground_level(p)? else {
                continue;
            };
            let s = self
                .structure(&p.structure)
                .expect("footprint found it")
                .transformed(p.turn, p.mirror);
            let base = level + 1 - p.sink;
            for i in 0..s.len() {
                let Ok(id) = usize::try_from(s.blocks[i]) else {
                    continue;
                };
                let block = &s.palette[id];
                if block.is_air() || is_left_out(block) {
                    continue;
                }
                let [x, y, z] = s.position(i);
                let (wx, wz) = (f.x0 + x, f.z0 + z);
                if (x0..x0 + w as i32).contains(&wx) && (z0..z0 + h as i32).contains(&wz) {
                    out.push((wx, base + y, wz, block.clone()));
                }
            }
        }
        Ok(out)
    }
}

/// Writes one structure into a world. `ground` gives the top block of each column of the
/// terrain under it. Returns how many blocks were written.
fn stamp(
    world: &mut World,
    structure: &Structure,
    p: &Placement,
    f: Footprint,
    level: i32,
    strip: Option<std::ops::Range<i32>>,
    ground: impl Fn(i32, i32) -> Option<i32>,
) -> usize {
    let keep = |x: i32| strip.as_ref().is_none_or(|r| r.contains(&x));
    let s = structure.transformed(p.turn, p.mirror);
    let base = level + 1 - p.sink;
    // World ids for the palette; `None` leaves the world's block (void, or air that
    // doesn't clear).
    let ids: Vec<Option<u16>> = s
        .palette
        .iter()
        .map(|b| {
            if is_left_out(b) || b.is_air() {
                p.clear.then_some(0)
            } else {
                Some(world.id(b))
            }
        })
        .collect();
    let id_of = |v: i32| usize::try_from(v).ok().and_then(|i| ids[i]);
    let [sx, sy, sz] = s.size;
    let mut written = 0;

    if p.ground == Ground::Fill {
        for x in 0..sx {
            for z in 0..sz {
                // The lowest block in this column that is really there.
                let lowest = (0..sy).find(|&y| {
                    let v = s.blocks[s.index(x, y, z)];
                    v >= 0 && id_of(v).is_some_and(|id| id != 0)
                });
                let (wx, wz) = (f.x0 + x, f.z0 + z);
                if !keep(wx) {
                    continue;
                }
                let (Some(ly), Some(top)) = (lowest, ground(wx, wz)) else {
                    continue;
                };
                let under = world.get(wx, top - 1, wz);
                let fill = if under != 0 && !world.block(under).name.ends_with("water") {
                    under
                } else {
                    world.get(wx, top, wz)
                };
                if fill == 0 {
                    continue;
                }
                for y in top + 1..base + ly {
                    world.set(wx, y, wz, fill);
                    world.set_water(wx, y, wz, 0);
                }
            }
        }
    }

    for i in 0..s.len() {
        let Some(id) = id_of(s.blocks[i]) else {
            continue;
        };
        let [x, y, z] = s.position(i);
        let (wx, wy, wz) = (f.x0 + x, base + y, f.z0 + z);
        if !keep(wx) {
            continue;
        }
        world.set(wx, wy, wz, id);
        world.set_water(wx, wy, wz, id_of(s.water[i]).unwrap_or(0));
        world.remove_block_entity(wx, wy, wz);
        if id != 0 {
            written += 1;
        }
        if let Some(entity) = s.block_entities.get(&i) {
            let is_structure_block = matches!(
                Tag::Compound(entity.clone()).get("id"),
                Some(Tag::String(k)) if k == "StructureBlock"
            );
            if id != 0 && !is_structure_block {
                world.add_block_entity(wx, wy, wz, entity.clone());
            }
        }
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;
    use bedrock::blocks;

    /// A 3 x 3 x 3 hut: a stone floor and a chest on it, air above, void in one corner.
    fn hut() -> Vec<u8> {
        let mut s = Structure::new([3, 3, 3]);
        let stone = s.palette_id(&blocks::stone());
        let air = s.palette_id(&Block::air());
        let chest = s.palette_id(
            &Block::new("chest").with("minecraft:cardinal_direction", Tag::string("south")),
        );
        let save = s.palette_id(&Block::new("structure_block"));
        for x in 0..3 {
            for z in 0..3 {
                s.set(x, 0, z, stone);
                for y in 1..3 {
                    s.set(x, y, z, air);
                }
            }
        }
        s.set(1, 1, 1, chest);
        s.set(2, 2, 2, -1);
        s.set(0, 2, 0, save);
        let i = s.index(1, 1, 1);
        s.block_entities.insert(
            i,
            vec![
                ("id".into(), Tag::string("Chest")),
                ("x".into(), Tag::Int(9)),
                ("y".into(), Tag::Int(9)),
                ("z".into(), Tag::Int(9)),
            ],
        );
        s.to_bytes()
    }

    fn slope() -> Project {
        let mut p = Project::new(Settings::default());
        for z in -40..40 {
            for x in -40..40 {
                p.set_height(x, z, Some(70.0 + (x as f32) * 0.5)).unwrap();
            }
        }
        p
    }

    fn placement(name: &str, ground: Ground) -> Placement {
        Placement {
            id: 0,
            structure: name.into(),
            x: 10,
            z: 0,
            turn: 0,
            mirror: false,
            ground,
            sink: 0,
            clear: true,
        }
    }

    #[test]
    fn importing_keeps_names_apart() {
        let mut p = Project::new(Settings::default());
        assert_eq!(p.import_structure("hut", hut()).unwrap(), "hut");
        assert_eq!(p.import_structure("hut", hut()).unwrap(), "hut (2)");
        assert!(p.import_structure("bad", b"nope".to_vec()).is_err());
        let info = p.structures();
        assert_eq!(info.len(), 2);
        assert_eq!(info[0].size, [3, 3, 3]);
        assert_eq!(info[0].block_entities, 1);
    }

    #[test]
    fn place_move_and_undo() {
        let mut p = slope();
        p.import_structure("hut", hut()).unwrap();
        let id = p.place(placement("hut", Ground::Fill)).unwrap();
        assert_eq!(p.undo_name(), Some("Place hut"));
        assert_eq!(p.placements().len(), 1);
        assert!(p.remove_structure("hut").is_err(), "it is in use");
        let mut moved = p.placements()[0].clone();
        moved.x = 20;
        p.update_placement(moved).unwrap();
        assert_eq!(p.undo_name(), Some("Move hut"));
        assert_eq!(p.placement_at(20, 0).map(|q| q.id), Some(id));
        assert!(p.placement_at(10, 0).is_none());
        p.undo().unwrap();
        assert_eq!(p.placements()[0].x, 10);
        p.undo().unwrap();
        assert!(p.placements().is_empty());
        p.redo().unwrap();
        assert_eq!(p.placements().len(), 1);
        p.remove_placement(id).unwrap();
        assert!(p.placements().is_empty());
        p.remove_structure("hut").unwrap();
    }

    #[test]
    fn turned_footprints_swap_sides() {
        let mut p = Project::new(Settings::default());
        let mut s = Structure::new([5, 2, 3]);
        let stone = s.palette_id(&blocks::stone());
        s.set(0, 0, 0, stone);
        p.import_structure("long", s.to_bytes()).unwrap();
        let mut q = placement("long", Ground::AsIs);
        let f = p.footprint(&q).unwrap();
        assert_eq!((f.x0, f.z0, f.width, f.depth), (8, -1, 5, 3));
        q.turn = 1;
        let f = p.footprint(&q).unwrap();
        assert_eq!((f.width, f.depth), (3, 5));
    }

    #[test]
    fn flatten_levels_the_ground_and_blends_it() {
        let mut p = slope();
        p.import_structure("hut", hut()).unwrap();
        let q = placement("hut", Ground::Flatten);
        let level = p.ground_level(&q).unwrap().unwrap();
        p.place(q).unwrap();
        // Under the hut and one column around it: flat.
        for x in 8..=12 {
            let h = p.height(x, 0).unwrap().unwrap();
            assert_eq!(h, level as f32, "column {x}");
        }
        // Further out the slope comes back.
        let far = p.height(10 + 1 + 1 + BLEND + 1, 0).unwrap().unwrap();
        assert_eq!(far, 70.0 + 19.0 * 0.5);
        let mid = p.height(13 + BLEND / 2, 0).unwrap().unwrap();
        assert!(mid > level as f32 && mid < 70.0 + (13 + BLEND / 2) as f32 * 0.5);
        p.undo().unwrap();
        assert_eq!(p.height(12, 0).unwrap(), Some(76.0));
    }

    #[test]
    fn export_writes_structures_on_the_ground() {
        let mut p = slope();
        p.import_structure("hut", hut()).unwrap();
        let q = placement("hut", Ground::Fill);
        let level = p.ground_level(&q).unwrap().unwrap();
        p.place(q).unwrap();
        let (world, report) = p.to_world().unwrap();
        assert_eq!(report.structures, 1);
        let stone = world.existing_id(&blocks::stone()).unwrap();
        // The floor sits one above the ground level, over all 9 columns.
        for x in 9..=11 {
            for z in -1..=1 {
                assert_eq!(world.get(x, level + 1, z), stone, "floor at {x} {z}");
            }
        }
        // On the low side the ground was filled up to the floor.
        let low = world.get(9, level, -1);
        assert_ne!(low, 0, "filled under the low side");
        // Air in the hut cleared the hill on the high side; void left it.
        assert_eq!(world.get(11, level + 2, 0), 0);
        let chest = world.get(10, level + 2, 0);
        assert_eq!(world.block(chest).name, "minecraft:chest");
        let entities = world.block_entities_near(10, 0);
        assert_eq!(
            entities.len(),
            1,
            "the chest's contents, not the structure block"
        );
        let e = Tag::Compound(entities[0].clone());
        assert_eq!(e.get("x"), Some(&Tag::Int(10)));
        assert_eq!(e.get("y"), Some(&Tag::Int(level + 2)));
        // The structure block was left out.
        assert!(world.existing_id(&Block::new("structure_block")).is_none());
    }

    #[test]
    fn trees_keep_away_from_structures() {
        let mut p = slope();
        let trees = p.add_layer(terrain::paint::Feature::Oak.name());
        for z in -40..40 {
            for x in -40..40 {
                p.set_layer(x, z, trees, 255).unwrap();
            }
        }
        p.import_structure("hut", hut()).unwrap();
        p.place(placement("hut", Ground::Fill)).unwrap();
        let grid = p.grid().unwrap();
        for (x, z) in [(10, 0), (7, 0), (13, 2)] {
            let i = grid.index_at(x, z).unwrap();
            assert_eq!(grid.features[0].1[i], 0, "no trees at {x} {z}");
        }
        let i = grid.index_at(20, 0).unwrap();
        assert_eq!(grid.features[0].1[i], 255);
        assert!(p.near_structure(13, 0));
        assert!(!p.near_structure(14, 0));
    }

    #[test]
    fn saved_projects_keep_their_structures() {
        let mut p = slope();
        p.import_structure("hut", hut()).unwrap();
        let mut q = placement("hut", Ground::AsIs);
        q.turn = 3;
        q.sink = 1;
        p.place(q).unwrap();
        let file =
            std::env::temp_dir().join(format!("bpaint-structures-{}.bpaint", std::process::id()));
        p.save(&file).unwrap();
        let back = Project::open(&file).unwrap();
        assert_eq!(back.placements(), p.placements());
        assert_eq!(back.structures(), p.structures());
        assert_eq!(back.structure("hut"), p.structure("hut"));
        std::fs::remove_file(&file).unwrap();
    }
    #[test]
    fn turned_stairs_doors_and_water_come_out_right() {
        // Waterlogged stairs facing east, a door facing east, and a bed pointing south (its
        // head south of its foot, as the game saves it). Unset blocks are structure void.
        let mut s = Structure::new([2, 2, 3]);
        let stairs = s.palette_id(&Block::new("oak_stairs").with("weirdo_direction", Tag::Int(0)));
        let water = s.palette_id(&blocks::water());
        let door = |upper: i8| {
            Block::new("wooden_door")
                .with("direction", Tag::Int(0))
                .with("door_hinge_bit", Tag::Byte(0))
                .with("upper_block_bit", Tag::Byte(upper))
        };
        let lower = s.palette_id(&door(0));
        let upper = s.palette_id(&door(1));
        let bed = |head: i8| {
            Block::new("bed")
                .with("direction", Tag::Int(0))
                .with("head_piece_bit", Tag::Byte(head))
        };
        let foot = s.palette_id(&bed(0));
        let head = s.palette_id(&bed(1));
        s.set(0, 0, 0, stairs);
        let i = s.index(0, 0, 0);
        s.water[i] = water;
        s.set(1, 0, 0, lower);
        s.set(1, 1, 0, upper);
        s.set(0, 0, 1, foot);
        s.set(0, 0, 2, head);
        let mut p = slope();
        p.import_structure("bits", s.to_bytes()).unwrap();
        let mut q = placement("bits", Ground::AsIs);
        q.turn = 1;
        p.place(q).unwrap();
        let (world, _) = p.to_world().unwrap();
        let mut found = std::collections::HashMap::new();
        for x in 0..20 {
            for z in -10..10 {
                for y in 60..100 {
                    let b = world.block(world.get(x, y, z));
                    let key = match b.name.as_str() {
                        "minecraft:oak_stairs" => "stairs",
                        "minecraft:wooden_door" => "door",
                        "minecraft:bed" => "bed",
                        _ => continue,
                    };
                    found.entry(key).or_insert_with(Vec::new).push((
                        (x, y, z),
                        b.clone(),
                        world.get_water(x, y, z),
                    ));
                }
            }
        }
        let state = |b: &Block, k: &str| Tag::Compound(b.states.clone()).get(k).cloned();
        // A quarter turn clockwise: east becomes south.
        let (_, st, wet) = &found["stairs"][0];
        assert_eq!(
            state(st, "weirdo_direction"),
            Some(Tag::Int(2)),
            "stairs face south"
        );
        assert_ne!(*wet, 0, "the stairs keep their water");
        assert_eq!(world.block(*wet).name, "minecraft:water");
        let doors = &found["door"];
        assert_eq!(doors.len(), 2);
        assert!(
            doors
                .iter()
                .all(|d| state(&d.1, "direction") == Some(Tag::Int(1)))
        );
        assert_eq!(doors[0].0.0, doors[1].0.0, "both door halves in one column");
        assert_eq!(doors[0].0.2, doors[1].0.2);
        // The bed now points west: its head is west of its foot.
        let beds = &found["bed"];
        assert_eq!(beds.len(), 2);
        let foot = beds
            .iter()
            .find(|b| state(&b.1, "head_piece_bit") == Some(Tag::Byte(0)))
            .unwrap();
        let head = beds
            .iter()
            .find(|b| state(&b.1, "head_piece_bit") == Some(Tag::Byte(1)))
            .unwrap();
        assert_eq!(
            state(&foot.1, "direction"),
            Some(Tag::Int(1)),
            "bed faces west"
        );
        assert_eq!(head.0.0, foot.0.0 - 1, "head just west of the foot");
        assert_eq!(head.0.2, foot.0.2);
    }
}
