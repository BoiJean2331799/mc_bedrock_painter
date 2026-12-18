//! Exporting a project a strip at a time, so a map of any size exports with little memory.

use std::cell::RefCell;

use bedrock::stream::{Export, Finished, Target};
use terrain::Report;

use crate::{Error, Project, Result, addons};

/// What an export wrote.
#[derive(Clone, Debug)]
pub struct Exported {
    pub report: Report,
    /// Chunks in the world, and for an update what it wrote and removed.
    pub finished: Finished,
}

impl Project {
    /// Writes the world to `target` a strip of chunks at a time: the terrain, the
    /// structures over it and the add-on packs. Tiles that match the saved file are let go
    /// after each strip. `progress` gets the share done, from 0 to 1, after each strip.
    pub fn export(&mut self, target: Target, progress: impl FnMut(f32)) -> Result<Exported> {
        self.export_in_strips(target, terrain::generate::STRIP_CHUNKS, progress)
    }

    /// [`Project::export`] with about `strip_chunks` chunks a strip.
    pub fn export_in_strips(
        &mut self,
        target: Target,
        strip_chunks: usize,
        mut progress: impl FnMut(f32),
    ) -> Result<Exported> {
        let area = self.export_area()?;
        let settings = self.export_settings();
        let columns = ((area.x0 + area.width as i32 - 1) >> 4) - (area.x0 >> 4) + 1;
        let save = |e: bedrock::SaveError| e.to_string();

        let mut export = Export::start(target).map_err(|e| Error::Format(e.to_string()))?;
        let project = RefCell::new(&mut *self);
        let (mut structures, mut structure_blocks, mut objects) = (0, 0, 0);
        // Your own trees and objects that can reach the strip being built.
        let roots = RefCell::new(Vec::new());
        let sea_level = settings.sea_level;
        let mut done = 0;
        let built = terrain::generate_strips(
            area,
            &settings,
            strip_chunks,
            |from, to| {
                let mut p = project.borrow_mut();
                let reach = p.object_reach();
                *roots.borrow_mut() = p
                    .object_roots(from - reach, to + reach)
                    .map_err(|e| e.to_string())?;
                let (from, to) = p.structure_columns(from - 2 * reach, to + 2 * reach);
                p.grid_columns(from, to).map_err(|e| e.to_string())
            },
            |mut world, grid, strip| {
                let p = project.borrow();
                let blocks = *strip.start() * 16..(*strip.end() + 1) * 16;
                objects += p.stamp_objects_in(
                    &mut world,
                    grid,
                    &roots.borrow(),
                    sea_level,
                    Some(blocks.clone()),
                );
                let (n, b) = p.stamp_structures_in(&mut world, grid, Some(blocks));
                structures += n;
                structure_blocks += b;
                world.retain_chunk_columns(strip.clone());
                export.add(&world).map_err(save)?;
                drop(world);
                drop(p);
                project.borrow_mut().unload_saved_tiles();
                done += strip.end() - strip.start() + 1;
                progress(done as f32 / columns as f32);
                Ok(())
            },
        );
        let (mut top, mut report) = match built {
            Ok(built) => built,
            Err(e) => {
                export.abandon();
                return Err(Error::Format(e));
            }
        };
        report.structures = structures;
        report.structure_blocks = structure_blocks;
        report.objects = objects;
        top.packs = self
            .addons
            .iter()
            .map(addons::Pack::to_world_pack)
            .collect();
        report.packs = top.packs.len();
        let finished = export
            .finish(&top)
            .map_err(|e| Error::Format(e.to_string()))?;
        Ok(Exported { report, finished })
    }
}
