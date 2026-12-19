//! Painting layers: ground types, biomes, trees and plants, caves and resources. Each is a tile layer with one
//! byte per column, named after what it holds (see [`terrain::paint`] for the values).

use terrain::caves::Cave;
use terrain::paint::{BIOMES, Feature};

use crate::tile::split;
use crate::{LayerId, Project, Result, Shape};

/// The layer holding painted ground types.
pub const TERRAIN_LAYER: &str = "Ground type";
/// The layer holding painted biomes.
pub const BIOME_LAYER: &str = "Biome";
/// The layer saying where there are more or fewer resources than on the rest of the map
/// (see [`terrain::resources::richness`]).
pub const RESOURCES_LAYER: &str = "Resources";
/// The layer saying where lakes above the sea are, and how high their water comes: 0 for
/// none, else the y of the water is [`terrain::generate::LAKE_BASE`] plus the value.
pub const LAKE_LAYER: &str = "Lake water";

/// What a paint brush puts down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paint {
    /// A ground type, 1-based into [`terrain::paint::TERRAINS`] and then the project's add-on ground
    /// types ([`Project::ground_types`]).
    Terrain(u8),
    /// A biome, 1-based into [`BIOMES`].
    Biome(u8),
    /// Trees of one kind, or plants, with a density.
    Feature(Feature),
    /// A kind of cave, with how much of it there is.
    Cave(Cave),
    /// More resources (true) or fewer (false) than on the rest of the map; density says how
    /// far: full density is four times as many, or none.
    Resources(bool),
    /// One of the project's own sets of trees or objects, by id, with a density.
    Objects(u32),
}

impl Paint {
    pub fn layer_name(self) -> std::borrow::Cow<'static, str> {
        match self {
            Paint::Terrain(_) => TERRAIN_LAYER.into(),
            Paint::Biome(_) => BIOME_LAYER.into(),
            Paint::Feature(f) => f.name().into(),
            Paint::Cave(c) => c.name().into(),
            Paint::Resources(_) => RESOURCES_LAYER.into(),
            Paint::Objects(id) => crate::objects::layer_name(id).into(),
        }
    }

    /// `ground_types` counts the built-in ground types and those from add-ons.
    fn check(self, ground_types: usize) -> Result<()> {
        let ok = match self {
            Paint::Terrain(v) => (1..=ground_types).contains(&(v as usize)),
            Paint::Biome(v) => (1..=BIOMES.len()).contains(&(v as usize)),
            Paint::Feature(_) | Paint::Cave(_) | Paint::Resources(_) | Paint::Objects(_) => true,
        };
        if ok {
            Ok(())
        } else {
            Err(crate::Error::Format(format!("there is no {self:?}")))
        }
    }
}

/// One dab of a paint brush.
#[derive(Clone, Copy, Debug)]
pub struct PaintDab {
    pub paint: Paint,
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    /// For trees, plants, scattered objects and caves: how far each dab moves the density
    /// towards `density` (or none when erasing), 0 to 1. Ground types and biomes are painted
    /// fully inside the brush.
    pub strength: f32,
    /// How thick the paint gets, 0 to 1: strokes build up to this and no further, and bring
    /// down anything painted thicker.
    pub density: f32,
    /// Take the paint away instead.
    pub erase: bool,
}

impl Project {
    /// The id of a named layer, if the project has it.
    pub fn layer_id(&self, name: &str) -> Option<LayerId> {
        self.layers().iter().find(|l| l.name == name).map(|l| l.id)
    }

    /// Applies one paint dab and returns the tiles it changed. Only columns with ground are
    /// painted.
    pub fn apply_paint_dab(&mut self, dab: &PaintDab) -> Result<Vec<(i32, i32)>> {
        self.apply_shaped_paint_dab(dab, &Shape::default())
    }

