//! Little-endian NBT, the form Bedrock uses on disk (level.dat, block palettes, block entities).
//!
//! Java Edition writes NBT big-endian; Bedrock writes every number little-endian and every
//! string as a 2-byte little-endian length followed by UTF-8.

use std::fmt;

/// One NBT value. A compound keeps its entries in the order they were added.
#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(Vec<Tag>),
    Compound(Compound),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

/// The entries of a compound, in order.
pub type Compound = Vec<(String, Tag)>;

impl Tag {
    /// The type id written before each named tag.
    pub fn id(&self) -> u8 {
        match self {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(_) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }

    /// A boolean, which NBT stores as a byte.
    pub fn bool(value: bool) -> Tag {
        Tag::Byte(value as i8)
    }

    pub fn string(value: impl Into<String>) -> Tag {
        Tag::String(value.into())
    }

    /// Looks up an entry of a compound by name.
    pub fn get(&self, name: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(entries) => entries.iter().find(|(k, _)| k == name).map(|(_, v)| v),
            _ => None,
        }
    }
}

/// Why bytes could not be read as NBT.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NbtError(pub String);

impl fmt::Display for NbtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NBT error: {}", self.0)
    }
}

impl std::error::Error for NbtError {}

// ---------- writing ----------

/// Writes a named root compound, as a file or palette entry holds it.
pub fn write_root(out: &mut Vec<u8>, name: &str, root: &Compound) {
    out.push(10);
    write_string(out, name);
    write_compound(out, root);
}

/// The bytes of a root compound with an empty name.
pub fn to_bytes(root: &Compound) -> Vec<u8> {
    let mut out = Vec::new();
    write_root(&mut out, "", root);
    out
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    let len = u16::try_from(bytes.len()).expect("NBT strings hold at most 65535 bytes");
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(bytes);
}

fn write_compound(out: &mut Vec<u8>, entries: &Compound) {
    for (name, tag) in entries {
        out.push(tag.id());
        write_string(out, name);
        write_payload(out, tag);
    }
    out.push(0); // TAG_End
}

fn write_payload(out: &mut Vec<u8>, tag: &Tag) {
    match tag {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_le_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_le_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_le_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_le_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_le_bytes()),
        Tag::ByteArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_le_bytes());
            out.extend(v.iter().map(|b| *b as u8));
        }
        Tag::String(s) => write_string(out, s),
        Tag::List(items) => {
            // An empty list has element type End.
            let id = items.first().map_or(0, Tag::id);
            debug_assert!(
                items.iter().all(|t| t.id() == id),
                "NBT list items must share a type"
            );
            out.push(id);
            out.extend_from_slice(&(items.len() as i32).to_le_bytes());
            for item in items {
                write_payload(out, item);
            }
        }
        Tag::Compound(entries) => write_compound(out, entries),
        Tag::IntArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_le_bytes());
            for x in v {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        Tag::LongArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_le_bytes());
            for x in v {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
}

// ---------- reading ----------

/// Reads one named root compound from the start of `bytes`.
/// Returns its name, its entries and how many bytes it took.
pub fn read_root(bytes: &[u8]) -> Result<(String, Compound, usize), NbtError> {
    let mut r = Reader { bytes, pos: 0 };
    let id = r.u8()?;
    if id != 10 {
        return Err(NbtError(format!(
            "root tag has type {id}, expected a compound (10)"
        )));
    }
    let name = r.string()?;
    let entries = r.compound(0)?;
    Ok((name, entries, r.pos))
}

