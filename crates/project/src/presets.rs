//! Paint presets: one brush that lays down several kinds of paint at once, such as a ground
//! type, a biome, trees and scattered objects, each with its own density.

use serde::{Deserialize, Serialize};
use terrain::caves::Cave;
use terrain::paint::Feature;

use crate::{Error, Paint, PaintDab, Project, Result, Shape};

/// One kind of paint in a preset, named the way the app names paint: `layer` is
/// "terrain", "biome", "feature", "objects", "cave" or "resources"; `value` is the ground
/// type or biome (1-based), the tree, plant or scatter id, your own set's id, the cave id,
/// or for resources 0 (more) or 1 (fewer).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresetItem {
    pub layer: String,
    pub value: u32,
    /// For everything but ground and biomes: how thick it gets, 0 to 1.
    #[serde(default = "full")]
    pub density: f32,
}

fn full() -> f32 {
    1.0
}

/// A named mix of paint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub id: u32,
    pub name: String,
    pub items: Vec<PresetItem>,
}

impl Paint {
    /// The paint a layer name and value stand for, as the app sends them.
    pub fn from_layer(layer: &str, value: u32) -> Result<Paint> {
        let small =
            || u8::try_from(value).map_err(|_| Error::Format(format!("unknown {layer} {value}")));
        let pick = |i: u32| usize::try_from(i).unwrap_or(usize::MAX);
        Ok(match layer {
            "terrain" => Paint::Terrain(small()?),
            "biome" => Paint::Biome(small()?),
            "feature" => Paint::Feature(
                *Feature::ALL
                    .get(pick(value))
                    .ok_or_else(|| Error::Format("unknown tree or plant".into()))?,
            ),
            "cave" => Paint::Cave(
                *Cave::ALL
                    .get(pick(value))
                    .ok_or_else(|| Error::Format("unknown kind of cave".into()))?,
            ),
            "resources" => Paint::Resources(value == 0),
            "objects" => Paint::Objects(value),
            other => return Err(Error::Format(format!("unknown layer {other}"))),
        })
    }
}

impl Project {
    pub fn presets(&self) -> &[Preset] {
        &self.presets
    }

    /// Adds a preset or, when one with its id is in the project, changes it. Gives its id.
    pub fn save_preset(&mut self, mut preset: Preset) -> Result<u32> {
        preset.name = preset.name.trim().to_string();
        if preset.name.is_empty() {
            return Err(Error::Format("give the preset a name".into()));
        }
        if preset.items.is_empty() {
            return Err(Error::Format("add at least one kind of paint".into()));
        }
        for item in &mut preset.items {
            Paint::from_layer(&item.layer, item.value)?;
            item.density = item.density.clamp(0.0, 1.0);
        }
        if let Some(old) = self.presets.iter_mut().find(|p| p.id == preset.id) {
            *old = preset.clone();
        } else {
            preset.id = self.presets.iter().map(|p| p.id + 1).max().unwrap_or(1);
            self.presets.push(preset.clone());
        }
        self.unsaved = true;
        Ok(preset.id)
    }

    pub fn remove_preset(&mut self, id: u32) -> Result<()> {
        let before = self.presets.len();
        self.presets.retain(|p| p.id != id);
        if self.presets.len() == before {
            return Err(Error::Format(
                "that preset is no longer in the project".into(),
            ));
        }
        self.unsaved = true;
        Ok(())
    }

    /// Takes a removed set of your own out of every preset.
    pub(crate) fn forget_set_in_presets(&mut self, set: u32) {
        for p in &mut self.presets {
            p.items
                .retain(|i| !(i.layer == "objects" && i.value == set));
        }
    }

