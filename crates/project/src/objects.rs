//! Your own trees and scattered objects: sets of imported structures painted like the
//! built-in trees and stones.
//!
//! A set holds one or more variants, each a structure in the project with a pick chance.
//! It is painted with a density on a layer of its own ("Objects N"). When the world is
//! exported, a column starts an object where the paint says so, the same way trees do;
//! which variant it gets, and how it is turned, comes from the column, so the same
//! project always gives the same world.

use std::collections::HashMap;

use bedrock::{Structure, World};
use serde::{Deserialize, Serialize};
use terrain::Grid;
use terrain::paint::hash01;

use crate::structures::is_left_out;
use crate::{Error, LayerId, Project, Result};

/// Whether a set is painted with the Trees tool or the Scatter tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ObjectKind {
    Tree,
    Scatter,
}

/// One structure a set can place, and how often it is picked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Variant {
    /// The structure's name in the project.
    pub structure: String,
    /// How often this one is picked, 0 to 1, against the other variants' chances.
    pub chance: f32,
}

/// A set of your own trees or objects.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectSet {
    /// Never reused, so the painted layer keeps its set.
    pub id: u32,
    pub name: String,
    pub kind: ObjectKind,
    pub variants: Vec<Variant>,
    /// How many there are where the set is painted at full density, 0 to 1: at 1, one
    /// column in [`ONE_IN`] starts one.
    pub amount: f32,
    /// Turn each one a random quarter turn, and mirror some.
    pub random_turn: bool,
    /// Blocks each one sinks into the ground.
    pub sink: i32,
}

/// At full amount and full density, one column in this many starts an object.
pub const ONE_IN: f32 = 12.0;

/// The most blocks a variant's bottom is stretched down to meet the ground on a slope.
const MOST_STRETCH: i32 = 8;

impl ObjectSet {
    pub fn layer_name(&self) -> String {
        layer_name(self.id)
    }

    /// The share of columns that start one where the set is painted at full density.
    pub fn chance(&self) -> f32 {
        self.amount.clamp(0.0, 1.0) / ONE_IN
    }

    /// How the set shows on the map.
    pub fn colour(&self) -> [u8; 3] {
        match self.kind {
            ObjectKind::Tree => [28, 92, 40],
            ObjectKind::Scatter => [150, 140, 125],
        }
    }

    fn salt(&self) -> u64 {
        0x0b1e_c700 + u64::from(self.id) * 8
    }

    /// Whether one of the set starts at a column painted with `density`.
    pub fn starts_at(&self, x: i32, z: i32, density: u8) -> bool {
        density > 0 && hash01(x, z, self.salt()) < f32::from(density) / 255.0 * self.chance()
    }

    /// The variant an object at a column gets, by the variants' chances.
    pub fn variant_at(&self, x: i32, z: i32) -> Option<usize> {
        let total: f32 = self.variants.iter().map(|v| v.chance.max(0.0)).sum();
        if total <= 0.0 {
            return None;
        }
        let mut pick = hash01(x, z, self.salt() + 1) * total;
        for (i, v) in self.variants.iter().enumerate() {
            let c = v.chance.max(0.0);
            if c > 0.0 && pick < c {
                return Some(i);
            }
            pick -= c;
        }
        self.variants.iter().rposition(|v| v.chance > 0.0)
    }

    /// The quarter turns and mirroring of an object at a column.
    pub fn turn_at(&self, x: i32, z: i32) -> (u8, bool) {
        if !self.random_turn {
            return (0, false);
        }
        let turn = (hash01(x, z, self.salt() + 2) * 4.0) as u8 % 4;
        (turn, hash01(x, z, self.salt() + 3) < 0.5)
    }
}

/// The layer a set is painted on.
pub fn layer_name(id: u32) -> String {
    format!("Objects {id}")
}

/// One object an export places: the column it stands on and what it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Root {
    pub x: i32,
    pub z: i32,
    set: usize,
    variant: usize,
    turn: u8,
    mirror: bool,
}

impl Project {
    pub fn object_sets(&self) -> &[ObjectSet] {
        &self.objects
    }

    pub fn object_set(&self, id: u32) -> Option<&ObjectSet> {
        self.objects.iter().find(|s| s.id == id)
    }

