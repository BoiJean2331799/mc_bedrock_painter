// Picture decoding for pack textures, written from scratch: TGA and PNG.
// Both give the same plain RGBA picture, so the texture sheet can be built in a page, a worker or Node.
import { inflateZlib } from './inflate.ts';

/** A picture as plain RGBA bytes, rows from the top. */
export interface Rgba { width: number; height: number; data: Uint8Array }

export const blank = (width: number, height: number): Rgba => ({ width, height, data: new Uint8Array(width * height * 4) });

/**
 * Reads a .tga file. Handles what Minecraft packs use: true colour (24 and 32 bit),
 * run-length packed true colour, 8-bit grey and 8-bit colour-mapped pictures, either row order.
 */
export function decodeTga(bytes: Uint8Array): Rgba {
  if (bytes.length < 18) throw new Error('TGA file is too short');
  const idLength = bytes[0], mapType = bytes[1], type = bytes[2];
  const mapFirst = bytes[3] | (bytes[4] << 8), mapLength = bytes[5] | (bytes[6] << 8), mapBits = bytes[7];
  const width = bytes[12] | (bytes[13] << 8), height = bytes[14] | (bytes[15] << 8);
  const bits = bytes[16], desc = bytes[17];
  const rle = type >= 9;
  const base = rle ? type - 8 : type; // 1 colour-mapped, 2 true colour, 3 grey
  if (![1, 2, 3].includes(base)) throw new Error(`TGA type ${type} is not supported`);
  if (!width || !height) throw new Error('TGA picture has no size');
  let o = 18 + idLength;

  // colour map, stored as BGR(A)
  let palette: Uint8Array | null = null;
  if (mapType === 1) {
    const mb = Math.ceil(mapBits / 8);
    palette = new Uint8Array((mapFirst + mapLength) * 4);
    for (let i = 0; i < mapLength; i++) {
      const p = (mapFirst + i) * 4;
      readPixel(bytes, o + i * mb, mapBits, palette, p);
    }
    o += mapLength * mb;
  }

  const px = Math.ceil(bits / 8);
  const count = width * height;
  const raw = new Uint8Array(count * 4);
  const put = (src: number, dst: number) => {
    if (base === 1) {
      const idx = px === 2 ? bytes[src] | (bytes[src + 1] << 8) : bytes[src];
      if (!palette) throw new Error('TGA colour map is missing');
      raw.set(palette.subarray(idx * 4, idx * 4 + 4), dst);
    } else if (base === 3) {
      const g = bytes[src];
      raw[dst] = raw[dst + 1] = raw[dst + 2] = g;
      raw[dst + 3] = px === 2 ? bytes[src + 1] : 255;
    } else readPixel(bytes, src, bits, raw, dst);
  };
  if (!rle) {
    if (o + count * px > bytes.length) throw new Error('TGA file ends early');
    for (let i = 0; i < count; i++) put(o + i * px, i * 4);
  } else {
    let i = 0;
    while (i < count) {
      if (o >= bytes.length) throw new Error('TGA file ends early');
      const head = bytes[o++];
      const n = (head & 0x7f) + 1;
      if (head & 0x80) {
        put(o, i * 4);
        for (let k = 1; k < n && i + k < count; k++) raw.copyWithin((i + k) * 4, i * 4, i * 4 + 4);
        o += px;
      } else {
        for (let k = 0; k < n && i + k < count; k++) put(o + k * px, (i + k) * 4);
        o += n * px;
      }
      i += n;
    }
  }

  // TGA rows start at the bottom unless bit 5 says top; columns can be mirrored by bit 4.
  const topDown = (desc & 0x20) !== 0, rightLeft = (desc & 0x10) !== 0;
  const alphaBits = desc & 0x0f;
  const out = new Uint8Array(count * 4);
  for (let y = 0; y < height; y++) {
    const sy = topDown ? y : height - 1 - y;
    for (let x = 0; x < width; x++) {
      const sx = rightLeft ? width - 1 - x : x;
      const s = (sy * width + sx) * 4, d = (y * width + x) * 4;
      out[d] = raw[s]; out[d + 1] = raw[s + 1]; out[d + 2] = raw[s + 2];
      out[d + 3] = base === 2 && bits === 32 && alphaBits === 0 ? 255 : raw[s + 3];
    }
  }
  return { width, height, data: out };
}

function readPixel(b: Uint8Array, o: number, bits: number, out: Uint8Array, d: number) {
  if (bits === 15 || bits === 16) {
    const v = b[o] | (b[o + 1] << 8);
    out[d] = ((v >> 10) & 31) * 255 / 31 | 0;
    out[d + 1] = ((v >> 5) & 31) * 255 / 31 | 0;
    out[d + 2] = (v & 31) * 255 / 31 | 0;
    out[d + 3] = bits === 16 && !(v & 0x8000) ? 0 : 255;
    return;
  }
  out[d] = b[o + 2]; out[d + 1] = b[o + 1]; out[d + 2] = b[o];
  out[d + 3] = bits === 32 ? b[o + 3] : 255;
}

const PNG_SIG = [137, 80, 78, 71, 13, 10, 26, 10];
export const isPng = (b: Uint8Array) => PNG_SIG.every((v, i) => b[i] === v);

