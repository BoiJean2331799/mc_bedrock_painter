// The brush maker: a square picture to paint white (the brush works fully) and black (not at
// all) with a soft or hard pen, with quick starts (shapes, noise, a piece of the map), then
// added to the brush picker or saved as a PNG.

import { message, save } from "@tauri-apps/plugin-dialog";
import { api, errorText } from "./api";

/** The picture's side in pixels: the size the app keeps picture brushes at. */
const N = 256;
const UNDO_STEPS = 30;

export interface MakerContext {
  /** The part of the map on screen, in blocks, or null with no project open. */
  mapArea: () => { x0: number; z0: number; x1: number; z1: number } | null;
}

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

const dialog = $<HTMLDialogElement>("maker-dialog");
const form = $<HTMLFormElement>("maker-form");
const canvas = $<HTMLCanvasElement>("maker-canvas");
const ctx = canvas.getContext("2d")!;
const startSelect = $<HTMLSelectElement>("maker-start");
const penSize = $<HTMLInputElement>("maker-pen");
const penSoft = $<HTMLInputElement>("maker-soft");
const penFlow = $<HTMLInputElement>("maker-flow");
const nameInput = $<HTMLInputElement>("maker-name");
const noiseSize = $<HTMLInputElement>("maker-noise-size");
const noiseRough = $<HTMLInputElement>("maker-noise-rough");
const seedInput = $<HTMLInputElement>("maker-seed");
const fadeBox = $<HTMLInputElement>("maker-fade-edges");
const status = $("maker-status");

let values: Float32Array = new Float32Array(N * N);
let undo: Float32Array[] = [];
let painting: { x: number; y: number } | null = null;
let context: MakerContext | null = null;
let finish: ((id: string | null) => void) | null = null;

canvas.width = canvas.height = N;

function draw() {
  const img = ctx.createImageData(N, N);
  for (let i = 0; i < N * N; i++) {
    const v = Math.round(clamp01(values[i]) * 255);
    img.data[i * 4] = img.data[i * 4 + 1] = img.data[i * 4 + 2] = v;
    img.data[i * 4 + 3] = 255;
  }
  ctx.putImageData(img, 0, 0);
}

function remember() {
  undo.push(values.slice());
  if (undo.length > UNDO_STEPS) undo.shift();
  $<HTMLButtonElement>("maker-undo").disabled = false;
}

function stepBack() {
  const last = undo.pop();
  if (!last) return;
  values = last;
  $<HTMLButtonElement>("maker-undo").disabled = undo.length === 0;
  draw();
}

// ---- Pen ----

function penTarget(e: PointerEvent): number {
  // The right button, or the Black choice, paints black.
  const ink = (form.elements.namedItem("ink") as RadioNodeList).value;
  return e.buttons === 2 || ink === "black" ? 0 : 1;
}

function toPicture(e: PointerEvent) {
  const r = canvas.getBoundingClientRect();
  return { x: ((e.clientX - r.left) / r.width) * N, y: ((e.clientY - r.top) / r.height) * N };
}

/** One round dab of the pen at (cx, cy), moving pixels towards `target`. */
function dab(cx: number, cy: number, target: number) {
  const radius = Number(penSize.value);
  const hard = 1 - Number(penSoft.value) / 100;
  const flow = Number(penFlow.value) / 100;
  const inner = radius * hard;
  const x0 = Math.max(0, Math.floor(cx - radius));
  const x1 = Math.min(N - 1, Math.ceil(cx + radius));
  const y0 = Math.max(0, Math.floor(cy - radius));
  const y1 = Math.min(N - 1, Math.ceil(cy + radius));
  for (let y = y0; y <= y1; y++) {
    for (let x = x0; x <= x1; x++) {
      const d = Math.hypot(x + 0.5 - cx, y + 0.5 - cy);
      if (d >= radius) continue;
      const w = d <= inner ? 1 : smooth(1 - (d - inner) / (radius - inner));
      const i = y * N + x;
      values[i] += (target - values[i]) * w * flow;
    }
  }
}

function strokeTo(p: { x: number; y: number }, target: number) {
  if (!painting) return;
  const spacing = Math.max(1, Number(penSize.value) / 4);
  const dist = Math.hypot(p.x - painting.x, p.y - painting.y);
  const steps = Math.max(1, Math.ceil(dist / spacing));
  for (let s = 1; s <= steps; s++) {
    const t = s / steps;
    dab(painting.x + (p.x - painting.x) * t, painting.y + (p.y - painting.y) * t, target);
  }
  painting = p;
  draw();
}

