// NBT for both editions: typed tag builders, plus reading and writing Java (big-endian, gzip)
// and Bedrock (little-endian, raw or zlib) NBT. Runs in Node and in the browser.
import { gzipSync, gunzipSync, zlibSync, unzlibSync, inflateSync } from 'fflate';
import { parseNbt, writeNbt, simplifyNbt } from './nbt-codec.ts';

export { parseNbt, writeNbt, simplifyNbt };
export type Tag = { type: string; value: any };
export type Comp = Record<string, Tag>;

export const T = {
  byte: (v: number | boolean): Tag => ({ type: 'byte', value: typeof v === 'boolean' ? (v ? 1 : 0) : v }),
  short: (v: number): Tag => ({ type: 'short', value: v }),
  int: (v: number): Tag => ({ type: 'int', value: v | 0 }),
  float: (v: number): Tag => ({ type: 'float', value: v }),
  double: (v: number): Tag => ({ type: 'double', value: v }),
  string: (v: string): Tag => ({ type: 'string', value: v }),
  comp: (v: Comp): Tag => ({ type: 'compound', value: v }),
  /** list of primitive tags of one type, e.g. list('int', [1,2,3]) */
  list: (type: string, values: any[]): Tag => ({ type: 'list', value: { type, value: values } }),
  /** list of compounds: pass the compounds' inner objects */
  comps: (values: Comp[]): Tag => ({ type: 'list', value: { type: 'compound', value: values } }),
  intArray: (v: ArrayLike<number>): Tag => ({ type: 'intArray', value: v }),
};

/** Drop undefined entries so builders can use optional fields. */
export const clean = (c: Record<string, Tag | undefined>): Comp =>
  Object.fromEntries(Object.entries(c).filter(([, v]) => v !== undefined)) as Comp;

/** Typed tags -> plain values (same result as prismarine-nbt's simplify). */
export const simplify = (t: any) => simplifyNbt(t);

const isGzip = (b: Uint8Array) => b[0] === 0x1f && b[1] === 0x8b;

/** Java NBT: big-endian, gzipped or not. */
export function parseJavaNbt(buf: Uint8Array): { type: 'compound'; name: string; value: Comp } {
  return parseNbt(isGzip(buf) ? gunzipSync(buf) : buf, false);
}
/** Java NBT, gzipped the way the game saves structure files. */
export function writeJavaNbt(value: Comp): Uint8Array {
  return gzipSync(writeNbt({ type: 'compound', name: '', value }, false));
}
/** Bedrock NBT: little-endian, no header. */
export function parseBedrockNbt(buf: Uint8Array): { type: 'compound'; name: string; value: Comp } {
  return parseNbt(buf, true);
}
export function writeBedrockNbt(value: Comp): Uint8Array {
  return writeNbt({ type: 'compound', name: '', value }, true);
}
/** Undo zlib (or raw deflate, which some tools write instead). */
export function unzlib(bytes: Uint8Array): Uint8Array {
  try { return unzlibSync(bytes); } catch { return inflateSync(bytes); }
}
export const zlib = (bytes: Uint8Array): Uint8Array => zlibSync(bytes);
/** Parse a nested little-endian NBT blob (the compressed structure of a version 2 .mcstructure). */
export function parseBedrockBlob(bytes: Uint8Array): any {
  return parseNbt(unzlib(bytes), true);
}