    /// Makes a new, empty set and gives its id.
    pub fn add_object_set(&mut self, name: &str, kind: ObjectKind) -> Result<u32> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Format("give the set a name".into()));
        }
        let id = self.objects.iter().map(|s| s.id + 1).max().unwrap_or(1);
        // Ids of removed sets are not reused while their layer is still in the project.
        let id = (id..)
            .find(|&i| self.layer_id(&layer_name(i)).is_none())
            .expect("a free id");
        self.objects.push(ObjectSet {
            id,
            name: name.to_string(),
            kind,
            variants: Vec::new(),
            amount: match kind {
                ObjectKind::Tree => 0.4,
                ObjectKind::Scatter => 0.3,
            },
            random_turn: true,
            sink: 0,
        });
        self.unsaved = true;
        Ok(id)
    }

    /// Changes a set's name, amount, turning, sinking and variants (their chances, or
    /// dropping some). Every variant must be a structure in the project.
    pub fn update_object_set(&mut self, set: ObjectSet) -> Result<()> {
        if set.name.trim().is_empty() {
            return Err(Error::Format("give the set a name".into()));
        }
        if let Some(v) = set
            .variants
            .iter()
            .find(|v| self.structure(&v.structure).is_none())
        {
            return Err(Error::Format(format!(
                "there is no structure called {}",
                v.structure
            )));
        }
        let old = self
            .objects
            .iter_mut()
            .find(|s| s.id == set.id)
            .ok_or_else(|| Error::Format("that set is no longer in the project".into()))?;
        let kind = old.kind;
        *old = ObjectSet {
            name: set.name.trim().to_string(),
            kind,
            amount: set.amount.clamp(0.0, 1.0),
            sink: set.sink.clamp(-64, 64),
            variants: set
                .variants
                .into_iter()
                .map(|v| Variant {
                    chance: v.chance.clamp(0.0, 1.0),
                    ..v
                })
                .collect(),
            ..set
        };
        self.unsaved = true;
        Ok(())
    }

    /// Imports structures and adds each to a set as a variant with full chance. Gives the
    /// names they got in the project.
    pub fn add_object_variants(
        &mut self,
        id: u32,
        files: Vec<(String, Vec<u8>)>,
    ) -> Result<Vec<String>> {
        if self.object_set(id).is_none() {
            return Err(Error::Format("that set is no longer in the project".into()));
        }
        // Read them all before adding any, so one bad file adds nothing.
        for (name, bytes) in &files {
            Structure::from_bytes(bytes).map_err(|e| Error::Format(format!("{name}: {e}")))?;
        }
        let mut names = Vec::new();
        for (name, bytes) in files {
            names.push(self.import_structure(&name, bytes)?);
        }
        let set = self
            .objects
            .iter_mut()
            .find(|s| s.id == id)
            .expect("checked above");
        set.variants.extend(names.iter().map(|n| Variant {
            structure: n.clone(),
            chance: 1.0,
        }));
        self.unsaved = true;
        Ok(names)
    }

    /// Takes a set out of the project. Its paint stays on the map, unused, and its
    /// structures stay in the project.
    pub fn remove_object_set(&mut self, id: u32) -> Result<()> {
        let before = self.objects.len();
        self.objects.retain(|s| s.id != id);
        if self.objects.len() == before {
            return Err(Error::Format("that set is no longer in the project".into()));
        }
        self.forget_set_in_presets(id);
        self.unsaved = true;
        Ok(())
    }

    /// The sets that use a structure, by name.
    pub(crate) fn sets_using(&self, structure: &str) -> Vec<&str> {
        self.objects
            .iter()
            .filter(|s| s.variants.iter().any(|v| v.structure == structure))
            .map(|s| s.name.as_str())
            .collect()
    }

    /// How far an object reaches from the column it stands on, at most.
    pub(crate) fn object_reach(&self) -> i32 {
        self.objects
            .iter()
            .flat_map(|s| &s.variants)
            .filter_map(|v| self.structure(&v.structure))
            .map(|s| s.size[0].max(s.size[2]) / 2 + 1)
            .max()
            .unwrap_or(0)
    }

    /// Every set painted on the map, with its layer.
    pub(crate) fn object_layers(&self) -> Vec<(&ObjectSet, LayerId)> {
        self.objects
            .iter()
            .filter_map(|s| self.layer_id(&s.layer_name()).map(|id| (s, id)))
            .collect()
    }

    /// The painted sets that have variants, with their layers.
    fn painted_sets(&self) -> Vec<(usize, LayerId)> {
        self.objects
            .iter()
            .enumerate()
            .filter(|(_, s)| s.variants.iter().any(|v| v.chance > 0.0))
            .filter_map(|(i, s)| self.layer_id(&s.layer_name()).map(|id| (i, id)))
            .collect()
    }

    /// Every object an export places standing on columns `from` to `to` (not included),
    /// over the whole map's depth.
    pub(crate) fn object_roots(&mut self, from: i32, to: i32) -> Result<Vec<Root>> {
        let sets = self.painted_sets();
        if sets.is_empty() || from >= to {
            return Ok(Vec::new());
        }
        let area = self.export_area()?;
        let mut roots = Vec::new();
        for z in area.z0..area.z0 + area.height as i32 {
            for x in from..to {
                for &(i, layer) in &sets {
                    let d = self.layer(x, z, layer)?;
                    let set = &self.objects[i];
                    if !set.starts_at(x, z, d) {
                        continue;
                    }
                    let Some(variant) = set.variant_at(x, z) else {
                        continue;
                    };
                    let (turn, mirror) = set.turn_at(x, z);
                    roots.push(Root {
                        x,
                        z,
                        set: i,
                        variant,
                        turn,
                        mirror,
                    });
                    // One object a column; the first set painted there wins.
                    break;
                }
            }
        }
        Ok(roots)
    }

    /// Where objects stand in an area and which set each is from, for the map: x, z and
    /// the set's id.
    pub fn objects_in(
        &mut self,
        x0: i32,
        z0: i32,
        w: usize,
        h: usize,
    ) -> Result<Vec<(i32, i32, u32)>> {
        let sets = self.painted_sets();
        let mut out = Vec::new();
        for z in z0..z0 + h as i32 {
            for x in x0..x0 + w as i32 {
                for &(i, layer) in &sets {
                    let d = self.layer(x, z, layer)?;
                    if self.objects[i].starts_at(x, z, d) {
                        out.push((x, z, self.objects[i].id));
                        break;
                    }
                }
            }
        }
        Ok(out)
    }

    /// Places `roots` in the world, keeping to the x columns in `strip`. Gives how many
    /// stand in the strip. Objects keep off ground under the sea and off placed
    /// structures, and don't cut into the ground except as far as their set sinks them.
    /// `grid` must hold every column `reach` ([`Project::object_reach`]) around each root.
    pub(crate) fn stamp_objects_in(
        &self,
        world: &mut World,
        grid: &Grid,
        roots: &[Root],
        sea_level: i32,
        strip: Option<std::ops::Range<i32>>,
    ) -> usize {
        let keep = |x: i32| strip.as_ref().is_none_or(|r| r.contains(&x));
        let mut turned: HashMap<(usize, usize, u8, bool), Option<Shape>> = HashMap::new();
        let mut placed = 0;
        for r in roots {
            let Some(top) = grid.top_at(r.x, r.z) else {
                continue;
            };
            // Under the sea. Read from the grid, not the world, so every strip decides the same
            // way about an object that reaches into it.
            if top < sea_level || self.near_structure(r.x, r.z) {
                continue;
            }
            let set = &self.objects[r.set];
            let shape = turned
                .entry((r.set, r.variant, r.turn, r.mirror))
                .or_insert_with(|| {
                    let s = self.structure(&set.variants[r.variant].structure)?;
                    Shape::new(&s.transformed(r.turn, r.mirror), world)
                });
            let Some(shape) = shape else { continue };
            // The lowest real block sits on the ground, less what the set sinks it.
            let base = top + 1 - set.sink - shape.bottom;
            let (x0, z0) = (r.x - shape.size[0] / 2, r.z - shape.size[2] / 2);
            for &(x, y, z, id, water) in &shape.blocks {
                let (wx, wy, wz) = (x0 + x, base + y, z0 + z);
                if !keep(wx) {
                    continue;
                }
                let ground = grid.top_at(wx, wz).unwrap_or(i32::MIN);
                // Into the ground only as deep as the set sinks.
                if wy <= ground && y - shape.bottom >= set.sink {
                    continue;
                }
                world.set(wx, wy, wz, id);
                world.set_water(wx, wy, wz, water);
                // A bottom block over lower ground reaches down to it, so trunks and
                // stones on a slope stand on the ground instead of floating.
                if y == shape.bottom {
                    let mut down = wy - 1;
                    while down > ground && wy - down <= MOST_STRETCH {
                        world.set(wx, down, wz, id);
                        world.set_water(wx, down, wz, 0);
                        down -= 1;
                    }
                }
            }
            if keep(r.x) {
                placed += 1;
            }
        }
        placed
    }
}