/** Reads a .png file: all colour types, bit depths 1 to 16, and interlaced pictures. */
export async function decodePng(bytes: Uint8Array): Promise<Rgba> {
  if (!isPng(bytes)) throw new Error('Not a PNG file');
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let o = 8;
  let width = 0, height = 0, depth = 8, colour = 6, interlace = 0;
  let plte: Uint8Array | null = null, trns: Uint8Array | null = null;
  const idat: Uint8Array[] = [];
  while (o + 8 <= bytes.length) {
    const len = dv.getUint32(o), type = String.fromCharCode(...bytes.subarray(o + 4, o + 8));
    const body = bytes.subarray(o + 8, o + 8 + len);
    if (type === 'IHDR') {
      width = dv.getUint32(o + 8); height = dv.getUint32(o + 12);
      depth = body[8]; colour = body[9]; interlace = body[12];
    } else if (type === 'PLTE') plte = body;
    else if (type === 'tRNS') trns = body;
    else if (type === 'IDAT') idat.push(body);
    else if (type === 'IEND') break;
    o += 12 + len;
  }
  if (!width || !height) throw new Error('PNG picture has no size');
  const total = idat.reduce((n, c) => n + c.length, 0);
  const joined = new Uint8Array(total);
  let p = 0;
  for (const c of idat) { joined.set(c, p); p += c.length; }
  const raw = await inflateZlib(joined);

  const channels = ({ 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 } as Record<number, number>)[colour];
  if (!channels) throw new Error(`PNG colour type ${colour} is not supported`);
  const bpp = Math.max(1, (channels * depth) >> 3); // bytes per pixel for filtering
  const out = new Uint8Array(width * height * 4);
  const max = (1 << depth) - 1;

  const passes = interlace
    ? [[0, 0, 8, 8], [4, 0, 8, 8], [0, 4, 4, 8], [2, 0, 4, 4], [0, 2, 2, 4], [1, 0, 2, 2], [0, 1, 1, 2]]
    : [[0, 0, 1, 1]];
  let r = 0;
  for (const [x0, y0, dx, dy] of passes) {
    const pw = Math.ceil((width - x0) / dx), ph = Math.ceil((height - y0) / dy);
    if (pw <= 0 || ph <= 0) continue;
    const stride = Math.ceil((pw * channels * depth) / 8);
    let prev = new Uint8Array(stride);
    for (let y = 0; y < ph; y++) {
      const filter = raw[r++];
      const line = raw.slice(r, r + stride);
      r += stride;
      unfilter(filter, line, prev, bpp);
      for (let x = 0; x < pw; x++) {
        const d = ((y0 + y * dy) * width + (x0 + x * dx)) * 4;
        // value as stored (0..max), and scaled to 0..255
        const rawSample = (c: number): number => {
          if (depth === 16) return (line[(x * channels + c) * 2] << 8) | line[(x * channels + c) * 2 + 1];
          if (depth === 8) return line[x * channels + c];
          const bit = (x * channels + c) * depth;
          return (line[bit >> 3] >> (8 - depth - (bit & 7))) & max;
        };
        const sample = (c: number): number => depth === 16 ? rawSample(c) >> 8 : depth === 8 ? rawSample(c) : Math.round((rawSample(c) * 255) / max);
        const trnsKey = (c: number) => trns && trns.length >= c * 2 + 2 ? (trns[c * 2] << 8) | trns[c * 2 + 1] : -1;
        if (colour === 3) {
          const i = rawSample(0);
          out[d] = plte?.[i * 3] ?? 0; out[d + 1] = plte?.[i * 3 + 1] ?? 0; out[d + 2] = plte?.[i * 3 + 2] ?? 0;
          out[d + 3] = trns && i < trns.length ? trns[i] : 255;
        } else if (colour === 0 || colour === 4) {
          const g = sample(0);
          out[d] = out[d + 1] = out[d + 2] = g;
          out[d + 3] = colour === 4 ? sample(1) : rawSample(0) === trnsKey(0) ? 0 : 255;
        } else {
          out[d] = sample(0); out[d + 1] = sample(1); out[d + 2] = sample(2);
          if (colour === 6) out[d + 3] = sample(3);
          else {
            out[d + 3] = trns && rawSample(0) === trnsKey(0) && rawSample(1) === trnsKey(1) && rawSample(2) === trnsKey(2) ? 0 : 255;
          }
        }
      }
      prev = line;
    }
  }
  return { width, height, data: out };
}

function unfilter(f: number, line: Uint8Array, prev: Uint8Array, bpp: number) {
  const n = line.length;
  switch (f) {
    case 0: return;
    case 1: for (let i = bpp; i < n; i++) line[i] = (line[i] + line[i - bpp]) & 255; return;
    case 2: for (let i = 0; i < n; i++) line[i] = (line[i] + prev[i]) & 255; return;
    case 3: for (let i = 0; i < n; i++) line[i] = (line[i] + (((i >= bpp ? line[i - bpp] : 0) + prev[i]) >> 1)) & 255; return;
    case 4:
      for (let i = 0; i < n; i++) {
        const a = i >= bpp ? line[i - bpp] : 0, b = prev[i], c = i >= bpp ? prev[i - bpp] : 0;
        const pa = Math.abs(b - c), pb = Math.abs(a - c), pc = Math.abs(a + b - 2 * c);
        line[i] = (line[i] + (pa <= pb && pa <= pc ? a : pb <= pc ? b : c)) & 255;
      }
      return;
    default: throw new Error(`PNG filter ${f} is not valid`);
  }
}

/** Picks the decoder from the file's first bytes (PNG has a signature, TGA has none). */
export async function decodeImage(bytes: Uint8Array): Promise<Rgba> {
  return isPng(bytes) ? decodePng(bytes) : decodeTga(bytes);
}
