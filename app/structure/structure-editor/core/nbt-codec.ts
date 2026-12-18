// A small NBT reader and writer that runs in Node and in the browser.
// Tags use the same shape as prismarine-nbt: { type, value }, longs as [high, low].
const TYPES = ['end', 'byte', 'short', 'int', 'long', 'float', 'double', 'byteArray', 'string', 'list', 'compound', 'intArray', 'longArray'];
const ID: Record<string, number> = Object.fromEntries(TYPES.map((t, i) => [t, i]));
const enc = new TextEncoder();
const dec = new TextDecoder();

export function parseNbt(bytes: Uint8Array, little: boolean): { type: 'compound'; name: string; value: any } {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let o = 0;
  const str = () => { const n = dv.getUint16(o, little); o += 2; const s = dec.decode(bytes.subarray(o, o + n)); o += n; return s; };
  const read = (t: number): any => {
    switch (t) {
      case 1: return dv.getInt8(o++);
      case 2: { const v = dv.getInt16(o, little); o += 2; return v; }
      case 3: { const v = dv.getInt32(o, little); o += 4; return v; }
      case 4: { const a = dv.getInt32(o, little), b = dv.getInt32(o + 4, little); o += 8; return little ? [b, a] : [a, b]; }
      case 5: { const v = dv.getFloat32(o, little); o += 4; return v; }
      case 6: { const v = dv.getFloat64(o, little); o += 8; return v; }
      case 7: { const n = read(3); const a: number[] = []; for (let i = 0; i < n; i++) a.push(dv.getInt8(o++)); return a; }
      case 8: return str();
      case 9: {
        const et = dv.getUint8(o++); const n = read(3); const a: any[] = [];
        for (let i = 0; i < n; i++) a.push(read(et));
        return { type: TYPES[et], value: a };
      }
      case 10: {
        const v: Record<string, any> = {};
        for (;;) { const ct = dv.getUint8(o++); if (ct === 0) break; const name = str(); v[name] = { type: TYPES[ct], value: read(ct) }; }
        return v;
      }
      case 11: { const n = read(3); const a: number[] = []; for (let i = 0; i < n; i++) a.push(read(3)); return a; }
      case 12: { const n = read(3); const a: any[] = []; for (let i = 0; i < n; i++) a.push(read(4)); return a; }
    }
    throw new Error(`Unknown NBT tag type ${t} at byte ${o}`);
  };
  const t = dv.getUint8(o++);
  if (t !== 10) throw new Error('This file does not start with an NBT compound');
  const name = str();
  return { type: 'compound', name, value: read(10) };
}

export function writeNbt(root: { type: string; name?: string; value: any }, little: boolean): Uint8Array {
  let buf = new Uint8Array(1 << 16), dv = new DataView(buf.buffer), o = 0;
  const need = (n: number) => {
    if (o + n <= buf.length) return;
    let len = buf.length * 2; while (len < o + n) len *= 2;
    const nb = new Uint8Array(len); nb.set(buf); buf = nb; dv = new DataView(buf.buffer);
  };
  const u8 = (v: number) => { need(1); dv.setUint8(o++, v); };
  const i32 = (v: number) => { need(4); dv.setInt32(o, v, little); o += 4; };
  const str = (s: string) => { const b = enc.encode(s); need(2 + b.length); dv.setUint16(o, b.length, little); o += 2; buf.set(b, o); o += b.length; };
  const write = (t: number, v: any) => {
    switch (t) {
      case 1: need(1); dv.setInt8(o++, v); return;
      case 2: need(2); dv.setInt16(o, v, little); o += 2; return;
      case 3: i32(v); return;
      case 4: { const [hi, lo] = Array.isArray(v) ? v : [Math.floor(Number(v) / 2 ** 32), Number(v) | 0]; if (little) { i32(lo); i32(hi); } else { i32(hi); i32(lo); } return; }
      case 5: need(4); dv.setFloat32(o, v, little); o += 4; return;
      case 6: need(8); dv.setFloat64(o, v, little); o += 8; return;
      case 7: i32(v.length); need(v.length); for (const b of v) dv.setInt8(o++, b); return;
      case 8: str(v); return;
      case 9: {
        const et = ID[v.type] ?? 0;
        u8(et); i32(v.value.length);
        for (const e of v.value) write(et, e);
        return;
      }
      case 10:
        for (const [k, tag] of Object.entries<any>(v)) {
          if (!tag) continue;
          const ct = ID[tag.type]; u8(ct); str(k); write(ct, tag.value);
        }
        u8(0); return;
      case 11: i32(v.length); for (const x of v) i32(x); return;
      case 12: i32(v.length); for (const x of v) write(4, x); return;
    }
    throw new Error(`Can't write NBT tag type ${t}`);
  };
  u8(10); str(root.name ?? ''); write(10, root.value);
  return buf.slice(0, o);
}

/** Turn typed tags into plain values (same result as prismarine-nbt's simplify). */
export function simplifyNbt(data: { type: string; value: any }): any {
  const tr = (value: any, type: string): any => {
    if (type === 'compound') { const r: any = {}; for (const k in value) r[k] = simplifyNbt(value[k]); return r; }
    if (type === 'list') return value.value.map((v: any) => tr(v, value.type));
    return value;
  };
  return tr(data.value, data.type);
}
