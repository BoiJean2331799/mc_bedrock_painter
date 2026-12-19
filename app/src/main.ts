// The window: toolbar, brush panel, map, status bar and the New and Export dialogs.
import { ask, message, open, save } from "@tauri-apps/plugin-dialog";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import {
  api,
  BRUSH_THUMB,
  errorText,
  type Beyond,
  type BrushItem,
  type Dab,
  type ErodeRequest,
  type Fade,
  type Ground,
  type Info,
  type AutoPaint,
  type LandOptions,
  type LandPreset,
  type Mode,
  type ObjectSet,
  type ObjectSets,
  type Preset,
  type PresetItem,
  type Presets,
  type PackInfo,
  type PaintDab,
  type Palettes,
  type PaintTool,
  type Caves,
  type Resources,
  type Placement,
  type PlaceResult,
  type StructureInfo,
  type Tool,
} from "./api";
import { MapView, clamp } from "./map";
import { StructureLayer, footprintOf } from "./structures";
import { openBrushMaker } from "./brushmaker";
import type { View3D } from "./view3d";

const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

const map = new MapView($<HTMLCanvasElement>("map"));
const layer = new StructureLayer(map);
let info: Info | null = null;
let busy = false;

// ---- 3D view ----

const view3dWrap = $("view3d");
let view3d: View3D | null = null;
let view3dOpen = false;

/** Opens or closes the 3D view. three.js loads the first time, so the window starts fast. */
async function set3D(open: boolean) {
  if (open && !view3d) {
    try {
      const { View3D } = await import("./view3d");
      view3dWrap.hidden = false;
      view3d = new View3D(view3dWrap);
    } catch (e) {
      say(`The 3D view can't start on this computer: ${errorText(e)}`);
      return;
    }
    view3d.setBlocks($<HTMLInputElement>("blocks").checked);
    if (palettes) view3d.setPalettes(palettes);
  }
  view3dOpen = open;
  view3dWrap.hidden = !open;
  document.querySelector("main")!.classList.toggle("with-3d", open);
  $("btn-3d").classList.toggle("active", open);
  if (info) view3d?.setColours(info.settings.sea_level, info.snow_line_used);
  view3d?.setOpen(open);
  map.redraw();
}
map.onDraw = () => {
  if (view3dOpen) view3d?.follow(map.visible(), map.bounds());
};
$("btn-3d").addEventListener("click", () => void set3D(!view3dOpen));
$("btn-3d-reset").addEventListener("click", () => view3d?.frame());
$<HTMLInputElement>("blocks").addEventListener("change", (e) => {
  view3d?.setBlocks((e.target as HTMLInputElement).checked);
});

// ---- Brush settings ----

const TOOL_NAMES: Record<Tool, string> = {
  raise: "Raise",
  lower: "Lower",
  smooth: "Smooth",
  flatten: "Flatten",
  noise: "Noise",
  erode: "Erode",
  ground: "Paint ground",
  biome: "Paint biome",
  trees: "Paint trees",
  scatter: "Scatter",
  caves: "Paint caves",
  resources: "Resources",
  presets: "Paint preset",
  structure: "Structures",
};
const TOOL_HINTS: Record<Tool, string> = {
  raise: "Builds the ground up. Hold the button to keep raising.",
  lower: "Digs the ground down. Below the sea level it fills with water.",
  smooth: "Evens out bumps and sharp edges.",
  flatten: "Levels the ground to the height where you started the stroke.",
  noise: "Adds rough, natural-looking bumps.",
  erode: "Rain carves gullies under the brush and leaves what it washes off lower down. Hold to carve deeper.",
  ground: "Paints the top blocks. Pick a type above; the soil under it changes too.",
  biome: "Paints the biome, which sets grass and water colours, weather and which animals spawn.",
  trees:
    "Each stroke adds more, up to the density. While Trees is picked, painted areas show bright green; " +
    "close up, the dark dots are the exact trees the world gets. " +
    "Your own… makes a kind from your .mcstructure trees.",
  scatter:
    "Each stroke adds more, up to the density. Stones, boulders, logs and bushes sit on the ground; " +
    "patches replace its top. While Scatter is picked, painted areas show orange; close up, the dots are " +
    "the exact objects the world gets. " +
    "Your own… makes a kind from your .mcstructure files.",
  caves:
    "Each stroke adds more. Caves, caverns and chasms are carved under the ground when you export; " +
    "overhangs leave a roof over a hollow, so paint them at the foot or edge of a cliff. While Caves is picked, painted areas show purple and striped.",
  resources:
    "Ores, dirt, gravel, other stone and geodes fill the whole map underground, as in the game. " +
    "Paint where there should be more or fewer; Density says how far, up to four times as many or none. " +
    "While Resources is picked, gold on the map means more and purple fewer.",
  presets:
    "Paints everything in the picked preset in one stroke: its ground, biome, trees, scatter and more, " +
    "each up to its own density. Erase takes it all away. New… makes a preset.",
  structure:
    "Click the map to place the picked structure. Click one to pick it, drag to move it. " +
    "Press , and . to turn it, M to mirror it, Delete to take it off.",
};
const PAINT_TOOLS: PaintTool[] = ["ground", "biome", "trees", "scatter", "caves", "resources", "presets"];
const isPaint = (t: Tool): t is PaintTool => (PAINT_TOOLS as Tool[]).includes(t);

// What each paint tool puts down: a 1-based ground type or biome, or a tree or plant id.
let palettes: Palettes | null = null;
const choice: Record<PaintTool, number> = {
  ground: 8,
  biome: 3,
  trees: 0,
  scatter: 8,
  caves: 0,
  resources: 0,
  presets: 0,
};
const eraseBox = $<HTMLInputElement>("erase");
const showBiomes = $<HTMLInputElement>("show-biomes");

// Your own trees and objects. Their swatches carry OWN + the set's id.
const OWN = 1000;
let objectSets: ObjectSet[] = [];
const ownKind = (t: PaintTool): ObjectSet["kind"] | null =>
  t === "trees" ? "tree" : t === "scatter" ? "scatter" : null;
const OWN_COLOUR = { tree: [28, 92, 40], scatter: [150, 140, 125] } as const;

/** The picked set of your own for the current tool, if one is picked. */
function pickedSet(): ObjectSet | undefined {
  const t = tool;
  if (!isPaint(t) || !ownKind(t) || choice[t] < OWN) return undefined;
  return objectSets.find((s) => s.id === choice[t] - OWN);
}

function swatchList(t: PaintTool) {
  if (!palettes) return [];
  if (t === "presets") return presets.map((p) => ({ name: p.name, colour: presetColour(p), value: p.id }));
  const kind = ownKind(t);
  if (kind) {
    const builtIn = palettes.features
      .filter((s) => s.scatter === (t === "scatter"))
      .map((s) => ({ ...s, value: s.id }));
    const own = objectSets
      .filter((s) => s.kind === kind)
      .map((s) => ({ name: s.name, colour: [...OWN_COLOUR[kind]], value: OWN + s.id }));
    return [...builtIn, ...own];
  }
  if (t === "ground") return palettes.terrains.map((s, i) => ({ ...s, value: i + 1 }));
  if (t === "biome") return palettes.biomes.map((s, i) => ({ ...s, value: i + 1 }));
  if (t === "caves") return palettes.caves.map((s) => ({ ...s, value: s.id }));
  if (t === "resources") return palettes.resources.map((s) => ({ ...s, value: s.id }));
  return palettes.features.filter((s) => s.scatter === (t === "scatter")).map((s) => ({ ...s, value: s.id }));
}

function showSwatches() {
  const box = $("swatches");
  box.replaceChildren();
  if (!isPaint(tool)) return;
  const t = tool;
  const list = swatchList(t);
  const firstAddon = t === "ground" && palettes ? list.length - palettes.addon_terrains : -1;
  const firstOwn = list.findIndex((s) => s.value >= OWN);
  for (const [i, s] of list.entries()) {
    if (i === firstAddon || i === firstOwn) {
      const head = document.createElement("p");
      head.className = "swatch-head";
      head.textContent = i === firstOwn ? "Your own" : "From your add-ons";
      box.append(head);
    }
    const b = document.createElement("button");
    b.type = "button";
    b.classList.toggle("active", s.value === choice[t]);
    const dot = document.createElement("i");
    dot.style.background = `rgb(${s.colour.join(",")})`;
    b.append(dot, s.name);
    b.addEventListener("click", () => {
      choice[t] = s.value;
      showSwatches();
    });
    if (s.value >= OWN) b.addEventListener("dblclick", () => void editObjectSet());
    box.append(b);
  }
  $<HTMLButtonElement>("object-edit").disabled = !pickedSet();
  $<HTMLButtonElement>("preset-edit").disabled = !pickedPreset();
  if (t === "presets" && !list.length) {
    const none = document.createElement("p");
    none.className = "hint";
    none.textContent = "No presets yet. Press New… to make one.";
    box.append(none);
  }
  box.querySelector(".active")?.scrollIntoView({ block: "nearest" });
}

function updateBiomeView() {
  map.setBiomes(showBiomes.checked || tool === "biome");
  map.setHighlight(tool === "trees" || tool === "scatter" || tool === "caves" || tool === "resources" ? tool : "");
}
showBiomes.addEventListener("change", updateBiomeView);

/** Gets the paint lists again: add-ons add ground types, and colour blocks in structures. */
async function reloadPalettes() {
  palettes = await api.palettes();
  const count = palettes.terrains.length;
  if (choice.ground > count) choice.ground = 8;
  view3d?.setPalettes(palettes);
  showSwatches();
}
void reloadPalettes();
let tool: Tool = "raise";
const radiusInput = $<HTMLInputElement>("radius");
const strengthInput = $<HTMLInputElement>("strength");
const densityInput = $<HTMLInputElement>("density");

function setTool(t: Tool) {
  tool = t;
  document.querySelectorAll<HTMLButtonElement>("button[data-tool]").forEach((b) => {
    b.classList.toggle("active", b.dataset.tool === t);
  });
  $("tool-hint").textContent = TOOL_HINTS[t];
  $("paint-panel").hidden = !isPaint(t);
  $("object-actions").hidden = t !== "trees" && t !== "scatter";
  $("preset-actions").hidden = t !== "presets";
  $("cave-actions").hidden = t !== "caves";
  $("resource-actions").hidden = t !== "resources";
  $("structure-panel").hidden = t !== "structure";
  $("brush-settings").hidden = t === "structure";
  if (t === "structure") {
    map.cursor = null;
    showStructures();
  } else layer.ghost = null;
  // Ground types and biomes are painted fully inside the brush; strength is for the rest.
  $("strength-wrap").hidden = t === "ground" || t === "biome";
  // A preset carries a density for each kind of paint in it.
  $("density-wrap").hidden = t !== "trees" && t !== "scatter" && t !== "caves" && t !== "resources";
  showSwatches();
  updateBiomeView();
}
document.querySelectorAll<HTMLButtonElement>("button[data-tool]").forEach((b) => {
  b.addEventListener("click", () => setTool(b.dataset.tool as Tool));
});
setTool("raise");

function radius() {
  return Number(radiusInput.value);
}
function setRadius(r: number) {
  radiusInput.value = String(clamp(Math.round(r), 1, 200));
  $("radius-out").textContent = radiusInput.value;
  updateCursor();
}
radiusInput.addEventListener("input", () => setRadius(radius()));
strengthInput.addEventListener("input", () => {
  $("strength-out").textContent = strengthInput.value;
});
densityInput.addEventListener("input", () => {
  $("density-out").textContent = `${densityInput.value}%`;
});

// Brush shapes: round, square, or a greyscale picture. Every tool paints with the one picked.
let brushList: BrushItem[] = [];
let brushId = "round";
const fadeSelect = $<HTMLSelectElement>("fade");
const angleInput = $<HTMLInputElement>("angle");

/** A canvas of a brush's 48 x 48 grey picture, as grey (for the list) or as white with the
 * grey as its see-through amount (to lay over the map). */
function brushCanvas(item: BrushItem, overlay: boolean) {
  const c = document.createElement("canvas");
  c.width = c.height = BRUSH_THUMB;
  const ctx = c.getContext("2d")!;
  const img = ctx.createImageData(BRUSH_THUMB, BRUSH_THUMB);
  item.thumb.forEach((v, i) => {
    img.data.set(overlay ? [255, 255, 255, v] : [v, v, v, 255], i * 4);
  });
  ctx.putImageData(img, 0, 0);
  return c;
}

