// The list of blocks the editor offers, with each block's states and the values they can take.
//
// The real list comes from the game itself: the "Dump the Bedrock block list" add-on writes it to a
// server log (format "blockdump-1"). Until that arrives, a stand-in list is built from the block
// mapping table the core already ships (GeyserMC's Java <-> Bedrock table), which covers every
// vanilla block that also exists in Java. Both end up in the same shape, so the editor doesn't care
// which one it has.
import type { BBlock, BStates } from '../../core/index.ts';

export type StateValue = string | number | boolean;

export interface BlockInfo {
  /** full id, e.g. "minecraft:oak_stairs" */
  id: string;
  /** default states */
  states: BStates;
  /** possible values for each state */
  values: Record<string, StateValue[]>;
  tags?: string[];
  waterloggable?: boolean;
  /** words to show and search: "Oak Stairs" */
  label: string;
}

/** The JSON the block dump add-on produces (after parse_blockdump / parseBlockDumpLog). */
export interface BlockDump {
  format: string;
  madeAt?: string;
  blockCount?: number;
  stateTypes: Record<string, StateValue[]>;
  blocks: Record<string, { states?: BStates; values?: Record<string, StateValue[]>; tags?: string[]; waterloggable?: boolean; error?: string; name?: string }>;
}

export function labelOf(id: string): string {
  const bare = id.replace(/^minecraft:/, '');
  const words = bare.replace(/[_.]+/g, ' ').trim();
  const pretty = words.replace(/\b\w/g, c => c.toUpperCase());
  return id.startsWith('minecraft:') || !id.includes(':') ? pretty : `${pretty} (${id.split(':')[0]})`;
}

function sortValues(v: StateValue[]): StateValue[] {
  return [...new Set(v)].sort((a, b) =>
    typeof a === 'number' && typeof b === 'number' ? a - b :
    typeof a === 'boolean' && typeof b === 'boolean' ? Number(a) - Number(b) : String(a).localeCompare(String(b)));
}

export class BlockTable {
  readonly byId = new Map<string, BlockInfo>();
  readonly list: BlockInfo[];

  readonly source: 'game' | 'placeholder';
  readonly note: string;

  constructor(blocks: BlockInfo[], source: 'game' | 'placeholder', note = '') {
    this.source = source; this.note = note;
    this.list = blocks.slice().sort((a, b) => a.id.localeCompare(b.id));
    for (const b of this.list) this.byId.set(b.id, b);
  }

  get size() { return this.list.length; }
  get(id: string) { return this.byId.get(id); }

  /** The block dump from the game. */
  static fromDump(d: BlockDump): BlockTable {
    if (!d || typeof d !== 'object' || !d.blocks || !d.stateTypes) throw new Error('This is not a block list from the block dump add-on.');
    const out: BlockInfo[] = [];
    for (const [id, e] of Object.entries(d.blocks)) {
      if (e.error) continue;
      const states = e.states ?? {};
      const values: Record<string, StateValue[]> = {};
      for (const k of Object.keys(states)) values[k] = sortValues(e.values?.[k] ?? d.stateTypes[k] ?? [states[k]]);
      out.push({ id, states, values, tags: e.tags, waterloggable: e.waterloggable, label: labelOf(id) });
    }
    return new BlockTable(out, 'game', d.madeAt ? `from the game, ${d.madeAt.slice(0, 10)}` : 'from the game');
  }

  /**
   * Stand-in list from the core's mapping table. `rows` are [javaName, javaProps, bedrockName, bedrockStates];
   * `javaToBedrock` gives each Java block's default as a Bedrock state, which becomes the default here.
   */
  static fromMappingRows(rows: [string, unknown, string, BStates | 0][], javaDefaults: (javaName: string) => BBlock | undefined): BlockTable {
    const groups = new Map<string, { values: Map<string, StateValue[]>; first: BStates; def?: BStates; javaNames: Set<string> }>();
    for (const [jn, , bn, bs] of rows) {
      let g = groups.get(bn);
      if (!g) { g = { values: new Map(), first: { ...(bs || {}) }, javaNames: new Set() }; groups.set(bn, g); }
      g.javaNames.add(jn);
      for (const [k, v] of Object.entries(bs || {})) (g.values.get(k) ?? g.values.set(k, []).get(k)!).push(v);
    }
    for (const [bn, g] of groups) {
      for (const jn of g.javaNames) {
        const d = javaDefaults(jn);
        if (d && d.name === bn) { g.def = d.states; break; }
      }
    }
    const out: BlockInfo[] = [];
    for (const [id, g] of groups) {
      const states: BStates = { ...(g.def ?? g.first) };
      const values: Record<string, StateValue[]> = {};
      for (const [k, v] of g.values) values[k] = sortValues(v);
      for (const k of Object.keys(states)) if (!values[k]) values[k] = [states[k]];
      out.push({ id, states, values, label: labelOf(id) });
    }
    // Bedrock-only blocks that have no Java twin, so the mapping table can't know them
    for (const id of ['minecraft:allow', 'minecraft:deny', 'minecraft:structure_void']) {
      if (!groups.has(id)) out.push({ id, states: {}, values: {}, label: labelOf(id) });
    }
    return new BlockTable(out, 'placeholder', 'stand-in list until the game\'s own list arrives');
  }

  /** The block with its default states. */
  defaultState(id: string): BBlock {
    const b = this.byId.get(id);
    return { name: id, states: { ...(b?.states ?? {}) } };
  }

