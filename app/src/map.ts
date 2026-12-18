// The 2D map: draws tile pictures from the Rust side, with pan and zoom, and a brush
// circle under the mouse. World x runs right and world z runs down, as on a Minecraft map.
import { api } from "./api";

export const TILE = 128;
const MAX_LOD = 7;
const MAX_REQUESTS = 6;
const CACHE_LIMIT = 900;
export const MIN_SCALE = 1 / 64;
export const MAX_SCALE = 32;

interface Entry {
  bitmap: ImageBitmap | null;
  version: number;
  used: number;
}

const key = (x: number, z: number) => `${x},${z}`;

export class MapView {
  readonly canvas: HTMLCanvasElement;
  private ctx: CanvasRenderingContext2D;
  /** The world position at the middle of the canvas. */
  cx = 0;
  cz = 0;
  /** Screen pixels (CSS) per block. */
  scale = 1;
  /** The brush circle, in world blocks, or null to hide it. */
  cursor: { x: number; z: number; radius: number } | null = null;
  /** How the cursor draws the brush: its outline, how far it is turned (degrees,
   * clockwise) and, for a picture brush, a white picture to lay over the map. */
  brushShape: { kind: "round" | "square" | "picture"; angle: number; picture: HTMLCanvasElement | null } = {
    kind: "round",
    angle: 0,
    picture: null,
  };

