// Structures on the 2D map: each placement drawn as its top view with an outline, the
// picked one highlighted, and a see-through ghost under the mouse before placing.
import { api, type Footprint, type PlacementView, type StructureInfo } from "./api";
import type { MapView } from "./map";

/** Where a structure would stand with its middle at (x, z), turned `turn` quarter turns. */
export function footprintOf(info: StructureInfo, x: number, z: number, turn: number): Footprint {
  const [sx, sy, sz] = info.size;
  const [width, depth] = turn % 2 === 1 ? [sz, sx] : [sx, sz];
  return { x0: x - Math.floor(width / 2), z0: z - Math.floor(depth / 2), width, depth, height: sy };
}

export const contains = (f: Footprint, x: number, z: number) =>
  x >= f.x0 && x < f.x0 + f.width && z >= f.z0 && z < f.z0 + f.depth;

export interface Ghost {
  structure: string;
  turn: number;
  mirror: boolean;
  footprint: Footprint;
}

export class StructureLayer {
  placements: PlacementView[] = [];
  /** The id of the picked placement, or null. */
  selected: number | null = null;
  /** What a click would place, drawn under the mouse. */
  ghost: Ghost | null = null;
  private pictures = new Map<string, ImageBitmap | null>();
  private loading = new Set<string>();
  private generation = 0;

  constructor(private map: MapView) {
    map.overlay = (ctx) => this.draw(ctx);
  }

  /** The placement covering a block, the one placed last when they overlap. */
  at(x: number, z: number): PlacementView | undefined {
    for (let i = this.placements.length - 1; i >= 0; i--) {
      if (contains(this.placements[i].footprint, x, z)) return this.placements[i];
    }
    return undefined;
  }

  get picked(): PlacementView | undefined {
    return this.placements.find((p) => p.id === this.selected);
  }

  /** Forgets the top-view pictures, all of them or one structure's. */
  forget(name?: string) {
    for (const [k, bitmap] of this.pictures) {
      if (name === undefined || k.startsWith(`${name}|`)) {
        bitmap?.close();
        this.pictures.delete(k);
      }
    }
    if (name === undefined) {
      this.generation++;
      this.loading.clear();
    }
    this.map.redraw();
  }

  private picture(name: string, turn: number, mirror: boolean): ImageBitmap | null {
    const k = `${name}|${turn}|${mirror}`;
    const have = this.pictures.get(k);
    if (have !== undefined) return have;
    if (!this.loading.has(k)) void this.load(k, name, turn, mirror);
    return null;
  }

  private async load(k: string, name: string, turn: number, mirror: boolean) {
    const generation = this.generation;
    this.loading.add(k);
    try {
      const buf = await api.structureTop(name, turn, mirror);
      const head = new DataView(buf);
      const w = head.getUint32(0, true);
      const d = head.getUint32(4, true);
      const rgba = new Uint8ClampedArray(buf, 8);
      const bitmap =
        w > 0 && d > 0 && rgba.length === w * d * 4 ? await createImageBitmap(new ImageData(rgba.slice(), w, d)) : null;
      if (generation !== this.generation) {
        bitmap?.close();
        return;
      }
      this.pictures.set(k, bitmap);
    } catch (e) {
      console.warn("structure picture failed", name, e);
      if (generation === this.generation) this.pictures.set(k, null);
    } finally {
      if (generation === this.generation) this.loading.delete(k);
      this.map.redraw();
    }
  }

  private drawOne(
    ctx: CanvasRenderingContext2D,
    f: Footprint,
    picture: ImageBitmap | null,
    style: "placed" | "picked" | "ghost",
    label: string | null,
  ) {
    const scale = this.map.scale;
    const p = this.map.toScreen(f.x0, f.z0);
    const w = Math.max(f.width * scale, 3);
    const h = Math.max(f.depth * scale, 3);
    ctx.save();
    ctx.globalAlpha = style === "ghost" ? 0.55 : 0.95;
    if (picture && w >= 4) {
      ctx.imageSmoothingEnabled = scale < 1;
      ctx.drawImage(picture, p.x, p.y, w, h);
    } else {
      ctx.fillStyle = "rgb(140 110 80)";
      ctx.fillRect(p.x, p.y, w, h);
    }
    ctx.globalAlpha = 1;
    if (style === "ghost") ctx.setLineDash([5, 4]);
    ctx.lineWidth = style === "picked" ? 2.5 : 1.5;
    ctx.strokeStyle = "rgb(0 0 0 / 0.7)";
    ctx.strokeRect(p.x - 1, p.y - 1, w + 2, h + 2);
    ctx.strokeStyle = style === "picked" ? "rgb(255 200 60)" : "rgb(255 255 255 / 0.9)";
    ctx.strokeRect(p.x, p.y, w, h);
    if (label) {
      ctx.setLineDash([]);
      ctx.font = "12px system-ui, sans-serif";
      ctx.textBaseline = "bottom";
      const tw = ctx.measureText(label).width;
      ctx.fillStyle = "rgb(0 0 0 / 0.7)";
      ctx.fillRect(p.x, p.y - 18, tw + 8, 16);
      ctx.fillStyle = "white";
      ctx.fillText(label, p.x + 4, p.y - 4);
    }
    ctx.restore();
  }

  private draw(ctx: CanvasRenderingContext2D) {
    for (const p of this.placements) {
      const picked = p.id === this.selected;
      this.drawOne(
        ctx,
        p.footprint,
        this.picture(p.structure, p.turn, p.mirror),
        picked ? "picked" : "placed",
        picked ? p.structure : null,
      );
    }
    const g = this.ghost;
    if (g) this.drawOne(ctx, g.footprint, this.picture(g.structure, g.turn, g.mirror), "ghost", null);
  }
}