/// A turned variant's real blocks as world ids, and its lowest layer with any.
struct Shape {
    size: [i32; 3],
    bottom: i32,
    blocks: Vec<(i32, i32, i32, u16, u16)>,
}

impl Shape {
    fn new(s: &Structure, world: &mut World) -> Option<Shape> {
        let ids: Vec<Option<u16>> = s
            .palette
            .iter()
            .map(|b| (!b.is_air() && !is_left_out(b)).then(|| world.id(b)))
            .collect();
        let id_of = |v: i32| usize::try_from(v).ok().and_then(|v| ids[v]);
        let mut blocks = Vec::new();
        for i in 0..s.len() {
            let Some(id) = id_of(s.blocks[i]) else {
                continue;
            };
            let [x, y, z] = s.position(i);
            blocks.push((x, y, z, id, id_of(s.water[i]).unwrap_or(0)));
        }
        let bottom = blocks.iter().map(|b| b.1).min()?;
        Some(Shape {
            size: s.size,
            bottom,
            blocks,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Paint, PaintDab, Settings};
    use bedrock::Block;

    /// A post `height` blocks tall of one block, with air around it in a 3 x 3 footprint.
    fn post(block: Block, height: i32) -> Vec<u8> {
        let mut s = Structure::new([3, height + 1, 3]);
        let id = s.palette_id(&block);
        let air = s.palette_id(&Block::air());
        s.blocks.fill(air);
        for y in 0..height {
            s.set(1, y, 1, id);
        }
        s.to_bytes()
    }

    fn slope() -> Project {
        let mut p = Project::new(Settings::default());
        for z in -60..60 {
            for x in -60..60 {
                p.set_height(x, z, Some(80.0 + x as f32 * 0.3)).unwrap();
            }
        }
        p
    }

    fn paint(p: &mut Project, id: u32) {
        p.apply_paint_dab(&PaintDab {
            paint: Paint::Objects(id),
            x: 0.0,
            z: 0.0,
            radius: 200.0,
            strength: 1.0,
            density: 1.0,
            erase: false,
        })
        .unwrap();
    }

    /// Logs and cobblestone standing right on the ground, by column.
    fn standing(p: &mut Project) -> (usize, usize, usize) {
        let (world, report) = p.to_world().unwrap();
        let grid = p.grid().unwrap();
        let id = |name: &str| world.existing_id(&Block::new(name)).unwrap_or(u16::MAX);
        let (log, cobble) = (id("oak_log"), id("cobblestone"));
        let (mut logs, mut cobbles) = (0, 0);
        for z in -60..60 {
            for x in -60..60 {
                let top = grid.top_at(x, z).unwrap();
                match world.get(x, top + 1, z) {
                    id if id == log => logs += 1,
                    id if id == cobble => cobbles += 1,
                    _ => {}
                }
            }
        }
        (logs, cobbles, report.objects)
    }

    #[test]
    fn variants_are_mixed_by_their_chances_and_stand_on_the_ground() {
        let mut p = slope();
        let id = p.add_object_set("Posts", ObjectKind::Scatter).unwrap();
        let names = p
            .add_object_variants(
                id,
                vec![
                    ("log".into(), post(Block::new("oak_log"), 3)),
                    ("cobble".into(), post(Block::new("cobblestone"), 1)),
                ],
            )
            .unwrap();
        assert_eq!(names, ["log", "cobble"]);
        let mut set = p.object_set(id).unwrap().clone();
        set.amount = 1.0;
        set.variants[1].chance = 0.25;
        p.update_object_set(set.clone()).unwrap();
        paint(&mut p, id);

        let (logs, cobbles, placed) = standing(&mut p);
        // 14,400 columns at one in 12: about 1,200 objects, four logs to one stone.
        assert!((900..1500).contains(&placed), "{placed}");
        assert_eq!(logs + cobbles, placed);
        let share = cobbles as f32 / placed as f32;
        assert!((0.12..0.28).contains(&share), "{share}");

        // A variant with no chance is never picked, and half the amount gives about half.
        set.variants[1].chance = 0.0;
        set.amount = 0.5;
        p.update_object_set(set).unwrap();
        let (logs, cobbles, fewer) = standing(&mut p);
        assert_eq!((cobbles, logs), (0, fewer));
        assert!((fewer as f32 / placed as f32 - 0.5).abs() < 0.1, "{fewer}");
    }

    #[test]
    fn the_bottom_reaches_down_to_ground_on_a_slope_and_sinks_when_asked() {
        let mut p = Project::new(Settings::default());
        // Steep ground: each column one block lower than the one east of it.
        for z in -20..20 {
            for x in -20..20 {
                p.set_height(x, z, Some(80.0 + x as f32)).unwrap();
            }
        }
        // A 3 x 1 x 1 slab of logs, the middle column on the root.
        let mut s = Structure::new([3, 1, 1]);
        let log = s.palette_id(&Block::new("oak_log"));
        for x in 0..3 {
            s.set(x, 0, 0, log);
        }
        let id = p.add_object_set("Slabs", ObjectKind::Scatter).unwrap();
        p.add_object_variants(id, vec![("slab".into(), s.to_bytes())])
            .unwrap();
        let mut set = p.object_set(id).unwrap().clone();
        (set.amount, set.random_turn) = (1.0, false);
        p.update_object_set(set.clone()).unwrap();
        paint(&mut p, id);
        let grid = p.grid().unwrap();
        let roots = p.object_roots(-20, 20).unwrap();
        assert!(!roots.is_empty());
        let (world, _) = p.to_world().unwrap();
        let wood = world.existing_id(&Block::new("oak_log")).unwrap();
        let r = roots
            .iter()
            .find(|r| r.x > -15 && r.x < 15 && r.z > -15 && r.z < 15)
            .unwrap();
        let top = grid.top_at(r.x, r.z).unwrap();
        // The west end hangs over lower ground and reaches down to it; the east end
        // would be inside the hill, and is left out.
        assert_eq!(world.get(r.x, top + 1, r.z), wood);
        assert_eq!(world.get(r.x - 1, top + 1, r.z), wood);
        assert_eq!(world.get(r.x - 1, top, r.z), wood);
        assert_ne!(world.get(r.x + 1, top + 1, r.z), wood);

        // Sunk one block, the slab replaces the top block of its own column.
        set.sink = 1;
        p.update_object_set(set).unwrap();
        let (world, _) = p.to_world().unwrap();
        assert_eq!(world.get(r.x, top, r.z), wood);
        assert_ne!(world.get(r.x, top + 1, r.z), wood);
    }

    #[test]
    fn sets_are_saved_and_keep_their_structures() {
        let mut p = slope();
        let id = p.add_object_set("Firs", ObjectKind::Tree).unwrap();
        p.add_object_variants(id, vec![("fir".into(), post(Block::new("oak_log"), 5))])
            .unwrap();
        paint(&mut p, id);
        assert!(p.remove_structure("fir").is_err());
        assert!(
            p.add_object_variants(id, vec![("bad".into(), b"nope".to_vec())])
                .is_err()
        );
        assert_eq!(p.structures().len(), 1);

        let path =
            std::env::temp_dir().join(format!("bpaint-objects-{}.bpaint", std::process::id()));
        p.save(&path).unwrap();
        let mut back = Project::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(back.object_sets(), p.object_sets());
        assert_eq!(standing(&mut back), standing(&mut p));

        back.remove_object_set(id).unwrap();
        back.remove_structure("fir").unwrap();
        // The paint stays but places nothing, and a new set gets a new layer.
        assert_eq!(standing(&mut back).2, 0);
        let again = back.add_object_set("Firs", ObjectKind::Tree).unwrap();
        assert_ne!(again, id);
    }
}
