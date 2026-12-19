// Typed calls to the app's Rust side (app/src-tauri/src/lib.rs).
import { invoke } from "@tauri-apps/api/core";

export type Mode = "creative" | "survival" | "adventure";
export type Tool =
  | "raise"
  | "lower"
  | "smooth"
  | "flatten"
  | "noise"
  | "erode"
  | "ground"
  | "biome"
  | "trees"
  | "scatter"
  | "caves"
  | "resources"
  | "presets"
  | "structure";
/** Tools that paint a layer instead of shaping the ground. */
export type PaintTool = "ground" | "biome" | "trees" | "scatter" | "caves" | "resources" | "presets";

/** How painted caves are carved (see terrain::caves::CaveSettings). */
export interface Caves {
  seed: number;
  lowest: number;
  cover: number;
  lava_below: number;
  /** How many 64 x 64 squares get an underground lake, 0 to 100 (%). */
  lakes: number;
  /** Caves, caverns, chasms and overhangs under the whole map, 0 to 255 (overhangs unused). */
  everywhere: [number, number, number, number];
}

/** Ores, other stone, deepslate and geodes (see terrain::resources::ResourceSettings). */
export interface Resources {
  seed: number;
  /** Stone below y 0 becomes deepslate. */
  deepslate: boolean;
  /** Percent of the game's amount by short name (coal, iron, ..., geodes), 0 to 400. */
  amounts: Record<string, number>;
}

export interface Settings {
  name: string;
  sea_level: number;
  snow_line: number | null;
  game_mode: Mode;
  caves: Caves;
  /** What the game makes past the edge of the map. */
  beyond: Beyond;
  resources: Resources;
}

export type Beyond = "void" | "ocean" | "plain" | "normal";

export interface Info {
  settings: Settings;
  path: string | null;
  unsaved: boolean;
  tiles: [number, number][];
  undo: string | null;
  redo: string | null;
  /** The snow line used for colours: the one set, or the one worked out from the sea. */
  snow_line_used: number;
}

export interface HeightmapInfo {
  width: number;
  height: number;
  bit_depth: number;
  min: number;
  max: number;
  max_value: number;
  distinct: number;
}

export interface ImportOptions {
  path: string;
  name: string;
  min_y: number;
  max_y: number;
  keep_range: boolean;
  sea_level: number;
  snow_line: number | null;
  scale: number;
  blur: number;
}

export interface ErodeRequest {
  /** x0, z0, x1, z1, corners included. */
  area: [number, number, number, number];
  /** Droplets per column; 0 for no rain. */
  rain: number;
  /** How much ground each droplet can carry. */
  carve: number;
  /** Slopes steeper than this many degrees crumble; null for none. */
  crumble: number | null;
  seed: number;
}

export interface ErodeResult {
  tiles: [number, number][];
  info: Info;
}

export interface Dab {
  tool: Tool;
  x: number;
  z: number;
  radius: number;
  strength: number;
  target: number;
  seed: number;
}

export interface PaintDab {
  layer: "terrain" | "biome" | "feature" | "cave" | "resources" | "objects" | "preset";
  /** The ground type or biome (1-based), the tree or plant id, or your own set's id. */
  value: number;
  x: number;
  z: number;
  radius: number;
  strength: number;
  /** For trees, scattered objects and caves: the most a stroke builds up to, 0 to 1. */
  density: number;
  erase: boolean;
}

export type Fade = "smooth" | "linear" | "hard" | "dome" | "spike";

export interface BrushItem {
  id: string;
  name: string;
  kind: "round" | "square" | "picture";
  /** Added from a PNG, so it can be removed. */
  removable: boolean;
  /** 48 x 48 grey pixels, unturned. */
  thumb: number[];
}

export const BRUSH_THUMB = 48;

export interface Swatch {
  name: string;
  colour: [number, number, number];
}

