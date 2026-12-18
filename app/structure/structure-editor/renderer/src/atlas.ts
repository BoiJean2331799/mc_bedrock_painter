// Packs the pack's block pictures into one texture sheet (an "atlas") for the GPU.
import { decodeImage, type Rgba } from './image.ts';
import type { ResourcePack, TextureRef } from './pack.ts';

export interface Tile {
  /** position in the sheet, 0..1, v measured from the top row */
  u0: number; v0: number; u1: number; v1: number;
  /** colour to multiply by (from terrain_texture.json tint_color) */
  tint?: number;
  /** some pixels are see-through (alpha below half) */
  cutout: boolean;
  /** some pixels are part see-through (alpha between 0 and 255, like stained glass) */
  translucent: boolean;
  /** average colour of the visible pixels, 0xRRGGBB */
  average: number;
  missing?: boolean;
}

export interface AtlasOptions {
  /** Size of one tile in pixels. Default: the most common picture width in the pack, at most 64. */
  tileSize?: number;
  /** Called as pictures are read, for a progress bar. */
  onProgress?: (done: number, total: number) => void;
}

export const refKey = (r: TextureRef) => r.overlay !== undefined ? `${r.path}|o${r.overlay.toString(16)}` : r.path;

export class Atlas {
  readonly width: number;
  readonly height: number;
  /** RGBA pixels, rows from the top */
  readonly data: Uint8Array;
  readonly tileSize: number;
  readonly tiles: Map<string, Tile>;
  readonly missing: Tile;
  constructor(width: number, height: number, data: Uint8Array, tileSize: number, tiles: Map<string, Tile>, missing: Tile) {
    this.width = width; this.height = height; this.data = data; this.tileSize = tileSize; this.tiles = tiles; this.missing = missing;
  }
  /** The tile for a picture, or the purple and black "missing" tile. */
  tile(ref: TextureRef | undefined): Tile {
    if (!ref) return this.missing;
    const t = this.tiles.get(refKey(ref));
    if (!t) return this.missing;
    return ref.tint !== undefined && t.tint === undefined ? { ...t, tint: ref.tint } : t;
  }
  has(ref: TextureRef) { return this.tiles.has(refKey(ref)); }
}

/** Reads every picture the pack's terrain_texture.json names (plus any extra refs) and packs them. */
export async function buildAtlas(pack: ResourcePack, extra: TextureRef[] = [], opts: AtlasOptions = {}): Promise<Atlas> {
  const wanted = new Map<string, TextureRef>();
  for (const r of [...pack.allTerrainRefs(), ...extra]) wanted.set(refKey(r), r);
  const paths = [...new Set([...wanted.values()].map(r => r.path))];

  // read pictures, a few at a time
  const pictures = new Map<string, Rgba>();
  let done = 0;
  const queue = [...paths];
  const worker = async () => {
    for (let p = queue.shift(); p !== undefined; p = queue.shift()) {
      const read = pack.images.get(p);
      if (read) {
        try { pictures.set(p, firstFrame(await decodeImage(await read()))); } catch { /* broken picture: shown as missing */ }
      }
      opts.onProgress?.(++done, paths.length);
    }
  };
  await Promise.all(Array.from({ length: 8 }, worker));
  return packAtlas(wanted, pictures, opts.tileSize);
}

