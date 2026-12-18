//! Writing a world a piece at a time.
//!
//! A big map has far more chunks than fit in memory at once, so an export can build the
//! world in strips and hand each strip to an [`Export`]: it encodes and writes that strip's
//! chunks, keeps only their hashes, and the strip can then be dropped. [`Export::finish`]
//! writes the rest (`level.dat`, the packs and the export record) from a world that holds
//! the name, game mode, spawn and packs but needs no chunks.
//!
//! [`World::save_folder`], [`World::save_mcworld`] and [`World::update_folder`] are the
//! same thing with the whole world as one strip.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use rusty_leveldb::{DB, StatusCode, WriteBatch};

use crate::update::{Record, UpdateReport, chunk_hash, terrain_keys};
use crate::world::{SaveError, World};

/// A chunk's position, its fingerprint and its database records (key, value).
type Encoded = ((i32, i32), u64, Vec<(Vec<u8>, Vec<u8>)>);

/// Where an export goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A new world folder; it must not exist yet.
    Folder(PathBuf),
    /// A new `.mcworld` file; it must not exist yet.
    Mcworld(PathBuf),
    /// A new `.zip` file holding the same world as a `.mcworld`, which browsers and file
    /// sharing keep as is. With `folder`, the world sits in a folder of that name inside
    /// the zip, ready to unzip into a server's `worlds` folder.
    Zip {
        file: PathBuf,
        folder: Option<String>,
    },
    /// A world folder from an earlier export, rewritten where its chunks changed.
    Update(PathBuf),
}

/// What [`Export::finish`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Finished {
    /// Chunks in the world.
    pub chunks: usize,
    /// For an update: what it wrote and removed.
    pub update: Option<UpdateReport>,
}

/// An export under way. Strips are added with [`Export::add`]; a chunk added twice is
/// written twice and the second one wins.
pub struct Export {
    target: Target,
    /// The folder being written: the target itself, or the staging folder of a `.mcworld`.
    dir: PathBuf,
    db: Option<DB>,
    hashes: BTreeMap<(i32, i32), u64>,
    /// For an update: the record of the export before, and whether there was one.
    old: Option<(Record, bool)>,
    written: usize,
}

fn database(e: rusty_leveldb::Status) -> SaveError {
    SaveError::Database(e.to_string())
}

impl Export {
    /// Starts an export. A new folder or file is refused when something is already there;
    /// an update is refused when the folder isn't a world or the game has it open.
    pub fn start(target: Target) -> Result<Export, SaveError> {
        let (dir, old) = match &target {
            Target::Folder(dir) => {
                if dir.exists() {
                    return Err(SaveError::Exists(dir.clone()));
                }
                fs::create_dir_all(dir)?;
                (dir.clone(), None)
            }
            Target::Mcworld(file) | Target::Zip { file, .. } => {
                if file.exists() {
                    return Err(SaveError::Exists(file.clone()));
                }
                let staging = staging_folder(file);
                if staging.exists() {
                    return Err(SaveError::Exists(staging));
                }
                fs::create_dir_all(&staging)?;
                (staging, None)
            }
            Target::Update(dir) => {
                if !dir.join("level.dat").is_file() || !dir.join("db").is_dir() {
                    return Err(SaveError::NotAWorld(dir.clone()));
                }
                let old = Record::read(dir);
                let had = old.is_some();
                (dir.clone(), Some((old.unwrap_or_default(), had)))
            }
        };
        let db = if old.is_some() {
            crate::db::open(&dir.join("db")).map_err(|e| {
                if e.code == StatusCode::LockError {
                    SaveError::InUse(dir.clone())
                } else {
                    database(e)
                }
            })
        } else {
            DB::open(dir.join("db"), crate::db::options()).map_err(database)
        };
        let db = match db {
            Ok(db) => db,
            Err(e) => {
                // Take away what this export made, never an existing world.
                if !matches!(target, Target::Update(_)) {
                    let _ = fs::remove_dir_all(&dir);
                }
                return Err(e);
            }
        };
        Ok(Export {
            target,
            dir,
            db: Some(db),
            hashes: BTreeMap::new(),
            old,
            written: 0,
        })
    }

    /// Chunks added so far.
    pub fn chunk_count(&self) -> usize {
        self.hashes.len()
    }

    /// Writes every chunk of `part`. For an update, only chunks whose hash differs from
    /// the export before are written, each with its old terrain taken away first.
    pub fn add(&mut self, part: &World) -> Result<(), SaveError> {
        // Encoding is the slow part, so chunks are encoded on every core at once.
        let encoded: Vec<Encoded> = part
            .chunks
            .par_iter()
            .map(|(&(cx, cz), chunk)| {
                let records = part.chunk_records(cx, cz, chunk);
                ((cx, cz), chunk_hash(&records), records)
            })
            .collect();
        let db = self.db.as_mut().expect("open until finish");
        let mut batch = WriteBatch::default();
        let mut in_batch = 0usize;
        for ((cx, cz), hash, records) in encoded {
            self.hashes.insert((cx, cz), hash);
            if let Some((old, _)) = &self.old {
                if old.chunks.get(&(cx, cz)) == Some(&hash) {
                    continue;
                }
                for key in terrain_keys(cx, cz) {
                    batch.delete(&key);
                }
            }
            in_batch += records.len();
            for (key, value) in records {
                batch.put(&key, &value);
            }
            self.written += 1;
            if in_batch >= 512 {
                db.write(std::mem::take(&mut batch), false)
                    .map_err(database)?;
                in_batch = 0;
            }
        }
        if in_batch > 0 {
            db.write(batch, false).map_err(database)?;
        }
        Ok(())
    }

