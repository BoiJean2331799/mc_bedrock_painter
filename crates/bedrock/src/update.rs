//! Updating a world that was exported before, in place.
//!
//! Every export writes `bedrock_painter.txt` into the world folder: a hash of each chunk it
//! wrote and the pack folders it added. An update builds the world again, compares each
//! chunk's hash with the one from last time and rewrites only the chunks that differ (and
//! removes the ones that are gone). Everything else in the world stays as it is: chunks
//! nobody changed in the app keep what players built there, chunks the game generated
//! around the map are not touched, and `level.dat` (game rules, time, player data) is kept.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use rayon::prelude::*;

use crate::pack::PackKind;
use crate::world::{SaveError, World};

/// The file an export leaves in the world folder.
pub const RECORD_FILE: &str = "bedrock_painter.txt";
const RECORD_HEADER: &str = "Bedrock Painter export record 1";

/// A pack folder an export wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackFolder {
    pub kind: PackKind,
    /// The folder's name inside `behavior_packs` or `resource_packs`.
    pub folder: String,
    pub uuid: String,
}

/// What an export wrote, kept in the world folder for the next update.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    /// Each chunk's hash, by chunk x and z.
    pub chunks: BTreeMap<(i32, i32), u64>,
    pub packs: Vec<PackFolder>,
}

impl Record {
    /// Reads the record of a world folder; `None` when it has none or it can't be read.
    pub fn read(dir: &Path) -> Option<Record> {
        let text = fs::read_to_string(dir.join(RECORD_FILE)).ok()?;
        let mut lines = text.lines();
        if lines.next()?.trim() != RECORD_HEADER {
            return None;
        }
        let mut record = Record::default();
        for line in lines {
            let parts: Vec<&str> = line.split_whitespace().collect();
            match parts.as_slice() {
                ["chunk", x, z, hash] => {
                    record.chunks.insert(
                        (x.parse().ok()?, z.parse().ok()?),
                        u64::from_str_radix(hash, 16).ok()?,
                    );
                }
                ["pack", kind, folder, uuid] => {
                    let kind = match *kind {
                        "behavior" => PackKind::Behavior,
                        "resource" => PackKind::Resource,
                        _ => return None,
                    };
                    // Only plain folder names are trusted, so an update never deletes
                    // anything outside the pack folders.
                    if crate::pack::folder_name(folder) != *folder {
                        return None;
                    }
                    record.packs.push(PackFolder {
                        kind,
                        folder: folder.to_string(),
                        uuid: uuid.to_string(),
                    });
                }
                [] => {}
                _ => return None,
            }
        }
        Some(record)
    }

    /// Writes the record into a world folder, through a temporary file so a crash never
    /// leaves half a record.
    pub fn write(&self, dir: &Path) -> std::io::Result<()> {
        let mut text = String::with_capacity(32 + self.chunks.len() * 32);
        text.push_str(RECORD_HEADER);
        text.push('\n');
        for p in &self.packs {
            let kind = match p.kind {
                PackKind::Behavior => "behavior",
                PackKind::Resource => "resource",
            };
            text.push_str(&format!("pack {kind} {} {}\n", p.folder, p.uuid));
        }
        for ((x, z), hash) in &self.chunks {
            text.push_str(&format!("chunk {x} {z} {hash:016x}\n"));
        }
        let temp = dir.join(format!("{RECORD_FILE}.new"));
        fs::write(&temp, text)?;
        fs::rename(temp, dir.join(RECORD_FILE))
    }
}

/// A 64-bit FNV-1a hash of a chunk's records, keys and values with their lengths.
/// Written out by hand so the value never changes between Rust versions.
pub fn chunk_hash(records: &[(Vec<u8>, Vec<u8>)]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for &b in (bytes.len() as u64).to_le_bytes().iter().chain(bytes) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    for (key, value) in records {
        eat(key);
        eat(value);
    }
    h
}

/// What an update did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateReport {
    /// Chunks in the new world.
    pub chunks: usize,
    /// Chunks written because they are new or changed.
    pub written: usize,
    /// Chunks of the earlier export that the new world no longer has, removed.
    pub removed: usize,
    /// Whether the world had a record from an earlier export. Without one every chunk
    /// counts as changed.
    pub had_record: bool,
}

/// Why a folder can't be updated.
fn not_a_world(dir: &Path) -> SaveError {
    SaveError::NotAWorld(dir.to_path_buf())
}

/// Every chunk record tag Bedrock keeps for terrain, so a rewritten chunk loses all of
/// its old terrain (an old subchunk high up would otherwise stay floating). Entities
/// (players' pets, item frames, armour stands) are stored elsewhere and are kept.
const TERRAIN_TAGS: [u8; 19] = [
    43, 44, 45, 46, 48, 49, 51, 53, 54, 56, 57, 58, 59, 60, 61, 62, 63, 64, 118,
];
const SUBCHUNK_TAG: u8 = 47;

