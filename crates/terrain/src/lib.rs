//! Turns a heightmap into Bedrock terrain.
//!
//! - [`heightmap`]: reads 8 and 16-bit PNG heightmaps, reports their range and rescales them
//! - [`surface`]: decides what each column is made of (grass, sand, stone, snow, water)
//! - [`generate`]: builds the world, one chunk per task, on every core
//! - [`paint`]: painted ground types, biomes, trees and plants
//! - [`caves`]: caves, caverns, chasms and overhangs carved under painted ground
//! - [`resources`]: ores, pockets of other stone, deepslate and geodes under the ground
//! - [`erode`]: rain that carves valleys and slopes that crumble
//! - [`island`]: draws a test island heightmap, so the tool can be tried without one

pub mod caves;
pub mod erode;
pub mod generate;
pub mod heightmap;
pub mod island;
pub mod landscape;
pub mod paint;
pub mod resources;
pub mod surface;

pub use generate::{Area, Grid, Report, Settings, generate, generate_grid, generate_strips};
pub use heightmap::Heightmap;