    /// Ends the export: removes chunks an earlier export had and this one doesn't (for an
    /// update), then writes `level.dat` (not for an update, which keeps the game's), the
    /// packs and the record from `top`, which needs no chunks. A `.mcworld` is zipped last.
    pub fn finish(mut self, top: &World) -> Result<Finished, SaveError> {
        if self.hashes.is_empty() {
            self.abandon();
            return Err(SaveError::Empty);
        }
        let mut db = self.db.take().expect("open until finish");
        let mut removed = 0;
        if let Some((old, _)) = &self.old {
            let mut batch = WriteBatch::default();
            for &(cx, cz) in old.chunks.keys().filter(|k| !self.hashes.contains_key(k)) {
                for key in terrain_keys(cx, cz) {
                    batch.delete(&key);
                }
                removed += 1;
            }
            db.write(batch, false).map_err(database)?;
            db.flush().map_err(database)?;
        } else {
            // Compact so the data sits in compressed tables rather than only in the log.
            db.compact_range(&[0u8], &[0xffu8; 16]).map_err(database)?;
        }
        db.close().map_err(database)?;
        drop(db);

        let dir = self.dir.clone();
        let forget: Vec<String> = match &self.old {
            Some((old, _)) => {
                // Take away the pack folders the last export wrote; the current ones follow.
                for p in &old.packs {
                    let folder = dir.join(p.kind.folder()).join(&p.folder);
                    if folder.is_dir() {
                        fs::remove_dir_all(folder)?;
                    }
                }
                old.packs.iter().map(|p| p.uuid.clone()).collect()
            }
            None => {
                fs::write(
                    dir.join("level.dat"),
                    crate::level_dat::to_file_bytes(&top.settings()),
                )?;
                fs::write(dir.join("levelname.txt"), top.name.as_bytes())?;
                Vec::new()
            }
        };
        let packs = top.write_packs(&dir, &forget)?;
        let chunks = self.hashes.len();
        Record {
            chunks: std::mem::take(&mut self.hashes),
            packs,
        }
        .write(&dir)?;

        let update = self.old.as_ref().map(|(_, had)| UpdateReport {
            chunks,
            written: self.written,
            removed,
            had_record: *had,
        });
        let zipped = match &self.target {
            Target::Mcworld(file) => Some((file, None)),
            Target::Zip { file, folder } => Some((
                file,
                folder
                    .as_deref()
                    .map(safe_folder_name)
                    .filter(|f| !f.is_empty()),
            )),
            _ => None,
        };
        if let Some((file, folder)) = zipped {
            let result = crate::world::zip_folder(&dir, file, folder.as_deref());
            fs::remove_dir_all(&dir)?;
            if result.is_err() {
                let _ = fs::remove_file(file);
            }
            result?;
        }
        Ok(Finished { chunks, update })
    }

    /// Gives up: takes away the new folder or the `.mcworld`'s or `.zip`'s staging folder. A world
    /// being updated keeps what was written to it so far, which is whole chunks only.
    pub fn abandon(mut self) {
        if let Some(db) = self.db.take() {
            drop(db);
        }
        if !matches!(self.target, Target::Update(_)) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

impl World {
    /// Keeps only the chunks whose x is in `strip`: after building a strip, the parts of
    /// structures and trees that reach past it are left for the strips they belong to.
    pub fn retain_chunk_columns(&mut self, strip: std::ops::RangeInclusive<i32>) {
        self.chunks.retain(|&(cx, _), _| strip.contains(&cx));
    }

    /// Drops every chunk, keeping the name, game mode, spawn, packs and block list.
    pub fn clear_chunks(&mut self) {
        self.chunks.clear();
    }

    /// Writes the whole world to `target` in one piece.
    pub fn export(&self, target: Target) -> Result<Finished, SaveError> {
        if self.chunks.is_empty() {
            return Err(SaveError::Empty);
        }
        let mut export = Export::start(target)?;
        if let Err(e) = export.add(self) {
            export.abandon();
            return Err(e);
        }
        export.finish(self)
    }
}

/// The world folder a target writes, for messages: the staging folder is never shown.
pub fn target_path(target: &Target) -> &Path {
    match target {
        Target::Folder(p) | Target::Mcworld(p) | Target::Update(p) => p,
        Target::Zip { file, .. } => file,
    }
}

/// Where a `.mcworld` or `.zip` is put together before it is zipped: beside the file, so
/// it is on the same disk.
fn staging_folder(file: &Path) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push("-staging");
    file.with_file_name(name)
}

/// A folder name for inside a zip: the world's name without characters that a file
/// system or the zip's paths would trip on. Empty when nothing usable is left.
pub fn safe_folder_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    cleaned.trim().trim_matches('.').trim().to_string()
}

impl World {
    /// The hash of each chunk's records, as an export record keeps them: two worlds with
    /// the same hashes write the same chunks.
    pub fn chunk_hashes(&self) -> BTreeMap<(i32, i32), u64> {
        self.chunks
            .par_iter()
            .map(|(&(cx, cz), chunk)| ((cx, cz), chunk_hash(&self.chunk_records(cx, cz, chunk))))
            .collect()
    }
}