/// The keys of every terrain record a chunk may have.
fn terrain_keys(cx: i32, cz: i32) -> impl Iterator<Item = Vec<u8>> {
    let prefix = [cx.to_le_bytes(), cz.to_le_bytes()].concat();
    let plain = TERRAIN_TAGS.into_iter().map({
        let prefix = prefix.clone();
        move |tag| [&prefix[..], &[tag]].concat()
    });
    // Subchunks from y -512 to 511 cover every height the game has ever used.
    let subchunks = (-32i8..32).map(move |y| [&prefix[..], &[SUBCHUNK_TAG, y as u8]].concat());
    plain.chain(subchunks)
}

impl World {
    /// Updates a world folder written by an earlier export (or copied from a game or a
    /// server), rewriting only the chunks that changed since that export. The world must
    /// not be open in the game or on a server while this runs.
    pub fn update_folder(&self, dir: &Path) -> Result<UpdateReport, SaveError> {
        if self.chunks.is_empty() {
            return Err(SaveError::Empty);
        }
        if !dir.join("level.dat").is_file() || !dir.join("db").is_dir() {
            return Err(not_a_world(dir));
        }
        let old = Record::read(dir);
        let had_record = old.is_some();
        let old = old.unwrap_or_default();
        // Hash every chunk on every core; keep the records only of chunks that changed.
        let built: Vec<_> = self
            .chunks
            .par_iter()
            .map(|(&(cx, cz), chunk)| {
                let records = self.chunk_records(cx, cz, chunk);
                let hash = chunk_hash(&records);
                let changed = old.chunks.get(&(cx, cz)) != Some(&hash);
                ((cx, cz), hash, changed.then_some(records))
            })
            .collect();
        let gone: Vec<(i32, i32)> = old
            .chunks
            .keys()
            .filter(|k| !self.chunks.contains_key(k))
            .copied()
            .collect();
        let mut db = crate::db::open(&dir.join("db")).map_err(|e| {
            if e.code == rusty_leveldb::StatusCode::LockError {
                SaveError::InUse(dir.to_path_buf())
            } else {
                SaveError::Database(e.to_string())
            }
        })?;
        let database = |e: rusty_leveldb::Status| SaveError::Database(e.to_string());
        let mut batch = rusty_leveldb::WriteBatch::default();
        let mut in_batch = 0usize;
        let mut written = 0usize;
        for (&(cx, cz), records) in built
            .iter()
            .filter_map(|(k, _, r)| r.as_ref().map(|r| (k, Some(r))))
            .chain(gone.iter().map(|k| (k, None)))
        {
            for key in terrain_keys(cx, cz) {
                batch.delete(&key);
            }
            if let Some(records) = records {
                for (key, value) in records {
                    batch.put(key, value);
                }
                written += 1;
            }
            in_batch += 1;
            if in_batch == 128 {
                db.write(std::mem::take(&mut batch), false)
                    .map_err(database)?;
                in_batch = 0;
            }
        }
        if in_batch > 0 {
            db.write(batch, false).map_err(database)?;
        }
        db.flush().map_err(database)?;
        db.close().map_err(database)?;
        drop(db);
        // Packs: take away the folders the last export wrote, then write the current ones.
        for p in &old.packs {
            let folder = dir.join(p.kind.folder()).join(&p.folder);
            if folder.is_dir() {
                fs::remove_dir_all(folder)?;
            }
        }
        let forget: Vec<String> = old.packs.iter().map(|p| p.uuid.clone()).collect();
        let packs = self.write_packs(dir, &forget)?;
        Record {
            chunks: built.iter().map(|&(k, h, _)| (k, h)).collect(),
            packs,
        }
        .write(dir)?;
        Ok(UpdateReport {
            chunks: self.chunks.len(),
            written,
            removed: gone.len(),
            had_record,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{blocks, pack::WorldPack};
    use rusty_leveldb::LdbIterator;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("bpaint-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// A 4 x 1 chunk strip of stone, `height` blocks tall in chunk `tall`.
    fn strip(tall: i32, height: i32) -> World {
        let mut w = World::new("strip");
        let stone = w.id(&blocks::stone());
        for cx in 0..4 {
            let top = if cx == tall { height } else { 60 };
            for x in 0..16 {
                for z in 0..16 {
                    w.fill_column(cx * 16 + x, z, -64, top, stone);
                }
            }
        }
        w
    }

    fn keys_of(dir: &Path, cx: i32) -> Vec<Vec<u8>> {
        let mut db = crate::db::open(&dir.join("db")).unwrap();
        let mut it = db.new_iter().unwrap();
        let mut out = Vec::new();
        while let Some((k, _)) = it.next() {
            if k.len() >= 9 && k[..4] == cx.to_le_bytes() && k[4..8] == 0i32.to_le_bytes() {
                out.push(k);
            }
        }
        out
    }

    #[test]
    fn only_changed_chunks_are_rewritten_and_the_rest_is_kept() {
        let dir = temp("changed");
        strip(1, 200).save_folder(&dir).unwrap();
        let record = Record::read(&dir).unwrap();
        assert_eq!(record.chunks.len(), 4);
        // A player builds something in chunk 3 and the game adds a chunk next to the map.
        {
            let mut db = crate::db::open(&dir.join("db")).unwrap();
            db.put(b"player-mark-in-chunk-3", b"kept").unwrap();
            let mut far = 10i32.to_le_bytes().to_vec();
            far.extend_from_slice(&0i32.to_le_bytes());
            far.push(44);
            db.put(&far, &[41]).unwrap();
            db.close().unwrap();
        }
        let level_before = fs::read(dir.join("level.dat")).unwrap();
        // Same world again: nothing to write.
        let report = strip(1, 200).update_folder(&dir).unwrap();
        assert_eq!(
            report,
            UpdateReport {
                chunks: 4,
                written: 0,
                removed: 0,
                had_record: true
            }
        );
        // The tall chunk is lowered: only it is written, and its high subchunks go away.
        let high = |dir: &Path| {
            keys_of(dir, 1)
                .iter()
                .filter(|k| k.len() == 10 && k[8] == 47 && (k[9] as i8) > 4)
                .count()
        };
        assert!(high(&dir) > 0);
        let report = strip(1, 60).update_folder(&dir).unwrap();
        assert_eq!(report.written, 1);
        assert_eq!(high(&dir), 0);
        assert_eq!(fs::read(dir.join("level.dat")).unwrap(), level_before);
        let mut db = crate::db::open(&dir.join("db")).unwrap();
        assert_eq!(
            db.get(b"player-mark-in-chunk-3").as_deref(),
            Some(&b"kept"[..])
        );
        let mut far = 10i32.to_le_bytes().to_vec();
        far.extend_from_slice(&0i32.to_le_bytes());
        far.push(44);
        assert!(db.get(&far).is_some(), "game chunk beyond the map is kept");
        drop(db);
        assert!(crate::world::inspect(&dir).is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn removed_chunks_go_and_packs_are_swapped() {
        let dir = temp("packs");
        let mut w = strip(0, 60);
        w.packs.push(WorldPack {
            kind: PackKind::Behavior,
            uuid: "aaaa-1".into(),
            version: [1, 0, 0],
            files: vec![("manifest.json".into(), b"{}".to_vec())],
        });
        w.save_folder(&dir).unwrap();
        assert!(
            dir.join("behavior_packs/aaaa_1_0_0/manifest.json")
                .is_file()
        );
        // Someone turns another pack on in the game.
        let list = dir.join("world_behavior_packs.json");
        let text = fs::read_to_string(&list).unwrap().replace(
            "\n]",
            ",\n  {\"pack_id\": \"other-pack\", \"version\": [3, 0, 0]}\n]",
        );
        fs::write(&list, text).unwrap();
        // The new world has three chunks and version 2 of the pack.
        let mut w = World::new("strip");
        let stone = w.id(&blocks::stone());
        for x in 0..48 {
            for z in 0..16 {
                w.fill_column(x, z, -64, 60, stone);
            }
        }
        w.packs.push(WorldPack {
            kind: PackKind::Behavior,
            uuid: "aaaa-1".into(),
            version: [2, 0, 0],
            files: vec![("manifest.json".into(), b"{\"v\":2}".to_vec())],
        });
        let report = w.update_folder(&dir).unwrap();
        assert_eq!(report.removed, 1);
        assert_eq!(report.written, 0);
        assert!(keys_of(&dir, 3).is_empty());
        assert!(!dir.join("behavior_packs/aaaa_1_0_0").exists());
        assert!(
            dir.join("behavior_packs/aaaa_2_0_0/manifest.json")
                .is_file()
        );
        let text = fs::read_to_string(&list).unwrap();
        assert!(text.contains("\"version\": [2, 0, 0]"));
        assert!(text.contains("other-pack"));
        assert!(!text.contains("[1, 0, 0]"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_world_without_a_record_or_in_use_is_handled() {
        let dir = temp("norecord");
        strip(0, 60).save_folder(&dir).unwrap();
        fs::remove_file(dir.join(RECORD_FILE)).unwrap();
        let report = strip(0, 60).update_folder(&dir).unwrap();
        assert!(!report.had_record);
        assert_eq!(report.written, 4);
        // Open in the game: refused, nothing written.
        let held = crate::db::open(&dir.join("db")).unwrap();
        assert!(matches!(
            strip(0, 70).update_folder(&dir),
            Err(SaveError::InUse(_))
        ));
        drop(held);
        assert!(matches!(
            strip(0, 60).update_folder(&dir.join("db")),
            Err(SaveError::NotAWorld(_))
        ));
        fs::remove_dir_all(&dir).unwrap();
    }
}
