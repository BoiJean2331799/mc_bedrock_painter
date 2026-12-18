//! Add-ons in a project: behavior and resource packs kept inside the project file, written
//! into every exported world, and the custom blocks they add.
//!
//! - [`read_addon`] reads a `.mcaddon`, `.mcpack` or `.zip` (packs may sit at any depth,
//!   or in `.mcpack` files inside it) or a folder, and finds each pack by its
//!   `manifest.json`.
//! - [`custom_blocks`] reads the blocks a behavior pack defines (`blocks/*.json`): the
//!   name, the states with a valid value for each, and a colour taken from the block's top
//!   texture in a resource pack, or else its map colour.
//! - Bedrock's JSON allows comments and trailing commas, so files are read loosely.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Cursor, Read};
use std::path::Path;

use bedrock::nbt::Tag;
use bedrock::pack::safe_path;
use bedrock::{Block, PackKind, WorldPack};
use serde::Serialize;
use serde_json::Value;

use crate::{Error, Project, Result};

/// The most an add-on may hold once unzipped, so a broken or hostile file can't fill memory.
pub const MAX_ADDON_BYTES: u64 = 512 * 1024 * 1024;
/// How deep packs may be nested in zips inside zips.
const MAX_DEPTH: usize = 3;

/// One behavior or resource pack.
#[derive(Clone, Debug, PartialEq)]
pub struct Pack {
    pub name: String,
    pub description: String,
    pub kind: PackKind,
    pub uuid: String,
    pub version: [u32; 3],
    /// Every file, by its path inside the pack.
    pub files: Vec<(String, Vec<u8>)>,
}

/// What the app shows about a pack.
#[derive(Clone, Debug, Serialize)]
pub struct PackInfo {
    pub name: String,
    pub description: String,
    /// "behavior" or "resource".
    pub kind: &'static str,
    pub version: String,
    /// Custom blocks the pack adds (behavior packs only).
    pub blocks: usize,
    /// Size of its files in bytes.
    pub bytes: usize,
}

/// A block an add-on adds.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomBlock {
    /// Its identifier, such as `spell:arcane_table`.
    pub id: String,
    /// The name players see.
    pub name: String,
    /// The block with a valid value for every state, ready to write into a world.
    pub block: Block,
    pub colour: [u8; 3],
    /// Light shows through it (glass-like or not a full cube).
    pub see_through: bool,
}

impl Pack {
    pub fn info(&self) -> PackInfo {
        PackInfo {
            name: self.name.clone(),
            description: self.description.clone(),
            kind: match self.kind {
                PackKind::Behavior => "behavior",
                PackKind::Resource => "resource",
            },
            version: self.version.map(|v| v.to_string()).join("."),
            blocks: if self.kind == PackKind::Behavior {
                block_files(self).count()
            } else {
                0
            },
            bytes: self.files.iter().map(|(_, b)| b.len()).sum(),
        }
    }

    pub fn to_world_pack(&self) -> WorldPack {
        WorldPack {
            kind: self.kind,
            uuid: self.uuid.clone(),
            version: self.version,
            files: self.files.clone(),
        }
    }

    fn file(&self, path: &str) -> Option<&[u8]> {
        let want = path.to_ascii_lowercase();
        self.files
            .iter()
            .find(|(p, _)| p.to_ascii_lowercase() == want)
            .map(|(_, b)| b.as_slice())
    }