    /// Paints with every kind of paint in a preset at once, each up to its own density, and
    /// gives the tiles that changed. Erasing takes away what the preset paints. Paint that
    /// is no longer in the project (a deleted set of your own, an add-on's ground type
    /// taken out) is left out.
    pub fn apply_preset_dab(
        &mut self,
        id: u32,
        dab: &PaintDab,
        shape: &Shape,
    ) -> Result<Vec<(i32, i32)>> {
        let preset = self
            .presets
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or_else(|| Error::Format("that preset is no longer in the project".into()))?;
        let mut changed = std::collections::BTreeSet::new();
        for item in &preset.items {
            let Ok(paint) = Paint::from_layer(&item.layer, item.value) else {
                continue;
            };
            if let Paint::Objects(set) = paint
                && self.object_set(set).is_none()
            {
                continue;
            }
            let one = PaintDab {
                paint,
                density: item.density,
                ..*dab
            };
            match self.apply_shaped_paint_dab(&one, shape) {
                Ok(tiles) => changed.extend(tiles),
                // A ground type or biome that is no longer there.
                Err(Error::Format(_)) => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(changed.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjectKind, Settings};

    fn item(layer: &str, value: u32, density: f32) -> PresetItem {
        PresetItem {
            layer: layer.into(),
            value,
            density,
        }
    }

    #[test]
    fn a_preset_paints_everything_in_it_at_once_and_erases_it() {
        let mut p = Project::new(Settings::default());
        for x in -40..40 {
            for z in -40..40 {
                p.set_height(x, z, Some(70.0)).unwrap();
            }
        }
        let set = p.add_object_set("Rocks", ObjectKind::Scatter).unwrap();
        let oak = Feature::ALL
            .iter()
            .position(|&f| f == Feature::Oak)
            .unwrap() as u32;
        let id = p
            .save_preset(Preset {
                id: 0,
                name: "Sandy woods".into(),
                items: vec![
                    item("terrain", 3, 1.0),
                    item("biome", 2, 1.0),
                    item("feature", oak, 0.4),
                    item("objects", set, 0.2),
                ],
            })
            .unwrap();
        let dab = |erase| PaintDab {
            paint: Paint::Terrain(1),
            x: 0.0,
            z: 0.0,
            radius: 10.0,
            strength: 1.0,
            density: 1.0,
            erase,
        };
        assert!(
            !p.apply_preset_dab(id, &dab(false), &Shape::default())
                .unwrap()
                .is_empty()
        );
        assert_eq!(p.paint_at(0, 0, crate::paint::TERRAIN_LAYER).unwrap(), 3);
        assert_eq!(p.paint_at(0, 0, crate::paint::BIOME_LAYER).unwrap(), 2);
        // Each up to its own density: 40% and 20% of 255.
        let oaks = p.paint_at(0, 0, Feature::Oak.name()).unwrap();
        let rocks = p.paint_at(0, 0, &crate::objects::layer_name(set)).unwrap();
        assert!((95..=102).contains(&oaks), "{oaks}");
        assert!((45..=51).contains(&rocks), "{rocks}");
        // Outside the brush nothing changes.
        assert_eq!(p.paint_at(30, 30, Feature::Oak.name()).unwrap(), 0);

        // A deleted set drops out of the preset, and erasing takes the rest away.
        p.remove_object_set(set).unwrap();
        assert_eq!(p.presets()[0].items.len(), 3);
        for _ in 0..3 {
            p.apply_preset_dab(id, &dab(true), &Shape::default())
                .unwrap();
        }
        assert_eq!(p.paint_at(0, 0, crate::paint::TERRAIN_LAYER).unwrap(), 0);
        assert_eq!(p.paint_at(0, 0, crate::paint::BIOME_LAYER).unwrap(), 0);
        assert_eq!(p.paint_at(0, 0, Feature::Oak.name()).unwrap(), 0);

        // Presets are saved with the project.
        let path =
            std::env::temp_dir().join(format!("bpaint-presets-{}.bpaint", std::process::id()));
        p.save(&path).unwrap();
        let back = Project::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(back.presets(), p.presets());
    }

    #[test]
    fn presets_need_a_name_and_known_paint() {
        let mut p = Project::new(Settings::default());
        let named = |name: &str, items| Preset {
            id: 0,
            name: name.into(),
            items,
        };
        assert!(
            p.save_preset(named(" ", vec![item("terrain", 1, 1.0)]))
                .is_err()
        );
        assert!(p.save_preset(named("Empty", vec![])).is_err());
        assert!(
            p.save_preset(named("Odd", vec![item("lava", 1, 1.0)]))
                .is_err()
        );
        let id = p
            .save_preset(named("Sand", vec![item("terrain", 3, 1.0)]))
            .unwrap();
        let mut changed = p.presets()[0].clone();
        changed.name = "Beach".into();
        assert_eq!(p.save_preset(changed).unwrap(), id);
        assert_eq!(p.presets().len(), 1);
        assert_eq!(p.presets()[0].name, "Beach");
        p.remove_preset(id).unwrap();
        assert!(p.presets().is_empty());
    }
}
