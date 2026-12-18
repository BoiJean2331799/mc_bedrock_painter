//! Writing Bedrock's LevelDB.
//!
//! Bedrock uses Mojang's fork of LevelDB. The file format is standard LevelDB; the only
//! difference is the block compressors: id 2 is zlib and id 4 is raw deflate (no zlib header),
//! which current games write. We write raw deflate and can read all three.

use std::cell::RefCell;
use std::io::Read;
use std::path::Path;
use std::rc::Rc;

use rusty_leveldb::compressor::NoneCompressor;
use rusty_leveldb::{Compressor, CompressorList, DB, Options, Status, StatusCode, WriteBatch};

pub const ZLIB_COMPRESSOR_ID: u8 = 2;
pub const RAW_DEFLATE_COMPRESSOR_ID: u8 = 4;

/// Deflate with or without the zlib header.
struct Deflate {
    zlib_header: bool,
    state: RefCell<Option<flate2::Compress>>,
}

impl Deflate {
    fn new(zlib_header: bool) -> Self {
        Deflate {
            zlib_header,
            state: RefCell::new(None),
        }
    }
}

fn compression_error(e: impl std::fmt::Display) -> Status {
    Status::new(StatusCode::CompressionError, &e.to_string())
}

impl Compressor for Deflate {
    fn encode(&self, block: Vec<u8>) -> rusty_leveldb::Result<Vec<u8>> {
        let mut state = self.state.borrow_mut();
        let state = state.get_or_insert_with(|| {
            flate2::Compress::new(flate2::Compression::new(6), self.zlib_header)
        });
        state.reset();
        let mut out = Vec::with_capacity(block.len() / 2 + 64);
        loop {
            let consumed = state.total_in() as usize;
            let status = state
                .compress_vec(&block[consumed..], &mut out, flate2::FlushCompress::Finish)
                .map_err(compression_error)?;
            if status == flate2::Status::StreamEnd {
                return Ok(out);
            }
            out.reserve(out.capacity().max(4096));
        }
    }

    fn decode(&self, block: Vec<u8>) -> rusty_leveldb::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(block.len() * 4);
        let result = if self.zlib_header {
            flate2::read::ZlibDecoder::new(&block[..]).read_to_end(&mut out)
        } else {
            flate2::read::DeflateDecoder::new(&block[..]).read_to_end(&mut out)
        };
        result.map_err(compression_error)?;
        Ok(out)
    }
}

/// LevelDB options for a Bedrock world.
pub fn options() -> Options {
    let mut list = CompressorList::new();
    list.set_with_id(0, NoneCompressor);
    list.set_with_id(ZLIB_COMPRESSOR_ID, Deflate::new(true));
    list.set_with_id(RAW_DEFLATE_COMPRESSOR_ID, Deflate::new(false));
    Options {
        compressor_list: Rc::new(list),
        compressor: RAW_DEFLATE_COMPRESSOR_ID,
        create_if_missing: true,
        ..Options::default()
    }
}

/// Writes all records into a new database at `path`, then compacts them into tables so
/// the data sits in compressed `.ldb` files rather than only in the log.
pub fn write_all(
    path: &Path,
    records: impl IntoIterator<Item = (Vec<u8>, Vec<u8>)>,
) -> Result<usize, Status> {
    let mut db = DB::open(path, options())?;
    let mut batch = WriteBatch::default();
    let mut in_batch = 0usize;
    let mut total = 0usize;
    for (key, value) in records {
        batch.put(&key, &value);
        in_batch += 1;
        total += 1;
        if in_batch == 512 {
            db.write(std::mem::take(&mut batch), false)?;
            in_batch = 0;
        }
    }
    if in_batch > 0 {
        db.write(batch, false)?;
    }
    db.compact_range(&[0u8], &[0xffu8; 16])?;
    db.close()?;
    Ok(total)
}

/// Opens an existing database to read it back (used by tests and checks).
pub fn open(path: &Path) -> Result<DB, Status> {
    DB::open(
        path,
        Options {
            create_if_missing: false,
            ..options()
        },
    )
}

/// Calls `each` with every key and value of a database, in key order. Opening a database
/// can tidy its files, so read a copy when the original must stay as it is.
pub fn read_all(path: &Path, mut each: impl FnMut(&[u8], &[u8])) -> Result<(), Status> {
    use rusty_leveldb::LdbIterator;
    let mut db = open(path)?;
    let mut iter = db.new_iter()?;
    while iter.advance() {
        if let Some((key, value)) = iter.current() {
            each(&key, &value);
        }
    }
    drop(iter);
    db.close()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_then_read_back() {
        let dir = std::env::temp_dir().join(format!("bpaint-db-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let records: Vec<_> = (0..2000u32)
            .map(|i| (i.to_be_bytes().to_vec(), vec![(i % 251) as u8; 300]))
            .collect();
        write_all(&dir, records.clone()).unwrap();
        // Tables exist, so the data was compressed into them.
        let tables = std::fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|x| x == "ldb")
            })
            .count();
        assert!(tables > 0, "expected .ldb tables after compaction");
        let mut db = open(&dir).unwrap();
        for (k, v) in &records {
            assert_eq!(db.get(k).as_deref(), Some(&v[..]));
        }
        drop(db);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