export interface Palettes {
  terrains: Swatch[];
  biomes: Swatch[];
  features: (Swatch & { id: number; scatter: boolean })[];
  caves: (Swatch & { id: number })[];
  /** More resources (id 0) or fewer (id 1). */
  resources: (Swatch & { id: number })[];
  /** The kinds of resource, for the settings. */
  resource_kinds: { key: string; name: string; depth: string }[];
  /** Ground codes from `surface` at or above this are painted ground types. */
  painted_code: number;
  /** How many ground types at the end of `terrains` come from add-ons. */
  addon_terrains: number;
}

export interface PackInfo {
  name: string;
  description: string;
  kind: "behavior" | "resource";
  version: string;
  /** Custom blocks the pack defines. */
  blocks: number;
  bytes: number;
}

/** A made-up landscape (see terrain::landscape). */
export interface LandOptions {
  kind: "island" | "islands" | "continent" | "mountains" | "hills" | "atoll" | "volcano";
  seed: number;
  width: number;
  length: number;
  min_y: number;
  max_y: number;
  sea_level: number;
  /** 0 (smooth) to 1 (rough). */
  roughness: number;
  /** 0 (low hills) to 1 (big ranges). */
  mountains: number;
  /** 0 (small) to 1 (huge); 0.5 grows with the map. */
  mountain_size: number;
  /** 0 (round) through 0.5 (sharp ridges) to 1 (jagged). */
  mountain_shape: number;
  /** How much of the map is land, 0 to 1; 0.5 is the kind's own. */
  land: number;
  big_islands: number;
  medium_islands: number;
  small_islands: number;
  /** 0 (one chain) to 1 (spread out). */
  spread: number;
  /** 0 (smooth) to 1 (ragged, with fjords). */
  coast: number;
  beach: number;
  lakes: number;
  lake_size: number;
  rivers: number;
  river_width: number;
  /** 0 (shallow lagoons) to 1 (a quick drop to deep water). */
  sea_floor: number;
  flat: number;
  plateaus: number;
  place: "middle" | "coast" | "scattered" | "spine";
  valleys: number;
}

/** Painting done on a new map, each amount 0 to 1. */
export interface AutoPaint {
  on: boolean;
  sand: number;
  forests: number;
  cliffs: number;
  snow: number;
  dry: boolean;
}

export interface LandPreset {
  id: string;
  name: string;
  land: LandOptions;
  paint: AutoPaint;
}

export interface LandPreview {
  width: number;
  length: number;
  /** Whole-block heights in row order. */
  heights: number[];
  /** The y of lake water above the sea in each cell, or null. */
  lakes: (number | null)[];
}

export interface ExportReport {
  chunks: number;
  water: number;
  beach: number;
  grass: number;
  cliff: number;
  snow: number;
  trees: number;
  plants: number;
  scattered: number;
  objects: number;
  structures: number;
  packs: number;
  cave_blocks: number;
  lava_blocks: number;
  water_blocks: number;
  ore_blocks: number;
  diamonds: number;
  geodes: number;
  spawn: [number, number, number];
  seconds: number;
}

export interface UpdateReport {
  chunks: number;
  written: number;
  removed: number;
  /** Whether the world had a record of an earlier export; without one every chunk is written. */
  had_record: boolean;
  packs: number;
  seconds: number;
}

export type Ground = "fill" | "flatten" | "as_is";

/** One kind of paint in a preset, named as in a PaintDab. */
export interface PresetItem {
  layer: "terrain" | "biome" | "feature" | "cave" | "resources" | "objects";
  value: number;
  /** For everything but ground and biomes: how thick it gets, 0 to 1. */
  density: number;
}

/** A named mix of paint laid down by one brush. */
export interface Preset {
  id: number;
  name: string;
  items: PresetItem[];
}

export interface Presets {
  id: number | null;
  presets: Preset[];
  info: Info;
}

/** One structure a set of your own trees or objects can place, and how often it is picked (0 to 1). */
export interface Variant {
  structure: string;
  chance: number;
}

/** A set of your own trees ("tree") or scattered objects ("scatter"). */
export interface ObjectSet {
  id: number;
  name: string;
  kind: "tree" | "scatter";
  variants: Variant[];
  /** How many there are at full density, 0 to 1. */
  amount: number;
  random_turn: boolean;
  sink: number;
}

