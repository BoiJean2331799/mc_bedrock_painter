// Java block states <-> Bedrock block states (GeyserMC table), shared by the converter and the editor.
import { DATA } from './data.ts';

export type JProps = Record<string, string>;
export type BStates = Record<string, string | number | boolean>;
export interface JBlock { name: string; props: JProps }
export interface BBlock { name: string; states: BStates }

const blocksData = DATA.blocks;
export const JAVA_VERSION: string = blocksData.javaVersion;
export const JAVA_DATA_VERSION: number = blocksData.javaDataVersion;
export const BEDROCK_VERSION: string = blocksData.bedrockVersion;
export const BEDROCK_BLOCK_VERSION: number = blocksData.bedrockBlockVersion;
export const JAVA_DEFAULTS: Record<string, JProps> = blocksData.defaults;

type Row = [string, JProps | 0, string, BStates | 0];
const rows: Row[] = blocksData.rows;

const sortObj = <T extends Record<string, any>>(o: T): string =>
  Object.keys(o).sort().map(k => `${k}=${o[k]}`).join(',');
export const javaKey = (name: string, props: JProps) => `${name}[${sortObj(props)}]`;
export const bedrockKey = (name: string, states: BStates) => `${name}[${sortObj(states)}]`;

const javaIndex = new Map<string, number>();
const bedrockIndex = new Map<string, number[]>();
const bedrockByName = new Map<string, number[]>();
const javaPropKeys = new Map<string, string[]>();
rows.forEach((r, i) => {
  const [jn, jp, bn, bs] = r;
  javaIndex.set(javaKey(jn, jp || {}), i);
  if (!javaPropKeys.has(jn)) javaPropKeys.set(jn, Object.keys(jp || {}));
  const bk = bedrockKey(bn, bs || {});
  (bedrockIndex.get(bk) ?? bedrockIndex.set(bk, []).get(bk)!).push(i);
  (bedrockByName.get(bn) ?? bedrockByName.set(bn, []).get(bn)!).push(i);
});

export const isJavaBlock = (name: string) => javaPropKeys.has(name);
export const javaHasProp = (name: string, prop: string) => javaPropKeys.get(name)?.includes(prop) ?? false;
export const rowJava = (i: number): JBlock => ({ name: rows[i][0], props: { ...(rows[i][1] || {}) } });
export const rowBedrock = (i: number): BBlock => ({ name: rows[i][2], states: { ...(rows[i][3] || {}) } });

/** Java state -> Bedrock state. Missing properties are filled from Java defaults. */
export function javaToBedrock(name: string, props: JProps): BBlock | undefined {
  const defs = JAVA_DEFAULTS[name];
  if (!defs) return undefined;
  const full: JProps = { ...defs };
  for (const [k, v] of Object.entries(props)) if (k in defs) full[k] = String(v);
  const i = javaIndex.get(javaKey(name, full));
  return i === undefined ? undefined : rowBedrock(i);
}

/**
 * Bedrock state -> all Java states that map to it.
 * If the exact state isn't in the table (an older Bedrock version, extra states),
 * the closest states of the same block are returned instead and `exact` is false.
 */
export function bedrockCandidates(name: string, states: BStates): { rows: number[]; exact: boolean } {
  const exact = bedrockIndex.get(bedrockKey(name, states));
  if (exact) return { rows: exact, exact: true };
  const same = bedrockByName.get(name);
  if (!same) return { rows: [], exact: false };
  let best: number[] = [], bestScore = -1;
  for (const i of same) {
    const s = rows[i][3] || {};
    let score = 0;
    for (const [k, v] of Object.entries(s)) if (states[k] === v) score += 2; else if (!(k in states)) score += 1;
    if (score > bestScore) { bestScore = score; best = [i]; } else if (score === bestScore) best.push(i);
  }
  return { rows: best, exact: false };
}

/** Pick the most natural Java state among candidates (name match, not waterlogged, defaults). */
export function pickJava(cands: number[], bedrockName: string): JBlock {
  const short = bedrockName.replace(/^minecraft:/, '');
  let best = cands[0], bestScore = -Infinity;
  for (const i of cands) {
    const [jn, jp] = rows[i];
    const props = jp || {};
    const defs = JAVA_DEFAULTS[jn] ?? {};
    let score = 0;
    if (jn === 'minecraft:' + short) score += 100;
    if (props.waterlogged === 'true') score -= 50;
    for (const [k, v] of Object.entries(props)) if (defs[k] === v) score += 1;
    if (props.distance) score -= Number(props.distance); // leaves: keep them from decaying
    if (score > bestScore) { bestScore = score; best = i; }
  }
  return rowJava(best);
}

/** Among candidates, the Java state with this name and the given properties (others may differ). */
export function findJava(cands: number[], name: string, want: JProps): JBlock | undefined {
  let best: number | undefined, bestScore = -1;
  for (const i of cands) {
    if (rows[i][0] !== name) continue;
    const p = rows[i][1] || {};
    let score = 0;
    for (const [k, v] of Object.entries(want)) if (p[k] === v) score++;
    if (p.waterlogged === 'false') score += 0.5;
    if (score > bestScore) { bestScore = score; best = i; }
  }
  return best === undefined ? undefined : rowJava(best);
}