    /// Applies one paint dab with a brush shape (round, square or a picture).
    pub fn apply_shaped_paint_dab(
        &mut self,
        dab: &PaintDab,
        shape: &Shape,
    ) -> Result<Vec<(i32, i32)>> {
        dab.paint.check(self.ground_type_count())?;
        if let Paint::Objects(set) = dab.paint
            && self.object_set(set).is_none()
        {
            return Err(crate::Error::Format(
                "that set is no longer in the project".into(),
            ));
        }
        let name = dab.paint.layer_name();
        let id = match self.layer_id(&name) {
            Some(id) => id,
            None if dab.erase => return Ok(Vec::new()),
            None => self.add_layer(&name),
        };
        let r = dab.radius.max(0.5);
        let reach = shape.reach(r);
        let (x0, z0) = (
            (dab.x - reach).floor() as i32,
            (dab.z - reach).floor() as i32,
        );
        let (x1, z1) = ((dab.x + reach).ceil() as i32, (dab.z + reach).ceil() as i32);
        let mut changed = std::collections::BTreeSet::new();
        for z in z0..=z1 {
            for x in x0..=x1 {
                let weight = shape.weight(x as f32 + 0.5 - dab.x, z as f32 + 0.5 - dab.z, r);
                if weight <= 0.0 || self.height(x, z)?.is_none() {
                    continue;
                }
                let current = self.layer(x, z, id)?;
                let new = match dab.paint {
                    Paint::Terrain(v) | Paint::Biome(v) => {
                        // Solid where the brush is strong, speckled where it fades, so
                        // edges blend.
                        let solid = (weight * 4.0).min(1.0);
                        if terrain::paint::hash01(x, z, 77) >= solid {
                            continue;
                        }
                        if dab.erase {
                            // Erasing takes away only what this brush paints.
                            if current == v { 0 } else { current }
                        } else {
                            v
                        }
                    }
                    Paint::Resources(more) => {
                        let k = (dab.strength * weight).clamp(0.0, 1.0);
                        if k <= 0.0 {
                            continue;
                        }
                        // Not painted reads as the map's own amount, half way up the scale.
                        let normal = terrain::resources::NORMAL as f32;
                        let c = if current == 0 { normal } else { current as f32 };
                        let d = dab.density.clamp(0.0, 1.0) * (normal - 1.0);
                        let target = if dab.erase {
                            normal
                        } else if more {
                            (normal + d).min(255.0)
                        } else {
                            normal - d
                        }
                        .round();
                        let mut n = (c + (target - c) * k).round();
                        if n == c && c != target {
                            n = c + (target - c).signum();
                        }
                        // Back to the map's amount: take the paint away.
                        if dab.erase && n == normal { 0 } else { n as u8 }
                    }
                    Paint::Feature(_) | Paint::Cave(_) | Paint::Objects(_) => {
                        let k = (dab.strength * weight).clamp(0.0, 1.0);
                        if k <= 0.0 {
                            continue;
                        }
                        let target = if dab.erase {
                            0.0
                        } else {
                            (dab.density.clamp(0.0, 1.0) * 255.0).round()
                        };
                        let c = current as f32;
                        let mut n = (c + (target - c) * k).round();
                        // Always move at least one step, so weak brushes still finish.
                        if n == c && c != target {
                            n = c + (target - c).signum();
                        }
                        n as u8
                    }
                };
                if new != current {
                    self.set_layer(x, z, id, new)?;
                    changed.insert(split(x, z).0);
                }
            }
        }
        Ok(changed.into_iter().collect())
    }

    /// A painted layer's value at a column, 0 when the project has no such layer.
    pub fn paint_at(&mut self, x: i32, z: i32, name: &str) -> Result<u8> {
        match self.layer_id(name) {
            Some(id) => self.layer(x, z, id),
            None => Ok(0),
        }
    }

