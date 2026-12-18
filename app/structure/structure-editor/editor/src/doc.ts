// The structure being edited: the .mcstructure data from the shared core, a palette that reuses
// entries, every edit recorded so it can be undone, and saving back to .mcstructure.
//
// Cells use the core's layout: index = (x * sizeY + y) * sizeZ + z. Layer 0 holds the block,
// layer 1 the second block in the cell (water in waterlogged blocks). -1 is structure void
// ("leave the world's block alone when the structure is loaded").
import {
  emptyMcStructure, readMcstructure, writeMcstructure, indexOf, posOf,
  type McStructure, type BBlock, type BStates, type Vec3, type Comp,
} from '../../core/index.ts';

export type Box = [number, number, number, number, number, number]; // x0,y0,z0,x1,y1,z1, inclusive

/** A copied piece of a structure: same cell layout as the structure, its own palette, block entity data by cell. */
export interface Clip { size: Vec3; palette: BBlock[]; layers: [Int32Array, Int32Array]; data: Map<number, Comp> }

/** Biggest structure the game's structure block saves in one go. */
export const MAX_SIZE: Vec3 = [64, 384, 64];
export const AIR: BBlock = { name: 'minecraft:air', states: {} };

/** A stable key for a block state, so equal states share one palette entry. */
export function blockKey(b: BBlock): string {
  const st = b.states ?? {};
  const keys = Object.keys(st).sort();
  return b.name + (keys.length ? '[' + keys.map(k => `${k}=${normal(st[k])}`).join(',') + ']' : '');
}
const normal = (v: unknown) => (v === true ? 1 : v === false ? 0 : v);

export const isAir = (b: BBlock | null | undefined) => !!b && /^minecraft:(air|cave_air|void_air)$/.test(b.name);

/** One undoable step. Cells are stored as parallel arrays; resizes keep the whole old structure. */
interface Step {
  label: string;
  idx: Int32Array; old0: Int32Array; old1: Int32Array; new0: Int32Array; new1: Int32Array;
  /** block entity data that was removed with the block it belonged to */
  bpd: Map<number, Comp>;
  /** block entity data the edit put in (pasted chests, signs...), taken out again on undo */
  added?: Map<number, Comp>;
  box: Box | null;
  /** for resizes: the structure before and after */
  before?: McStructure; after?: McStructure;
}

/** Collects the cells one edit changes. */
export class Batch {
  private idx: number[] = []; private o0: number[] = []; private o1: number[] = []; private n0: number[] = []; private n1: number[] = [];
  private seen = new Set<number>();
  readonly bpd = new Map<number, Comp>();
  readonly added = new Map<number, Comp>();
  box: Box | null = null;
  readonly doc: EditDoc;
  readonly label: string;
  constructor(doc: EditDoc, label: string) { this.doc = doc; this.label = label; }

  get count() { return this.idx.length; }

  /** Set one cell. `l1` undefined keeps layer 1 as it is. Returns true when something changed. */
  set(x: number, y: number, z: number, l0: number, l1?: number): boolean {
    const s = this.doc.s;
    const i = indexOf(s.size, x, y, z);
    const a = s.layers[0][i], b = s.layers[1][i];
    const nb = l1 === undefined ? b : l1;
    if (a === l0 && b === nb) return false;
    if (this.seen.has(i)) {
      // a second change to the same cell in one edit: the first recorded old value stays
      s.layers[0][i] = l0; s.layers[1][i] = nb;
      const k = this.idx.lastIndexOf(i);
      this.n0[k] = l0; this.n1[k] = nb;
    } else {
      this.seen.add(i);
      this.idx.push(i); this.o0.push(a); this.o1.push(b); this.n0.push(l0); this.n1.push(nb);
      s.layers[0][i] = l0; s.layers[1][i] = nb;
    }
    if (a !== l0) {
      const k = String(i);
      const d = s.blockPositionData[k];
      if (d) { if (!this.bpd.has(i)) this.bpd.set(i, d); delete s.blockPositionData[k]; }
    }
    const bx = this.box;
    if (!bx) this.box = [x, y, z, x, y, z];
    else {
      if (x < bx[0]) bx[0] = x; if (y < bx[1]) bx[1] = y; if (z < bx[2]) bx[2] = z;
      if (x > bx[3]) bx[3] = x; if (y > bx[4]) bx[4] = y; if (z > bx[5]) bx[5] = z;
    }
    return true;
  }