/** Builds the sheet from pictures already in memory (also used by tests). */
export function packAtlas(wanted: Map<string, TextureRef>, pictures: Map<string, Rgba>, tileSize?: number): Atlas {
  const usable = [...wanted.entries()].filter(([, r]) => pictures.has(r.path));
  const size = tileSize ?? Math.min(64, Math.max(16, modeWidth([...pictures.values()])));
  const cell = size + 2; // one pixel of repeated edge on each side, so neighbours never bleed in
  const count = usable.length + 1;
  const perRow = Math.ceil(Math.sqrt(count));
  const width = pow2(perRow * cell);
  const rows = Math.ceil(count / Math.floor(width / cell));
  const height = pow2(rows * cell);
  const cols = Math.floor(width / cell);
  const data = new Uint8Array(width * height * 4);
  const tiles = new Map<string, Tile>();

  const place = (slot: number, pic: Rgba): Omit<Tile, 'tint'> => {
    const cx = (slot % cols) * cell, cy = Math.floor(slot / cols) * cell;
    let cut = false, part = false, r = 0, g = 0, b = 0, n = 0;
    for (let y = -1; y <= size; y++) for (let x = -1; x <= size; x++) {
      const sx = Math.min(size - 1, Math.max(0, x)), sy = Math.min(size - 1, Math.max(0, y));
      // nearest sampling when the picture is not the tile size
      const px = Math.floor((sx * pic.width) / size), py = Math.floor((sy * pic.height) / size);
      const s = (py * pic.width + px) * 4, d = ((cy + 1 + y) * width + (cx + 1 + x)) * 4;
      data[d] = pic.data[s]; data[d + 1] = pic.data[s + 1]; data[d + 2] = pic.data[s + 2]; data[d + 3] = pic.data[s + 3];
      if (x === sx && y === sy) {
        const a = pic.data[s + 3];
        if (a < 128) cut = true;
        if (a > 8 && a < 247) part = true;
        if (a >= 128) { r += pic.data[s]; g += pic.data[s + 1]; b += pic.data[s + 2]; n++; }
      }
    }
    const average = n ? ((Math.round(r / n) << 16) | (Math.round(g / n) << 8) | Math.round(b / n)) : 0;
    return { u0: (cx + 1) / width, v0: (cy + 1) / height, u1: (cx + 1 + size) / width, v1: (cy + 1 + size) / height, cutout: cut, translucent: part, average };
  };

  const missing = { ...place(0, missingPicture()), missing: true };
  usable.forEach(([key, ref], i) => {
    let pic = pictures.get(ref.path)!;
    if (ref.overlay !== undefined) pic = applyOverlay(pic, ref.overlay);
    tiles.set(key, { ...place(i + 1, pic), tint: ref.tint });
  });
  return new Atlas(width, height, data, size, tiles, missing);
}

/** Animated pictures are frames stacked top to bottom; the first frame is used. */
export function firstFrame(p: Rgba): Rgba {
  if (p.height <= p.width || p.height % p.width) return p;
  return { width: p.width, height: p.width, data: p.data.slice(0, p.width * p.width * 4) };
}

/**
 * Grass sides and similar: where the alpha channel is set, the grey pixels are coloured with
 * `color`; elsewhere the picture shows as is. The result is fully opaque.
 */
export function applyOverlay(p: Rgba, color: number): Rgba {
  const out = new Uint8Array(p.data);
  const cr = (color >> 16) & 255, cg = (color >> 8) & 255, cb = color & 255;
  for (let i = 0; i < out.length; i += 4) {
    const t = out[i + 3] / 255;
    out[i] = Math.round(out[i] * (1 - t + (t * cr) / 255));
    out[i + 1] = Math.round(out[i + 1] * (1 - t + (t * cg) / 255));
    out[i + 2] = Math.round(out[i + 2] * (1 - t + (t * cb) / 255));
    out[i + 3] = 255;
  }
  return { width: p.width, height: p.height, data: out };
}

function missingPicture(): Rgba {
  const data = new Uint8Array(16 * 16 * 4);
  for (let y = 0; y < 16; y++) for (let x = 0; x < 16; x++) {
    const on = (x < 8) !== (y < 8), i = (y * 16 + x) * 4;
    data[i] = on ? 248 : 0; data[i + 1] = 0; data[i + 2] = on ? 248 : 0; data[i + 3] = 255;
  }
  return { width: 16, height: 16, data };
}

const pow2 = (n: number) => { let p = 64; while (p < n) p *= 2; return p; };
function modeWidth(pics: Rgba[]): number {
  const c = new Map<number, number>();
  for (const p of pics) c.set(p.width, (c.get(p.width) ?? 0) + 1);
  let best = 16, n = 0;
  for (const [w, k] of c) if (k > n) { best = w; n = k; }
  return best;
}