    /// The trees an export would grow in the `w` x `h` area at (`x0`, `z0`): where each
    /// starts and its kind.
    pub fn trees_in(
        &mut self,
        x0: i32,
        z0: i32,
        w: usize,
        h: usize,
    ) -> Result<Vec<(i32, i32, Feature)>> {
        let kinds: Vec<(Feature, LayerId)> = Feature::ALL
            .into_iter()
            .filter(|f| f.is_tree())
            .filter_map(|f| self.layer_id(f.name()).map(|id| (f, id)))
            .collect();
        let mut out = Vec::new();
        if kinds.is_empty() {
            return Ok(out);
        }
        for z in z0..z0 + h as i32 {
            for x in x0..x0 + w as i32 {
                if self.near_structure(x, z) {
                    continue;
                }
                for &(f, id) in &kinds {
                    let d = self.layer(x, z, id)?;
                    if terrain::paint::tree_at(f, x, z, d) {
                        out.push((x, z, f));
                        break;
                    }
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    fn flat() -> Project {
        let mut p = Project::new(Settings::default());
        for z in -40..40 {
            for x in -40..40 {
                p.set_height(x, z, Some(70.0)).unwrap();
            }
        }
        p
    }

    fn dab(paint: Paint, erase: bool) -> PaintDab {
        PaintDab {
            paint,
            x: 0.0,
            z: 0.0,
            radius: 10.0,
            strength: 0.5,
            density: 1.0,
            erase,
        }
    }

    #[test]
    fn ground_types_paint_inside_the_brush_and_undo() {
        let mut p = flat();
        p.begin_edit("Paint");
        let changed = p.apply_paint_dab(&dab(Paint::Terrain(8), false)).unwrap();
        p.end_edit();
        assert!(!changed.is_empty());
        assert_eq!(p.paint_at(0, 0, TERRAIN_LAYER).unwrap(), 8);
        assert_eq!(p.paint_at(4, -3, TERRAIN_LAYER).unwrap(), 8);
        assert_eq!(p.paint_at(15, 0, TERRAIN_LAYER).unwrap(), 0, "outside");
        // Another type erased leaves this one; erasing this type takes it away.
        p.apply_paint_dab(&dab(Paint::Terrain(3), true)).unwrap();
        assert_eq!(p.paint_at(0, 0, TERRAIN_LAYER).unwrap(), 8);
        p.undo().unwrap();
        assert_eq!(p.paint_at(0, 0, TERRAIN_LAYER).unwrap(), 0);
        p.redo().unwrap();
        p.apply_paint_dab(&dab(Paint::Terrain(8), true)).unwrap();
        assert_eq!(p.paint_at(0, 0, TERRAIN_LAYER).unwrap(), 0);
        assert!(p.apply_paint_dab(&dab(Paint::Terrain(0), false)).is_err());
        assert!(p.apply_paint_dab(&dab(Paint::Biome(200), false)).is_err());
    }

    #[test]
    fn tree_density_builds_up_and_erases() {
        let mut p = flat();
        let oak = Paint::Feature(Feature::Oak);
        p.apply_paint_dab(&dab(oak, false)).unwrap();
        let first = p.paint_at(0, 0, Feature::Oak.name()).unwrap();
        assert!((120..=135).contains(&first), "{first}");
        let edge = p.paint_at(8, 0, Feature::Oak.name()).unwrap();
        assert!(edge < first / 2, "{edge}");
        for _ in 0..20 {
            p.apply_paint_dab(&dab(oak, false)).unwrap();
        }
        assert_eq!(p.paint_at(0, 0, Feature::Oak.name()).unwrap(), 255);
        for _ in 0..30 {
            p.apply_paint_dab(&dab(oak, true)).unwrap();
        }
        assert_eq!(p.paint_at(0, 0, Feature::Oak.name()).unwrap(), 0);
    }

    #[test]
    fn density_caps_what_strokes_build_up_to_and_lowers_thicker_paint() {
        let mut p = flat();
        let bushes = Paint::Feature(Feature::Bushes);
        let mut half = dab(bushes, false);
        half.density = 0.4;
        for _ in 0..30 {
            p.apply_paint_dab(&half).unwrap();
        }
        assert_eq!(p.paint_at(0, 0, Feature::Bushes.name()).unwrap(), 102);
        for _ in 0..30 {
            p.apply_paint_dab(&dab(bushes, false)).unwrap();
        }
        assert_eq!(p.paint_at(0, 0, Feature::Bushes.name()).unwrap(), 255);
        for _ in 0..30 {
            p.apply_paint_dab(&half).unwrap();
        }
        assert_eq!(p.paint_at(0, 0, Feature::Bushes.name()).unwrap(), 102);
    }

    #[test]
    fn painted_layers_go_into_the_export_grid_and_survive_saving() {
        let mut p = flat();
        p.apply_paint_dab(&dab(Paint::Terrain(8), false)).unwrap();
        p.apply_paint_dab(&dab(Paint::Biome(18), false)).unwrap();
        for _ in 0..20 {
            p.apply_paint_dab(&dab(Paint::Feature(Feature::Spruce), false))
                .unwrap();
        }
        let file = std::env::temp_dir().join(format!("paint-{}.bpaint", std::process::id()));
        p.save(&file).unwrap();
        let mut p = Project::open(&file).unwrap();
        let _ = std::fs::remove_file(&file);
        let grid = p.grid().unwrap();
        let i = |x: i32, z: i32| ((z - grid.z0) as usize) * grid.width + (x - grid.x0) as usize;
        assert_eq!(grid.terrain[i(0, 0)], 8);
        assert_eq!(grid.biome[i(0, 0)], 18);
        assert_eq!(grid.terrain[i(30, 30)], 0);
        let (f, density) = &grid.features[0];
        assert_eq!(*f, Feature::Spruce);
        assert_eq!(density[i(0, 0)], 255);
        let trees = p.trees_in(-40, -40, 80, 80).unwrap();
        assert!(!trees.is_empty() && trees.iter().all(|t| t.2 == Feature::Spruce));
        let (_, report) = p.to_world().unwrap();
        assert_eq!(report.trees, trees.len());
    }
}