  /**
   * Search by name. Words can be in any order and partial: "stair oak", "polished deep", "lever".
   * Best matches first: exact name, then names starting with the text, then word starts, then anywhere.
   */
  search(query: string, limit = 60): BlockInfo[] {
    const q = query.trim().toLowerCase().replace(/^minecraft:/, '');
    if (!q) return this.list.filter(b => COMMON.has(b.id)).sort((a, b) => COMMON_ORDER.indexOf(a.id) - COMMON_ORDER.indexOf(b.id)).slice(0, limit);
    const whole = q.replace(/\s+/g, '_');
    const words = q.split(/[\s_:]+/).filter(Boolean);
    const scored: [number, BlockInfo][] = [];
    for (const b of this.list) {
      const bare = b.id.toLowerCase().replace(/^minecraft:/, '');
      const full = b.id.toLowerCase();
      let score = -1;
      if (bare === whole || full === q) score = 0;
      else if (bare.startsWith(whole)) score = 1;
      else if (bare.includes('_' + whole)) score = 2;
      else if (bare.includes(whole) || full.includes(q)) score = 3;
      else {
        const parts = bare.split('_');
        if (words.every(w => parts.some(p => p.startsWith(w)))) score = 4;
        else if (words.every(w => bare.includes(w))) score = 5;
        else if (b.tags?.some(t => t.toLowerCase().includes(whole))) score = 6;
      }
      if (score >= 0) scored.push([score * 1000 + bare.length, b]);
    }
    scored.sort((a, b) => a[0] - b[0] || a[1].id.localeCompare(b[1].id));
    return scored.slice(0, limit).map(s => s[1]);
  }

  /** Values to offer for one state of a block (the block's own list, or just the current value). */
  options(id: string, state: string, current?: StateValue): StateValue[] {
    const v = this.byId.get(id)?.values[state] ?? [];
    return current === undefined || v.some(x => x === current) ? v : [current, ...v];
  }
}

/** Shown when the search box is empty: everyday building blocks. */
const COMMON_ORDER = [
  'minecraft:stone', 'minecraft:cobblestone', 'minecraft:stone_bricks', 'minecraft:oak_planks', 'minecraft:spruce_planks',
  'minecraft:oak_log', 'minecraft:spruce_log', 'minecraft:dirt', 'minecraft:grass_block', 'minecraft:sand', 'minecraft:glass',
  'minecraft:oak_stairs', 'minecraft:stone_brick_stairs', 'minecraft:oak_slab', 'minecraft:oak_fence', 'minecraft:oak_door',
  'minecraft:torch', 'minecraft:lantern', 'minecraft:deepslate_bricks', 'minecraft:polished_andesite', 'minecraft:bricks',
  'minecraft:white_wool', 'minecraft:white_concrete', 'minecraft:quartz_block', 'minecraft:water', 'minecraft:oak_leaves',
  'minecraft:bookshelf', 'minecraft:chest', 'minecraft:crafting_table', 'minecraft:barrier', 'minecraft:structure_void',
];
const COMMON = new Set(COMMON_ORDER);

// ---------- reading the block dump straight from a server log ----------

function fnv(text: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) { h ^= text.charCodeAt(i); h = Math.imul(h, 0x01000193) >>> 0; }
  return h.toString(16).padStart(8, '0');
}

/**
 * Rebuilds the block dump JSON from a Bedrock server log (same rules as tools/parse_blockdump.mjs):
 * each chunk carries its length and checksum, so wrapped or mixed lines are put back together.
 */
export function parseBlockDumpLog(log: string): BlockDump {
  const lines = log.replace(/\r/g, '').split('\n');
  const chunks = new Map<number, string>();
  let head: { len: number; total: number; fnv: string } | null = null;
  let open: { i: number; len: number; fnv: string; text: string } | null = null;
  const logLine = /^\s*(\[\d{4}-\d\d-\d\d|NO LOG FILE|\d{4}-\d\d-\d\d )/;
  const close = () => {
    if (open && open.text.length === open.len && fnv(open.text) === open.fnv) chunks.set(open.i, open.text);
    open = null;
  };
  for (const raw of lines) {
    const b = raw.match(/BLOCKDUMP BEGIN blocks=(\d+) len=(\d+) chunks=(\d+) fnv=([0-9a-f]{8})/);
    if (b) { close(); head = { len: +b[2], total: +b[3], fnv: b[4] }; chunks.clear(); continue; }
    const m = raw.match(/BLOCKDUMP (\d+)\/(\d+) len=(\d+) fnv=([0-9a-f]{8}) :(.*)$/);
    if (m) {
      close();
      open = { i: +m[1], len: +m[3], fnv: m[4], text: m[5].trim() };
      if (open.text.length >= open.len) close();
      continue;
    }
    if (!open) continue;
    if (logLine.test(raw) || raw.includes('BLOCKDUMP')) { close(); continue; }
    const o = open as { text: string; len: number };
    o.text += raw.trim();
    if (o.text.length >= o.len) close();
  }
  close();
  if (!head) throw new Error("No 'BLOCKDUMP BEGIN' line in that log.");
  const h = head as { len: number; total: number; fnv: string };
  const missing: number[] = [];
  let text = '';
  for (let i = 1; i <= h.total; i++) { const c = chunks.get(i); if (c === undefined) missing.push(i); else text += c; }
  if (missing.length) throw new Error(`The log is missing ${missing.length} of ${h.total} parts of the block list (${missing.slice(0, 10).join(', ')}${missing.length > 10 ? '…' : ''}).`);
  if (text.length !== h.len || fnv(text) !== h.fnv) throw new Error("All parts were found, but together they don't match their checksum.");
  return JSON.parse(text);
}

/** A block list file: the dump JSON, or a server log that holds the dump. */
export function readBlockListFile(text: string): BlockTable {
  const t = text.trimStart();
  if (t.startsWith('{')) return BlockTable.fromDump(JSON.parse(t));
  return BlockTable.fromDump(parseBlockDumpLog(text));
}
