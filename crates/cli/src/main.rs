//! `bpaint`: the command-line side of mc_bedrock_painter.
//!
//! Commands:
//!   bpaint hello [--out DIR | --mcworld FILE] [--chunks N] [--name NAME] [--survival]
//!       Writes a small test world: grass, dirt and stone on bedrock, with one hill.
//!   bpaint check DIR
//!       Reads a world folder back and prints what it holds.

use std::path::PathBuf;
use std::process::ExitCode;

use bedrock::{GameMode, World, blocks};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("hello") => hello(&args[1..]),
        Some("check") => check(&args[1..]),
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
  bpaint check DIR";

/// Reads `--flag value` pairs.
fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn hello(args: &[String]) -> Result<(), String> {
    let chunks: i32 = flag(args, "--chunks")
        .map(|n| {
            n.parse()
                .map_err(|_| format!("--chunks needs a number, got {n}"))
        })
        .transpose()?
        .unwrap_or(8);
    if !(1..=64).contains(&chunks) {
        return Err("--chunks must be between 1 and 64".into());
    }
    let name = flag(args, "--name").unwrap_or("Bedrock Painter test");
    let mut world = World::new(name);
    if args.iter().any(|a| a == "--survival") {
        world.game_mode = GameMode::Survival;
    }
    build_hello(&mut world, chunks);

    if let Some(file) = flag(args, "--mcworld") {
        let file = PathBuf::from(file);
        world.save_mcworld(&file).map_err(|e| e.to_string())?;
        println!("Wrote {} ({} chunks)", file.display(), world.chunk_count());
    } else {
        let dir = PathBuf::from(flag(args, "--out").unwrap_or("hello_world"));
        world.save_folder(&dir).map_err(|e| e.to_string())?;
        println!(
            "Wrote world folder {} ({} chunks)",
            dir.display(),
            world.chunk_count()
        );
    }
    Ok(())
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
