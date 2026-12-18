// Upgrades block states from older Bedrock versions to the version the tables use, with the
// schemas from pmmp/BedrockBlockUpgradeSchema (CC0). Follows PocketMine-MP's BlockStateUpgrader.
import { DATA } from './data.ts';

type Val = { int?: number; string?: string; byte?: number };
type Typed = { type: 'int' | 'string' | 'byte'; value: number | string };
type States = Record<string, Typed>;
interface Flatten { prefix: string; flattenedProperty: string; suffix: string; flattenedValueRemaps?: Record<string, string> }
interface Schema {
  maxVersionMajor: number; maxVersionMinor: number; maxVersionPatch: number; maxVersionRevision: number;
  renamedIds?: Record<string, string>;
  renamedProperties?: Record<string, Record<string, string>>;
  addedProperties?: Record<string, Record<string, Val>>;
  removedProperties?: Record<string, string[]>;
  remappedPropertyValues?: Record<string, Record<string, string>>;
  remappedPropertyValuesIndex?: Record<string, { old: Val; new: Val }[]>;
  flattenedProperties?: Record<string, Flatten>;
  remappedStates?: Record<string, { oldState: Record<string, Val> | null; newName?: string; newFlattenedName?: Flatten;
    newState: Record<string, Val> | null; copiedState?: string[] }[]>;
}

const schemas: Schema[] = DATA.upgradeSchemas;
const version = (s: Schema) => ((s.maxVersionMajor << 24) | (s.maxVersionMinor << 16) | (s.maxVersionPatch << 8) | s.maxVersionRevision) >>> 0;
export const LATEST_SCHEMA_VERSION = Math.max(...schemas.map(version));

const fromVal = (v: Val): Typed =>
  v.int !== undefined ? { type: 'int', value: v.int } : v.byte !== undefined ? { type: 'byte', value: v.byte } : { type: 'string', value: v.string ?? '' };
const same = (a: Typed | undefined, b: Val) => !!a && a.type === fromVal(b).type && a.value === fromVal(b).value;
const asString = (t: Typed) => String(t.value);

function flatten(rule: Flatten, states: States): [string, States] {
  const v = states[rule.flattenedProperty];
  const out = { ...states };
  delete out[rule.flattenedProperty];
  const s = v ? asString(v) : '';
  return [rule.prefix + (rule.flattenedValueRemaps?.[s] ?? s) + rule.suffix, out];
}

function remapValue(schema: Schema, name: string, prop: string, value: Typed): Typed {
  const key = schema.remappedPropertyValues?.[name]?.[prop];
  if (!key) return value;
  for (const r of schema.remappedPropertyValuesIndex?.[key] ?? []) if (same(value, r.old)) return fromVal(r.new);
  return value;
}

function apply(schema: Schema, name: string, states: States): [string, States] {
  for (const r of schema.remappedStates?.[name] ?? []) {
    if (r.oldState && !Object.entries(r.oldState).every(([k, v]) => same(states[k], v))) continue;
    const newStates: States = {};
    for (const [k, v] of Object.entries(r.newState ?? {})) newStates[k] = fromVal(v);
    for (const k of r.copiedState ?? []) if (states[k]) newStates[k] = states[k];
    if (r.newName) return [r.newName, newStates];
    return flatten(r.newFlattenedName!, { ...newStates, [r.newFlattenedName!.flattenedProperty]: states[r.newFlattenedName!.flattenedProperty] });
  }
  let s: States = { ...states };
  for (const [k, v] of Object.entries(schema.addedProperties?.[name] ?? {})) if (!(k in s)) s[k] = fromVal(v);
  for (const k of schema.removedProperties?.[name] ?? []) delete s[k];
  const renamed = schema.renamedProperties?.[name] ?? {};
  for (const [oldK, newK] of Object.entries(renamed)) {
    if (!(oldK in s)) continue;
    const v = remapValue(schema, name, oldK, s[oldK]);
    delete s[oldK];
    s[newK] = v;
  }
  for (const prop of Object.keys(schema.remappedPropertyValues?.[name] ?? {})) {
    if (prop in renamed || !(prop in s)) continue;
    s[prop] = remapValue(schema, name, prop, s[prop]);
  }
  let newName = schema.renamedIds?.[name];
  if (!newName && schema.flattenedProperties?.[name]) [newName, s] = flatten(schema.flattenedProperties[name], s);
  return [newName ?? name, s];
}

/**
 * Upgrade a Bedrock block state saved by game version `blockVersion`.
 * States use the converter's plain form: booleans for bytes, numbers for ints.
 */
export function upgradeBedrockState(name: string, states: Record<string, any>, blockVersion: number,
  byteKeys: Set<string>): { name: string; states: Record<string, any>; changed: boolean } {
  let typed: States = {};
  for (const [k, v] of Object.entries(states)) {
    typed[k] = typeof v === 'boolean' || byteKeys.has(k) ? { type: 'byte', value: Number(v) }
      : typeof v === 'number' ? { type: 'int', value: v } : { type: 'string', value: String(v) };
  }
  let n = name;
  const from = blockVersion >>> 0;
  let changed = false;
  for (const schema of schemas) {
    // Mojang don't always bump the version, so a schema for the same version still applies.
    if (from > version(schema)) continue;
    const [nn, ns] = apply(schema, n, typed);
    if (nn !== n || JSON.stringify(ns) !== JSON.stringify(typed)) changed = true;
    n = nn; typed = ns;
  }
  const out: Record<string, any> = {};
  for (const [k, t] of Object.entries(typed)) out[k] = t.type === 'byte' ? Number(t.value) !== 0 : t.value;
  return { name: n, states: out, changed };
}
