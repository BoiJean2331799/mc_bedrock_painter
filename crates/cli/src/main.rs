//! `bpaint`: the command-line side of mc_bedrock_painter.
//!
//! Commands:
//!   bpaint hello [OUTPUT] [--chunks N] [--name NAME] [--survival]
//!       Writes a small test world: grass, dirt and stone on bedrock, with one hill.
//!   bpaint info HEIGHTMAP.png
//!       Prints a heightmap's size, bit depth and value range.
//!   bpaint import HEIGHTMAP.png [OUTPUT] [options]
//!       Turns a heightmap into a world, with water up to the sea level.
//!   bpaint island FILE.png [--size N] [--seed N]
//!       Draws a test island heightmap.
//!   bpaint landscape FILE.png [--kind K] [landscape options]
//!       Makes up a landscape and saves it as a 16-bit heightmap.
//!   bpaint project new FILE.bpaint --from HEIGHTMAP.png [import options]
//!   bpaint project new FILE.bpaint --generate K [landscape options]
//!   bpaint project info FILE.bpaint
//!   bpaint project export FILE.bpaint [OUTPUT]
//!   bpaint project update FILE.bpaint WORLD_FOLDER
//!   bpaint project heightmap FILE.bpaint OUT.png
//!       Makes, describes and exports painter projects (the app's own file). `update`
//!       rewrites only the chunks that changed since the world was last exported.
//!   bpaint check DIR
//!       Reads a world folder back and prints what it holds.
//!
//! `--beyond void|ocean|plain|normal` sets what the game makes past the edge of the map
//! (import, project new, project export, hello): empty void, an endless ocean up to the sea
//! level, a flat grass plain, or the game's own terrain.
//!
//! OUTPUT is one of `--out DIR` (a world folder), `--mcworld FILE`, or `--zip FILE` (the
//! same world as a .zip; add `--zip-folder NAME` to put it in a folder inside the zip).

use std::path::PathBuf;
use std::process::ExitCode;

use bedrock::{Beyond, Export, GameMode, Target, World, blocks};
use project::Project;
use project::newmap::{AutoPaint, land_presets};
use terrain::landscape::{Kind as LandKind, Landscape, Place};
use terrain::{Heightmap, Settings};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("hello") => hello(&args[1..]),
        Some("check") => check(&args[1..]),
        Some("info") => info(&args[1..]),
        Some("import") => import(&args[1..]),
        Some("island") => island(&args[1..]),
        Some("landscape") => landscape(&args[1..]),
        Some("project") => project_command(&args[1..]),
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
  bpaint hello [OUTPUT] [--chunks N] [--name NAME] [--survival] [--beyond B]
  bpaint info HEIGHTMAP.png
  bpaint import HEIGHTMAP.png [OUTPUT] [--name NAME] [--survival]
      [--min-y Y] [--max-y Y] [--keep-range] [--sea-level Y] [--snow-line Y]
      [--scale F | --size WxH] [--blur R] [--beyond B]
  bpaint island FILE.png [--size N] [--seed N]
  bpaint landscape FILE.png [--kind K] [LAND]
  bpaint project new FILE.bpaint --from HEIGHTMAP.png [import options]
  bpaint project new FILE.bpaint --generate K [LAND] [--name NAME] [--survival]
      [--snow-line Y] [--beyond B]
  bpaint project info FILE.bpaint
  bpaint project export FILE.bpaint [OUTPUT] [--beyond B]
  bpaint project update FILE.bpaint WORLD_FOLDER
  bpaint project heightmap FILE.bpaint OUT.png
  bpaint check DIR
