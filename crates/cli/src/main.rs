//! `bpaint`: the command-line side of mc_bedrock_painter.
//!
//! Commands:
//!   bpaint hello [--out DIR | --mcworld FILE] [--chunks N] [--name NAME] [--survival]
//!       Writes a small test world: grass, dirt and stone on bedrock, with one hill.
//!   bpaint info HEIGHTMAP.png
//!       Prints a heightmap's size, bit depth and value range.
//!   bpaint import HEIGHTMAP.png [--out DIR | --mcworld FILE] [options]
//!       Turns a heightmap into a world, with water up to the sea level.
//!   bpaint island FILE.png [--size N] [--seed N]
//!       Draws a test island heightmap.
//!   bpaint check DIR
//!       Reads a world folder back and prints what it holds.

use std::path::PathBuf;
use std::process::ExitCode;

use bedrock::{GameMode, World, blocks};
use terrain::{Heightmap, Settings};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("hello") => hello(&args[1..]),
        Some("check") => check(&args[1..]),
        Some("info") => info(&args[1..]),
        Some("import") => import(&args[1..]),
        Some("island") => island(&args[1..]),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

const USAGE: &str = "usage:
  bpaint hello [--out DIR | --mcworld FILE] [--chunks N] [--name NAME] [--survival]
  bpaint info HEIGHTMAP.png
  bpaint import HEIGHTMAP.png [--out DIR | --mcworld FILE] [--name NAME] [--survival]
      [--min-y Y] [--max-y Y] [--keep-range] [--sea-level Y] [--snow-line Y]
      [--scale F | --size WxH] [--blur R]
  bpaint island FILE.png [--size N] [--seed N]
  bpaint check DIR";

/// Reads `--flag value` pairs.
fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// Reads a `--flag number` pair, or `default` when the flag is missing.
fn number<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> Result<T, String> {
    match flag(args, name) {
        Some(v) => v
            .parse()
            .map_err(|_| format!("{name} needs a number, got {v}")),
        None => Ok(default),
    }
}

/// The first argument that is not a flag or a flag's value.
fn positional(args: &[String]) -> Option<&str> {
    let mut i = 0;
    while i < args.len() {
        if args[i].starts_with("--") {
            let takes_value = !matches!(args[i].as_str(), "--survival" | "--keep-range");
            i += if takes_value { 2 } else { 1 };
        } else {
            return Some(&args[i]);
        }
    }
    None
}

/// Saves to `--mcworld FILE` or to the folder `--out DIR` (default `default_dir`).
fn save(world: &World, args: &[String], default_dir: &str) -> Result<(), String> {
    let start = std::time::Instant::now();
    if let Some(file) = flag(args, "--mcworld") {
        let file = PathBuf::from(file);
        world.save_mcworld(&file).map_err(|e| e.to_string())?;
        println!(
            "Wrote {} ({} chunks) in {:.1}s",
            file.display(),
            world.chunk_count(),
            start.elapsed().as_secs_f32()
        );
    } else {
        let dir = PathBuf::from(flag(args, "--out").unwrap_or(default_dir));
        world.save_folder(&dir).map_err(|e| e.to_string())?;
        println!(
            "Wrote world folder {} ({} chunks) in {:.1}s",
            dir.display(),
            world.chunk_count(),
            start.elapsed().as_secs_f32()
        );
    }
    Ok(())
}

