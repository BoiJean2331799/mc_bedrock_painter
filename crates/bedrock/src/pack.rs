//! Add-on packs inside a world: each pack's files go in `behavior_packs/NAME/` or
//! `resource_packs/NAME/`, and `world_behavior_packs.json` / `world_resource_packs.json`
//! turn them on, by the uuid and version in the pack's `manifest.json`. The game, and a
//! Bedrock Dedicated Server, load packs from the world's own folders.

/// Behavior packs hold blocks, items, entities and scripts; resource packs hold textures,
/// models and sounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackKind {
    Behavior,
    Resource,
}

impl PackKind {
    /// The world folder that holds packs of this kind.
    pub fn folder(self) -> &'static str {
        match self {
            PackKind::Behavior => "behavior_packs",
            PackKind::Resource => "resource_packs",
        }
    }

    /// The file that turns packs of this kind on for the world.
    pub fn list_file(self) -> &'static str {
        match self {
            PackKind::Behavior => "world_behavior_packs.json",
            PackKind::Resource => "world_resource_packs.json",
        }
    }
}

/// One pack to write into a world.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldPack {
    pub kind: PackKind,
    /// The header uuid from `manifest.json`.
    pub uuid: String,
    /// The header version from `manifest.json`.
    pub version: [u32; 3],
    /// Every file of the pack, by its path inside the pack (`manifest.json`, `blocks/a.json`).
    pub files: Vec<(String, Vec<u8>)>,
}

/// A folder name made from a pack's name: letters, digits, `-` and `_` only.
pub fn folder_name(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    out = out.trim_matches('_').to_string();
    if out.is_empty() { "pack".into() } else { out }
}

/// The text of `world_behavior_packs.json` or `world_resource_packs.json` for these packs,
/// followed by `others`: entries already in the world's list, kept as they were written.
pub fn list_json(packs: &[&WorldPack], others: &[String]) -> String {
    let entries: Vec<String> = packs
        .iter()
        .map(|p| {
            format!(
                "  {{ \"pack_id\": \"{}\", \"version\": [{}, {}, {}] }}",
                json_escape(&p.uuid),
                p.version[0],
                p.version[1],
                p.version[2]
            )
        })
        .chain(others.iter().map(|raw| format!("  {}", raw.trim())))
        .collect();
    format!("[\n{}\n]\n", entries.join(",\n"))
}

/// The entries of a world's pack list file, each as its pack uuid and its raw text, so an
/// update can keep packs someone else turned on. Only the top-level `{...}` objects are
/// read; a file that isn't a list gives nothing.
pub fn list_entries(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let (mut depth, mut start, mut in_string, mut escaped) = (0usize, None, false, false);
    for (i, c) in text.char_indices() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '{' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0
                    && let Some(s) = start.take()
                {
                    let raw = &text[s..=i];
                    if let Some(uuid) = string_after(raw, "\"pack_id\"") {
                        out.push((uuid, raw.to_string()));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// The first quoted string after `key` and its colon.
fn string_after(text: &str, key: &str) -> Option<String> {
    let rest = &text[text.find(key)? + key.len()..];
    let rest = rest
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string())
}

fn json_escape(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            '"' => vec!['\\', '"'],
            '\\' => vec!['\\', '\\'],
            c if (c as u32) < 0x20 => format!("\\u{:04x}", c as u32).chars().collect(),
            c => vec![c],
        })
        .collect()
}

/// A file path inside a pack that is safe to write under the pack's folder: relative,
/// with no `..`, no drive letter and no empty parts.
pub fn safe_path(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let parts: Vec<&str> = path
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.is_empty() || parts.iter().any(|p| *p == ".." || p.contains(':')) {
        return None;
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_json_names_each_pack() {
        let p = WorldPack {
            kind: PackKind::Behavior,
            uuid: "9554c670-6273-461d-b821-e3512479b5a7".into(),
            version: [0, 21, 0],
            files: vec![],
        };
        assert_eq!(
            list_json(&[&p], &[]),
            "[\n  { \"pack_id\": \"9554c670-6273-461d-b821-e3512479b5a7\", \"version\": [0, 21, 0] }\n]\n"
        );
        assert_eq!(list_json(&[], &[]), "[\n\n]\n");
        let entries = list_entries(
            "[ {\"pack_id\" : \"aaa\", \"version\": [1,0,0]}, // note\n {\"version\":[2,0,0], \"pack_id\": \"b}b\"} ]",
        );
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].0, "aaa");
        assert_eq!(entries[1].0, "b}b");
        assert_eq!(
            list_json(&[&p], &[entries[1].1.clone()]),
            "[\n  { \"pack_id\": \"9554c670-6273-461d-b821-e3512479b5a7\", \"version\": [0, 21, 0] },\n  {\"version\":[2,0,0], \"pack_id\": \"b}b\"}\n]\n"
        );
    }

    #[test]
    fn unsafe_paths_are_refused() {
        assert_eq!(safe_path("blocks/a.json").as_deref(), Some("blocks/a.json"));
        assert_eq!(safe_path("./x\\y.png").as_deref(), Some("x/y.png"));
        assert_eq!(safe_path("../evil"), None);
        assert_eq!(safe_path("a/../../b"), None);
        assert_eq!(safe_path("C:/x"), None);
        assert_eq!(safe_path(""), None);
        assert_eq!(folder_name("Spell Book!"), "Spell_Book");
        assert_eq!(folder_name("??"), "pack");
    }
}