export interface ObjectSets {
  id: number | null;
  sets: ObjectSet[];
  info: Info;
}

export interface StructureInfo {
  name: string;
  size: [number, number, number];
  blocks: number;
  block_entities: number;
  entities: number;
  placed: number;
}

/** A structure on the map. `x` and `z` are its middle; `turn` counts quarter turns clockwise. */
export interface Placement {
  id: number;
  structure: string;
  x: number;
  z: number;
  turn: number;
  mirror: boolean;
  ground: Ground;
  sink: number;
  clear: boolean;
}

export interface Footprint {
  x0: number;
  z0: number;
  width: number;
  depth: number;
  height: number;
}

export type PlacementView = Placement & { footprint: Footprint };

export interface PlaceResult {
  id: number;
  info: Info;
  placements: PlacementView[];
  changed: [number, number][];
}

/** What opening a Minecraft world found. */
export interface Opened {
  name: string;
  chunks: number;
  columns: number;
  water_columns: number;
  sea_level: number;
  ground_painted: number;
  biomes_painted: number;
  covered_columns: number;
}

export interface OpenedWorld {
  info: Info;
  opened: Opened;
}

export const api = {
  info: () => invoke<Info | null>("info"),
  heightmapInfo: (path: string) => invoke<HeightmapInfo>("heightmap_info", { path }),
  newFromHeightmap: (options: ImportOptions) => invoke<Info>("new_from_heightmap", { options }),
  newFlat: (name: string, width: number, height: number, ground: number, seaLevel: number) =>
    invoke<Info>("new_flat", { name, width, height, ground, seaLevel }),
  openProject: (path: string) => invoke<Info>("open_project", { path }),
  openWorld: (path: string) => invoke<OpenedWorld>("open_world", { path }),
  saveProject: (path: string | null) => invoke<Info>("save_project", { path }),
  setSettings: (settings: Settings) => invoke<Info>("set_settings", { settings }),
  /** `highlight` is the paint tool whose paint stands out: "trees", "scatter", "caves", "resources" or "". */
  tileImage: (x: number, z: number, lod: number, biomes: boolean, highlight: string) =>
    invoke<ArrayBuffer>("tile_image", { x, z, lod, biomes, highlight }),
  palettes: () => invoke<Palettes>("palettes"),
  paintDabs: (dabs: PaintDab[]) => invoke<[number, number][]>("paint_dabs", { dabs }),
  brushes: () => invoke<BrushItem[]>("brushes"),
  setBrush: (id: string, fade: Fade, angle: number) => invoke<void>("set_brush", { id, fade, angle }),
  /** Adds a PNG brush and returns its id. */
  addBrush: (path: string) => invoke<string>("add_brush", { path }),
  removeBrush: (id: string) => invoke<void>("remove_brush", { id }),
  /** Adds a brush drawn in the brush maker; returns its id. */
  makeBrush: (name: string, png: Uint8Array) =>
    invoke<string>("make_brush", { name, png: Array.from(png) }),
  saveBrushPng: (path: string, png: Uint8Array) =>
    invoke<void>("save_brush_png", { path, png: Array.from(png) }),
  /** Painted ground types (1 byte each, 0 for none) at the points `heights` uses, then as
   * many bytes of lake water (0 for none, else the water's y less 63). */
  paintSamples: (x0: number, z0: number, nx: number, nz: number, step: number) =>
    invoke<ArrayBuffer>("paint_samples", { x0, z0, nx, nz, step }),
  /** 12 bytes per tree: x, z (i32), ground y (i16), kind, 0. */
  trees: (x0: number, z0: number, w: number, h: number) => invoke<ArrayBuffer>("trees", { x0, z0, w, h }),
  heightAt: (x: number, z: number) => invoke<number | null>("height_at", { x, z }),
  beginStroke: (name: string) => invoke<void>("begin_stroke", { name }),
  dabs: (dabs: Dab[]) => invoke<[number, number][]>("dabs", { dabs }),
  endStroke: () => invoke<Info>("end_stroke"),
  /** Undoes the last erosion preview and shows a new one. */
  erodePreview: (request: ErodeRequest) => invoke<ErodeResult>("erode_preview", { request }),
  /** Keeps the erosion preview as an undo step, or undoes it. */
  erodeFinish: (keep: boolean) => invoke<ErodeResult>("erode_finish", { keep }),
  undo: () => invoke<Info>("undo"),
  redo: () => invoke<Info>("redo"),
  /** Heights (f32, NaN where empty) on a grid of nx by nz points, `step` blocks apart. */
  /** Runs of hollow blocks for the 3D view (see the Rust side's `cave_runs`). */
  caveRuns: (x0: number, z0: number, w: number, h: number) =>
    invoke<ArrayBuffer>("cave_runs", { x0, z0, w, h }),
  heights: (x0: number, z0: number, nx: number, nz: number, step: number) =>
    invoke<ArrayBuffer>("heights", { x0, z0, nx, nz, step }),
  /** 4 bytes per column: top block (i16, -32768 when empty), kind of ground, 0. */
  surface: (x0: number, z0: number, w: number, h: number) => invoke<ArrayBuffer>("surface", { x0, z0, w, h }),
  importStructure: (path: string) => invoke<string>("import_structure", { path }),
  openStructureEditor: () => invoke<void>("open_structure_editor"),
  structures: () => invoke<StructureInfo[]>("structures"),
  removeStructure: (name: string) => invoke<Info>("remove_structure", { name }),
  placements: () => invoke<PlacementView[]>("placements"),
  placeStructure: (placement: Placement) => invoke<PlaceResult>("place_structure", { placement }),
  updatePlacement: (placement: Placement) => invoke<PlaceResult>("update_placement", { placement }),
  removePlacement: (id: number) => invoke<Info>("remove_placement", { id }),
  structureTop: (name: string, turn: number, mirror: boolean) =>
    invoke<ArrayBuffer>("structure_top", { name, turn, mirror }),
  structureBlocks: (x0: number, z0: number, w: number, h: number) =>
    invoke<ArrayBuffer>("structure_blocks", { x0, z0, w, h }),
  presets: () => invoke<Preset[]>("presets"),
  savePreset: (preset: Preset) => invoke<Presets>("save_preset", { preset }),
  removePreset: (id: number) => invoke<Presets>("remove_preset", { id }),
  objectSets: () => invoke<ObjectSet[]>("object_sets"),
  addObjectSet: (name: string, kind: ObjectSet["kind"]) => invoke<ObjectSets>("add_object_set", { name, kind }),
  updateObjectSet: (set: ObjectSet) => invoke<ObjectSets>("update_object_set", { set }),
  removeObjectSet: (id: number) => invoke<ObjectSets>("remove_object_set", { id }),
  addObjectVariants: (id: number, paths: string[]) => invoke<ObjectSets>("add_object_variants", { id, paths }),
  packs: () => invoke<PackInfo[]>("packs"),
  /** Adds an add-on and returns the names of its packs. */
  addAddon: (path: string) => invoke<string[]>("add_addon", { path }),
  removePack: (index: number) => invoke<Info>("remove_pack", { index }),
  /** `zipFolder` names a folder inside a .zip to hold the world; only for "zip". */
  exportWorld: (path: string, format: "mcworld" | "zip" | "folder", zipFolder: string | null) =>
    invoke<ExportReport>("export_world", { path, format, zipFolder }),
  /** Saves the ground height as a 16-bit PNG; gives the y of black and white. */
  exportHeightmap: (path: string) => invoke<[number, number]>("export_heightmap", { path }),
  landscapePreview: (land: LandOptions, size: number) =>
    invoke<LandPreview>("landscape_preview", { land, size }),
  landPresets: () => invoke<LandPreset[]>("land_presets"),
  newGenerated: (land: LandOptions, paint: AutoPaint, name: string, snowLine: number | null) =>
    invoke<Info>("new_generated", { land, paint, name, snowLine }),
  updateWorld: (path: string) => invoke<UpdateReport>("update_world", { path }),
};

/** The text of an error from the Rust side. */
export function errorText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}