canvas.addEventListener("contextmenu", (e) => e.preventDefault());
canvas.addEventListener("pointerdown", (e) => {
  e.preventDefault();
  canvas.setPointerCapture(e.pointerId);
  remember();
  painting = toPicture(e);
  dab(painting.x, painting.y, penTarget(e));
  draw();
});
canvas.addEventListener("pointermove", (e) => {
  if (painting && e.buttons) strokeTo(toPicture(e), penTarget(e));
});
canvas.addEventListener("pointerup", () => (painting = null));
canvas.addEventListener("pointercancel", () => (painting = null));

// ---- Quick starts ----

/** Fills the picture from `f(u, v)`, with u and v from -1 to 1 across it. */
function fill(f: (u: number, v: number) => number) {
  for (let y = 0; y < N; y++) {
    for (let x = 0; x < N; x++) {
      values[y * N + x] = clamp01(f(((x + 0.5) / N) * 2 - 1, ((y + 0.5) / N) * 2 - 1));
    }
  }
}

const shapes: Record<string, (u: number, v: number) => number> = {
  blank: () => 0,
  circle: (u, v) => smoothstep(0.95, 0.45, Math.hypot(u, v)),
  star: (u, v) => {
    const d = Math.hypot(u, v);
    const a = Math.atan2(v, u) + Math.PI / 2;
    // 1 at each of the 5 points, 0 halfway between them.
    const t = 1 - Math.abs(((((a * 5) / (2 * Math.PI)) % 1) + 1) % 1 - 0.5) * 2;
    const reach = 0.4 + 0.52 * t * t;
    return smoothstep(reach, reach - 0.25, d);
  },
  ridge: (u, v) => smoothstep(0.4, 0, Math.abs(v)) * smoothstep(0.98, 0.55, Math.abs(u)),
  ring: (u, v) => smoothstep(0.22, 0.02, Math.abs(Math.hypot(u, v) - 0.62)),
  crater: (u, v) => {
    const d = Math.hypot(u, v);
    return smoothstep(0.98, 0.7, d) * (0.35 + 0.65 * smoothstep(0.3, 0.75, d));
  },
};

/** A soft round fade to black at the edges, so a brush doesn't leave square marks. */
function edgeFade(u: number, v: number) {
  return smoothstep(1, 0.6, Math.hypot(u, v));
}

function fillNoise() {
  const size = Number(noiseSize.value);
  const rough = Number(noiseRough.value) / 100;
  const seed = Number(seedInput.value) >>> 0;
  const raw = new Float32Array(N * N);
  let lo = Infinity;
  let hi = -Infinity;
  for (let y = 0; y < N; y++) {
    for (let x = 0; x < N; x++) {
      const v = fbm(x / size, y / size, seed, 0.35 + 0.35 * rough, 2 + Math.round(rough * 4));
      raw[y * N + x] = v;
      lo = Math.min(lo, v);
      hi = Math.max(hi, v);
    }
  }
  const span = Math.max(1e-6, hi - lo);
  fill((u, v) => {
    const x = Math.min(N - 1, Math.floor(((u + 1) / 2) * N));
    const y = Math.min(N - 1, Math.floor(((v + 1) / 2) * N));
    const n = (raw[y * N + x] - lo) / span;
    return fadeBox.checked ? n * edgeFade(u, v) : n;
  });
}