function showBrushes() {
  const box = $("brushes");
  box.replaceChildren();
  for (const item of brushList) {
    const b = document.createElement("button");
    b.type = "button";
    b.title = item.name;
    b.setAttribute("aria-label", item.name);
    b.classList.toggle("active", item.id === brushId);
    b.append(brushCanvas(item, false));
    b.addEventListener("click", () => void pickBrush(item.id));
    box.append(b);
  }
  box.querySelector(".active")?.scrollIntoView({ block: "nearest" });
  const current = brushList.find((b) => b.id === brushId);
  $("remove-brush").hidden = !current?.removable;
  // Pictures fade the way they are drawn; round and square ones take an edge.
  $("fade-wrap").hidden = current?.kind === "picture";
  map.brushShape = {
    kind: current?.kind ?? "round",
    angle: Number(angleInput.value),
    picture: current?.kind === "picture" ? brushCanvas(current, true) : null,
  };
  map.redraw();
}

async function loadBrushes() {
  brushList = await api.brushes();
  if (!brushList.some((b) => b.id === brushId)) brushId = "round";
  showBrushes();
}

async function applyBrush() {
  $("angle-out").textContent = `${angleInput.value}°`;
  try {
    await api.setBrush(brushId, fadeSelect.value as Fade, Number(angleInput.value));
  } catch (e) {
    // The brush is gone (removed); go back to the round one.
    console.warn(errorText(e));
    brushId = "round";
    await api.setBrush(brushId, fadeSelect.value as Fade, Number(angleInput.value));
  }
  showBrushes();
}

async function pickBrush(id: string) {
  brushId = id;
  await applyBrush();
}

function turnBrush(by: number) {
  angleInput.value = String((((Number(angleInput.value) + by) % 360) + 360) % 360);
  void applyBrush();
}

fadeSelect.addEventListener("change", async () => {
  await applyBrush();
  // The round and square pictures change with the edge.
  await loadBrushes();
});
angleInput.addEventListener("input", () => void applyBrush());
$("add-brush").addEventListener("click", async () => {
  const path = await open({
    title: "Add a brush from a greyscale PNG",
    filters: [{ name: "PNG picture", extensions: ["png"] }],
  });
  if (typeof path !== "string") return;
  try {
    brushId = await api.addBrush(path);
    await loadBrushes();
    await applyBrush();
  } catch (e) {
    await message(errorText(e), { title: "Couldn't add that brush", kind: "error" });
  }
});
$("make-brush").addEventListener("click", async () => {
  const id = await openBrushMaker({ mapArea: () => (info ? map.visible() : null) });
  if (!id) return;
  brushId = id;
  await loadBrushes();
  await applyBrush();
});
$("remove-brush").addEventListener("click", async () => {
  const current = brushList.find((b) => b.id === brushId);
  if (!current?.removable) return;
  const yes = await ask(`Remove the brush “${current.name}”? This deletes the app's copy of the picture. A PNG file you added it from stays where it is.`, {
    title: "Remove brush",
    kind: "warning",
  });
  if (!yes) return;
  try {
    await api.removeBrush(current.id);
  } catch (e) {
    await message(errorText(e), { title: "Couldn't remove that brush", kind: "error" });
  }
  brushId = "round";
  await loadBrushes();
  await applyBrush();
});
void loadBrushes();

/** The dab strength the Rust side expects for the current tool. */
function dabStrength(): number {
  const s = Number(strengthInput.value) / 100;
  switch (tool) {
    case "raise":
    case "lower":
      return s * 4; // blocks in the middle of each dab
    case "noise":
      return s * 1.5;
    case "smooth":
    case "erode":
    case "trees":
    case "scatter":
    case "caves":
    case "resources":
    case "presets":
      return s; // share of the way to the average, rain, or full density
    default:
      return s * 0.5; // share of the way to the target
  }
}

// ---- Status and buttons ----

let messageTimer = 0;
function say(text: string) {
  $("st-msg").textContent = text;
  clearTimeout(messageTimer);
  messageTimer = window.setTimeout(() => ($("st-msg").textContent = ""), 6000);
}

function update(next: Info | null) {
  info = next;
  if (info) view3d?.setColours(info.settings.sea_level, info.snow_line_used);
  const open = info !== null;
  $("empty").hidden = open;
  for (const id of ["btn-save", "btn-save-as", "btn-export", "btn-fit", "btn-3d", "btn-erode"]) {
    $<HTMLButtonElement>(id).disabled = !open || busy;
  }
  for (const id of ["btn-new", "btn-open"]) $<HTMLButtonElement>(id).disabled = busy;
  const undo = $<HTMLButtonElement>("btn-undo");
  const redo = $<HTMLButtonElement>("btn-redo");
  undo.disabled = busy || !info?.undo;
  redo.disabled = busy || !info?.redo;
  undo.title = info?.undo ? `Undo ${info.undo} (Ctrl+Z)` : "Nothing to undo";
  redo.title = info?.redo ? `Redo ${info.redo} (Ctrl+Shift+Z)` : "Nothing to redo";
  const name = info?.settings.name ?? "";
  const file = info?.path ? info.path.split(/[\\/]/).pop() : "not saved yet";
  $("project-title").textContent = info ? `${name} — ${file}` : "No project open";
  $("st-saved").textContent = info ? (info.unsaved ? "● Unsaved changes" : "Saved") : "";
  document.title = info ? `${info.unsaved ? "• " : ""}${name} – Bedrock Painter` : "Bedrock Painter";
}

/** The busy line without its share done, so progress can be added to it. */
let busyText = "";

// A big export writes the world a strip at a time and says how far along it is.
void listen<number>("export-progress", (e) => {
  if (!busy) return;
  const done = Math.min(100, Math.round(e.payload * 100));
  $("busy-text").textContent = done >= 100 ? `${busyText} finishing up` : `${busyText} ${done}%`;
});

async function withBusy<T>(text: string, work: () => Promise<T>): Promise<T | undefined> {
  if (busy) return undefined;
  busy = true;
  busyText = text;
  $("busy-text").textContent = text;
  $("busy").hidden = false;
  update(info);
  try {
    return await work();
  } catch (e) {
    await message(errorText(e), { title: "Bedrock Painter", kind: "error" });
    return undefined;
  } finally {
    busy = false;
    $("busy").hidden = true;
    update(info);
  }
}

/** Asks before throwing away unsaved changes. True means go ahead. */
async function okToDiscard(): Promise<boolean> {
  if (!info?.unsaved) return true;
  return ask("Your project has unsaved changes. Continue without saving them?", {
    title: "Unsaved changes",
    kind: "warning",
    okLabel: "Don't save",
    cancelLabel: "Cancel",
  });
}

function loaded(next: Info) {
  update(next);
  map.setTiles(next.tiles);
  view3d?.reset();
  layer.selected = null;
  layer.forget();
  map.fit();
  void reloadStructures();
  void reloadAddons();
  void reloadPalettes();
  void reloadObjectSets();
  void reloadPresets();
}

// ---- Paint presets ----

let presets: Preset[] = [];

function pickedPreset(): Preset | undefined {
  return tool === "presets" ? presets.find((p) => p.id === choice.presets) : undefined;
}

/** A preset's swatch: its ground's colour, else its first item's, else grey. */
function presetColour(p: Preset): number[] {
  if (!palettes) return [128, 128, 128];
  for (const item of p.items) {
    const c = itemSwatch(item)?.colour;
    if (c) return [...c];
  }
  return [128, 128, 128];
}

/** Every kind of paint a preset can hold beside ground and biome, as "layer:value" and a name. */
function itemChoices(): { group: string; key: string; name: string }[] {
  if (!palettes) return [];
  const out: { group: string; key: string; name: string }[] = [];
  for (const f of palettes.features) {
    out.push({ group: f.scatter ? "Scatter" : "Trees and plants", key: `feature:${f.id}`, name: f.name });
  }
  for (const s of objectSets) {
    out.push({ group: "Your own", key: `objects:${s.id}`, name: s.name });
  }
  for (const c of palettes.caves) out.push({ group: "Caves", key: `cave:${c.id}`, name: c.name });
  for (const r of palettes.resources) {
    out.push({ group: "Resources", key: `resources:${r.id}`, name: `Resources: ${r.name}` });
  }
  return out;
}

function itemSwatch(item: PresetItem) {
  if (!palettes) return undefined;
  switch (item.layer) {
    case "terrain":
      return palettes.terrains[item.value - 1];
    case "biome":
      return palettes.biomes[item.value - 1];
    case "feature":
      return palettes.features.find((f) => f.id === item.value);
    case "cave":
      return palettes.caves.find((c) => c.id === item.value);
    case "resources":
      return palettes.resources.find((r) => r.id === item.value);
    case "objects": {
      const set = objectSets.find((s) => s.id === item.value);
      return set ? { name: set.name, colour: [...OWN_COLOUR[set.kind]] } : undefined;
    }
  }
}

async function reloadPresets() {
  presets = info ? await api.presets() : [];
  if (!presets.some((p) => p.id === choice.presets)) choice.presets = presets[0]?.id ?? 0;
  showSwatches();
}

function presetsChanged(r: Presets) {
  presets = r.presets;
  if (r.id !== null) choice.presets = r.id;
  else if (!presets.some((p) => p.id === choice.presets)) choice.presets = presets[0]?.id ?? 0;
  update(r.info);
  showSwatches();
}

const presetDialog = $<HTMLDialogElement>("preset-dialog");
const presetForm = $<HTMLFormElement>("preset-form");
const presetField = <T extends HTMLInputElement | HTMLSelectElement>(name: string) =>
  presetForm.elements.namedItem(name) as T;
/** The preset in the dialog, with changes not saved yet; id 0 for a new one. */
let editingPreset: Preset | null = null;

function fillSelect(select: HTMLSelectElement, none: string, names: string[], value: number) {
  select.replaceChildren(new Option(none, "0"));
  names.forEach((n, i) => select.append(new Option(n, String(i + 1))));
  select.value = String(value);
}

function showPresetItems() {
  const box = $("preset-items");
  box.replaceChildren();
  if (!editingPreset) return;
  const choices = itemChoices();
  for (const [i, item] of editingPreset.items.entries()) {
    if (item.layer === "terrain" || item.layer === "biome") continue;
    const row = document.createElement("div");
    row.className = "preset-item";
    const select = document.createElement("select");
    let group: HTMLOptGroupElement | null = null;
    for (const c of choices) {
      if (group?.label !== c.group) {
        group = document.createElement("optgroup");
        group.label = c.group;
        select.append(group);
      }
      group.append(new Option(c.name, c.key));
    }
    select.value = `${item.layer}:${item.value}`;
    select.addEventListener("change", () => {
      const [layer, value] = select.value.split(":");
      item.layer = layer as PresetItem["layer"];
      item.value = Number(value);
    });
    const slider = document.createElement("input");
    slider.type = "range";
    slider.min = "1";
    slider.max = "100";
    slider.value = String(Math.round(item.density * 100));
    slider.title = "Density";
    slider.setAttribute("aria-label", "Density");
    const out = document.createElement("output");
    out.textContent = `${slider.value}%`;
    slider.addEventListener("input", () => {
      item.density = Number(slider.value) / 100;
      out.textContent = `${slider.value}%`;
    });
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = "Remove";
    remove.addEventListener("click", () => {
      editingPreset?.items.splice(i, 1);
      showPresetItems();
    });
    row.append(select, slider, out, remove);
    box.append(row);
  }
}

function openPresetDialog(preset: Preset) {
  if (!palettes) return;
  editingPreset = structuredClone(preset);
  const ground = preset.items.find((i) => i.layer === "terrain")?.value ?? 0;
  const biome = preset.items.find((i) => i.layer === "biome")?.value ?? 0;
  $("preset-title").textContent = preset.id ? "Edit preset" : "New preset";
  presetField<HTMLInputElement>("name").value = preset.name;
  fillSelect(presetField<HTMLSelectElement>("ground"), "Leave as it is", palettes.terrains.map((t) => t.name), ground);
  fillSelect(presetField<HTMLSelectElement>("biome"), "Leave as it is", palettes.biomes.map((b) => b.name), biome);
  $("preset-delete").hidden = !preset.id;
  $("preset-error").textContent = "";
  showPresetItems();
  presetDialog.showModal();
}