  private tiles = new Set<string>();
  private versions = new Map<string, number>();
  /** Pictures by "x,z,lod". */
  private cache = new Map<string, Entry>();
  private loading = new Set<string>();
  private wanted: { tile: string; lod: number }[] = [];
  private frame = 0;
  private dirty = true;
  private generation = 0;
  /** Painted biomes are tinted in when true. */
  private biomes = false;
  /** The paint tool whose paint stands out on the map, or "". */
  private highlight = "";
  /** Draws more on top of the tiles and under the brush, such as structures. */
  overlay: ((ctx: CanvasRenderingContext2D) => void) | null = null;
  /** Called after each draw, so the 3D view can follow the map. */
  onDraw: (() => void) | null = null;

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error("this window can't draw 2D pictures");
    this.ctx = ctx;
    new ResizeObserver(() => this.redraw()).observe(canvas);
    const loop = () => {
      if (this.dirty) {
        this.dirty = false;
        this.draw();
        this.onDraw?.();
      }
      requestAnimationFrame(loop);
    };
    requestAnimationFrame(loop);
  }

  redraw() {
    this.dirty = true;
  }

  /** Forgets every picture, for a newly opened project. */
  setTiles(tiles: [number, number][]) {
    this.generation++;
    this.tiles = new Set(tiles.map(([x, z]) => key(x, z)));
    this.versions.clear();
    this.cache.forEach((e) => e.bitmap?.close());
    this.cache.clear();
    this.loading.clear();
    this.redraw();
  }

  /** Marks tiles as changed. Their old pictures stay on screen until new ones arrive. */
  invalidate(tiles: [number, number][]) {
    const marked = new Set<string>();
    for (const [x, z] of tiles) {
      // Shading reads the north-west neighbour and tree crowns reach a little past a
      // tile's edge, so the tiles all around change too.
      for (const [dx, dz] of [[0, 0], [1, 0], [0, 1], [1, 1], [-1, 0], [0, -1], [-1, -1], [1, -1], [-1, 1]]) {
        const k = key(x + dx, z + dz);
        if (this.tiles.has(k) && !marked.has(k)) {
          marked.add(k);
          this.versions.set(k, (this.versions.get(k) ?? 0) + 1);
        }
      }
    }
    if (marked.size) this.redraw();
  }

  /** Shows or hides painted biomes. */
  setBiomes(on: boolean) {
    if (on === this.biomes) return;
    this.biomes = on;
    this.invalidateAll();
  }

  /** Makes one kind of paint stand out: "trees", "scatter", "caves", "resources" or "". */
  setHighlight(tool: string) {
    if (tool === this.highlight) return;
    this.highlight = tool;
    this.invalidateAll();
  }

  invalidateAll() {
    for (const k of this.tiles) this.versions.set(k, (this.versions.get(k) ?? 0) + 1);
    this.redraw();
  }

  /** The world bounds of all tiles, in blocks. */
  bounds(): { x0: number; z0: number; x1: number; z1: number } | null {
    if (!this.tiles.size) return null;
    let x0 = Infinity, z0 = Infinity, x1 = -Infinity, z1 = -Infinity;
    for (const k of this.tiles) {
      const [x, z] = k.split(",").map(Number);
      x0 = Math.min(x0, x * TILE);
      z0 = Math.min(z0, z * TILE);
      x1 = Math.max(x1, (x + 1) * TILE);
      z1 = Math.max(z1, (z + 1) * TILE);
    }
    return { x0, z0, x1, z1 };
  }

  fit() {
    const b = this.bounds();
    const w = this.canvas.clientWidth || 800;
    const h = this.canvas.clientHeight || 600;
    if (!b) {
      this.cx = this.cz = 0;
      this.scale = 1;
    } else {
      this.cx = (b.x0 + b.x1) / 2;
      this.cz = (b.z0 + b.z1) / 2;
      const s = Math.min((w * 0.92) / (b.x1 - b.x0), (h * 0.92) / (b.z1 - b.z0));
      this.scale = clamp(s, MIN_SCALE, MAX_SCALE);
    }
    this.redraw();
  }

  /** The part of the world on screen, in blocks. */
  visible(): { x0: number; z0: number; x1: number; z1: number } {
    const a = this.toWorld(0, 0);
    const b = this.toWorld(this.canvas.clientWidth, this.canvas.clientHeight);
    return { x0: a.x, z0: a.z, x1: b.x, z1: b.z };
  }

  toWorld(sx: number, sy: number): { x: number; z: number } {
    return {
      x: this.cx + (sx - this.canvas.clientWidth / 2) / this.scale,
      z: this.cz + (sy - this.canvas.clientHeight / 2) / this.scale,
    };
  }

  /** Zooms by `factor`, keeping the world point under (sx, sy) still. */
  zoomAt(sx: number, sy: number, factor: number) {
    const before = this.toWorld(sx, sy);
    this.scale = clamp(this.scale * factor, MIN_SCALE, MAX_SCALE);
    const after = this.toWorld(sx, sy);
    this.cx += before.x - after.x;
    this.cz += before.z - after.z;
    this.redraw();
  }

  panBy(dx: number, dy: number) {
    this.cx -= dx / this.scale;
    this.cz -= dy / this.scale;
    this.redraw();
  }

  private lod(): number {
    const devicePixelsPerBlock = this.scale * devicePixelRatio;
    return clamp(Math.floor(Math.log2(1 / devicePixelsPerBlock)), 0, MAX_LOD);
  }

  private draw() {
    const dpr = devicePixelRatio || 1;
    const cw = this.canvas.clientWidth;
    const ch = this.canvas.clientHeight;
    if (this.canvas.width !== Math.round(cw * dpr) || this.canvas.height !== Math.round(ch * dpr)) {
      this.canvas.width = Math.round(cw * dpr);
      this.canvas.height = Math.round(ch * dpr);
    }
    const ctx = this.ctx;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    this.frame++;

    const lod = this.lod();
    ctx.imageSmoothingEnabled = this.scale * dpr < 1;
    const tl = this.toWorld(0, 0);
    const br = this.toWorld(cw, ch);
    const tx0 = Math.floor(tl.x / TILE), tz0 = Math.floor(tl.z / TILE);
    const tx1 = Math.floor(br.x / TILE), tz1 = Math.floor(br.z / TILE);
    const size = TILE * this.scale;
    this.wanted = [];

    // Outline of the whole map, so empty areas inside it read as "no ground".
    const b = this.bounds();
    if (b) {
      ctx.fillStyle = "rgb(255 255 255 / 0.04)";
      const p = this.toScreen(b.x0, b.z0);
      ctx.fillRect(p.x, p.y, (b.x1 - b.x0) * this.scale, (b.z1 - b.z0) * this.scale);
    }

    for (let tz = tz0; tz <= tz1; tz++) {
      for (let tx = tx0; tx <= tx1; tx++) {
        const k = key(tx, tz);
        if (!this.tiles.has(k)) continue;
        const p = this.toScreen(tx * TILE, tz * TILE);
        const version = this.versions.get(k) ?? 0;
        // Tile edges on whole device pixels, so neighbouring tiles meet without seams.
        const x0 = Math.round(p.x * dpr) / dpr;
        const y0 = Math.round(p.y * dpr) / dpr;
        const x1 = Math.round((p.x + size) * dpr) / dpr;
        const y1 = Math.round((p.y + size) * dpr) / dpr;
        const snapped = (bitmap: ImageBitmap) => ctx.drawImage(bitmap, x0, y0, x1 - x0, y1 - y0);
        const entry = this.cache.get(`${k},${lod}`);
        let drawn = false;
        if (entry?.bitmap) {
          entry.used = this.frame;
          snapped(entry.bitmap);
          drawn = true;
        }
        if (!entry || entry.version !== version) this.wanted.push({ tile: k, lod });
        if (!drawn) {
          // Draw another zoom level's picture while this one loads.
          for (let d = 1; d <= MAX_LOD && !drawn; d++) {
            for (const other of [lod + d, lod - d]) {
              const e = this.cache.get(`${k},${other}`);
              if (e?.bitmap) {
                e.used = this.frame;
                snapped(e.bitmap);
                drawn = true;
                break;
              }
            }
          }
        }
      }
    }

    this.overlay?.(ctx);

    if (this.cursor) {
      const c = this.toScreen(this.cursor.x, this.cursor.z);
      const r = Math.max(this.cursor.radius * this.scale, 2);
      const shape = this.brushShape;
      ctx.save();
      ctx.translate(c.x, c.y);
      ctx.rotate((shape.angle * Math.PI) / 180);
      if (shape.kind === "picture" && shape.picture) {
        ctx.globalAlpha = 0.45;
        ctx.imageSmoothingEnabled = true;
        ctx.drawImage(shape.picture, -r, -r, r * 2, r * 2);
        ctx.globalAlpha = 1;
      }
      const outline = (grow: number) => {
        ctx.beginPath();
        if (shape.kind === "round") ctx.arc(0, 0, r + grow, 0, Math.PI * 2);
        else ctx.rect(-r - grow, -r - grow, (r + grow) * 2, (r + grow) * 2);
        ctx.stroke();
      };
      ctx.lineWidth = 1.5;
      ctx.strokeStyle = shape.kind === "picture" ? "rgb(0 0 0 / 0.35)" : "rgb(0 0 0 / 0.7)";
      outline(1);
      ctx.strokeStyle = shape.kind === "picture" ? "rgb(255 255 255 / 0.5)" : "rgb(255 255 255 / 0.95)";
      outline(0);
      ctx.restore();
    }

    this.fetchWanted();
    this.trimCache();
  }

  /** Where a world position is on the canvas, in CSS pixels. */
  toScreen(x: number, z: number) {
    return {
      x: (x - this.cx) * this.scale + this.canvas.clientWidth / 2,
      y: (z - this.cz) * this.scale + this.canvas.clientHeight / 2,
    };
  }

  private fetchWanted() {
    // Tiles nearest the middle first.
    const mid = this.toWorld(this.canvas.clientWidth / 2, this.canvas.clientHeight / 2);
    const dist = (k: string) => {
      const [x, z] = k.split(",").map(Number);
      return ((x + 0.5) * TILE - mid.x) ** 2 + ((z + 0.5) * TILE - mid.z) ** 2;
    };
    this.wanted.sort((a, b) => dist(a.tile) - dist(b.tile));
    for (const { tile, lod } of this.wanted) {
      if (this.loading.size >= MAX_REQUESTS) break;
      const cacheKey = `${tile},${lod}`;
      if (this.loading.has(cacheKey)) continue;
      this.load(tile, lod, cacheKey);
    }
  }

  private async load(tile: string, lod: number, cacheKey: string) {
    const generation = this.generation;
    const version = this.versions.get(tile) ?? 0;
    this.loading.add(cacheKey);
    try {
      const [x, z] = tile.split(",").map(Number);
      const bytes = new Uint8ClampedArray(await api.tileImage(x, z, lod, this.biomes, this.highlight));
      if (generation !== this.generation) return;
      const side = TILE >> lod;
      const bitmap =
        bytes.length === side * side * 4
          ? await createImageBitmap(new ImageData(bytes, side, side))
          : null;
      if (generation !== this.generation) {
        bitmap?.close();
        return;
      }
      const old = this.cache.get(cacheKey);
      // A newer request may have finished first; keep the newest picture.
      if (old && old.version > version) {
        bitmap?.close();
        return;
      }
      old?.bitmap?.close();
      this.cache.set(cacheKey, { bitmap, version, used: this.frame });
    } catch (e) {
      console.error("tile picture failed", tile, e);
      // Store an empty entry so a broken tile isn't asked for again and again.
      if (generation === this.generation) {
        this.cache.set(cacheKey, { bitmap: null, version, used: this.frame });
      }
    } finally {
      if (generation === this.generation) this.loading.delete(cacheKey);
      this.redraw();
    }
  }

  private trimCache() {
    if (this.cache.size <= CACHE_LIMIT) return;
    const entries = [...this.cache.entries()].sort((a, b) => a[1].used - b[1].used);
    for (const [k, e] of entries.slice(0, this.cache.size - CACHE_LIMIT * 0.75)) {
      if (e.used === this.frame) break;
      e.bitmap?.close();
      this.cache.delete(k);
    }
  }
}

export function clamp(v: number, lo: number, hi: number) {
  return Math.min(hi, Math.max(lo, v));
}