const MAX_DEPTH: usize = 512;

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], NbtError> {
        let end = self
            .pos
            .checked_add(n)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| NbtError(format!("ran out of bytes at offset {}", self.pos)))?;
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, NbtError> {
        Ok(self.take(1)?[0])
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], NbtError> {
        Ok(self.take(N)?.try_into().unwrap())
    }

    fn len(&mut self) -> Result<usize, NbtError> {
        let n = i32::from_le_bytes(self.array()?);
        usize::try_from(n).map_err(|_| NbtError(format!("negative length {n}")))
    }

    fn string(&mut self) -> Result<String, NbtError> {
        let len = u16::from_le_bytes(self.array()?) as usize;
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|e| NbtError(format!("bad UTF-8: {e}")))
    }

    fn compound(&mut self, depth: usize) -> Result<Compound, NbtError> {
        if depth > MAX_DEPTH {
            return Err(NbtError("nested too deeply".into()));
        }
        let mut entries = Vec::new();
        loop {
            let id = self.u8()?;
            if id == 0 {
                return Ok(entries);
            }
            let name = self.string()?;
            let tag = self.payload(id, depth + 1)?;
            entries.push((name, tag));
        }
    }

    fn payload(&mut self, id: u8, depth: usize) -> Result<Tag, NbtError> {
        Ok(match id {
            1 => Tag::Byte(self.u8()? as i8),
            2 => Tag::Short(i16::from_le_bytes(self.array()?)),
            3 => Tag::Int(i32::from_le_bytes(self.array()?)),
            4 => Tag::Long(i64::from_le_bytes(self.array()?)),
            5 => Tag::Float(f32::from_le_bytes(self.array()?)),
            6 => Tag::Double(f64::from_le_bytes(self.array()?)),
            7 => {
                let n = self.len()?;
                Tag::ByteArray(self.take(n)?.iter().map(|b| *b as i8).collect())
            }
            8 => Tag::String(self.string()?),
            9 => {
                let item_id = self.u8()?;
                let n = self.len()?;
                let mut items = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    items.push(self.payload(item_id, depth + 1)?);
                }
                Tag::List(items)
            }
            10 => Tag::Compound(self.compound(depth)?),
            11 => {
                let n = self.len()?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(i32::from_le_bytes(self.array()?));
                }
                Tag::IntArray(v)
            }
            12 => {
                let n = self.len()?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(i64::from_le_bytes(self.array()?));
                }
                Tag::LongArray(v)
            }
            other => return Err(NbtError(format!("unknown tag type {other}"))),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_every_type() {
        let root: Compound = vec![
            ("b".into(), Tag::Byte(-3)),
            ("s".into(), Tag::Short(-300)),
            ("i".into(), Tag::Int(123_456)),
            ("l".into(), Tag::Long(-9_000_000_000)),
            ("f".into(), Tag::Float(1.5)),
            ("d".into(), Tag::Double(-2.25)),
            ("ba".into(), Tag::ByteArray(vec![1, -1, 2])),
            ("str".into(), Tag::string("été")),
            ("list".into(), Tag::List(vec![Tag::Int(1), Tag::Int(2)])),
            ("empty".into(), Tag::List(vec![])),
            (
                "c".into(),
                Tag::Compound(vec![("x".into(), Tag::bool(true))]),
            ),
            ("ia".into(), Tag::IntArray(vec![7, -7])),
            ("la".into(), Tag::LongArray(vec![1 << 40])),
        ];
        let bytes = to_bytes(&root);
        let (name, back, used) = read_root(&bytes).unwrap();
        assert_eq!(name, "");
        assert_eq!(back, root);
        assert_eq!(used, bytes.len());
    }

    #[test]
    fn numbers_are_little_endian() {
        let bytes = to_bytes(&vec![("v".into(), Tag::Int(1))]);
        // 0x0a, name len 0 0, then tag 3, name len 1 0, 'v', then 01 00 00 00, end.
        assert_eq!(bytes, vec![10, 0, 0, 3, 1, 0, b'v', 1, 0, 0, 0, 0]);
    }

    #[test]
    fn truncated_input_is_an_error() {
        let bytes = to_bytes(&vec![("v".into(), Tag::Long(5))]);
        assert!(read_root(&bytes[..bytes.len() - 3]).is_err());
    }
}