  /** Give the cell just set its block entity data (a chest's items, a sign's text). */
  setData(x: number, y: number, z: number, d: Comp) {
    const i = indexOf(this.doc.s.size, x, y, z);
    const k = String(i);
    const old = this.doc.s.blockPositionData[k];
    if (old && !this.bpd.has(i)) this.bpd.set(i, old);
    this.doc.s.blockPositionData[k] = d;
    this.added.set(i, d);
  }

  toStep(): Step {
    return {
      label: this.label, idx: Int32Array.from(this.idx), old0: Int32Array.from(this.o0), old1: Int32Array.from(this.o1),
      new0: Int32Array.from(this.n0), new1: Int32Array.from(this.n1), bpd: this.bpd, box: this.box,
      added: this.added.size ? this.added : undefined,
    };
  }
}

export interface ReplaceMatch {
  /** block name to look for */
  name: string;
  /** only this exact state; when left out any state of that block matches */
  states?: BStates;
}

export class EditDoc {
  s: McStructure;
  name: string;
  /** goes up with every change, so autosave knows when there is something new */
  version = 0;
  private keys = new Map<string, number>();
  private undoStack: Step[] = [];
  private redoStack: Step[] = [];
  /** Called after each change with the cells that changed, or 'all' after a resize or a new structure. */
  onChange?: (what: Box | 'all') => void;
  maxUndo = 200;
  /** undo keeps at most this many changed cells in all (a full 64x384x64 fill is 1.5 million) */
  maxUndoCells = 12_000_000;

  private trimUndo() {
    let cells = 0;
    for (const s of this.undoStack) cells += s.idx.length + (s.before ? s.before.layers[0].length : 0);
    while (this.undoStack.length > 1 && (this.undoStack.length > this.maxUndo || cells > this.maxUndoCells)) {
      const s = this.undoStack.shift()!;
      cells -= s.idx.length + (s.before ? s.before.layers[0].length : 0);
    }
  }

  constructor(s: McStructure, name: string) {
    this.s = s; this.name = name;
    this.reindex();
  }

  static blank(size: Vec3, name = 'new structure'): EditDoc {
    return new EditDoc(emptyMcStructure(clampSize(size)), name);
  }
  static fromBytes(bytes: Uint8Array, name: string): EditDoc {
    return new EditDoc(readMcstructure(bytes), name);
  }

  get size(): Vec3 { return this.s.size; }
  get canUndo() { return this.undoStack.length > 0; }
  get canRedo() { return this.redoStack.length > 0; }
  get undoLabel() { return this.undoStack.at(-1)?.label; }
  get redoLabel() { return this.redoStack.at(-1)?.label; }

  private reindex() {
    this.keys.clear();
    this.s.palette.forEach((b, i) => { const k = blockKey(b); if (!this.keys.has(k)) this.keys.set(k, i); });
  }

  /** The palette index for a block state, adding it when it is new. */
  paletteIndex(b: BBlock): number {
    const clean: BBlock = { name: b.name, states: { ...(b.states ?? {}) } };
    const k = blockKey(clean);
    let i = this.keys.get(k);
    if (i === undefined) { i = this.s.palette.length; this.s.palette.push(clean); this.keys.set(k, i); }
    return i;
  }

  inside(x: number, y: number, z: number) {
    const [a, b, c] = this.s.size;
    return x >= 0 && y >= 0 && z >= 0 && x < a && y < b && z < c;
  }

  /** The block in a cell (layer 0 by default), or null for structure void or outside. */
  get(x: number, y: number, z: number, layer = 0): BBlock | null {
    if (!this.inside(x, y, z)) return null;
    const p = this.s.layers[layer][indexOf(this.s.size, x, y, z)];
    return p >= 0 ? this.s.palette[p] : null;
  }

  begin(label: string) { return new Batch(this, label); }

  /** Finish an edit: keep it for undo and tell the view. */
  commit(b: Batch): number {
    if (!b.count) return 0;
    this.undoStack.push(b.toStep());
    this.trimUndo();
    this.redoStack = [];
    this.version++;
    this.onChange?.(b.box!);
    return b.count;
  }

  // ---------- edits ----------

  /** Put a block in a cell. Layer 1 is cleared unless `keepWater` and the cell held water there. */
  place(x: number, y: number, z: number, block: BBlock, label = 'Place'): boolean {
    if (!this.inside(x, y, z)) return false;
    const b = this.begin(label);
    b.set(x, y, z, this.paletteIndex(block), -1);
    return this.commit(b) > 0;
  }

