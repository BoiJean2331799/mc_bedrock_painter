//! Downloads the block textures of Minecraft's vanilla resource pack for the structure
//! editor, from Mojang's own bedrock-samples repository on GitHub. Nothing Mojang made
//! ships with the app: the files are fetched only when the user asks, and the editor keeps
//! them for next time.
//!
//! Only what the editor reads is fetched: `blocks.json`, `textures/terrain_texture.json`
//! and every block picture the second one names (about 1300 small files).

use std::io::{Cursor, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig};

/// Where the vanilla resource pack's files are, on Mojang's bedrock-samples repository.
const BASE: &str = "https://raw.githubusercontent.com/Mojang/bedrock-samples/main/resource_pack/";
/// Downloads at the same time.
const WORKERS: usize = 12;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        // The computer's own certificates, so it works behind a company's proxy too.
        .tls_config(
            TlsConfig::builder()
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent("bedrock-painter")
        .build()
        .into()
}

fn get(agent: &ureq::Agent, path: &str) -> Result<Option<Vec<u8>>, String> {
    match agent.get(format!("{BASE}{path}")).call() {
        Ok(mut response) => response
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()
            .map(Some)
            .map_err(|e| format!("{path}: {e}")),
        Err(ureq::Error::StatusCode(404)) => Ok(None),
        Err(e) => Err(format!("could not download {path}: {e}")),
    }
}

/// Every `textures/...` path named in `terrain_texture.json`.
pub fn picture_paths(terrain_texture: &[u8]) -> Result<Vec<String>, String> {
    // The file starts with a `//` comment, which JSON doesn't allow.
    let text = String::from_utf8_lossy(terrain_texture);
    let text: String = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("terrain_texture.json: {e}"))?;
    let mut paths = Vec::new();
    fn walk(v: &serde_json::Value, out: &mut Vec<String>) {
        match v {
            serde_json::Value::String(s) if s.starts_with("textures/") => out.push(s.clone()),
            serde_json::Value::Array(a) => a.iter().for_each(|v| walk(v, out)),
            serde_json::Value::Object(o) => o.values().for_each(|v| walk(v, out)),
            _ => {}
        }
    }
    walk(
        json.get("texture_data")
            .ok_or("terrain_texture.json has no texture_data")?,
        &mut paths,
    );
    paths.sort();
    paths.dedup();
    Ok(paths)
}

/// Downloads the files and gives them as a zip laid out like the pack. `progress` gets
/// the pictures done and the number to do. A picture the pack names but doesn't have is
/// left out, as the game does.
pub fn download(progress: impl Fn(usize, usize) + Sync) -> Result<Vec<u8>, String> {
    let agent = agent();
    let blocks = get(&agent, "blocks.json")?.ok_or("blocks.json was not found")?;
    let terrain = get(&agent, "textures/terrain_texture.json")?
        .ok_or("terrain_texture.json was not found")?;
    let paths = picture_paths(&terrain)?;
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let found: Mutex<Vec<(String, Vec<u8>)>> = Mutex::new(Vec::new());
    let failed: Mutex<Option<String>> = Mutex::new(None);
    progress(0, paths.len());
    std::thread::scope(|scope| {
        for _ in 0..WORKERS {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= paths.len() || failed.lock().unwrap().is_some() {
                        break;
                    }
                    // The game prefers .png and falls back to .tga.
                    let mut got = Ok(None);
                    for ext in ["png", "tga"] {
                        let name = format!("{}.{ext}", paths[i]);
                        got = get(&agent, &name).map(|b| b.map(|b| (name, b)));
                        if !matches!(got, Ok(None)) {
                            break;
                        }
                    }
                    match got {
                        Ok(Some(file)) => found.lock().unwrap().push(file),
                        Ok(None) => {}
                        Err(e) => {
                            failed.lock().unwrap().get_or_insert(e);
                        }
                    }
                    progress(done.fetch_add(1, Ordering::Relaxed) + 1, paths.len());
                }
            });
        }
    });
    if let Some(e) = failed.into_inner().unwrap() {
        return Err(e);
    }
    let mut found = found.into_inner().unwrap();
    found.sort();
    if found.is_empty() {
        return Err("no block pictures could be downloaded".into());
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let files = [
        ("blocks.json".to_string(), blocks),
        ("textures/terrain_texture.json".to_string(), terrain),
    ];
    for (name, bytes) in files.iter().chain(found.iter()) {
        zip.start_file(format!("resource_pack/{name}"), stored)
            .and_then(|_| zip.write_all(bytes).map_err(Into::into))
            .map_err(|e| format!("could not pack the textures: {e}"))?;
    }
    Ok(zip
        .finish()
        .map_err(|e| format!("could not pack the textures: {e}"))?
        .into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_every_picture_named_in_terrain_texture() {
        let json = br##"// a comment
{ "texture_data": {
    "stone": { "textures": "textures/blocks/stone" },
    "grass": { "textures": [ "textures/blocks/grass_top", { "path": "textures/blocks/grass_carried", "tint_color": "#79c05a" } ] },
    "dirt": { "textures": { "variations": [ { "path": "textures/blocks/dirt" }, { "path": "textures/blocks/stone" } ] } }
} }"##;
        assert_eq!(
            picture_paths(json).unwrap(),
            [
                "textures/blocks/dirt",
                "textures/blocks/grass_carried",
                "textures/blocks/grass_top",
                "textures/blocks/stone"
            ]
        );
    }

    /// Downloads the real pack: run by hand, with network.
    #[test]
    #[ignore]
    fn downloads_the_vanilla_pack() {
        let zip = download(|_, _| {}).unwrap();
        let files = zip::ZipArchive::new(Cursor::new(&zip)).unwrap().len();
        eprintln!("{files} files, {} bytes", zip.len());
        assert!(files > 1000);
        std::fs::write("/tmp/vanilla-textures.zip", &zip).unwrap();
    }
}