$("preset-new").addEventListener("click", () => {
  if (!info) return;
  let name = "My preset";
  for (let n = 2; presets.some((p) => p.name === name); n++) name = `My preset ${n}`;
  openPresetDialog({ id: 0, name, items: [] });
});
$("preset-edit").addEventListener("click", () => {
  const p = pickedPreset();
  if (p) openPresetDialog(p);
});
$("preset-add-item").addEventListener("click", () => {
  if (!editingPreset) return;
  // The first kind of paint the preset doesn't hold yet.
  const used = new Set(editingPreset.items.map((i) => `${i.layer}:${i.value}`));
  const choices = itemChoices();
  const first = choices.find((c) => !used.has(c.key)) ?? choices[0];
  if (!first) return;
  const [layer, value] = first.key.split(":");
  editingPreset.items.push({ layer: layer as PresetItem["layer"], value: Number(value), density: 0.4 });
  showPresetItems();
});
$("preset-delete").addEventListener("click", async () => {
  if (!editingPreset?.id) return;
  const sure = await ask(`Delete the preset ${editingPreset.name}? What you painted with it stays on the map.`, {
    title: "Delete",
    kind: "warning",
    okLabel: "Delete",
    cancelLabel: "Cancel",
  });
  if (!sure) return;
  try {
    presetsChanged(await api.removePreset(editingPreset.id));
    presetDialog.close();
    editingPreset = null;
  } catch (e) {
    $("preset-error").textContent = errorText(e);
  }
});
presetForm.addEventListener("submit", async (e) => {
  if (e.submitter?.getAttribute("value") !== "ok" || !editingPreset) return;
  e.preventDefault();
  const ground = Number(presetField<HTMLSelectElement>("ground").value);
  const biome = Number(presetField<HTMLSelectElement>("biome").value);
  const items: PresetItem[] = [
    ...(ground ? [{ layer: "terrain" as const, value: ground, density: 1 }] : []),
    ...(biome ? [{ layer: "biome" as const, value: biome, density: 1 }] : []),
    ...editingPreset.items.filter((i) => i.layer !== "terrain" && i.layer !== "biome"),
  ];
  if (!items.length) {
    $("preset-error").textContent = "Pick a ground type or biome, or add something to paint.";
    return;
  }
  try {
    presetsChanged(
      await api.savePreset({ ...editingPreset, name: presetField<HTMLInputElement>("name").value, items }),
    );
    presetDialog.close();
    editingPreset = null;
  } catch (err) {
    $("preset-error").textContent = errorText(err);
  }
});

// ---- Your own trees and objects ----

async function reloadObjectSets() {
  objectSets = info ? await api.objectSets() : [];
  for (const t of ["trees", "scatter"] as const) {
    if (choice[t] >= OWN && !objectSets.some((s) => s.id === choice[t] - OWN)) {
      choice[t] = t === "trees" ? 0 : 8;
    }
  }
  showSwatches();
}

/** Takes the sets back from a change and redraws the map, since what it shows changed. */
function objectSetsChanged(r: ObjectSets) {
  objectSets = r.sets;
  update(r.info);
  map.invalidateAll();
  showSwatches();
}

const MCSTRUCTURE = [{ name: "Bedrock structure", extensions: ["mcstructure"] }];