    /// Builds a pack from its files, reading `manifest.json`.
    pub fn from_files(files: Vec<(String, Vec<u8>)>) -> Result<Pack> {
        let bad = |why: &str| Error::Format(format!("an add-on pack {why}"));
        let manifest = files
            .iter()
            .find(|(p, _)| p.eq_ignore_ascii_case("manifest.json"))
            .ok_or_else(|| bad("has no manifest.json"))?;
        let json =
            loose_json(&manifest.1).ok_or_else(|| bad("has a manifest.json that can't be read"))?;
        let header = json
            .get("header")
            .ok_or_else(|| bad("manifest has no header"))?;
        let uuid = header
            .get("uuid")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("manifest has no uuid"))?
            .to_string();
        let version =
            version_of(header.get("version")).ok_or_else(|| bad("manifest has no version"))?;
        let types: Vec<&str> = json
            .get("modules")
            .and_then(Value::as_array)
            .map(|m| {
                m.iter()
                    .filter_map(|m| m.get("type").and_then(Value::as_str))
                    .collect()
            })
            .unwrap_or_default();
        let kind = if types.contains(&"resources") {
            PackKind::Resource
        } else if types
            .iter()
            .any(|t| matches!(*t, "data" | "script" | "javascript" | "client_data"))
        {
            PackKind::Behavior
        } else {
            return Err(bad(&format!(
                "is not a behavior or resource pack (modules: {})",
                if types.is_empty() {
                    "none".into()
                } else {
                    types.join(", ")
                }
            )));
        };
        let mut pack = Pack {
            name: String::new(),
            description: String::new(),
            kind,
            uuid,
            version,
            files,
        };
        let lang = lang_entries(&pack);
        let text = |key: &str| {
            let raw = header
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            lang.get(&raw).cloned().unwrap_or(raw)
        };
        pack.name = strip_formatting(&text("name"));
        pack.description = strip_formatting(&text("description"));
        if pack.name.trim().is_empty() {
            pack.name = "Unnamed pack".into();
        }
        Ok(pack)
    }
}

/// `[1, 2, 3]` or `"1.2.3"`.
fn version_of(v: Option<&Value>) -> Option<[u32; 3]> {
    match v? {
        Value::Array(a) if a.len() == 3 => {
            let mut out = [0u32; 3];
            for (o, x) in out.iter_mut().zip(a) {
                *o = u32::try_from(x.as_u64()?).ok()?;
            }
            Some(out)
        }
        Value::String(s) => {
            let core = s.split(['-', '+']).next()?;
            let parts: Vec<u32> = core
                .split('.')
                .map(|p| p.parse().ok())
                .collect::<Option<_>>()?;
            (parts.len() == 3).then(|| [parts[0], parts[1], parts[2]])
        }
        _ => None,
    }
}

/// Minecraft's `§` colour codes taken out of a name.
fn strip_formatting(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// `texts/en_US.lang` as key = value pairs.
fn lang_entries(pack: &Pack) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(bytes) = pack.file("texts/en_US.lang") else {
        return out;
    };
    for line in String::from_utf8_lossy(bytes).lines() {
        let line = line.split('\t').next().unwrap_or("");
        let line = match line.find("##") {
            Some(i) => &line[..i],
            None => line,
        };
        if let Some((k, v)) = line.split_once('=') {
            out.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    out
}

/// Reads JSON the way Bedrock does: `//` and `/* */` comments and trailing commas allowed,
/// and a byte order mark at the start.
pub fn loose_json(bytes: &[u8]) -> Option<Value> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    if let Ok(v) = serde_json::from_str(text) {
        return Some(v);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => {
                for n in chars.by_ref() {
                    if n == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for n in chars.by_ref() {
                    if last == '*' && n == '/' {
                        break;
                    }
                    last = n;
                }
                out.push(' ');
            }
            ',' => {
                // A comma followed only by white space and a closing bracket is dropped.
                let rest: String = chars.clone().take_while(|n| n.is_whitespace()).collect();
                let after = chars.clone().nth(rest.chars().count());
                if !matches!(after, Some('}') | Some(']')) {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
    }
    serde_json::from_str(&out).ok()
}

/// Every file of a folder, by its path inside it.
fn folder_files(dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in fs::read_dir(&d)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                stack.push(path);
                continue;
            }
            total += entry.metadata()?.len();
            if total > MAX_ADDON_BYTES {
                return Err(too_big());
            }
            let rel = path
                .strip_prefix(dir)
                .expect("inside the folder")
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, fs::read(&path)?));
        }
    }
    Ok(out)
}

fn too_big() -> Error {
    Error::Format(format!(
        "the add-on is bigger than {} MB once unzipped",
        MAX_ADDON_BYTES / 1024 / 1024
    ))
}