fn load_heightmap(args: &[String]) -> Result<(PathBuf, Heightmap), String> {
    let path = PathBuf::from(positional(args).ok_or("give the heightmap's file name")?);
    let map = Heightmap::load_png(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((path, map))
}

fn info(args: &[String]) -> Result<(), String> {
    let (path, map) = load_heightmap(args)?;
    let (lo, hi) = map.range();
    println!("{}", path.display());
    println!("  Size: {} x {} pixels", map.width, map.height);
    println!(
        "  World size: {} x {} chunks",
        map.width.div_ceil(16),
        map.height.div_ceil(16)
    );
    println!("  Bit depth: {}", map.bit_depth);
    println!(
        "  Values: {lo} to {hi} (this image type holds 0 to {})",
        map.max_value
    );
    let distinct = map.distinct_values();
    println!("  Different values: {distinct}");
    if distinct < 256 {
        println!(
            "  Few height steps: stretched over many blocks this shows terraces; --blur 2 smooths them."
        );
    }
    Ok(())
}

fn import(args: &[String]) -> Result<(), String> {
    let (path, mut map) = load_heightmap(args)?;
    if let Some(size) = flag(args, "--size") {
        let (w, h) = size
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .filter(|&(w, h): &(usize, usize)| w > 0 && h > 0)
            .ok_or_else(|| format!("--size needs WIDTHxHEIGHT, like 1024x768, got {size}"))?;
        map = map.resized(w, h);
    } else if let Some(scale) = flag(args, "--scale") {
        let f: f64 = scale
            .parse()
            .ok()
            .filter(|f: &f64| *f > 0.0)
            .ok_or_else(|| format!("--scale needs a number above 0, got {scale}"))?;
        let w = ((map.width as f64 * f).round() as usize).max(1);
        let h = ((map.height as f64 * f).round() as usize).max(1);
        map = map.resized(w, h);
    }
    if map.width * map.height > 8192 * 8192 {
        return Err("the world would be larger than 8192 x 8192 blocks".into());
    }
    map = map.blurred(number(args, "--blur", 0usize)?);

    let defaults = Settings::default();
    let settings = Settings {
        name: flag(args, "--name").map(str::to_string).unwrap_or_else(|| {
            path.file_stem()
                .map_or("Imported".into(), |s| s.to_string_lossy().into_owned())
        }),
        min_y: number(args, "--min-y", defaults.min_y)?,
        max_y: number(args, "--max-y", defaults.max_y)?,
        keep_range: args.iter().any(|a| a == "--keep-range"),
        sea_level: number(args, "--sea-level", defaults.sea_level)?,
        snow_line: flag(args, "--snow-line")
            .map(|v| {
                v.parse()
                    .map_err(|_| format!("--snow-line needs a number, got {v}"))
            })
            .transpose()?,
        game_mode: if args.iter().any(|a| a == "--survival") {
            GameMode::Survival
        } else {
            GameMode::Creative
        },
    };
    let start = std::time::Instant::now();
    let (world, report) = terrain::generate(&map, &settings)?;
    println!(
        "Built {} x {} blocks in {:.1}s: heights {} to {}, sea level {}, snow from {}",
        map.width,
        map.height,
        start.elapsed().as_secs_f32(),
        report.lowest,
        report.highest,
        settings.sea_level,
        report.snow_line
    );
    println!(
        "  Water {}%, beach {}%, grass {}%, cliffs {}%, snow {}%",
        report.percent(report.water),
        report.percent(report.beach),
        report.percent(report.grass),
        report.percent(report.cliff),
        report.percent(report.snow)
    );
    let (x, y, z) = report.spawn;
    println!("  Spawn: {x} {y} {z}");
    save(&world, args, "imported_world")
}

fn island(args: &[String]) -> Result<(), String> {
    let path = PathBuf::from(positional(args).ok_or("give a file name for the image")?);
    if path.exists() {
        return Err(format!(
            "{} already exists; pick a new name",
            path.display()
        ));
    }
    let size: usize = number(args, "--size", 1024)?;
    if !(16..=8192).contains(&size) {
        return Err("--size must be between 16 and 8192".into());
    }
    let seed: u32 = number(args, "--seed", 1)?;
    terrain::island::island(size, seed)
        .save_png16(&path)
        .map_err(|e| e.to_string())?;
    println!("Wrote {} ({size} x {size}, 16-bit)", path.display());
    Ok(())
}

fn hello(args: &[String]) -> Result<(), String> {
    let chunks: i32 = number(args, "--chunks", 8)?;
    if !(1..=64).contains(&chunks) {
        return Err("--chunks must be between 1 and 64".into());
    }
    let name = flag(args, "--name").unwrap_or("Bedrock Painter test");
    let mut world = World::new(name);
    if args.iter().any(|a| a == "--survival") {
        world.game_mode = GameMode::Survival;
    }
    build_hello(&mut world, chunks);
    save(&world, args, "hello_world")
}

/// Ground at y = 64 with a round hill in the middle, about 24 blocks tall.
/// The world is `chunks` x `chunks` chunks, centred on x = 0, z = 0.
fn build_hello(world: &mut World, chunks: i32) {
    let bedrock = world.id(&blocks::bedrock());
    let stone = world.id(&blocks::stone());
    let dirt = world.id(&blocks::dirt());
    let grass = world.id(&blocks::grass_block());
    let half = chunks * 8;
    let radius = (half as f64 * 0.6).max(6.0);
    for x in -half..half {
        for z in -half..half {
            let d2 = (x as f64 + 0.5).powi(2) + (z as f64 + 0.5).powi(2);
            let hill = 24.0 * (-d2 / (2.0 * (radius / 2.0).powi(2))).exp();
            let top = 64 + hill.round() as i32;
            world.set(x, -64, z, bedrock);
            world.fill_column(x, z, -63, top - 4, stone);
            world.fill_column(x, z, top - 3, top - 1, dirt);
            world.set(x, top, z, grass);
        }
    }
    // Spawn on the hilltop.
    let top = world.top_y(0, 0).unwrap_or(64);
    world.spawn = Some((0, top + 1, 0));
}

fn check(args: &[String]) -> Result<(), String> {
    let dir = PathBuf::from(args.first().ok_or("check needs a world folder")?);
    let report = bedrock::world::inspect(&dir).map_err(|e| e.to_string())?;
    print!("{report}");
    Ok(())
}