async function pickStructures(title: string): Promise<string[]> {
  const picked = await open({ title, multiple: true, filters: MCSTRUCTURE });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

$("object-new").addEventListener("click", async () => {
  if (!info || !isPaint(tool)) return;
  const kind = ownKind(tool);
  if (!kind) return;
  const paths = await pickStructures(
    kind === "tree" ? "Pick one or more trees (.mcstructure)" : "Pick one or more objects (.mcstructure)",
  );
  if (!paths.length) return;
  const first = paths[0].split(/[\\/]/).pop()?.replace(/\.mcstructure$/i, "") ?? "";
  const base = paths.length === 1 ? first : kind === "tree" ? "My trees" : "My objects";
  let name = base;
  for (let n = 2; objectSets.some((s) => s.name === name); n++) name = `${base} (${n})`;
  const r = await withBusy("Reading the structures…", async () => {
    const made = await api.addObjectSet(name, kind);
    try {
      return await api.addObjectVariants(made.id!, paths);
    } catch (e) {
      // Nothing usable was added: take the empty set away again.
      await api.removeObjectSet(made.id!);
      throw e;
    }
  });
  if (!r) return;
  const set = r.sets.find((s) => s.name === name);
  objectSetsChanged(r);
  if (set) {
    choice[tool] = OWN + set.id;
    showSwatches();
    say(`Added ${set.name} with ${set.variants.length} variant${set.variants.length === 1 ? "" : "s"}. Paint it on the map, or press Edit… to change it.`);
    await editObjectSet();
  }
});

const objectsDialog = $<HTMLDialogElement>("objects-dialog");
const objectsForm = $<HTMLFormElement>("objects-form");
const objectsField = <T extends HTMLInputElement>(name: string) => objectsForm.elements.namedItem(name) as T;
/** The set being changed in the dialog, with the changes not saved yet. */
let editing: ObjectSet | null = null;

function showVariants() {
  const box = $("object-variants");
  box.replaceChildren();
  if (!editing) return;
  const total = editing.variants.reduce((sum, v) => sum + v.chance, 0);
  for (const [i, v] of editing.variants.entries()) {
    const row = document.createElement("div");
    row.className = "variant";
    const name = document.createElement("span");
    name.className = "name";
    name.textContent = v.structure;
    name.title = v.structure;
    const slider = document.createElement("input");
    slider.type = "range";
    slider.min = "0";
    slider.max = "100";
    slider.value = String(Math.round(v.chance * 100));
    slider.title = "Pick chance";
    slider.setAttribute("aria-label", `Pick chance of ${v.structure}`);
    const out = document.createElement("output");
    out.textContent = total > 0 ? `${Math.round((v.chance / total) * 100)}%` : "0%";
    out.title = "Share of the ones placed";
    slider.addEventListener("input", () => {
      if (!editing) return;
      editing.variants[i].chance = Number(slider.value) / 100;
      showVariants();
      ($("object-variants").querySelectorAll("input")[i] as HTMLInputElement | undefined)?.focus();
    });
    const remove = document.createElement("button");
    remove.type = "button";
    remove.textContent = "Remove";
    remove.title = "Take this variant out of the set (the structure stays in the project)";
    remove.addEventListener("click", () => {
      editing?.variants.splice(i, 1);
      showVariants();
    });
    row.append(name, slider, out, remove);
    box.append(row);
  }
}

function showObjectAmount() {
  $("object-amount-out").textContent = `${objectsField<HTMLInputElement>("amount").value}%`;
}
objectsField<HTMLInputElement>("amount").addEventListener("input", showObjectAmount);

async function editObjectSet() {
  const set = pickedSet();
  if (!set) return;
  editing = structuredClone(set);
  $("objects-title").textContent = set.kind === "tree" ? "Your own trees" : "Your own objects";
  objectsField<HTMLInputElement>("name").value = set.name;
  objectsField<HTMLInputElement>("amount").value = String(Math.max(1, Math.round(set.amount * 100)));
  objectsField<HTMLInputElement>("random_turn").checked = set.random_turn;
  objectsField<HTMLInputElement>("sink").value = String(set.sink);
  $("objects-error").textContent = "";
  showObjectAmount();
  showVariants();
  objectsDialog.showModal();
}
$("object-edit").addEventListener("click", () => void editObjectSet());

$("object-add-variants").addEventListener("click", async () => {
  if (!editing) return;
  const paths = await pickStructures("Add variants (.mcstructure)");
  if (!paths.length) return;
  try {
    const r = await api.addObjectVariants(editing.id, paths);
    const saved = r.sets.find((s) => s.id === editing?.id);
    if (saved && editing) {
      // New variants are kept right away; the rest of the dialog still waits for Save.
      const have = new Set(editing.variants.map((v) => v.structure));
      for (const v of saved.variants) if (!have.has(v.structure)) editing.variants.push(v);
    }
    objectSetsChanged(r);
    showVariants();
  } catch (e) {
    $("objects-error").textContent = errorText(e);
  }
});

$("object-delete").addEventListener("click", async () => {
  if (!editing) return;
  const sure = await ask(
    `Delete ${editing.name}? What you painted with it stays on the map but places nothing, and its structures stay in the project.`,
    { title: "Delete", kind: "warning", okLabel: "Delete", cancelLabel: "Cancel" },
  );
  if (!sure) return;
  try {
    objectSetsChanged(await api.removeObjectSet(editing.id));
    objectsDialog.close();
    editing = null;
    await reloadObjectSets();
  } catch (e) {
    $("objects-error").textContent = errorText(e);
  }
});

objectsForm.addEventListener("submit", async (e) => {
  if (e.submitter?.getAttribute("value") !== "ok" || !editing) return;
  e.preventDefault();
  const name = objectsField<HTMLInputElement>("name").value.trim();
  const sink = Math.round(Number(objectsField<HTMLInputElement>("sink").value));
  if (!name || !Number.isFinite(sink)) {
    $("objects-error").textContent = "Fill in the name and the sink.";
    return;
  }
  const set: ObjectSet = {
    ...editing,
    name,
    amount: Number(objectsField<HTMLInputElement>("amount").value) / 100,
    random_turn: objectsField<HTMLInputElement>("random_turn").checked,
    sink: clamp(sink, -64, 64),
  };
  try {
    objectSetsChanged(await api.updateObjectSet(set));
    objectsDialog.close();
    editing = null;
  } catch (err) {
    $("objects-error").textContent = errorText(err);
  }
});

// ---- New project ----

const newDialog = $<HTMLDialogElement>("new-dialog");
const newForm = $<HTMLFormElement>("new-form");
let heightmapPath: string | null = null;

type NewKind = "heightmap" | "generate" | "flat";
function newKind(): NewKind {
  return (newForm.elements.namedItem("kind") as RadioNodeList).value as NewKind;
}
newForm.querySelectorAll<HTMLInputElement>("input[name=kind]").forEach((r) =>
  r.addEventListener("change", () => {
    $("hm-fields").hidden = newKind() !== "heightmap";
    $("gen-fields").hidden = newKind() !== "generate";
    $("flat-fields").hidden = newKind() !== "flat";
    if (newKind() === "generate") showLandPreview();
  }),
);

// The finer generator settings, as sliders (0 to 100) in folding groups.
type GenSlider = { name: string; label: string; tip: string; ends?: [string, string] };
const GEN_GROUPS: { title: string; sliders: GenSlider[]; extra?: "counts" | "place" | "paint" }[] = [
  {
    title: "Islands and coast",
    extra: "counts",
    sliders: [
      { name: "land_share", label: "Land share", tip: "How much of the map is land. The middle is the kind's own amount.", ends: ["Mostly sea", "Mostly land"] },
      { name: "spread", label: "Islands", tip: "Islands in one curving chain, or spread over the whole map.", ends: ["In a chain", "Spread out"] },
      { name: "coast", label: "Coastline", tip: "Smooth shores, or ragged ones with bays, inlets and (near the top) fjords.", ends: ["Smooth", "Ragged"] },
      { name: "beach", label: "Beach width", tip: "How wide and flat the ground is where it meets the sea." },
    ],
  },
  {
    title: "Water",
    sliders: [
      { name: "lakes", label: "Lakes", tip: "How many lakes, including mountain lakes above the sea." },
      { name: "lake_size", label: "Lake size", tip: "How big each lake is." },
      { name: "rivers", label: "Rivers", tip: "How many rivers run from the hills to the sea." },
      { name: "river_width", label: "River width", tip: "How wide each river is." },
      { name: "sea_floor", label: "Sea floor", tip: "Shallow lagoons far out from the shore, or a quick drop to deep water.", ends: ["Shallow", "Deep"] },
    ],
  },
  {
    title: "Land shape",
    extra: "place",
    sliders: [
      { name: "flat", label: "Flat land", tip: "How much land stays flat between the hills: wide plains at the top." },
      { name: "plateaus", label: "Plateaus and mesas", tip: "Flat-topped hills with cliff sides, like badlands mesas." },
      { name: "valleys", label: "Valley depth", tip: "How deep the land cuts between mountains." },
    ],
  },
  {
    title: "Painting",
    extra: "paint",
    sliders: [
      { name: "paint_sand", label: "Sand", tip: "How far sand reaches up from the sea and lakes." },
      { name: "paint_forests", label: "Forests", tip: "How much of the lower hills is forest: oak and birch low down, spruce higher up." },
      { name: "paint_cliffs", label: "Bare stone", tip: "Stone, andesite and gravel on steep slopes and high ground." },
      { name: "paint_snow", label: "Snow", tip: "How far down the mountains the snow comes." },
    ],
  },
];
const ISLAND_COUNTS: Record<LandOptions["kind"], [number, number, number]> = {
  island: [1, 2, 6],
  islands: [3, 10, 30],
  continent: [1, 2, 4],
  mountains: [0, 0, 0],
  hills: [0, 0, 0],
  atoll: [1, 3, 20],
  volcano: [1, 1, 5],
};
{
  const more = $("gen-more");
  for (const g of GEN_GROUPS) {
    const d = document.createElement("details");
    const sum = document.createElement("summary");
    sum.textContent = g.title;
    d.append(sum);
    const grid = document.createElement("div");
    grid.className = "gen-grid";
    if (g.extra === "counts") {
      const counts = document.createElement("div");
      counts.className = "counts wide";
      counts.title = "Islands of each size in the sea. On one big island or a volcano, the first big island is the main one.";
      for (const [name, label, max] of [["big_islands", "Big islands", 12], ["medium_islands", "Medium", 40], ["small_islands", "Small", 150]] as const) {
        const l = document.createElement("label");
        l.className = "field";
        l.innerHTML = `${label} <input name="${name}" type="number" min="0" max="${max}" step="1" />`;
        counts.append(l);
      }
      grid.append(counts);
    }
    if (g.extra === "paint") {
      const l = document.createElement("label");
      l.className = "check wide";
      l.innerHTML = `<input name="paint_on" type="checkbox" checked /> Paint the land as it is made`;
      l.title = "Paints sand, forests, stone and snow on the new map. You can paint over all of it after.";
      grid.append(l);
    }
    for (const sl of g.sliders) {
      const l = document.createElement("label");
      l.className = "slider";
      l.title = sl.tip;
      l.innerHTML = `<span>${sl.label} <output></output></span><input name="${sl.name}" type="range" min="0" max="100" />`;
      grid.append(l);
    }
    if (g.extra === "place") {
      const l = document.createElement("label");
      l.className = "field";
      l.title = "Where on the land the mountains rise.";
      l.innerHTML = `Mountains go <select name="place">
        <option value="middle">In the middle</option>
        <option value="coast">Along the coast</option>
        <option value="scattered">Scattered</option>
        <option value="spine">In one long spine</option></select>`;
      grid.append(l);
    }
    if (g.extra === "paint") {
      const l = document.createElement("label");
      l.className = "check wide";
      l.innerHTML = `<input name="paint_dry" type="checkbox" /> Dry land: red sand, terracotta and acacia, in the badlands biome`;
      grid.append(l);
    }
    d.append(grid);
    more.append(d);
  }
}
const sliderSpec = new Map(GEN_GROUPS.flatMap((g) => g.sliders).map((s) => [s.name, s]));
function genInput(name: string): HTMLInputElement {
  return newForm.elements.namedItem(name) as HTMLInputElement;
}
/** Shows a slider's value beside its name: a word at the ends, else the number. */
function showSliderValue(name: string) {
  const input = genInput(name);
  const out = input.parentElement!.querySelector("output")!;
  const v = Number(input.value);
  const ends = sliderSpec.get(name)?.ends;
  out.textContent = ends && v <= 10 ? ends[0] : ends && v >= 90 ? ends[1] : v === 0 ? "None" : String(v);
}
function setSlider(name: string, share: number) {
  genInput(name).value = String(Math.round(share * 100));
  showSliderValue(name);
}
for (const name of sliderSpec.keys()) {
  genInput(name).addEventListener("input", () => showSliderValue(name));
}
/** Greys out island counts where the kind has no islands, and paint sliders when off. */
function updateGenFields() {
  const kind = (newForm.elements.namedItem("land") as HTMLSelectElement).value;
  const noIslands = kind === "mountains" || kind === "hills";
  for (const n of ["big_islands", "medium_islands", "small_islands", "spread"]) genInput(n).disabled = noIslands;
  const on = genInput("paint_on").checked;
  for (const n of ["paint_sand", "paint_forests", "paint_cliffs", "paint_snow", "paint_dry"]) genInput(n).disabled = !on;
}
function setIslandCounts(kind: LandOptions["kind"]) {
  ISLAND_COUNTS[kind].forEach((v, i) => {
    genInput(["big_islands", "medium_islands", "small_islands"][i]).value = String(v);
  });
}
/** Puts a ready-made place's settings into the form, keeping the map's size, pattern
 * and heights. */
function applyLandPreset(p: LandPreset) {
  const l = p.land;
  (newForm.elements.namedItem("land") as HTMLSelectElement).value = l.kind;
  (newForm.elements.namedItem("place") as HTMLSelectElement).value = l.place;
  for (const [name, v] of [
    ["roughness", l.roughness],
    ["mountains", l.mountains],
    ["mountain_size", l.mountain_size],
    ["mountain_shape", l.mountain_shape],
  ] as const) {
    genInput(name).value = String(Math.round(v * 100));
    genInput(name).dispatchEvent(new Event("input"));
  }
  setSlider("land_share", l.land);
  for (const name of ["spread", "coast", "beach", "lakes", "lake_size", "rivers", "river_width", "sea_floor", "flat", "plateaus", "valleys"] as const) {
    setSlider(name, l[name]);
  }
  genInput("big_islands").value = String(l.big_islands);
  genInput("medium_islands").value = String(l.medium_islands);
  genInput("small_islands").value = String(l.small_islands);
  genInput("paint_on").checked = p.paint.on;
  genInput("paint_dry").checked = p.paint.dry;
  setSlider("paint_sand", p.paint.sand);
  setSlider("paint_forests", p.paint.forests);
  setSlider("paint_cliffs", p.paint.cliffs);
  setSlider("paint_snow", p.paint.snow);
  updateGenFields();
  showLandPreview();
}
let landPresets: LandPreset[] = [];
api.landPresets().then((list) => {
  landPresets = list;
  const select = $<HTMLSelectElement>("gen-preset");
  select.innerHTML = "";
  for (const p of list) select.add(new Option(p.name, p.id));
  const custom = list.find((p) => p.id === "custom");
  if (custom) applyLandPreset(custom);
});
$("gen-preset").addEventListener("change", () => {
  const p = landPresets.find((p) => p.id === $<HTMLSelectElement>("gen-preset").value);
  if (p) applyLandPreset(p);
});
(newForm.elements.namedItem("land") as HTMLSelectElement).addEventListener("change", () => {
  setIslandCounts((newForm.elements.namedItem("land") as HTMLSelectElement).value as LandOptions["kind"]);
  updateGenFields();
});
genInput("paint_on").addEventListener("change", updateGenFields);

function autoPaint(): AutoPaint {
  return {
    on: genInput("paint_on").checked,
    sand: num(newForm, "paint_sand") / 100,
    forests: num(newForm, "paint_forests") / 100,
    cliffs: num(newForm, "paint_cliffs") / 100,
    snow: num(newForm, "paint_snow") / 100,
    dry: genInput("paint_dry").checked,
  };
}

// Generated land: a small picture of it redraws as the settings change.
function landOptions(): LandOptions {
  return {
    kind: (newForm.elements.namedItem("land") as HTMLSelectElement).value as LandOptions["kind"],
    seed: Math.max(0, Math.floor(num(newForm, "seed"))) || 0,
    width: num(newForm, "gen_width"),
    length: num(newForm, "gen_length"),
    min_y: num(newForm, "gen_min"),
    max_y: num(newForm, "gen_max"),
    sea_level: num(newForm, "gen_sea"),
    roughness: num(newForm, "roughness") / 100,
    mountains: num(newForm, "mountains") / 100,
    mountain_size: num(newForm, "mountain_size") / 100,
    mountain_shape: num(newForm, "mountain_shape") / 100,
    land: num(newForm, "land_share") / 100,
    big_islands: Math.max(0, Math.floor(num(newForm, "big_islands"))) || 0,
    medium_islands: Math.max(0, Math.floor(num(newForm, "medium_islands"))) || 0,
    small_islands: Math.max(0, Math.floor(num(newForm, "small_islands"))) || 0,
    spread: num(newForm, "spread") / 100,
    coast: num(newForm, "coast") / 100,
    beach: num(newForm, "beach") / 100,
    lakes: num(newForm, "lakes") / 100,
    lake_size: num(newForm, "lake_size") / 100,
    rivers: num(newForm, "rivers") / 100,
    river_width: num(newForm, "river_width") / 100,
    sea_floor: num(newForm, "sea_floor") / 100,
    flat: num(newForm, "flat") / 100,
    plateaus: num(newForm, "plateaus") / 100,
    place: (newForm.elements.namedItem("place") as HTMLSelectElement).value as LandOptions["place"],
    valleys: num(newForm, "valleys") / 100,
  };
}

let previewTimer = 0;
let previewAsked = 0;
function showLandPreview() {
  window.clearTimeout(previewTimer);
  previewTimer = window.setTimeout(drawLandPreview, 120);
}

async function drawLandPreview() {
  const land = landOptions();
  const ask = ++previewAsked;
  let p;
  try {
    p = await api.landscapePreview(land, 220);
  } catch (e) {
    $("new-error").textContent = errorText(e);
    return;
  }
  if (ask !== previewAsked) return; // a newer picture is on its way
  $("new-error").textContent = "";
  const { width: w, length: l, heights: h, lakes } = p;
  const img = new ImageData(w, l);
  const sea = land.sea_level;
  const paint = autoPaint();
  // Where snow starts, as painting puts it (see AutoPaint::snow_line).
  const snow = paint.on
    ? sea + Math.round((land.max_y - sea) * (0.35 + 0.8 * (1 - paint.snow)))
    : sea + ((land.max_y - sea) * 3) / 4;
  const sandAbove = paint.on ? 1 + Math.floor(4 * paint.sand) : 2;
  const blocksPerCell = land.width / w;
  for (let i = 0; i < w * l; i++) {
    const y = h[i];
    let c: number[];
    const lake = lakes[i];
    if (lake !== null && y < lake) {
      c = [60, 140, 225];
    } else if (y <= sea) {
      const depth = Math.min(1, (sea - y) / Math.max(1, sea - land.min_y));
      c = [40 - 25 * depth, 110 - 60 * depth, 200 - 80 * depth];
    } else {
      const x = i % w;
      const right = x + 1 < w ? h[i + 1] : y;
      const below = i + w < h.length ? h[i + w] : y;
      const shade = clamp(1 + ((y - right) + (y - below)) * (0.5 / blocksPerCell), 0.6, 1.4);
      const t = (y - sea) / Math.max(1, snow - sea);
      const dry = paint.on && paint.dry;
      const base =
        y <= sea + sandAbove && (!paint.on || paint.sand > 0)
          ? dry
            ? [190, 110, 50]
            : [220, 205, 150]
          : y >= snow
            ? [240, 244, 248]
            : t < 0.55
              ? dry
                ? [200, 120, 70]
                : [90, 160, 70]
              : dry
                ? [160, 90, 60]
                : [140, 125, 100];
      c = base.map((v) => v * shade);
    }
    img.data.set([c[0], c[1], c[2], 255], i * 4);
  }
  const small = document.createElement("canvas");
  small.width = w;
  small.height = l;
  small.getContext("2d")!.putImageData(img, 0, 0);
  const canvas = $<HTMLCanvasElement>("gen-preview");
  const ctx = canvas.getContext("2d")!;
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  const k = Math.min(canvas.width / w, canvas.height / l);
  const [dw, dl] = [w * k, l * k];
  ctx.drawImage(small, (canvas.width - dw) / 2, (canvas.height - dl) / 2, dw, dl);
}

for (const name of ["land", "seed", "roughness", "mountains", "mountain_size", "mountain_shape", "gen_width", "gen_length", "gen_min", "gen_max", "gen_sea", "big_islands", "medium_islands", "small_islands", "place", "paint_on", "paint_dry", ...sliderSpec.keys()]) {
  const el = newForm.elements.namedItem(name) as HTMLElement;
  el.addEventListener("input", showLandPreview);
  el.addEventListener("change", showLandPreview);
}
$("gen-rough").addEventListener("input", () => {
  $("gen-rough-out").textContent = $<HTMLInputElement>("gen-rough").value;
});
$("gen-peaks").addEventListener("input", () => {
  $("gen-peaks-out").textContent = $<HTMLInputElement>("gen-peaks").value;
});
/** Words for the mountain size and shape sliders, from their 0 to 100 value. */
function mountainSizeWord(v: number): string {
  return v < 20 ? "Small" : v < 40 ? "Smaller" : v <= 60 ? "Usual" : v <= 80 ? "Bigger" : "Huge";
}
function mountainShapeWord(v: number): string {
  return v < 20 ? "Round" : v < 40 ? "Rounded ridges" : v <= 60 ? "Sharp ridges" : v <= 80 ? "Craggy" : "Jagged";
}
$("gen-size").addEventListener("input", () => {
  $("gen-size-out").textContent = mountainSizeWord(Number($<HTMLInputElement>("gen-size").value));
});
$("gen-shape").addEventListener("input", () => {
  $("gen-shape-out").textContent = mountainShapeWord(Number($<HTMLInputElement>("gen-shape").value));
});
$("gen-reroll").addEventListener("click", () => {
  (newForm.elements.namedItem("seed") as HTMLInputElement).value = String(
    Math.floor(Math.random() * 1000000),
  );
  showLandPreview();
});

$("hm-choose").addEventListener("click", async () => {
  const path = await open({
    title: "Choose a heightmap",
    filters: [{ name: "PNG picture", extensions: ["png"] }],
  });
  if (typeof path !== "string") return;
  try {
    const hm = await api.heightmapInfo(path);
    heightmapPath = path;
    const file = path.split(/[\\/]/).pop();
    $("hm-info").textContent = `${file}: ${hm.width} × ${hm.height}, ${hm.bit_depth}-bit, ${hm.distinct} heights`;
    const nameInput = newForm.elements.namedItem("name") as HTMLInputElement;
    if (!nameInput.dataset.edited && file) nameInput.value = file.replace(/\.png$/i, "");
    $("new-error").textContent = "";
  } catch (e) {
    heightmapPath = null;
    $("hm-info").textContent = "No picture chosen.";
    $("new-error").textContent = errorText(e);
  }
});
(newForm.elements.namedItem("name") as HTMLInputElement).addEventListener("input", (e) => {
  (e.target as HTMLInputElement).dataset.edited = "1";
});

async function newProject() {
  if (busy || !(await okToDiscard())) return;
  $("new-error").textContent = "";
  newDialog.showModal();
}

const num = (form: HTMLFormElement, name: string) =>
  Number((form.elements.namedItem(name) as HTMLInputElement).value);
const optionalNum = (form: HTMLFormElement, name: string) => {
  const v = (form.elements.namedItem(name) as HTMLInputElement).value.trim();
  return v === "" ? null : Number(v);
};
const text = (form: HTMLFormElement, name: string) =>
  (form.elements.namedItem(name) as HTMLInputElement).value.trim();

newForm.addEventListener("submit", async (e) => {
  const submitter = (e as SubmitEvent).submitter as HTMLButtonElement | null;
  if (submitter?.value !== "ok") return;
  e.preventDefault();
  const name = text(newForm, "name") || "My world";
  if (newKind() === "heightmap") {
    if (!heightmapPath) {
      $("new-error").textContent = "Choose a heightmap picture first.";
      return;
    }
    const options = {
      path: heightmapPath,
      name,
      min_y: num(newForm, "min_y"),
      max_y: num(newForm, "max_y"),
      keep_range: (newForm.elements.namedItem("keep_range") as HTMLInputElement).checked,
      sea_level: num(newForm, "hm_sea"),
      snow_line: optionalNum(newForm, "snow"),
      scale: num(newForm, "scale"),
      blur: num(newForm, "blur"),
    };
    if (options.max_y <= options.min_y) {
      $("new-error").textContent = "The highest y must be above the lowest y.";
      return;
    }
    newDialog.close();
    const next = await withBusy("Building the project…", () => api.newFromHeightmap(options));
    if (next) loaded(next);
  } else if (newKind() === "generate") {
    const land = landOptions();
    if (!(land.width >= 16 && land.length >= 16 && land.width <= 16384 && land.length <= 16384)) {
      $("new-error").textContent = "Width and length must be between 16 and 16384 blocks.";
      return;
    }
    if (!(land.min_y < land.sea_level && land.sea_level < land.max_y)) {
      $("new-error").textContent = "The sea level must be between the lowest and highest y.";
      return;
    }
    newDialog.close();
    const next = await withBusy("Making the land…", () => api.newGenerated(land, autoPaint(), name, null));
    if (next) loaded(next);
  } else {
    const width = num(newForm, "width");
    const length = num(newForm, "length");
    if (!(width >= 16 && length >= 16 && width <= 16384 && length <= 16384)) {
      $("new-error").textContent = "Width and length must be between 16 and 16384 blocks.";
      return;
    }
    newDialog.close();
    const next = await withBusy("Building the project…", () =>
      api.newFlat(name, width, length, num(newForm, "ground"), num(newForm, "flat_sea")),
    );
    if (next) loaded(next);
  }
});

// ---- Open, save ----

const PROJECT_FILTER = [{ name: "Bedrock Painter project", extensions: ["bpaint"] }];

const OPEN_FILTER = [
  { name: "Project or Minecraft world", extensions: ["bpaint", "mcworld", "zip", "dat"] },
  ...PROJECT_FILTER,
  { name: "Minecraft world", extensions: ["mcworld", "zip", "dat"] },
];

/** Opens a project, or turns a Minecraft world into a new one. */
async function openProject() {
  if (busy || !(await okToDiscard())) return;
  const path = await open({ title: "Open a project or a world", filters: OPEN_FILTER });
  if (typeof path !== "string") return;
  if (/\.bpaint$/i.test(path)) {
    const next = await withBusy("Opening…", () => api.openProject(path));
    if (next) loaded(next);
    return;
  }
  const world = await withBusy("Reading the world…", () => api.openWorld(path));
  if (!world) return;
  loaded(world.info);
  const o = world.opened;
  const left = o.covered_columns > 0 ? " Trees and buildings were left out." : "";
  say(
    `Opened ${o.name}: ${o.columns.toLocaleString()} columns, sea level ${o.sea_level}.${left} Save it as a project to keep it.`,
  );
}

/** Saves; asks where when the project has never been saved or `choose` is set. */
async function saveProject(choose: boolean): Promise<boolean> {
  if (!info || busy) return false;
  let path: string | null = null;
  if (choose || !info.path) {
    path = await save({
      title: "Save the project",
      defaultPath: `${info.settings.name || "world"}.bpaint`,
      filters: PROJECT_FILTER,
    });
    if (!path) return false;
    if (!/\.bpaint$/i.test(path)) path += ".bpaint";
  }
  const next = await withBusy("Saving…", () => api.saveProject(path));
  if (!next) return false;
  update(next);
  return true;
}

// ---- Export ----

const exportDialog = $<HTMLDialogElement>("export-dialog");
const exportForm = $<HTMLFormElement>("export-form");

const formatField = () => exportForm.elements.namedItem("format") as HTMLSelectElement;
// The last world folder exported or updated, offered first when updating again.
let lastWorldFolder: string | null = null;

const beyondField = () => exportForm.elements.namedItem("beyond") as HTMLSelectElement;
const zipFolderField = () => exportForm.elements.namedItem("zipfolder") as HTMLInputElement;

function showExportHint() {
  const format = formatField().value;
  const update = format === "update";
  const heightmap = format === "heightmap";
  $("zip-folder-row").hidden = format !== "zip";
  $("export-hint").innerHTML = heightmap
    ? "A 16-bit grey picture of the ground height, for other tools or to start a new project from. Only the height is saved: paint, caves and structures are not."
    : update
    ? "Pick a world folder you exported before, where it is now (your server's <code>worlds</code> folder or a copy). Only the chunks you changed since then are rewritten, so what players built everywhere else stays. The world keeps its own name, game mode and what lies past the map. Close the world in the game or stop the server first."
    : format === "folder"
      ? "A world folder goes in your server's <code>worlds</code> folder."
      : format === "zip"
        ? zipFolderField().checked
          ? "The world sits in a folder named after it inside the zip: unzip it into your server's <code>worlds</code> folder."
          : "The same world as a .mcworld, in a .zip that browsers and file sharing keep as is. Rename it to .mcworld to open it in Minecraft."
        : "A .mcworld file opens in Minecraft.";
  const button = exportForm.querySelector<HTMLButtonElement>("button.primary");
  if (button) button.textContent = update ? "Update…" : heightmap ? "Save…" : "Export…";
}
formatField().addEventListener("change", showExportHint);
zipFolderField().addEventListener("change", showExportHint);

async function saveHeightmap(safeName: string) {
  let path = await save({
    title: "Save the heightmap",
    defaultPath: `${safeName}.png`,
    filters: [{ name: "PNG picture", extensions: ["png"] }],
  });
  if (!path) return;
  if (!path.toLowerCase().endsWith(".png")) path += ".png";
  exportDialog.close();
  const target = path;
  const range = await withBusy("Saving the heightmap…", () => api.exportHeightmap(target));
  if (!range) return;
  const [lo, hi] = range;
  await message(
    `Black is y ${lo} and white is y ${hi}.\n\n` +
      `To start a project from it, use New, From a heightmap, with ${lo} as the lowest y, ` +
      `${hi} as the highest y and Keep the image's full range ticked.`,
    { title: "Heightmap saved", kind: "info" },
  );
}

function exportWorld() {
  if (!info || busy) return;
  showExportHint();
  const s = info.settings;
  (exportForm.elements.namedItem("name") as HTMLInputElement).value = s.name;
  (exportForm.elements.namedItem("mode") as HTMLSelectElement).value = s.game_mode;
  beyondField().value = s.beyond ?? "void";
  (exportForm.elements.namedItem("sea") as HTMLInputElement).value = String(s.sea_level);
  (exportForm.elements.namedItem("snow") as HTMLInputElement).value =
    s.snow_line === null ? "" : String(s.snow_line);
  $("export-error").textContent = "";
  exportDialog.showModal();
}

exportForm.addEventListener("submit", async (e) => {
  const submitter = (e as SubmitEvent).submitter as HTMLButtonElement | null;
  if (submitter?.value !== "ok" || !info) return;
  e.preventDefault();
  const format = formatField().value;
  const folder = format === "folder";
  const zip = format === "zip";
  const settings = {
    ...info.settings,
    name: text(exportForm, "name") || "My world",
    game_mode: (exportForm.elements.namedItem("mode") as HTMLSelectElement).value as Mode,
    sea_level: num(exportForm, "sea"),
    snow_line: optionalNum(exportForm, "snow"),
    beyond: beyondField().value as Beyond,
  };
  try {
    update(await api.setSettings(settings));
  } catch (err) {
    $("export-error").textContent = errorText(err);
    return;
  }
  if (format === "update") {
    await updateWorld();
    return;
  }
  const safeName = settings.name.replace(/[\\/:*?"<>|]/g, "_");
  if (format === "heightmap") {
    await saveHeightmap(safeName);
    return;
  }
  const ext = zip ? "zip" : "mcworld";
  let path = await save({
    title: folder ? "Name the world folder" : "Save the world",
    defaultPath: folder ? safeName : `${safeName}.${ext}`,
    filters: folder
      ? []
      : [{ name: zip ? "Zip file" : "Minecraft world", extensions: [ext] }],
  });
  if (!path) return;
  if (!folder && !path.toLowerCase().endsWith(`.${ext}`)) path += `.${ext}`;
  exportDialog.close();
  // The settings changed above; redraw in case the sea level or snow line moved.
  map.invalidateAll();
  const target = path;
  const kind = folder ? "folder" : zip ? "zip" : "mcworld";
  const zipFolder = zip && zipFolderField().checked ? safeName : null;
  const report = await withBusy("Building the world…", () =>
    api.exportWorld(target, kind, zipFolder),
  );
  if (!report) return;
  if (folder) lastWorldFolder = target;
  const [x, y, z] = report.spawn;
  await message(
    `Saved ${report.chunks.toLocaleString()} chunks in ${report.seconds.toFixed(1)} s.\n\n` +
      `Water ${report.water}%, beach ${report.beach}%, grass ${report.grass}%, ` +
      `cliffs ${report.cliff}%, snow ${report.snow}%.\n` +
      (report.trees || report.plants
        ? `${report.trees.toLocaleString()} trees and ${report.plants.toLocaleString()} plants.\n`
        : "") +
      (report.scattered ? `${report.scattered.toLocaleString()} scattered objects.\n` : "") +
      (report.objects ? `${report.objects.toLocaleString()} of your own trees and objects.\n` : "") +
      (report.structures
        ? `${report.structures.toLocaleString()} structure${report.structures === 1 ? "" : "s"} placed.\n`
        : "") +
      (report.packs
        ? `${report.packs} add-on pack${report.packs === 1 ? "" : "s"} attached.\n`
        : "") +
      (report.cave_blocks
        ? `${report.cave_blocks.toLocaleString()} blocks carved into caves` +
          (report.lava_blocks ? `, ${report.lava_blocks.toLocaleString()} of them lava` : "") +
          (report.water_blocks
            ? `${report.lava_blocks ? " and" : ","} ${report.water_blocks.toLocaleString()} ${report.lava_blocks ? "" : "of them "}water`
            : "") +
          ".\n"
        : "") +
      (report.ore_blocks
        ? `${report.ore_blocks.toLocaleString()} ore blocks, ${report.diamonds.toLocaleString()} of them diamonds` +
          (report.geodes ? `, and ${report.geodes.toLocaleString()} amethyst geode${report.geodes === 1 ? "" : "s"}` : "") +
          ".\n"
        : "") +
      `You'll start at ${x} ${y} ${z}.`,
    { title: "World exported", kind: "info" },
  );
});

async function updateWorld() {
  const picked = await open({
    title: "Pick the world folder to update",
    directory: true,
    defaultPath: lastWorldFolder ?? undefined,
  });
  if (typeof picked !== "string") return;
  exportDialog.close();
  map.invalidateAll();
  const report = await withBusy("Building the world and comparing chunks…", () =>
    api.updateWorld(picked),
  );
  if (!report) return;
  lastWorldFolder = picked;
  const chunks = report.chunks.toLocaleString();
  const lines = [
    report.written === 0 && report.removed === 0
      ? `Nothing changed since the last export, so no chunks were rewritten (${report.seconds.toFixed(1)} s).`
      : `Rewrote ${report.written.toLocaleString()} of ${chunks} chunks in ${report.seconds.toFixed(1)} s.`,
  ];
  if (report.removed)
    lines.push(
      `${report.removed.toLocaleString()} chunk${report.removed === 1 ? "" : "s"} no longer on your map ${report.removed === 1 ? "was" : "were"} taken out.`,
    );
  lines.push(
    report.had_record
      ? "Everything else in the world, including what players built in other chunks, was left as it was."
      : "This world had no record of an export from Bedrock Painter, so every chunk of your map was written. Chunks the game made around it, and the world's settings, were kept.",
  );
  if (report.packs)
    lines.push(`${report.packs} add-on pack${report.packs === 1 ? "" : "s"} updated in the world.`);
  await message(lines.join("\n\n"), { title: "World updated", kind: "info" });
}

// ---- Cave settings ----

const cavesDialog = $<HTMLDialogElement>("caves-dialog");
const cavesForm = $<HTMLFormElement>("caves-form");
const cavesField = (name: string) => cavesForm.elements.namedItem(name) as HTMLInputElement;
for (const i of [0, 1, 2]) {
  $<HTMLInputElement>(`ev-${i}`).addEventListener("input", (e) => {
    $(`ev-${i}-out`).textContent = (e.target as HTMLInputElement).value;
  });
}

function openCaveSettings() {
  if (!info || busy) return;
  const c = info.settings.caves;
  cavesField("lowest").value = String(c.lowest);
  cavesField("cover").value = String(c.cover);
  cavesField("lava").value = String(c.lava_below);
  cavesField("lakes").value = String(c.lakes);
  cavesField("seed").value = String(c.seed);
  for (const i of [0, 1, 2]) {
    const pct = String(Math.round((c.everywhere[i] / 255) * 100));
    cavesField(`ev${i}`).value = pct;
    $(`ev-${i}-out`).textContent = pct;
  }
  $("caves-error").textContent = "";
  cavesDialog.showModal();
}
$("cave-settings").addEventListener("click", openCaveSettings);

cavesForm.addEventListener("submit", async (e) => {
  const submitter = (e as SubmitEvent).submitter as HTMLButtonElement | null;
  if (submitter?.value !== "ok" || !info) return;
  e.preventDefault();
  const ev = (i: number) => Math.round((Number(cavesField(`ev${i}`).value) / 100) * 255);
  const caves: Caves = {
    seed: Math.max(0, Math.floor(num(cavesForm, "seed"))),
    lowest: num(cavesForm, "lowest"),
    cover: num(cavesForm, "cover"),
    lava_below: num(cavesForm, "lava"),
    lakes: Math.round(Math.min(100, Math.max(0, num(cavesForm, "lakes")))),
    everywhere: [ev(0), ev(1), ev(2), info.settings.caves.everywhere[3]],
  };
  if (![caves.seed, caves.lowest, caves.cover, caves.lava_below, caves.lakes].every(Number.isFinite)) {
    $("caves-error").textContent = "Fill in every number.";
    return;
  }
  try {
    update(await api.setSettings({ ...info.settings, caves }));
    cavesDialog.close();
    // The 3D view's blocks show the caves.
    view3d?.refreshAll();
  } catch (err) {
    $("caves-error").textContent = errorText(err);
  }
});

// ---- Resource settings ----

const resourcesDialog = $<HTMLDialogElement>("resources-dialog");
const resourcesForm = $<HTMLFormElement>("resources-form");

function openResourceSettings() {
  if (!info || !palettes) return;
  const r = info.settings.resources;
  const list = $("resource-amounts");
  list.replaceChildren();
  for (const k of palettes.resource_kinds) {
    const label = document.createElement("label");
    label.className = "field";
    label.title = k.depth;
    const input = document.createElement("input");
    input.type = "number";
    input.name = `amount-${k.key}`;
    input.min = "0";
    input.max = "400";
    input.step = "10";
    input.value = String(r.amounts[k.key] ?? 100);
    const hint = document.createElement("small");
    hint.textContent = k.depth;
    label.append(`${k.name} (%)`, input, hint);
    list.append(label);
  }
  (resourcesForm.elements.namedItem("deepslate") as HTMLInputElement).checked = r.deepslate;
  (resourcesForm.elements.namedItem("seed") as HTMLInputElement).value = String(r.seed);
  $("resources-error").textContent = "";
  resourcesDialog.showModal();
}
$("resource-settings").addEventListener("click", openResourceSettings);
$("resources-normal").addEventListener("click", () => {
  for (const input of $("resource-amounts").querySelectorAll("input")) input.value = "100";
});
resourcesForm.addEventListener("submit", async (e) => {
  if (e.submitter?.getAttribute("value") !== "ok" || !info || !palettes) return;
  e.preventDefault();
  const amounts: Record<string, number> = {};
  for (const k of palettes.resource_kinds) {
    const v = num(resourcesForm, `amount-${k.key}`);
    if (!Number.isFinite(v)) {
      $("resources-error").textContent = "Fill in every number.";
      return;
    }
    amounts[k.key] = Math.round(Math.min(400, Math.max(0, v)));
  }
  const seed = num(resourcesForm, "seed");
  if (!Number.isFinite(seed)) {
    $("resources-error").textContent = "Fill in every number.";
    return;
  }
  const resources: Resources = {
    seed: Math.max(0, Math.floor(seed)),
    deepslate: (resourcesForm.elements.namedItem("deepslate") as HTMLInputElement).checked,
    amounts,
  };
  try {
    update(await api.setSettings({ ...info.settings, resources }));
    resourcesDialog.close();
  } catch (err) {
    $("resources-error").textContent = errorText(err);
  }
});

// ---- Erode ----

const erodeDialog = $<HTMLDialogElement>("erode-dialog");
const erodeForm = $<HTMLFormElement>("erode-form");
const erodeField = <T extends HTMLInputElement | HTMLSelectElement>(name: string) =>
  erodeForm.elements.namedItem(name) as T;
let erodeArea: [number, number, number, number] = [0, 0, 0, 0];
let erodeSeed = 1;
let erodeTimer = 0;
// A preview runs one at a time; a change while one runs asks for another after it.
let erodeRunning = false;
let erodeAgain = false;

function erodeRequest(): ErodeRequest {
  const rain = Number(erodeField<HTMLInputElement>("rain").value);
  const crumble = erodeField<HTMLInputElement>("crumble").checked;
  return {
    area: erodeField<HTMLSelectElement>("area").value === "map" ? mapArea() : erodeArea,
    rain: (rain / 100) * 3, // droplets per column, up to 3
    carve: Number(erodeField<HTMLInputElement>("carve").value) / 100,
    crumble: crumble ? Number(erodeField<HTMLInputElement>("angle").value) : null,
    seed: erodeSeed,
  };
}

function mapArea(): [number, number, number, number] {
  const b = map.bounds();
  return b ? [b.x0, b.z0, b.x1 - 1, b.z1 - 1] : [0, 0, 0, 0];
}

function showErodeValues() {
  const rain = Number(erodeField<HTMLInputElement>("rain").value);
  $("erode-rain-out").textContent = rain === 0 ? "none" : `${rain}`;
  $("erode-carve-out").textContent = erodeField<HTMLInputElement>("carve").value;
  $("erode-angle-out").textContent = `${erodeField<HTMLInputElement>("angle").value}°`;
  $("erode-angle-wrap").hidden = !erodeField<HTMLInputElement>("crumble").checked;
}

function scheduleErode(delay = 250) {
  showErodeValues();
  clearTimeout(erodeTimer);
  erodeTimer = window.setTimeout(() => void runErode(), delay);
}

async function runErode() {
  if (!erodeDialog.open) return;
  if (erodeRunning) {
    erodeAgain = true;
    return;
  }
  erodeRunning = true;
  $("erode-status").textContent = "Working…";
  $<HTMLButtonElement>("erode-apply").disabled = true;
  const start = performance.now();
  try {
    const result = await api.erodePreview(erodeRequest());
    update(result.info);
    map.invalidate(result.tiles);
    view3d?.tilesChanged(result.tiles);
    const seconds = ((performance.now() - start) / 1000).toFixed(1);
    $("erode-status").textContent = result.tiles.length
      ? `Showing the result (${seconds} s). Move the map to look around.`
      : "Nothing changed. Try more rain or carving, or an area with hills.";
  } catch (e) {
    $("erode-status").textContent = errorText(e);
  } finally {
    erodeRunning = false;
    $<HTMLButtonElement>("erode-apply").disabled = false;
    if (erodeAgain && erodeDialog.open) {
      erodeAgain = false;
      void runErode();
    }
  }
}

function openErode() {
  if (!info || busy || painting || erodeDialog.open) return;
  const v = map.visible();
  erodeArea = [Math.floor(v.x0), Math.floor(v.z0), Math.ceil(v.x1) - 1, Math.ceil(v.z1) - 1];
  erodeSeed = Math.floor(Math.random() * 2 ** 31);
  erodeDialog.show();
  $("btn-erode").classList.add("active");
  scheduleErode(0);
}

async function closeErode(keep: boolean) {
  clearTimeout(erodeTimer);
  erodeAgain = false;
  // Let a preview that is still running finish before deciding what to keep.
  while (erodeRunning) await new Promise((r) => setTimeout(r, 50));
  erodeDialog.close();
  $("btn-erode").classList.remove("active");
  try {
    const result = await api.erodeFinish(keep);
    update(result.info);
    map.invalidate(result.tiles);
    view3d?.tilesChanged(result.tiles);
    if (keep && info?.undo === "Erosion") say("Erosion applied. Undo takes it back.");
  } catch (e) {
    say(errorText(e));
  }
}

erodeForm.addEventListener("input", () => scheduleErode());
erodeForm.addEventListener("change", () => scheduleErode());
$("erode-again").addEventListener("click", () => {
  erodeSeed = Math.floor(Math.random() * 2 ** 31);
  scheduleErode(0);
});
erodeForm.addEventListener("submit", (e) => {
  e.preventDefault();
  const submitter = (e as SubmitEvent).submitter as HTMLButtonElement | null;
  void closeErode(submitter?.value === "ok");
});
erodeDialog.addEventListener("cancel", (e) => {
  e.preventDefault();
  void closeErode(false);
});
$("btn-erode").addEventListener("click", () => {
  if (erodeDialog.open) void closeErode(false);
  else openErode();
});
showErodeValues();

// ---- Structures ----

let structureList: StructureInfo[] = [];
let pickedName: string | null = null;
/** Turn, mirror and ground for the next placement; the picked placement shows its own. */
const next: Pick<Placement, "turn" | "mirror" | "ground" | "sink" | "clear"> = {
  turn: 0,
  mirror: false,
  ground: "fill",
  sink: 0,
  clear: true,
};
let dragging: { id: number; dx: number; dz: number; moved: boolean } | null = null;
const groundSelect = $<HTMLSelectElement>("structure-ground");
const sinkInput = $<HTMLInputElement>("structure-sink");
const clearBox = $<HTMLInputElement>("structure-clear");

async function reloadStructures() {
  if (!info) {
    structureList = [];
    layer.placements = [];
  } else {
    [structureList, layer.placements] = await Promise.all([api.structures(), api.placements()]);
  }
  if (pickedName && !structureList.some((s) => s.name === pickedName)) pickedName = null;
  if (!pickedName && structureList.length) pickedName = structureList[0].name;
  if (layer.selected !== null && !layer.picked) layer.selected = null;
  showStructures();
  view3d?.structuresChanged();
}

function sizeText(s: StructureInfo) {
  const [x, y, z] = s.size;
  return `${x}×${z}×${y} · ${s.blocks.toLocaleString()} blocks${s.placed ? ` · ${s.placed} on map` : ""}`;
}

function showStructures() {
  const box = $("structure-list");
  box.replaceChildren();
  if (!structureList.length) {
    const note = document.createElement("div");
    note.className = "empty-note";
    note.textContent = info ? "No structures yet." : "Open a project first.";
    box.append(note);
  }
  for (const s of structureList) {
    const b = document.createElement("button");
    b.type = "button";
    b.classList.toggle("active", s.name === pickedName);
    const name = document.createElement("span");
    name.textContent = s.name;
    const small = document.createElement("small");
    small.textContent = sizeText(s);
    b.title = `${s.size[0]} wide, ${s.size[2]} deep, ${s.size[1]} high`;
    b.append(name, small);
    b.addEventListener("click", () => {
      pickedName = s.name;
      layer.selected = null;
      showStructures();
    });
    box.append(b);
  }
  box.querySelector(".active")?.scrollIntoView({ block: "nearest" });
  $<HTMLButtonElement>("import-structure").disabled = !info;
  $("remove-structure").hidden = !pickedName;

  const p = layer.picked;
  const shown = p ?? next;
  groundSelect.value = shown.ground;
  sinkInput.value = String(shown.sink);
  clearBox.checked = shown.clear;
  $("mirror").classList.toggle("active", shown.mirror);
  $("remove-placement").hidden = !p;
  $("placement-title").textContent = p
    ? `${p.structure} at x ${p.x}, z ${p.z}. Drag it to move it.`
    : pickedName
      ? `Click the map to place ${pickedName}.`
      : info
        ? "Import a .mcstructure file, or make one with Editor…, to start."
        : "";
  updateGhost();
  map.redraw();
}

function updateGhost() {
  const s = structureList.find((x) => x.name === pickedName);
  if (tool !== "structure" || !s || !pointer || !info || panning || spaceHeld || dragging || layer.selected !== null) {
    layer.ghost = null;
    return;
  }
  const w = map.toWorld(pointer.x, pointer.y);
  const x = Math.floor(w.x);
  const z = Math.floor(w.z);
  layer.ghost = layer.at(x, z)
    ? null
    : { structure: s.name, turn: next.turn, mirror: next.mirror, footprint: footprintOf(s, x, z, next.turn) };
}

function placed(r: PlaceResult) {
  update(r.info);
  layer.placements = r.placements;
  layer.selected = r.id;
  if (r.changed.length) {
    map.invalidate(r.changed);
    view3d?.tilesChanged(r.changed);
  }
  view3d?.structuresChanged();
  // The "placed" counts in the list change too.
  void api.structures().then((list) => {
    structureList = list;
    showStructures();
  });
  showStructures();
}

/** Runs one change to structures, one at a time, after any stroke still being sent. */
function structureChange(work: () => Promise<void>) {
  queue(async () => {
    try {
      await work();
    } catch (e) {
      say(errorText(e));
      await reloadStructures();
    }
  });
}

async function structureDown(wx: number, wz: number) {
  const x = Math.floor(wx);
  const z = Math.floor(wz);
  const hit = layer.at(x, z);
  if (hit) {
    layer.selected = hit.id;
    dragging = { id: hit.id, dx: hit.x - wx, dz: hit.z - wz, moved: false };
    showStructures();
    return;
  }
  if (layer.selected !== null) {
    // A click beside the picked one lets it go; the next click places.
    layer.selected = null;
    showStructures();
    return;
  }
  if (!pickedName) {
    say("Import a structure first, with Import… in the panel.");
    return;
  }
  const placement: Placement = { id: 0, structure: pickedName, x, z, ...next };
  structureChange(async () => {
    placed(await api.placeStructure(placement));
    // Stay ready to place more; a click on one picks it.
    layer.selected = null;
    showStructures();
  });
}

function dragTo(wx: number, wz: number) {
  const p = layer.placements.find((q) => q.id === dragging?.id);
  if (!p || !dragging) return;
  const x = Math.round(wx + dragging.dx);
  const z = Math.round(wz + dragging.dz);
  if (x === p.x && z === p.z) return;
  p.footprint = { ...p.footprint, x0: p.footprint.x0 + x - p.x, z0: p.footprint.z0 + z - p.z };
  p.x = x;
  p.z = z;
  dragging.moved = true;
  $("placement-title").textContent = `${p.structure} at x ${p.x}, z ${p.z}`;
  map.redraw();
}

async function endDrag() {
  const d = dragging;
  dragging = null;
  const p = layer.placements.find((q) => q.id === d?.id);
  if (!d?.moved || !p) return;
  const { footprint: _, ...placement } = p;
  structureChange(async () => placed(await api.updatePlacement(placement)));
}

/** Changes the picked placement, or the settings for the next one. */
function changeStructure(change: Partial<Placement>) {
  const p = layer.picked;
  if (!p) {
    Object.assign(next, change);
    showStructures();
    return;
  }
  const { footprint: _, ...placement } = p;
  structureChange(async () => placed(await api.updatePlacement({ ...placement, ...change })));
}

async function turnStructure(by: number) {
  const turn = (((layer.picked ?? next).turn + by) % 4 + 4) % 4;
  changeStructure({ turn });
}

async function mirrorStructure() {
  changeStructure({ mirror: !(layer.picked ?? next).mirror });
}

async function removePlacement() {
  const p = layer.picked;
  if (!p) return;
  structureChange(async () => {
    update(await api.removePlacement(p.id));
    layer.selected = null;
    await reloadStructures();
    // Flattened ground stays; Undo brings the structure back.
    say(`Took ${p.structure} off the map. Undo puts it back.`);
  });
}

$("turn-left").addEventListener("click", () => void turnStructure(-1));
$("turn-right").addEventListener("click", () => void turnStructure(1));
$("mirror").addEventListener("click", () => void mirrorStructure());
$("remove-placement").addEventListener("click", () => void removePlacement());
groundSelect.addEventListener("change", () => changeStructure({ ground: groundSelect.value as Ground }));
sinkInput.addEventListener("change", () => {
  const sink = clamp(Math.round(Number(sinkInput.value) || 0), -64, 64);
  changeStructure({ sink });
});
clearBox.addEventListener("change", () => changeStructure({ clear: clearBox.checked }));

$("import-structure").addEventListener("click", async () => {
  if (!info) return;
  const path = await open({
    title: "Import a structure",
    filters: [{ name: "Bedrock structure", extensions: ["mcstructure"] }],
  });
  if (typeof path !== "string") return;
  const name = await withBusy("Reading the structure…", () => api.importStructure(path));
  if (!name) return;
  pickedName = name;
  layer.selected = null;
  update(await api.info());
  await reloadStructures();
  say(`Added ${name}. Click the map to place it.`);
});

$("open-structure-editor").addEventListener("click", () =>
  api.openStructureEditor().catch((e) => say(`The structure editor did not open: ${e}`)),
);

// "Use on the map" in the structure editor window adds the structure to this project.
listen<string>("structure-added", async (e) => {
  pickedName = e.payload;
  layer.selected = null;
  setTool("structure");
  update(await api.info());
  await reloadStructures();
  say(`Added ${e.payload} from the structure editor. Click the map to place it.`);
});

$("remove-structure").addEventListener("click", async () => {
  const s = structureList.find((x) => x.name === pickedName);
  if (!s) return;
  if (s.placed) {
    await message(
      `${s.name} is on the map ${s.placed === 1 ? "once" : `${s.placed} times`}. Take ${s.placed === 1 ? "it" : "them"} off the map first.`,
      { title: "Remove structure", kind: "info" },
    );
    return;
  }
  const yes = await ask(`Remove ${s.name} from this project? Your .mcstructure file stays where it is.`, {
    title: "Remove structure",
    kind: "warning",
  });
  if (!yes) return;
  try {
    update(await api.removeStructure(s.name));
    layer.forget(s.name);
    pickedName = null;
    await reloadStructures();
  } catch (e) {
    say(errorText(e));
  }
});

// ---- Add-ons ----

let addonList: PackInfo[] = [];
let pickedAddon: number | null = null;

function sizeOf(bytes: number) {
  return bytes >= 1048576 ? `${(bytes / 1048576).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

function showAddons() {
  const box = $("addon-list");
  box.replaceChildren();
  $<HTMLButtonElement>("add-addon").disabled = !info;
  if (!addonList.length) {
    const note = document.createElement("p");
    note.className = "empty-note";
    note.textContent = info
      ? "No add-ons yet. Added ones go into every world you export."
      : "Open a project to add one.";
    box.append(note);
  }
  for (const [i, a] of addonList.entries()) {
    const b = document.createElement("button");
    b.type = "button";
    b.classList.toggle("active", i === pickedAddon);
    b.title = a.description;
    const name = document.createElement("span");
    name.textContent = a.name;
    const small = document.createElement("small");
    const kind = a.kind === "behavior" ? "Behavior pack" : "Resource pack";
    const blocks = a.blocks ? `, ${a.blocks} block${a.blocks === 1 ? "" : "s"}` : "";
    small.textContent = `${kind} ${a.version}${blocks}, ${sizeOf(a.bytes)}`;
    b.append(name, small);
    b.addEventListener("click", () => {
      pickedAddon = i;
      showAddons();
    });
    box.append(b);
  }
  $("remove-addon").hidden = pickedAddon === null;
}

async function reloadAddons() {
  addonList = info ? await api.packs() : [];
  if (pickedAddon !== null && pickedAddon >= addonList.length) pickedAddon = null;
  showAddons();
}

/** After add-ons change: new ground types, and new colours on the map and in 3D. */
async function addonsChanged() {
  await reloadAddons();
  await reloadPalettes();
  layer.forget();
  map.invalidateAll();
  view3d?.structuresChanged();
}

showAddons();

$("add-addon").addEventListener("click", async () => {
  if (!info || busy) return;
  const path = await open({
    title: "Add an add-on",
    filters: [{ name: "Minecraft add-on", extensions: ["mcaddon", "mcpack", "zip"] }],
  });
  if (typeof path !== "string") return;
  const names = await withBusy("Reading the add-on…", () => api.addAddon(path));
  if (!names) return;
  update(await api.info());
  await addonsChanged();
  const blocks = palettes?.addon_terrains ?? 0;
  say(
    `Added ${names.join(" and ")}.` +
      (blocks ? ` Its blocks are at the end of the Ground list.` : ""),
  );
});

$("remove-addon").addEventListener("click", async () => {
  if (pickedAddon === null || busy) return;
  const a = addonList[pickedAddon];
  const yes = await ask(
    `Remove ${a.name} from this project? Worlds you export won't have it any more. Ground painted with its blocks stays painted and comes back if you add it again. Your add-on file stays where it is.`,
    { title: "Remove add-on", kind: "warning" },
  );
  if (!yes) return;
  try {
    update(await api.removePack(pickedAddon));
    pickedAddon = null;
    await addonsChanged();
  } catch (e) {
    say(errorText(e));
  }
});

// ---- Undo, redo ----

async function undo() {
  if (!info?.undo || busy || painting || erodeDialog.open) return;
  try {
    update(await api.undo());
    map.invalidateAll();
    view3d?.refreshAll();
    await reloadStructures();
  } catch (e) {
    say(errorText(e));
  }
}
async function redo() {
  if (!info?.redo || busy || painting || erodeDialog.open) return;
  try {
    update(await api.redo());
    map.invalidateAll();
    view3d?.refreshAll();
    await reloadStructures();
  } catch (e) {
    say(errorText(e));
  }
}

// ---- Map: pan, zoom, paint ----

const canvas = map.canvas;
let spaceHeld = false;
let panning: { x: number; y: number } | null = null;
let painting = false;
let last: { x: number; z: number } | null = null;
let lastDabTime = 0;
let holdTimer = 0;
let strokeTarget = 0;
let strokeSeed = 0;
let pending: Omit<Dab, "target">[] = [];
let pendingPaint: PaintDab[] = [];
let pumping = false;
/** Calls to the Rust side for a stroke run one after another, in order. */
let chain: Promise<unknown> = Promise.resolve();
let pointer: { x: number; y: number } | null = null;

function updateCursor() {
  if (tool === "structure") {
    map.cursor = null;
    updateGhost();
  } else if (!pointer || !info || panning || spaceHeld) {
    map.cursor = null;
  } else {
    const w = map.toWorld(pointer.x, pointer.y);
    map.cursor = { x: w.x, z: w.z, radius: radius() };
  }
  map.redraw();
}

function queue(step: () => Promise<unknown>) {
  chain = chain.then(step).catch((e) => say(errorText(e)));
}

function pump() {
  if (pumping) return;
  pumping = true;
  queue(async () => {
    try {
      while (pending.length || pendingPaint.length) {
        const changed = pending.length
          ? await api.dabs(pending.splice(0).map((d) => ({ ...d, target: strokeTarget })))
          : await api.paintDabs(pendingPaint.splice(0));
        map.invalidate(changed);
        view3d?.tilesChanged(changed);
      }
    } finally {
      pumping = false;
    }
  });
}

function addDab(x: number, z: number) {
  if (tool === "presets") {
    const preset = pickedPreset();
    if (!preset) {
      say("Make a preset first: press New… under Presets.");
      return;
    }
    pendingPaint.push({
      layer: "preset",
      value: preset.id,
      x,
      z,
      radius: radius(),
      strength: dabStrength(),
      density: 1,
      erase: eraseBox.checked,
    });
  } else if (isPaint(tool)) {
    const own = pickedSet();
    const layer =
      own
        ? "objects"
        : tool === "ground"
        ? "terrain"
        : tool === "biome"
          ? "biome"
          : tool === "caves"
            ? "cave"
            : tool === "resources"
              ? "resources"
              : "feature";
    pendingPaint.push({
      layer,
      value: own ? own.id : choice[tool],
      x,
      z,
      radius: radius(),
      strength: dabStrength(),
      density: Number(densityInput.value) / 100,
      erase: eraseBox.checked,
    });
  } else {
    pending.push({ tool, x, z, radius: radius(), strength: dabStrength(), seed: strokeSeed });
  }
  lastDabTime = performance.now();
  pump();
}

function strokeTo(x: number, z: number) {
  if (!last) return;
  const spacing = Math.max(radius() / 4, 0.5);
  const dx = x - last.x;
  const dz = z - last.z;
  const dist = Math.hypot(dx, dz);
  if (dist < spacing) return;
  const steps = Math.floor(dist / spacing);
  for (let i = 1; i <= steps; i++) {
    addDab(last.x + (dx * i) / steps, last.z + (dz * i) / steps);
  }
  last = { x, z };
}

function startStroke(x: number, z: number) {
  painting = true;
  last = { x, z };
  strokeSeed = Math.floor(Math.random() * 2 ** 31);
  const name = isPaint(tool) && eraseBox.checked ? TOOL_NAMES[tool].replace("Paint", "Erase") : TOOL_NAMES[tool];
  const flatten = tool === "flatten";
  const sea = info?.settings.sea_level ?? 62;
  queue(() => api.beginStroke(name));
  if (flatten) {
    queue(async () => {
      strokeTarget = (await api.heightAt(Math.floor(x), Math.floor(z))) ?? sea;
    });
  }
  addDab(x, z);
  // Keep working while the button is held still.
  holdTimer = window.setInterval(() => {
    if (painting && last && performance.now() - lastDabTime > 60) addDab(last.x, last.z);
  }, 60);
}

function endStroke() {
  if (!painting) return;
  painting = false;
  last = null;
  clearInterval(holdTimer);
  queue(async () => update(await api.endStroke()));
}

canvas.addEventListener("contextmenu", (e) => e.preventDefault());

canvas.addEventListener("pointerdown", (e) => {
  if (!info || busy) return;
  // While Erode is open the map shows its preview; it can be moved but not painted.
  if (erodeDialog.open && e.button === 0 && !spaceHeld) return;
  canvas.setPointerCapture(e.pointerId);
  if (e.button === 1 || e.button === 2 || (e.button === 0 && spaceHeld)) {
    panning = { x: e.clientX, y: e.clientY };
    canvas.style.cursor = "grabbing";
    updateCursor();
    return;
  }
  if (e.button === 0 && tool === "structure") {
    const w = map.toWorld(e.offsetX, e.offsetY);
    void structureDown(w.x, w.z);
    return;
  }
  if (e.button === 0 && !painting) {
    const w = map.toWorld(e.offsetX, e.offsetY);
    startStroke(w.x, w.z);
  }
});

canvas.addEventListener("pointermove", (e) => {
  pointer = { x: e.offsetX, y: e.offsetY };
  if (panning) {
    map.panBy(e.clientX - panning.x, e.clientY - panning.y);
    panning = { x: e.clientX, y: e.clientY };
    return;
  }
  const w = map.toWorld(e.offsetX, e.offsetY);
  if (painting) strokeTo(w.x, w.z);
  if (dragging) dragTo(w.x, w.z);
  updateCursor();
  showPosition(w.x, w.z);
});

function pointerUp(e: PointerEvent) {
  if (canvas.hasPointerCapture(e.pointerId)) canvas.releasePointerCapture(e.pointerId);
  if (panning) {
    panning = null;
    canvas.style.cursor = spaceHeld ? "grab" : "";
    updateCursor();
  }
  if (painting && e.button === 0) endStroke();
  if (dragging && e.button === 0) void endDrag();
}
canvas.addEventListener("pointerup", pointerUp);
canvas.addEventListener("pointercancel", (e) => {
  pointerUp(e);
  endStroke();
});
canvas.addEventListener("pointerleave", () => {
  if (!painting && !panning) {
    pointer = null;
    updateCursor();
  }
});

canvas.addEventListener(
  "wheel",
  (e) => {
    e.preventDefault();
    if (!info) return;
    // Trackpad pinch arrives as ctrl + wheel; mouse wheels send larger steps.
    const delta = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    map.zoomAt(e.offsetX, e.offsetY, Math.exp(-delta * (e.ctrlKey ? 0.01 : 0.0015)));
    updateCursor();
    showZoom();
  },
  { passive: false },
);

// The height under the mouse, asked for at most once at a time.
let heightAsk: { x: number; z: number } | null = null;
let heightBusy = false;
function showPosition(x: number, z: number) {
  const bx = Math.floor(x);
  const bz = Math.floor(z);
  $("st-pos").textContent = `x ${bx}, z ${bz}`;
  heightAsk = { x: bx, z: bz };
  if (heightBusy) return;
  heightBusy = true;
  const loop = async () => {
    while (heightAsk) {
      const at = heightAsk;
      heightAsk = null;
      try {
        const h = await api.heightAt(at.x, at.z);
        $("st-height").textContent = h === null ? "no ground" : `height ${Math.round(h)}`;
      } catch {
        $("st-height").textContent = "height –";
      }
    }
    heightBusy = false;
  };
  void loop();
}

function showZoom() {
  const pct = map.scale * 100;
  $("st-zoom").textContent = `zoom ${pct >= 10 ? Math.round(pct) : pct.toFixed(1)}%`;
}

// ---- Keyboard ----

window.addEventListener("keydown", (e) => {
  if (document.querySelector("dialog[open]")) return;
  const target = e.target as HTMLElement;
  if (target.tagName === "INPUT" && !["range", "checkbox"].includes((target as HTMLInputElement).type)) return;
  const mod = e.ctrlKey || e.metaKey;
  const k = e.key.toLowerCase();
  if (mod && k === "z") {
    e.preventDefault();
    void (e.shiftKey ? redo() : undo());
  } else if (mod && k === "y") {
    e.preventDefault();
    void redo();
  } else if (mod && k === "s") {
    e.preventDefault();
    void saveProject(e.shiftKey);
  } else if (mod && k === "o") {
    e.preventDefault();
    void openProject();
  } else if (mod && k === "n") {
    e.preventDefault();
    void newProject();
  } else if (mod && k === "e") {
    e.preventDefault();
    exportWorld();
  } else if (mod) {
    return;
  } else if (e.key === " " && !e.repeat) {
    e.preventDefault();
    spaceHeld = true;
    canvas.style.cursor = "grab";
    updateCursor();
  } else if (e.key === "[") {
    setRadius(radius() / 1.25);
  } else if (e.key === "]") {
    setRadius(Math.max(radius() + 1, radius() * 1.25));
  } else if (k === "v" && info) {
    void set3D(!view3dOpen);
  } else if (k === "b" && view3dOpen) {
    const box = $<HTMLInputElement>("blocks");
    box.checked = !box.checked;
    view3d?.setBlocks(box.checked);
  } else if (k === "f") {
    map.fit();
    showZoom();
  } else if (["1", "2", "3", "4", "5", "6", "7", "8", "9"].includes(e.key)) {
    const keys: Tool[] = ["raise", "lower", "smooth", "flatten", "noise", "ground", "biome", "trees", "erode"];
    setTool(keys[Number(e.key) - 1]);
  } else if (k === "r" && info) {
    openErode();
  } else if (k === "x") {
    eraseBox.checked = !eraseBox.checked;
  } else if (e.key === "0") {
    setTool("structure");
  } else if (k === "c" && !e.ctrlKey && !e.metaKey) {
    setTool("caves");
  } else if (k === "s") {
    setTool("scatter");
  } else if (k === "o") {
    setTool("resources");
  } else if (k === "p") {
    setTool("presets");
  } else if (tool === "structure" && e.key === ",") {
    void turnStructure(-1);
  } else if (tool === "structure" && e.key === ".") {
    void turnStructure(1);
  } else if (tool === "structure" && k === "m") {
    void mirrorStructure();
  } else if (tool === "structure" && (e.key === "Delete" || e.key === "Backspace")) {
    e.preventDefault();
    void removePlacement();
  } else if (tool === "structure" && e.key === "Escape") {
    layer.selected = null;
    showStructures();
  } else if (e.key === ",") {
    turnBrush(-15);
  } else if (e.key === ".") {
    turnBrush(15);
  } else if (e.key === "+" || e.key === "=") {
    map.zoomAt(canvas.clientWidth / 2, canvas.clientHeight / 2, 1.5);
    showZoom();
  } else if (e.key === "-") {
    map.zoomAt(canvas.clientWidth / 2, canvas.clientHeight / 2, 1 / 1.5);
    showZoom();
  }
});
window.addEventListener("keyup", (e) => {
  if (e.key === " ") {
    spaceHeld = false;
    if (!panning) canvas.style.cursor = "";
    updateCursor();
  }
});
window.addEventListener("blur", () => {
  spaceHeld = false;
  endStroke();
});

// ---- Buttons ----

$("btn-new").addEventListener("click", () => void newProject());
$("btn-new-empty").addEventListener("click", () => void newProject());
$("btn-open").addEventListener("click", () => void openProject());
$("btn-open-empty").addEventListener("click", () => void openProject());
$("btn-save").addEventListener("click", () => void saveProject(false));
$("btn-save-as").addEventListener("click", () => void saveProject(true));
$("btn-undo").addEventListener("click", () => void undo());
$("btn-redo").addEventListener("click", () => void redo());
$("btn-export").addEventListener("click", exportWorld);
$("btn-fit").addEventListener("click", () => {
  map.fit();
  showZoom();
});

// ---- Closing the window ----

void getCurrentWindow().onCloseRequested(async (e) => {
  // Let a stroke finish so its changes count.
  await chain;
  if (!info?.unsaved) return;
  const leave = await ask("Your project has unsaved changes. Quit without saving them?", {
    title: "Unsaved changes",
    kind: "warning",
    okLabel: "Quit",
    cancelLabel: "Cancel",
  });
  if (!leave) e.preventDefault();
});

// ---- Start ----

void (async () => {
  update(await api.info());
  if (info) loaded(info);
  showZoom();
})();