OUTPUT: --out DIR | --mcworld FILE | --zip FILE [--zip-folder NAME]
B (past the map edge): void | ocean | plain | normal
K (kind of land): island | islands | continent | mountains | hills | atoll | volcano,
  or a ready-made place, painted too: archipelago | atoll | fjords | alpine | volcano
  | river-plains | mesas (a kind's name means the kind; add --preset to pick the place)
LAND: [--seed N] [--size WxL] [--min-y Y] [--max-y Y] [--sea-level Y] [--roughness 0-1] [--mountains 0-1]
      [--mountain-size 0-1 (small and steep to huge)] [--mountain-shape 0-1 (round to jagged)]
      [--land 0-1] [--islands BIG,MEDIUM,SMALL] [--spread 0-1 (chain to spread out)]
      [--coast 0-1 (smooth to ragged)] [--beach 0-1] [--lakes 0-1] [--lake-size 0-1]
      [--rivers 0-1] [--river-width 0-1] [--sea-floor 0-1 (shallow to deep)] [--flat 0-1]
      [--plateaus 0-1] [--place middle|coast|scattered|spine] [--valleys 0-1]
      [--preset] [--auto-paint | --no-paint] [--sand 0-1] [--forests 0-1] [--cliffs 0-1] [--snow 0-1] [--dry]";

/// Reads `--beyond`, if given.
fn beyond(args: &[String]) -> Result<Option<Beyond>, String> {
    flag(args, "--beyond")
        .map(|v| {
            Beyond::from_name(v)
                .ok_or_else(|| format!("--beyond is void, ocean, plain or normal, not {v}"))
        })
        .transpose()
}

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

/// Where to write: `--mcworld FILE`, `--zip FILE` (with `--zip-folder NAME`, the world
/// sits in that folder inside the zip), or the folder `--out DIR` (default `default_dir`).
fn target(args: &[String], default_dir: &str) -> Target {
    if let Some(file) = flag(args, "--mcworld") {
        Target::Mcworld(PathBuf::from(file))
    } else if let Some(file) = flag(args, "--zip") {
        Target::Zip {
            file: PathBuf::from(file),
            folder: flag(args, "--zip-folder").map(str::to_string),
        }
    } else {
        Target::Folder(PathBuf::from(flag(args, "--out").unwrap_or(default_dir)))
    }
}

/// Says what was written and how long it took.
fn print_written(target: &Target, chunks: usize, start: std::time::Instant) {
    let secs = start.elapsed().as_secs_f32();
    match target {
        Target::Mcworld(file) | Target::Zip { file, .. } => {
            println!("Wrote {} ({chunks} chunks) in {secs:.1}s", file.display())
        }
        Target::Folder(dir) => println!(
            "Wrote world folder {} ({chunks} chunks) in {secs:.1}s",
            dir.display()
        ),
        Target::Update(dir) => println!("Updated {} in {secs:.1}s", dir.display()),
    }
}

/// Saves a world built in one piece where [`target`] says.
fn save(world: &World, args: &[String], default_dir: &str) -> Result<(), String> {
    let start = std::time::Instant::now();
    let target = target(args, default_dir);
    let done = world.export(target.clone()).map_err(|e| e.to_string())?;
    print_written(&target, done.chunks, start);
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

/// Reads the heightmap and every import option: resize, blur, heights, sea and snow.
fn prepare_import(args: &[String]) -> Result<(Heightmap, Settings), String> {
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
    if map.width * map.height > 16384 * 16384 {
        return Err("the world would be larger than 16384 x 16384 blocks".into());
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
        beyond: beyond(args)?.unwrap_or(defaults.beyond),
        ..defaults
    };
    Ok((map, settings))
}

fn import(args: &[String]) -> Result<(), String> {
    let (map, settings) = prepare_import(args)?;
    let start = std::time::Instant::now();
    let (width, height) = (map.width, map.height);
    settings.check()?;
    let grid = terrain::Grid::centred(width, height, settings.heights(&map));
    drop(map);
    // Built and written a strip at a time, so a big heightmap needs little memory.
    let target = target(args, "imported_world");
    let mut export = Export::start(target.clone()).map_err(|e| e.to_string())?;
    let built = terrain::generate_strips(
        terrain::Area::of(&grid),
        &settings,
        terrain::generate::STRIP_CHUNKS,
        |from, to| Ok(grid.columns(from, to)),
        |world, _, _| export.add(&world).map_err(|e| e.to_string()),
    );
    let (top, report) = match built {
        Ok(built) => built,
        Err(e) => {
            export.abandon();
            return Err(e);
        }
    };
    println!(
        "Built {width} x {height} blocks in {:.1}s: heights {} to {}, sea level {}, snow from {}",
        start.elapsed().as_secs_f32(),
        report.lowest,
        report.highest,
        settings.sea_level,
        report.snow_line
    );
    print_report(&report);
    let done = export.finish(&top).map_err(|e| e.to_string())?;
    print_written(&target, done.chunks, start);
    Ok(())
}

fn print_report(report: &terrain::Report) {
    println!(
        "  Water {}%, beach {}%, grass {}%, cliffs {}%, snow {}%",
        report.percent(report.water),
        report.percent(report.beach),
        report.percent(report.grass),
        report.percent(report.cliff),
        report.percent(report.snow)
    );
    if report.painted + report.trees + report.plants + report.scattered > 0 {
        println!(
            "  Painted ground {}%, {} trees, {} plants, {} scattered objects",
            report.percent(report.painted),
            report.trees,
            report.plants,
            report.scattered
        );
    }
    let (x, y, z) = report.spawn;
    println!("  Spawn: {x} {y} {z}");
}

fn project_command(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("new") => project_new(&args[1..]),
        Some("info") => project_info(&args[1..]),
        Some("export") => project_export(&args[1..]),
        Some("update") => project_update(&args[1..]),
        Some("heightmap") => project_heightmap(&args[1..]),
        _ => Err(format!("unknown project command\n{USAGE}")),
    }
}

fn project_new(args: &[String]) -> Result<(), String> {
    let file = PathBuf::from(positional(args).ok_or("give the project's file name")?);
    if file.exists() {
        return Err(format!(
            "{} already exists; pick a new name",
            file.display()
        ));
    }
    if let Some(kind) = flag(args, "--generate") {
        let (land, paint) = landscape_options(args, kind)?;
        let snow = if paint.on {
            paint.snow_line(&land)
        } else {
            land.snow_line()
        };
        let settings = project::Settings {
            name: flag(args, "--name").unwrap_or("Generated").to_string(),
            sea_level: land.sea_level,
            snow_line: Some(number(args, "--snow-line", snow)?),
            game_mode: if args.iter().any(|a| a == "--survival") {
                project::Mode::Survival
            } else {
                project::Mode::Creative
            },
            beyond: beyond(args)?.unwrap_or_default(),
            ..project::Settings::default()
        };
        let start = std::time::Instant::now();
        let mut project =
            Project::generated_painted(settings, &land, &paint).map_err(|e| e.to_string())?;
        project.save(&file).map_err(|e| e.to_string())?;
        println!(
            "Wrote project {} ({} x {} blocks of {}) in {:.1}s",
            file.display(),
            land.width,
            land.length,
            land.kind.name(),
            start.elapsed().as_secs_f32()
        );
        return Ok(());
    }
    let from = flag(args, "--from")
        .ok_or("give a heightmap with --from FILE.png, or a kind of land with --generate")?;
    let mut import_args = vec![from.to_string()];
    import_args.extend(args.iter().cloned());
    let (map, settings) = prepare_import(&import_args)?;
    let start = std::time::Instant::now();
    let mut project = Project::from_heightmap(&map, &settings).map_err(|e| e.to_string())?;
    project.save(&file).map_err(|e| e.to_string())?;
    println!(
        "Wrote project {} ({} tiles) in {:.1}s",
        file.display(),
        project.tile_keys().len(),
        start.elapsed().as_secs_f32()
    );
    Ok(())
}

fn open_project(args: &[String]) -> Result<(PathBuf, Project), String> {
    let file = PathBuf::from(positional(args).ok_or("give the project's file name")?);
    let project = Project::open(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok((file, project))
}

fn project_info(args: &[String]) -> Result<(), String> {
    let (file, mut project) = open_project(args)?;
    let s = project.settings.clone();
    println!("{}", file.display());
    println!("  Name: {}", s.name);
    println!("  Sea level: {}", s.sea_level);
    if let Some(snow) = s.snow_line {
        println!("  Snow line: {snow}");
    }
    println!("  Game mode: {:?}", s.game_mode);
    println!("  Past the map edge: {}", s.beyond.name());
    let tiles = project.tile_keys();
    println!("  Tiles: {} (128 x 128 blocks each)", tiles.len());
    if !project.layers().is_empty() {
        let names: Vec<_> = project.layers().iter().map(|l| l.name.as_str()).collect();
        println!("  Layers: {}", names.join(", "));
    }
    let grid = project.grid().map_err(|e| e.to_string())?;
    let tops: Vec<i32> = grid
        .heights
        .iter()
        .copied()
        .filter(|&h| h != terrain::Grid::VOID)
        .collect();
    println!(
        "  Area: x {} to {}, z {} to {}",
        grid.x0,
        grid.x0 + grid.width as i32 - 1,
        grid.z0,
        grid.z0 + grid.height as i32 - 1
    );
    println!(
        "  Ground: {} columns, heights {} to {}",
        tops.len(),
        tops.iter().min().unwrap_or(&0),
        tops.iter().max().unwrap_or(&0)
    );
    Ok(())
}

fn project_export(args: &[String]) -> Result<(), String> {
    let (_, mut project) = open_project(args)?;
    if let Some(b) = beyond(args)? {
        project.settings.beyond = b;
    }
    let start = std::time::Instant::now();
    let target = target(args, "exported_world");
    let done = project
        .export(target.clone(), |_| {})
        .map_err(|e| e.to_string())?;
    print_report(&done.report);
    print_written(&target, done.finished.chunks, start);
    Ok(())
}

fn project_update(args: &[String]) -> Result<(), String> {
    let (_, mut project) = open_project(args)?;
    let folder = args
        .iter()
        .filter(|a| !a.starts_with("--"))
        .nth(1)
        .ok_or("give the world folder to update")?;
    let start = std::time::Instant::now();
    let done = project
        .export(Target::Update(PathBuf::from(folder)), |_| {})
        .map_err(|e| e.to_string())?;
    print_report(&done.report);
    let update = done.finished.update.unwrap_or_default();
    if !update.had_record {
        println!("  No record of an earlier export, so every chunk was written.");
    }
    println!(
        "Updated {folder}: {} of {} chunks written, {} removed, in {:.1}s",
        update.written,
        update.chunks,
        update.removed,
        start.elapsed().as_secs_f32()
    );
    Ok(())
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

/// Reads the landscape options (see USAGE) for a landscape of kind `kind`, which may also
/// name a ready-made place; gives the painting to do on it too.
fn landscape_options(args: &[String], kind: &str) -> Result<(Landscape, AutoPaint), String> {
    let preset = args.iter().any(|a| a == "--preset") || LandKind::from_name(kind).is_none();
    let (d, paint) = match land_presets().into_iter().find(|p| preset && p.id == kind) {
        Some(p) => (p.land, p.paint),
        None => {
            let kind = LandKind::from_name(kind).ok_or_else(|| {
                format!(
                    "the kind of land is island, islands, continent, mountains, hills, atoll or \
                     volcano, or a ready-made place, not {kind}"
                )
            })?;
            let off = if args.iter().any(|a| a == "--auto-paint") {
                AutoPaint::default()
            } else {
                AutoPaint::OFF
            };
            (
                Landscape {
                    kind,
                    ..Landscape::default()
                },
                off,
            )
        }
    };
    let (width, length) = match flag(args, "--size") {
        Some(size) => size
            .split_once('x')
            .and_then(|(w, l)| Some((w.parse().ok()?, l.parse().ok()?)))
            .ok_or_else(|| format!("--size needs WIDTHxLENGTH, like 2048x1024, got {size}"))?,
        None => (d.width, d.length),
    };
    let islands = match flag(args, "--islands") {
        Some(v) => {
            let n: Vec<u32> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
            match n[..] {
                [big, medium, small] => [big, medium, small],
                _ => {
                    return Err(format!(
                        "--islands needs BIG,MEDIUM,SMALL, like 1,4,20, got {v}"
                    ));
                }
            }
        }
        None => [d.big_islands, d.medium_islands, d.small_islands],
    };
    let place = match flag(args, "--place") {
        Some(v) => Place::from_name(v)
            .ok_or_else(|| format!("--place is middle, coast, scattered or spine, not {v}"))?,
        None => d.place,
    };
    let land = Landscape {
        kind: d.kind,
        seed: number(args, "--seed", d.seed)?,
        width,
        length,
        min_y: number(args, "--min-y", d.min_y)?,
        max_y: number(args, "--max-y", d.max_y)?,
        sea_level: number(args, "--sea-level", d.sea_level)?,
        roughness: number(args, "--roughness", d.roughness)?,
        mountains: number(args, "--mountains", d.mountains)?,
        mountain_size: number(args, "--mountain-size", d.mountain_size)?,
        mountain_shape: number(args, "--mountain-shape", d.mountain_shape)?,
        land: number(args, "--land", d.land)?,
        big_islands: islands[0],
        medium_islands: islands[1],
        small_islands: islands[2],
        spread: number(args, "--spread", d.spread)?,
        coast: number(args, "--coast", d.coast)?,
        beach: number(args, "--beach", d.beach)?,
        lakes: number(args, "--lakes", d.lakes)?,
        lake_size: number(args, "--lake-size", d.lake_size)?,
        rivers: number(args, "--rivers", d.rivers)?,
        river_width: number(args, "--river-width", d.river_width)?,
        sea_floor: number(args, "--sea-floor", d.sea_floor)?,
        flat: number(args, "--flat", d.flat)?,
        plateaus: number(args, "--plateaus", d.plateaus)?,
        place,
        valleys: number(args, "--valleys", d.valleys)?,
    };
    land.check()?;
    let on = paint.on && !args.iter().any(|a| a == "--no-paint");
    let paint = AutoPaint {
        on,
        sand: number(args, "--sand", paint.sand)?,
        forests: number(args, "--forests", paint.forests)?,
        cliffs: number(args, "--cliffs", paint.cliffs)?,
        snow: number(args, "--snow", paint.snow)?,
        dry: if args.iter().any(|a| a == "--dry") {
            true
        } else {
            paint.dry
        },
    };
    Ok((land, paint))
}

fn landscape(args: &[String]) -> Result<(), String> {
    let path = PathBuf::from(positional(args).ok_or("give a file name for the image")?);
    if path.exists() {
        return Err(format!(
            "{} already exists; pick a new name",
            path.display()
        ));
    }
    let (land, _) = landscape_options(args, flag(args, "--kind").unwrap_or("island"))?;
    let span = (land.max_y - land.min_y) as f32;
    let values = land
        .heights()
        .into_iter()
        .map(|y| (y - land.min_y as f32) / span * 65535.0)
        .collect();
    Heightmap::from_values(land.width, land.length, 65535.0, values)
        .save_png16(&path)
        .map_err(|e| e.to_string())?;
    println!(
        "Wrote {} ({} x {}, 16-bit). Black is y {}, white y {}, the sea is at y {}: import it with \
         --min-y {} --max-y {} --keep-range --sea-level {}.",
        path.display(),
        land.width,
        land.length,
        land.min_y,
        land.max_y,
        land.sea_level,
        land.min_y,
        land.max_y,
        land.sea_level
    );
    Ok(())
}

fn project_heightmap(args: &[String]) -> Result<(), String> {
    let (_, mut project) = open_project(args)?;
    let out = args
        .iter()
        .filter(|a| !a.starts_with("--"))
        .nth(1)
        .ok_or("give the picture's file name after the project")?;
    let (lo, hi) = project
        .save_heightmap(&PathBuf::from(out))
        .map_err(|e| e.to_string())?;
    println!(
        "Wrote {out}. Black is y {lo} and white y {hi}: import it with --min-y {lo} --max-y {hi} \
         --keep-range to get the same ground back."
    );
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
    if let Some(b) = beyond(args)? {
        world.beyond = b;
        // The hello world's ground is at y = 64.
        world.sea_level = 63;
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