/// Every file of a zip, by its path; files that are zips themselves are opened too, their
/// files listed under their own name as a folder.
fn zip_files(
    bytes: &[u8],
    prefix: &str,
    depth: usize,
    total: &mut u64,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<()> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| Error::Format("the add-on is not a zip file or a folder".into()))?;
    for i in 0..zip.len() {
        let mut file = zip.by_index(i)?;
        if file.is_dir() {
            continue;
        }
        let Some(name) = file.name().ok().and_then(|n| safe_path(&n)) else {
            continue;
        };
        *total += file.size();
        if *total > MAX_ADDON_BYTES {
            return Err(too_big());
        }
        let mut data = Vec::with_capacity(file.size().min(64 << 20) as usize);
        file.by_ref().take(MAX_ADDON_BYTES).read_to_end(&mut data)?;
        let path = format!("{prefix}{name}");
        let lower = name.to_ascii_lowercase();
        if depth < MAX_DEPTH
            && (lower.ends_with(".mcpack")
                || lower.ends_with(".mcaddon")
                || lower.ends_with(".zip"))
        {
            zip_files(&data, &format!("{path}/"), depth + 1, total, out)?;
        } else {
            out.push((path, data));
        }
    }
    Ok(())
}

/// Reads an add-on file or folder and returns its packs.
pub fn read_addon(path: &Path) -> Result<Vec<Pack>> {
    let files = if path.is_dir() {
        folder_files(path)?
    } else {
        let bytes = fs::read(path)?;
        let mut out = Vec::new();
        zip_files(&bytes, "", 0, &mut 0, &mut out)?;
        out
    };
    split_packs(files)
}

/// Splits files into packs: each `manifest.json` starts one at its folder; a file belongs
/// to the deepest pack folder it is in. Files outside every pack are left out.
pub fn split_packs(files: Vec<(String, Vec<u8>)>) -> Result<Vec<Pack>> {
    let mut roots: Vec<String> = files
        .iter()
        .filter_map(|(p, _)| {
            let lower = p.to_ascii_lowercase();
            if lower == "manifest.json" {
                Some(String::new())
            } else {
                lower
                    .ends_with("/manifest.json")
                    .then(|| p[..p.len() - "manifest.json".len()].to_string())
            }
        })
        .collect();
    // Deepest first, so each file goes to the most specific pack.
    roots.sort_by_key(|r| std::cmp::Reverse(r.len()));
    roots.dedup();
    if roots.is_empty() {
        return Err(Error::Format(
            "no pack found: the add-on has no manifest.json".into(),
        ));
    }
    let mut grouped: BTreeMap<String, Vec<(String, Vec<u8>)>> = BTreeMap::new();
    for (path, bytes) in files {
        if let Some(root) = roots.iter().find(|r| path.starts_with(r.as_str())) {
            grouped
                .entry(root.clone())
                .or_default()
                .push((path[root.len()..].to_string(), bytes));
        }
    }
    let mut packs = Vec::new();
    let mut problems = Vec::new();
    for (root, files) in grouped {
        match Pack::from_files(files) {
            Ok(p) => packs.push(p),
            Err(e) => problems.push(format!(
                "{}: {e}",
                if root.is_empty() { "/" } else { &root }
            )),
        }
    }
    if packs.is_empty() {
        return Err(Error::Format(problems.join("; ")));
    }
    // Behavior packs first, then by name, so the list reads the same every time.
    packs.sort_by(|a, b| {
        (a.kind != PackKind::Behavior, &a.name).cmp(&(b.kind != PackKind::Behavior, &b.name))
    });
    Ok(packs)
}

fn block_files(pack: &Pack) -> impl Iterator<Item = &(String, Vec<u8>)> {
    pack.files.iter().filter(|(p, _)| {
        let lower = p.to_ascii_lowercase();
        lower.starts_with("blocks/") && lower.ends_with(".json")
    })
}

/// Resource pack lookups across every resource pack.
struct Resources<'a> {
    packs: Vec<&'a Pack>,
    /// terrain_texture.json short name → texture paths, from every pack.
    textures: HashMap<String, String>,
    /// blocks.json entries.
    blocks: HashMap<String, Value>,
    lang: HashMap<String, String>,
}