  /** Empty a cell: air (clears the world's block when loaded) or structure void (keeps it). */
  erase(x: number, y: number, z: number, toVoid = false, label = 'Erase'): boolean {
    if (!this.inside(x, y, z)) return false;
    const b = this.begin(label);
    b.set(x, y, z, toVoid ? -1 : this.paletteIndex(AIR), -1);
    return this.commit(b) > 0;
  }

  /** Fill a box with a block, with air, or (null) with structure void. */
  fill(box: Box, block: BBlock | null, label = 'Fill'): number {
    const [x0, y0, z0, x1, y1, z1] = this.clampBox(box);
    const p = block ? this.paletteIndex(block) : -1;
    const b = this.begin(label);
    for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) for (let z = z0; z <= z1; z++) b.set(x, y, z, p, -1);
    return this.commit(b);
  }

  /** Fill only the shell of a box: all six sides (`hollow`), or the four upright sides (`walls`). */
  fillShell(box: Box, block: BBlock | null, kind: 'hollow' | 'walls', label = kind === 'hollow' ? 'Hollow box' : 'Walls'): number {
    const [x0, y0, z0, x1, y1, z1] = this.clampBox(box);
    const p = block ? this.paletteIndex(block) : -1;
    const b = this.begin(label);
    for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) for (let z = z0; z <= z1; z++) {
      const side = x === x0 || x === x1 || z === z0 || z === z1;
      if (side || (kind === 'hollow' && (y === y0 || y === y1))) b.set(x, y, z, p, -1);
    }
    return this.commit(b);
  }

  /** Copy the blocks in a box (both layers and block entity data). */
  copy(box: Box): Clip {
    const [x0, y0, z0, x1, y1, z1] = this.clampBox(box);
    const size: Vec3 = [x1 - x0 + 1, y1 - y0 + 1, z1 - z0 + 1];
    const n = size[0] * size[1] * size[2];
    const l0 = new Int32Array(n).fill(-1), l1 = new Int32Array(n).fill(-1);
    const palette: BBlock[] = [], at = new Map<number, number>();
    const pal = (p: number) => {
      if (p < 0) return -1;
      let q = at.get(p);
      if (q === undefined) { q = palette.length; palette.push(this.s.palette[p]); at.set(p, q); }
      return q;
    };
    const data = new Map<number, Comp>();
    for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) for (let z = z0; z <= z1; z++) {
      const i = indexOf(this.s.size, x, y, z), j = indexOf(size, x - x0, y - y0, z - z0);
      l0[j] = pal(this.s.layers[0][i]); l1[j] = pal(this.s.layers[1][i]);
      const d = this.s.blockPositionData[String(i)];
      if (d) data.set(j, d);
    }
    return { size, palette, layers: [l0, l1], data };
  }

  /** Put a copied piece with its low corner at x, y, z. Air in the piece is left out unless `withAir`;
   *  structure void always is. Parts that fall outside the structure are left out. Returns the cells changed
   *  and how many fell outside. */
  paste(c: Clip, at: Vec3, withAir = false, label = 'Paste'): { changed: number; outside: number } {
    const b = this.begin(label);
    const map = c.palette.map(bl => this.paletteIndex(bl));
    let outside = 0;
    const [cx, cy, cz] = c.size;
    for (let x = 0; x < cx; x++) for (let y = 0; y < cy; y++) for (let z = 0; z < cz; z++) {
      const j = indexOf(c.size, x, y, z);
      const p = c.layers[0][j];
      if (p < 0 || (!withAir && isAir(c.palette[p]))) continue;
      const tx = at[0] + x, ty = at[1] + y, tz = at[2] + z;
      if (!this.inside(tx, ty, tz)) { outside++; continue; }
      const w = c.layers[1][j];
      b.set(tx, ty, tz, map[p], w >= 0 ? map[w] : -1);
      const d = c.data.get(j);
      if (d) b.setData(tx, ty, tz, d);
    }
    return { changed: this.commit(b), outside };
  }

  /** Blocks needed to build the box (or the whole structure), by name, most first. Counts items, not halves:
   * the top half of a door or tall plant and the head of a bed are left out, and so are air, water and lava. */
  materials(box?: Box): [string, number][] {
    const [x0, y0, z0, x1, y1, z1] = box ? this.clampBox(box) : [0, 0, 0, this.s.size[0] - 1, this.s.size[1] - 1, this.s.size[2] - 1];
    const per = new Map<number, number>();
    for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) for (let z = z0; z <= z1; z++) {
      const p = this.s.layers[0][indexOf(this.s.size, x, y, z)];
      if (p >= 0) per.set(p, (per.get(p) ?? 0) + 1);
    }
    const out = new Map<string, number>();
    for (const [p, c] of per) {
      const b = this.s.palette[p];
      const st = b.states ?? {};
      if (isAir(b) || /^minecraft:(flowing_)?(water|lava)$/.test(b.name)) continue;
      if (st.upper_block_bit === true || st.upper_block_bit === 1 || st.head_piece_bit === true || st.head_piece_bit === 1) continue;
      out.set(b.name, (out.get(b.name) ?? 0) + c);
    }
    return [...out].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  }

  /** The first cell holding a block with this name (bottom up), or null. */
  firstOf(name: string): Vec3 | null {
    const [sx, sy, sz] = this.s.size;
    for (let y = 0; y < sy; y++) for (let x = 0; x < sx; x++) for (let z = 0; z < sz; z++) {
      const p = this.s.layers[0][indexOf(this.s.size, x, y, z)];
      if (p >= 0 && this.s.palette[p].name === name) return [x, y, z];
    }
    return null;
  }

  /** Replace matching blocks inside a box. `keepStates` carries over states both blocks have (turn stairs into other stairs). */
  replace(box: Box, match: ReplaceMatch, block: BBlock | null, keepStates = true, label = 'Replace'): number {
    const [x0, y0, z0, x1, y1, z1] = this.clampBox(box);
    const s = this.s;
    // which palette entries match, and what each turns into
    const into = new Map<number, number>();
    const wantKey = match.states ? blockKey({ name: match.name, states: match.states }) : null;
    s.palette.forEach((p, i) => {
      if (p.name !== match.name) return;
      if (wantKey && blockKey(p) !== wantKey) return;
      if (!block) { into.set(i, -1); return; }
      let states = { ...(block.states ?? {}) };
      if (keepStates) for (const k of Object.keys(states)) if (k in (p.states ?? {})) states[k] = p.states[k];
      into.set(i, this.paletteIndex({ name: block.name, states }));
    });
    if (!into.size) return 0;
    const b = this.begin(label);
    for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) for (let z = z0; z <= z1; z++) {
      const v = s.layers[0][indexOf(s.size, x, y, z)];
      const n = into.get(v);
      if (n !== undefined) b.set(x, y, z, n, -1);
    }
    return this.commit(b);
  }

  /** Change the size. Blocks keep their place from the corner at 0,0,0; what falls outside is cut off. */
  resize(size: Vec3): boolean {
    const ns = clampSize(size);
    const os = this.s.size;
    if (ns[0] === os[0] && ns[1] === os[1] && ns[2] === os[2]) return false;
    const before = this.s;
    const after = emptyMcStructure(ns);
    after.formatVersion = before.formatVersion; after.compressed = before.compressed;
    after.origin = [...before.origin] as Vec3;
    after.palette = before.palette.map(b => ({ name: b.name, states: { ...b.states } }));
    after.entities = before.entities;
    const mx = Math.min(os[0], ns[0]), my = Math.min(os[1], ns[1]), mz = Math.min(os[2], ns[2]);
    for (let x = 0; x < mx; x++) for (let y = 0; y < my; y++) for (let z = 0; z < mz; z++) {
      const i = indexOf(os, x, y, z), j = indexOf(ns, x, y, z);
      after.layers[0][j] = before.layers[0][i];
      after.layers[1][j] = before.layers[1][i];
      const d = before.blockPositionData[String(i)];
      if (d) after.blockPositionData[String(j)] = d;
    }
    const e = new Int32Array(0);
    this.undoStack.push({ label: 'Resize', idx: e, old0: e, old1: e, new0: e, new1: e, bpd: new Map(), box: null, before, after });
    this.trimUndo();
    this.redoStack = [];
    this.swap(after);
    return true;
  }

  private swap(s: McStructure) {
    this.s = s;
    this.reindex();
    this.version++;
    this.onChange?.('all');
  }

  undo(): string | undefined { return this.travel(this.undoStack, this.redoStack, true); }
  redo(): string | undefined { return this.travel(this.redoStack, this.undoStack, false); }

  private travel(from: Step[], to: Step[], back: boolean): string | undefined {
    const st = from.pop();
    if (!st) return undefined;
    to.push(st);
    if (st.before && st.after) { this.swap(back ? st.before : st.after); return st.label; }
    const s = this.s;
    const v0 = back ? st.old0 : st.new0, v1 = back ? st.old1 : st.new1;
    for (let k = 0; k < st.idx.length; k++) {
      const i = st.idx[k];
      s.layers[0][i] = v0[k]; s.layers[1][i] = v1[k];
    }
    if (back) {
      if (st.added) for (const i of st.added.keys()) delete s.blockPositionData[String(i)];
      for (const [i, d] of st.bpd) s.blockPositionData[String(i)] = d;
    } else {
      for (const i of st.bpd.keys()) delete s.blockPositionData[String(i)];
      if (st.added) for (const [i, d] of st.added) s.blockPositionData[String(i)] = d;
    }
    this.version++;
    this.onChange?.(st.box ?? 'all');
    return st.label;
  }

  clampBox(b: Box): Box {
    const [sx, sy, sz] = this.s.size;
    const c = (v: number, m: number) => Math.max(0, Math.min(m - 1, v));
    return [c(Math.min(b[0], b[3]), sx), c(Math.min(b[1], b[4]), sy), c(Math.min(b[2], b[5]), sz),
      c(Math.max(b[0], b[3]), sx), c(Math.max(b[1], b[4]), sy), c(Math.max(b[2], b[5]), sz)];
  }

  // ---------- reading the whole structure ----------

  /** How many cells hold a real block (not void, not air), and how many different blocks there are. */
  stats(): { blocks: number; kinds: number } {
    const l = this.s.layers[0], used = new Set<number>();
    let blocks = 0;
    for (let i = 0; i < l.length; i++) {
      const p = l[i];
      if (p < 0) continue;
      if (!isAir(this.s.palette[p])) { blocks++; used.add(p); }
    }
    return { blocks, kinds: used.size };
  }

  /** Count of each block name in a box, most first (for the replace menu). */
  namesIn(box: Box): [string, number][] {
    const [x0, y0, z0, x1, y1, z1] = this.clampBox(box);
    const counts = new Map<string, number>();
    for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) for (let z = z0; z <= z1; z++) {
      const p = this.s.layers[0][indexOf(this.s.size, x, y, z)];
      if (p < 0) continue;
      const n = this.s.palette[p].name;
      counts.set(n, (counts.get(n) ?? 0) + 1);
    }
    return [...counts].sort((a, b) => b[1] - a[1]);
  }

  /** Count of each exact block state in a box, most first. */
  statesIn(box: Box): [BBlock, number][] {
    const [x0, y0, z0, x1, y1, z1] = this.clampBox(box);
    const counts = new Map<number, number>();
    for (let x = x0; x <= x1; x++) for (let y = y0; y <= y1; y++) for (let z = z0; z <= z1; z++) {
      const p = this.s.layers[0][indexOf(this.s.size, x, y, z)];
      if (p >= 0) counts.set(p, (counts.get(p) ?? 0) + 1);
    }
    // equal states can sit at two palette indices in files made by other tools: merge them
    const merged = new Map<string, [BBlock, number]>();
    for (const [p, c] of counts) {
      const b = this.s.palette[p], k = blockKey(b);
      const m = merged.get(k);
      if (m) m[1] += c; else merged.set(k, [b, c]);
    }
    return [...merged.values()].sort((a, b) => b[1] - a[1]);
  }

  /** Save as .mcstructure (version 1). Unused palette entries are dropped; block entities and entities are kept. */
  toBytes(): Uint8Array {
    const s = this.s;
    const remap = new Map<number, number>();
    const palette: BBlock[] = [];
    const map = (p: number) => {
      if (p < 0) return -1;
      let q = remap.get(p);
      if (q === undefined) { q = palette.length; palette.push(s.palette[p]); remap.set(p, q); }
      return q;
    };
    const l0 = new Int32Array(s.layers[0].length), l1 = new Int32Array(s.layers[1].length);
    for (let i = 0; i < l0.length; i++) { l0[i] = map(s.layers[0][i]); l1[i] = map(s.layers[1][i]); }
    // keep block entity data only where a block still stands
    const bpd: Record<string, Comp> = {};
    for (const [k, v] of Object.entries(s.blockPositionData)) if (l0[Number(k)] >= 0) bpd[k] = v;
    return writeMcstructure({ size: s.size, layers: [l0, l1], palette, blockPositionData: bpd, entities: s.entities, origin: s.origin });
  }
}

export function clampSize(s: ArrayLike<number>): Vec3 {
  return [0, 1, 2].map(i => Math.max(1, Math.min(MAX_SIZE[i], Math.round(Number(s[i]) || 1)))) as Vec3;
}

export { indexOf, posOf };