async function fillFromMap() {
  const area = context?.mapArea();
  if (!area) {
    status.textContent = "Open or make a project first.";
    return false;
  }
  // The biggest square in the middle of what the map shows.
  const side = Math.max(4, Math.floor(Math.min(area.x1 - area.x0, area.z1 - area.z0)));
  const step = Math.max(1, Math.ceil(side / N));
  const n = Math.max(2, Math.floor(side / step));
  const cx = (area.x0 + area.x1) / 2;
  const cz = (area.z0 + area.z1) / 2;
  const x0 = Math.round(cx - (n * step) / 2);
  const z0 = Math.round(cz - (n * step) / 2);
  const heights = new Float32Array(await api.heights(x0, z0, n, n, step));
  let lo = Infinity;
  let hi = -Infinity;
  for (const h of heights) {
    if (Number.isNaN(h)) continue;
    lo = Math.min(lo, h);
    hi = Math.max(hi, h);
  }
  if (lo === Infinity) {
    status.textContent = "There's no ground in the middle of the map view.";
    return false;
  }
  const span = Math.max(1, hi - lo);
  const at = (i: number, j: number) => {
    const h = heights[Math.min(n - 1, j) * n + Math.min(n - 1, i)];
    return Number.isNaN(h) ? 0 : (h - lo) / span;
  };
  fill((u, v) => {
    // Blend between the 4 nearest samples.
    const fx = ((u + 1) / 2) * n - 0.5;
    const fy = ((v + 1) / 2) * n - 0.5;
    const i = Math.max(0, Math.floor(fx));
    const j = Math.max(0, Math.floor(fy));
    const tx = clamp01(fx - i);
    const ty = clamp01(fy - j);
    const h =
      (at(i, j) * (1 - tx) + at(i + 1, j) * tx) * (1 - ty) +
      (at(i, j + 1) * (1 - tx) + at(i + 1, j + 1) * tx) * ty;
    return fadeBox.checked ? h * edgeFade(u, v) : h;
  });
  status.textContent = `Took ${n * step} × ${n * step} blocks around x ${Math.round(cx)}, z ${Math.round(cz)}, y ${Math.floor(lo)} to ${Math.ceil(hi)}.`;
  return true;
}

function showStartOptions() {
  const kind = startSelect.value;
  $("maker-noise").hidden = kind !== "noise";
  $("maker-fade-wrap").hidden = kind !== "noise" && kind !== "map";
  $("maker-reroll").hidden = kind !== "noise";
  $("maker-map-hint").hidden = kind !== "map";
}

async function applyStart() {
  const kind = startSelect.value;
  status.textContent = "";
  remember();
  if (kind === "noise") {
    fillNoise();
  } else if (kind === "map") {
    try {
      if (!(await fillFromMap())) {
        stepBack();
        return;
      }
    } catch (e) {
      stepBack();
      status.textContent = errorText(e);
      return;
    }
  } else {
    fill(shapes[kind] ?? shapes.blank);
  }
  draw();
}

startSelect.addEventListener("change", () => {
  showStartOptions();
  void applyStart();
});
$("maker-apply").addEventListener("click", () => void applyStart());
$("maker-reroll").addEventListener("click", () => {
  seedInput.value = String(Math.floor(Math.random() * 100000));
  void applyStart();
});
for (const input of [noiseSize, noiseRough, seedInput]) {
  input.addEventListener("change", () => {
    if (startSelect.value === "noise") void applyStart();
  });
}
fadeBox.addEventListener("change", () => {
  if (startSelect.value === "noise" || startSelect.value === "map") void applyStart();
});

// ---- Changes to the whole picture ----

$("maker-invert").addEventListener("click", () => {
  remember();
  values = values.map((v) => 1 - v);
  draw();
});
$("maker-blur").addEventListener("click", () => {
  remember();
  values = blur(values, 3);
  draw();
});
$("maker-fade").addEventListener("click", () => {
  remember();
  fillWith((u, v, old) => old * edgeFade(u, v));
  draw();
});
$("maker-undo").addEventListener("click", stepBack);

function fillWith(f: (u: number, v: number, old: number) => number) {
  const old = values.slice();
  fill((u, v) => {
    const x = Math.min(N - 1, Math.floor(((u + 1) / 2) * N));
    const y = Math.min(N - 1, Math.floor(((v + 1) / 2) * N));
    return f(u, v, old[y * N + x]);
  });
}

dialog.addEventListener("keydown", (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "z") {
    e.preventDefault();
    stepBack();
  }
});

// ---- Saving ----

/** The picture as a PNG file's bytes. */
async function png(): Promise<Uint8Array> {
  const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/png"));
  if (!blob) throw new Error("couldn't make the picture");
  return new Uint8Array(await blob.arrayBuffer());
}

function brushName() {
  return nameInput.value.trim() || "My brush";
}