impl<'a> Resources<'a> {
    fn new(all: &'a [Pack]) -> Self {
        let packs: Vec<&Pack> = all
            .iter()
            .filter(|p| p.kind == PackKind::Resource)
            .collect();
        let mut textures = HashMap::new();
        let mut blocks = HashMap::new();
        let mut lang = HashMap::new();
        for p in &packs {
            if let Some(data) = p
                .file("textures/terrain_texture.json")
                .and_then(loose_json)
                .and_then(|j| j.get("texture_data").cloned())
                .and_then(|d| d.as_object().cloned())
            {
                for (k, v) in data {
                    if let Some(path) = texture_path(v.get("textures")) {
                        textures.insert(k, path);
                    }
                }
            }
            if let Some(obj) = p
                .file("blocks.json")
                .and_then(loose_json)
                .and_then(|j| j.as_object().cloned())
            {
                for (k, v) in obj {
                    blocks.insert(k, v);
                }
            }
            lang.extend(lang_entries(p));
        }
        for p in all.iter().filter(|p| p.kind == PackKind::Behavior) {
            for (k, v) in lang_entries(p) {
                lang.entry(k).or_insert(v);
            }
        }
        Resources {
            packs,
            textures,
            blocks,
            lang,
        }
    }

    /// The average colour of a texture by its short name, where it is a PNG.
    fn colour(&self, short: &str) -> Option<([u8; 3], bool)> {
        let path = self
            .textures
            .get(short)
            .cloned()
            .unwrap_or_else(|| short.to_string());
        let file = format!("{path}.png");
        self.packs
            .iter()
            .find_map(|p| p.file(&file))
            .and_then(average_colour)
    }
}

/// The first path in a terrain_texture.json `textures` entry: a string, a list (variations)
/// or an object with `path`.
fn texture_path(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => a.iter().find_map(|x| texture_path(Some(x))),
        Value::Object(o) => o.get("path").and_then(Value::as_str).map(str::to_string),
        _ => None,
    }
}

/// The average colour of a PNG's pixels that aren't see-through, and whether a good part of
/// it is see-through.
pub fn average_colour(bytes: &[u8]) -> Option<([u8; 3], bool)> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    if info.width as u64 * info.height as u64 > 4096 * 4096 {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..frame.buffer_size()];
    let channels = match frame.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    let (mut sum, mut n, mut clear) = ([0u64; 3], 0u64, 0u64);
    for px in data.chunks_exact(channels) {
        let (rgb, a) = match channels {
            1 => ([px[0]; 3], 255),
            2 => ([px[0]; 3], px[1]),
            3 => ([px[0], px[1], px[2]], 255),
            _ => ([px[0], px[1], px[2]], px[3]),
        };
        if a < 128 {
            clear += 1;
            continue;
        }
        for (s, c) in sum.iter_mut().zip(rgb) {
            *s += u64::from(c);
        }
        n += 1;
    }
    (n > 0).then(|| (sum.map(|s| (s / n) as u8), clear * 4 > n + clear))
}

/// A colour made from a name, for blocks without a texture or map colour.
fn name_colour(id: &str) -> [u8; 3] {
    let mut h: u32 = 2166136261;
    for b in id.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(16777619);
    }
    [
        100 + (h & 0x7f) as u8,
        100 + ((h >> 8) & 0x7f) as u8,
        100 + ((h >> 16) & 0x7f) as u8,
    ]
}

fn hex_colour(v: &Value) -> Option<[u8; 3]> {
    match v {
        Value::String(s) => {
            let s = s.trim_start_matches('#');
            if s.len() != 6 {
                return None;
            }
            let n = u32::from_str_radix(s, 16).ok()?;
            Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
        }
        Value::Array(a) if a.len() >= 3 => {
            let f = |i: usize| a[i].as_f64().map(|x| if x <= 1.0 { x * 255.0 } else { x });
            Some([f(0)? as u8, f(1)? as u8, f(2)? as u8])
        }
        _ => None,
    }
}

