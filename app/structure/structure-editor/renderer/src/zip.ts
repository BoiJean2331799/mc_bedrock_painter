// Reads .zip, .mcpack and .mcaddon files (all plain zip files) without a library.
import { inflateRaw } from './inflate.ts';

export interface ZipEntry { path: string; size: number; read(): Promise<Uint8Array> }

/** Lists the files in a zip. Each file is only unpacked when read() is called. */
export function readZip(bytes: Uint8Array): ZipEntry[] {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  // The end record sits in the last 22 bytes plus an optional comment of up to 64 KB.
  let end = -1;
  for (let i = bytes.length - 22; i >= Math.max(0, bytes.length - 22 - 65535); i--) {
    if (dv.getUint32(i, true) === 0x06054b50) { end = i; break; }
  }
  if (end < 0) throw new Error('This is not a zip file (no end record)');
  let count = dv.getUint16(end + 10, true);
  let dirOffset = dv.getUint32(end + 16, true);
  // zip64: the real values are in the zip64 end record
  if (dirOffset === 0xffffffff || count === 0xffff) {
    const loc = end - 20;
    if (loc >= 0 && dv.getUint32(loc, true) === 0x07064b50) {
      const z = Number(dv.getBigUint64(loc + 8, true));
      count = Number(dv.getBigUint64(z + 32, true));
      dirOffset = Number(dv.getBigUint64(z + 48, true));
    }
  }
  const dec = new TextDecoder();
  const out: ZipEntry[] = [];
  let o = dirOffset;
  for (let i = 0; i < count; i++) {
    if (dv.getUint32(o, true) !== 0x02014b50) throw new Error('Zip file list is damaged');
    const method = dv.getUint16(o + 10, true);
    let csize = dv.getUint32(o + 20, true), usize = dv.getUint32(o + 24, true);
    const nameLen = dv.getUint16(o + 28, true), extraLen = dv.getUint16(o + 30, true), commentLen = dv.getUint16(o + 32, true);
    let local = dv.getUint32(o + 42, true);
    const path = dec.decode(bytes.subarray(o + 46, o + 46 + nameLen)).replace(/\\/g, '/');
    // zip64 sizes and offset live in the extra field
    let e = o + 46 + nameLen;
    const eEnd = e + extraLen;
    while (e + 4 <= eEnd) {
      const id = dv.getUint16(e, true), len = dv.getUint16(e + 2, true);
      if (id === 0x0001) {
        let q = e + 4;
        if (usize === 0xffffffff) { usize = Number(dv.getBigUint64(q, true)); q += 8; }
        if (csize === 0xffffffff) { csize = Number(dv.getBigUint64(q, true)); q += 8; }
        if (local === 0xffffffff) { local = Number(dv.getBigUint64(q, true)); }
      }
      e += 4 + len;
    }
    o += 46 + nameLen + extraLen + commentLen;
    if (path.endsWith('/')) continue;
    const at = local, cs = csize, m = method;
    out.push({
      path, size: usize,
      async read() {
        if (dv.getUint32(at, true) !== 0x04034b50) throw new Error(`Zip entry ${path} is damaged`);
        const start = at + 30 + dv.getUint16(at + 26, true) + dv.getUint16(at + 28, true);
        const data = bytes.subarray(start, start + cs);
        if (m === 0) return data;
        if (m === 8) return inflateRaw(data);
        throw new Error(`Zip entry ${path} uses packing method ${m}, which is not supported`);
      },
    });
  }
  return out;
}