$("maker-save-png").addEventListener("click", async () => {
  const path = await save({
    title: "Save the brush as a PNG",
    defaultPath: `${brushName()}.png`,
    filters: [{ name: "PNG picture", extensions: ["png"] }],
  });
  if (!path) return;
  try {
    await api.saveBrushPng(path, await png());
    status.textContent = "Saved. The Add PNG… button makes it a brush again, on any computer.";
  } catch (e) {
    await message(errorText(e), { title: "Couldn't save the brush", kind: "error" });
  }
});

form.addEventListener("submit", async (e) => {
  const button = (e as SubmitEvent).submitter as HTMLButtonElement | null;
  if (button?.value !== "ok") {
    finish?.(null);
    finish = null;
    return;
  }
  e.preventDefault();
  try {
    const id = await api.makeBrush(brushName(), await png());
    dialog.close();
    finish?.(id);
    finish = null;
  } catch (err) {
    await message(errorText(err), { title: "Couldn't add the brush", kind: "error" });
  }
});
dialog.addEventListener("close", () => {
  finish?.(null);
  finish = null;
});

/** Opens the brush maker. Resolves with the new brush's id, or null if it was closed. */
export function openBrushMaker(ctx: MakerContext): Promise<string | null> {
  context = ctx;
  status.textContent = "";
  undo = [];
  $<HTMLButtonElement>("maker-undo").disabled = true;
  showStartOptions();
  if (startSelect.value === "map") startSelect.value = "circle";
  fill(shapes[startSelect.value] ?? shapes.circle);
  if (startSelect.value === "noise") fillNoise();
  draw();
  dialog.showModal();
  return new Promise((done) => (finish = done));
}

// ---- Small helpers ----

function clamp01(v: number) {
  return v < 0 ? 0 : v > 1 ? 1 : v;
}

function smooth(t: number) {
  const c = clamp01(t);
  return c * c * (3 - 2 * c);
}

/** 1 at or past `a`, 0 at or past `b`, easing between (works with a < b or a > b). */
function smoothstep(b: number, a: number, x: number) {
  return smooth((x - b) / (a - b));
}

/** A box blur `r` pixels each way, done twice so it looks round. */
function blur(src: Float32Array, r: number): Float32Array {
  let a: Float32Array = src;
  for (let pass = 0; pass < 2; pass++) {
    const b = new Float32Array(N * N);
    for (let y = 0; y < N; y++) {
      for (let x = 0; x < N; x++) {
        let sum = 0;
        let count = 0;
        for (let k = -r; k <= r; k++) {
          const xx = x + k;
          if (xx < 0 || xx >= N) continue;
          sum += a[y * N + xx];
          count++;
        }
        b[y * N + x] = sum / count;
      }
    }
    const c = new Float32Array(N * N);
    for (let y = 0; y < N; y++) {
      for (let x = 0; x < N; x++) {
        let sum = 0;
        let count = 0;
        for (let k = -r; k <= r; k++) {
          const yy = y + k;
          if (yy < 0 || yy >= N) continue;
          sum += b[yy * N + x];
          count++;
        }
        c[y * N + x] = sum / count;
      }
    }
    a = c;
  }
  return a;
}

function hash(x: number, y: number, seed: number) {
  let h = Math.imul(x, 374761393) ^ Math.imul(y, 668265263) ^ Math.imul(seed, 2246822519);
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return (h ^ (h >>> 16)) >>> 0;
}

/** Gradient noise, about -1 to 1. */
function gradient(x: number, y: number, seed: number) {
  const xi = Math.floor(x);
  const yi = Math.floor(y);
  const fx = x - xi;
  const fy = y - yi;
  const corner = (i: number, j: number) => {
    const a = (hash(xi + i, yi + j, seed) / 4294967296) * Math.PI * 2;
    return Math.cos(a) * (fx - i) + Math.sin(a) * (fy - j);
  };
  const fade = (t: number) => t * t * t * (t * (t * 6 - 15) + 10);
  const u = fade(fx);
  const v = fade(fy);
  const top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * u;
  const bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * u;
  return (top + (bottom - top) * v) * 1.4;
}

function fbm(x: number, y: number, seed: number, gain: number, layers: number) {
  let sum = 0;
  let amp = 1;
  let freq = 1;
  for (let i = 0; i < layers; i++) {
    sum += gradient(x * freq + i * 17.3, y * freq - i * 9.1, seed + i) * amp;
    amp *= gain;
    freq *= 2;
  }
  return sum;
}