/// A valid value for a state, from the block's `states` (or older `properties`) entry: the
/// first of a list, or the lowest of a range.
fn first_state_value(v: &Value) -> Option<Tag> {
    let one = |x: &Value| match x {
        Value::Bool(b) => Some(Tag::bool(*b)),
        Value::Number(n) => n.as_i64().map(|i| Tag::Int(i as i32)),
        Value::String(s) => Some(Tag::String(s.clone())),
        _ => None,
    };
    match v {
        Value::Array(a) => a.first().and_then(one),
        Value::Object(o) => match o.get("values")? {
            Value::Object(r) => r
                .get("min")
                .and_then(Value::as_i64)
                .map(|i| Tag::Int(i as i32)),
            other => first_state_value(other),
        },
        _ => None,
    }
}

/// States that block traits add, with a valid value each.
fn trait_states(traits: &Value) -> Vec<(String, Tag)> {
    let mut out = Vec::new();
    let enabled = |name: &str| -> Vec<String> {
        traits
            .get(name)
            .and_then(|t| t.get("enabled_states"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    for s in enabled("minecraft:placement_direction") {
        let v = match s.as_str() {
            "minecraft:cardinal_direction" => "north",
            "minecraft:facing_direction" => "down",
            _ => continue,
        };
        out.push((s, Tag::string(v)));
    }
    for s in enabled("minecraft:placement_position") {
        let v = match s.as_str() {
            "minecraft:block_face" => "down",
            "minecraft:vertical_half" => "bottom",
            _ => continue,
        };
        out.push((s, Tag::string(v)));
    }
    for s in enabled("minecraft:connection") {
        if s == "minecraft:cardinal_connections" {
            for side in ["north", "east", "south", "west"] {
                out.push((format!("minecraft:connection_{side}"), Tag::bool(false)));
            }
        }
    }
    out
}

/// The texture short name of a block's top face, and whether it renders see-through.
fn top_texture(components: &Value, rp_entry: Option<&Value>) -> (Option<String>, bool) {
    if let Some(m) = components
        .get("minecraft:material_instances")
        .and_then(Value::as_object)
    {
        let resolve = |key: &str| {
            let mut v = m.get(key)?;
            // An instance can name another instance instead of a texture.
            for _ in 0..4 {
                match v {
                    Value::String(s) => v = m.get(s.as_str())?,
                    _ => break,
                }
            }
            Some(v)
        };
        if let Some(inst) = resolve("up").or_else(|| resolve("*")) {
            let texture = inst
                .get("texture")
                .and_then(Value::as_str)
                .map(str::to_string);
            let method = inst
                .get("render_method")
                .and_then(Value::as_str)
                .unwrap_or("opaque");
            return (
                texture,
                matches!(method, "blend" | "alpha_test" | "alpha_test_single_sided"),
            );
        }
    }
    let from_rp = rp_entry
        .and_then(|e| e.get("textures"))
        .and_then(|t| match t {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => o
                .get("up")
                .or_else(|| o.get("side"))
                .and_then(Value::as_str)
                .map(str::to_string),
            _ => None,
        });
    (from_rp, false)
}

/// The blocks every behavior pack adds, in pack order, each once.
pub fn custom_blocks(packs: &[Pack]) -> Vec<CustomBlock> {
    let res = Resources::new(packs);
    let mut out: Vec<CustomBlock> = Vec::new();
    for pack in packs.iter().filter(|p| p.kind == PackKind::Behavior) {
        let mut files: Vec<_> = block_files(pack).collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, bytes) in files {
            let Some(json) = loose_json(bytes) else {
                continue;
            };
            let Some(def) = json.get("minecraft:block") else {
                continue;
            };
            let desc = def.get("description").cloned().unwrap_or(Value::Null);
            let Some(id) = desc.get("identifier").and_then(Value::as_str) else {
                continue;
            };
            if !id.contains(':') || id.starts_with("minecraft:") || out.iter().any(|b| b.id == id) {
                continue;
            }
            let mut states: Vec<(String, Tag)> = Vec::new();
            for key in ["states", "properties"] {
                if let Some(obj) = desc.get(key).and_then(Value::as_object) {
                    for (k, v) in obj {
                        if let Some(t) = first_state_value(v) {
                            states.push((k.clone(), t));
                        }
                    }
                }
            }
            if let Some(traits) = desc.get("traits") {
                states.extend(trait_states(traits));
            }
            states.sort_by(|a, b| a.0.cmp(&b.0));
            states.dedup_by(|a, b| a.0 == b.0);
            let components = def.get("components").cloned().unwrap_or(Value::Null);
            let geometry = match components.get("minecraft:geometry") {
                Some(Value::String(s)) => s.clone(),
                Some(Value::Object(o)) => o
                    .get("identifier")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                _ => "minecraft:geometry.full_block".into(),
            };
            let (texture, mut see_through) = top_texture(&components, res.blocks.get(id));
            if geometry != "minecraft:geometry.full_block" {
                see_through = true;
            }
            let from_texture = texture.as_deref().and_then(|t| res.colour(t));
            let colour = match from_texture {
                Some((c, clear)) => {
                    see_through |= clear;
                    c
                }
                None => components
                    .get("minecraft:map_color")
                    .and_then(|v| match v {
                        Value::Object(o) => o.get("color").and_then(hex_colour),
                        other => hex_colour(other),
                    })
                    .unwrap_or_else(|| name_colour(id)),
            };
            let name = components
                .get("minecraft:display_name")
                .and_then(Value::as_str)
                .map(|n| res.lang.get(n).cloned().unwrap_or_else(|| n.to_string()))
                .or_else(|| res.lang.get(&format!("tile.{id}.name")).cloned())
                .unwrap_or_else(|| pretty_id(id));
            let mut block = Block::new(id);
            block.states = states;
            out.push(CustomBlock {
                id: id.to_string(),
                name: strip_formatting(&name),
                block,
                colour,
                see_through,
            });
        }
    }
    out
}

/// `spell:arcane_table` → `Arcane table`.
fn pretty_id(id: &str) -> String {
    let name = id.split(':').nth(1).unwrap_or(id).replace('_', " ");
    let mut c = name.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => id.to_string(),
    }
}

/// The most add-on blocks that can be painted as ground: their app ground codes
/// ([`crate::preview::PAINTED`] plus the painted value) must fit in one byte.
pub const MAX_ADDON_GROUND: usize = 200;

/// A ground type an add-on block gives, for the app's list.
#[derive(Clone, Debug, Serialize)]
pub struct GroundType {
    pub name: String,
    pub colour: [u8; 3],
    /// Whether an add-on in the project still defines the block.
    pub present: bool,
}

impl Project {
    /// The packs in the project, in the order they are kept.
    pub fn packs(&self) -> Vec<PackInfo> {
        self.addons.iter().map(Pack::info).collect()
    }

    /// The blocks the project's add-ons add.
    pub fn custom_blocks(&self) -> &[CustomBlock] {
        &self.custom
    }

    /// Adds the packs of an add-on file or folder. A pack with the uuid of one already in
    /// the project replaces it, so a newer version of an add-on updates it. Returns the
    /// names of the packs added.
    pub fn add_addon(&mut self, path: &Path) -> Result<Vec<String>> {
        self.add_packs(read_addon(path)?)
    }

    /// Adds packs already read with [`read_addon`]; see [`Project::add_addon`].
    pub fn add_packs(&mut self, packs: Vec<Pack>) -> Result<Vec<String>> {
        let names = packs.iter().map(|p| p.name.clone()).collect();
        for pack in packs {
            match self.addons.iter_mut().find(|p| p.uuid == pack.uuid) {
                Some(old) => *old = pack,
                None => self.addons.push(pack),
            }
        }
        self.addons_changed();
        Ok(names)
    }

    /// Takes a pack out of the project. Ground painted with its blocks stays painted and
    /// comes back with the pack.
    pub fn remove_pack(&mut self, index: usize) -> Result<()> {
        if index >= self.addons.len() {
            return Err(Error::Format("there is no such add-on pack".into()));
        }
        self.addons.remove(index);
        self.addons_changed();
        Ok(())
    }

    fn addons_changed(&mut self) {
        self.custom = custom_blocks(&self.addons);
        for b in &self.custom {
            if !self.ground_blocks.contains(&b.id) {
                self.ground_blocks.push(b.id.clone());
            }
        }
        // A painted value is one byte, and so is the app's ground code for it.
        self.ground_blocks.truncate(MAX_ADDON_GROUND);
        self.unsaved = true;
    }

    /// Add-on ground types, in painted-value order after the built-in ones.
    pub fn ground_types(&self) -> Vec<GroundType> {
        self.ground_blocks
            .iter()
            .map(|id| match self.custom.iter().find(|b| &b.id == id) {
                Some(b) => GroundType {
                    name: b.name.clone(),
                    colour: b.colour,
                    present: true,
                },
                None => GroundType {
                    name: pretty_id(id),
                    colour: name_colour(id),
                    present: false,
                },
            })
            .collect()
    }

    /// The block written for add-on ground type `i`: the add-on's block with its states,
    /// or the bare name when the add-on is no longer in the project.
    pub fn ground_block(&self, i: usize) -> Block {
        let id = &self.ground_blocks[i];
        self.custom
            .iter()
            .find(|b| &b.id == id)
            .map(|b| b.block.clone())
            .unwrap_or_else(|| Block::new(id))
    }

    /// The map colour of painted ground value `v` (1-based), built-in or from an add-on.
    pub fn ground_colour(&self, v: u8) -> Option<[u8; 3]> {
        let i = usize::from(v).checked_sub(1)?;
        let builtin = terrain::paint::TERRAINS.len();
        if i < builtin {
            return Some(terrain::paint::TERRAINS[i].colour);
        }
        let id = self.ground_blocks.get(i - builtin)?;
        Some(
            self.custom
                .iter()
                .find(|b| &b.id == id)
                .map_or_else(|| name_colour(id), |b| b.colour),
        )
    }

    /// How many ground types can be painted, built-in and from add-ons.
    pub fn ground_type_count(&self) -> usize {
        terrain::paint::TERRAINS.len() + self.ground_blocks.len()
    }

    /// A block's colour and whether light shows through it, add-on blocks included.
    pub fn block_colour(&self, block: &Block) -> ([u8; 3], bool) {
        match self.custom.iter().find(|b| b.id == block.name) {
            Some(b) => (b.colour, b.see_through),
            None => crate::colours::block_colour(block),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
        list.iter()
            .map(|(p, s)| (p.to_string(), s.as_bytes().to_vec()))
            .collect()
    }

    const BP_MANIFEST: &str = r#"{
        // comments are allowed
        "format_version": 2,
        "header": { "name": "pack.name", "description": "Spells", "uuid": "aaaa-1",
                    "version": [0, 21, 0], },
        "modules": [ { "type": "data", "uuid": "b", "version": [0, 21, 0] } ]
    }"#;
    const RP_MANIFEST: &str = r#"{ "format_version": 3,
        "header": { "name": "§6Spell Book Resources", "uuid": "rrrr-1", "version": "1.2.3" },
        "modules": [ { "type": "resources", "uuid": "c", "version": "1.2.3" } ] }"#;

    fn png_of(rgba: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 2, 2);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&rgba.repeat(4)).unwrap();
        }
        out
    }

    #[test]
    fn loose_json_takes_comments_and_trailing_commas() {
        let v = loose_json(br#"{ "a": [1, 2, ], /* x */ "b": "//not a comment", }"#).unwrap();
        assert_eq!(v["a"], serde_json::json!([1, 2]));
        assert_eq!(v["b"], "//not a comment");
    }

    #[test]
    fn packs_are_found_by_manifest_and_read() {
        let mut list = files(&[
            ("SpellBook/behavior_pack/manifest.json", BP_MANIFEST),
            (
                "SpellBook/behavior_pack/texts/en_US.lang",
                "pack.name=Spell Book\n",
            ),
            (
                "SpellBook/behavior_pack/blocks/table.json",
                r##"{ "format_version": "1.21.60", "minecraft:block": {
                    "description": { "identifier": "spell:arcane_table",
                        "states": { "spell:lit": [false, true], "spell:level": { "values": { "min": 2, "max": 5 } } },
                        "traits": { "minecraft:placement_direction": { "enabled_states": ["minecraft:cardinal_direction"] } } },
                    "components": { "minecraft:display_name": "Arcane Table",
                        "minecraft:material_instances": { "*": { "texture": "side" }, "up": { "texture": "top" } },
                        "minecraft:map_color": "#4e2870" } } }"##,
            ),
            (
                "SpellBook/behavior_pack/blocks/plain.json",
                r##"{ "minecraft:block": { "description": { "identifier": "spell:plain_stone" },
                    "components": { "minecraft:map_color": "#102030" } } }"##,
            ),
            ("SpellBook/resource_pack/manifest.json", RP_MANIFEST),
            (
                "SpellBook/resource_pack/textures/terrain_texture.json",
                r#"{ "texture_data": { "top": { "textures": "textures/blocks/table_top" } } }"#,
            ),
            ("readme.txt", "not in a pack"),
        ]);
        list.push((
            "SpellBook/resource_pack/textures/blocks/table_top.png".into(),
            png_of([200, 100, 50, 255]),
        ));
        let packs = split_packs(list).unwrap();
        assert_eq!(packs.len(), 2);
        assert_eq!(packs[0].name, "Spell Book");
        assert_eq!(packs[0].kind, PackKind::Behavior);
        assert_eq!(packs[0].version, [0, 21, 0]);
        assert!(packs[0].files.iter().any(|(p, _)| p == "blocks/table.json"));
        assert_eq!(packs[1].name, "Spell Book Resources");
        assert_eq!(packs[1].version, [1, 2, 3]);
        assert_eq!(packs[0].info().blocks, 2);

        let blocks = custom_blocks(&packs);
        assert_eq!(blocks.len(), 2);
        let table = blocks
            .iter()
            .find(|b| b.id == "spell:arcane_table")
            .unwrap();
        assert_eq!(table.name, "Arcane Table");
        // The top texture wins over the map colour.
        assert_eq!(table.colour, [200, 100, 50]);
        assert!(!table.see_through);
        assert_eq!(
            table.block.states,
            vec![
                (
                    "minecraft:cardinal_direction".to_string(),
                    Tag::string("north")
                ),
                ("spell:level".to_string(), Tag::Int(2)),
                ("spell:lit".to_string(), Tag::bool(false)),
            ]
        );
        let plain = blocks.iter().find(|b| b.id == "spell:plain_stone").unwrap();
        assert_eq!(plain.name, "Plain stone");
        assert_eq!(plain.colour, [0x10, 0x20, 0x30]);
    }

    #[test]
    fn nested_mcpacks_in_a_zip_are_opened() {
        let zip_of = |list: Vec<(String, Vec<u8>)>| {
            let mut out = Cursor::new(Vec::new());
            {
                let mut z = zip::ZipWriter::new(&mut out);
                for (p, b) in list {
                    z.start_file(p, zip::write::SimpleFileOptions::default())
                        .unwrap();
                    std::io::Write::write_all(&mut z, &b).unwrap();
                }
                z.finish().unwrap();
            }
            out.into_inner()
        };
        let bp = zip_of(files(&[("manifest.json", BP_MANIFEST)]));
        let rp = zip_of(files(&[("manifest.json", RP_MANIFEST)]));
        let addon = zip_of(vec![("a.mcpack".into(), bp), ("b.mcpack".into(), rp)]);
        let dir = std::env::temp_dir().join(format!("bp-addon-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("x.mcaddon");
        fs::write(&file, addon).unwrap();
        let packs = read_addon(&file).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(packs.len(), 2);
        assert_eq!(packs[0].uuid, "aaaa-1");
        assert_eq!(packs[1].uuid, "rrrr-1");
    }

    #[test]
    fn a_zip_without_packs_is_refused() {
        assert!(split_packs(files(&[("x.txt", "hi")])).is_err());
        let bad = files(&[(
            "manifest.json",
            r#"{"header":{"uuid":"a","version":[1,0,0]},"modules":[{"type":"skin_pack"}]}"#,
        )]);
        assert!(split_packs(bad).is_err());
    }
}
