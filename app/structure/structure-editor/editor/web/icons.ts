// Little block pictures for the block list, cut from the texture sheet.
import type { BlockBook } from '../../renderer/src/blocks.ts';
import type { BlockState } from '../../renderer/src/shapes.ts';

let sheet: HTMLCanvasElement | null = null;
let sheetOf: BlockBook | null = null;

function sheetFor(book: BlockBook): HTMLCanvasElement {
  if (sheet && sheetOf === book) return sheet;
  const a = book.atlas;
  const c = document.createElement('canvas');
  c.width = a.width; c.height = a.height;
  c.getContext('2d')!.putImageData(new ImageData(new Uint8ClampedArray(a.data), a.width, a.height), 0, 0);
  sheet = c; sheetOf = book;
  return c;
}

/** Draws a block's front picture into a canvas (tinted like grass and leaves). Returns false when the block has no picture. */
export function drawIcon(canvas: HTMLCanvasElement, book: BlockBook | null, b: BlockState): boolean {
  const g = canvas.getContext('2d')!;
  g.clearRect(0, 0, canvas.width, canvas.height);
  if (!book) return false;
  let look;
  try { look = book.look(b); } catch { return false; }
  if (!look.quads.length) return false;
  // the biggest quad facing south (the side you see first), else facing up, else any
  const area = (q: typeof look.quads[0]) => {
    const p = q.pos; const ax = Math.abs(p[3] - p[0]) + Math.abs(p[6] - p[3]), ay = Math.abs(p[4] - p[1]) + Math.abs(p[7] - p[4]), az = Math.abs(p[5] - p[2]) + Math.abs(p[8] - p[5]);
    return ax + ay + az;
  };
  const pick = (dir: (n: number[]) => boolean) => look.quads.filter(q => dir(q.normal as number[])).sort((a, c) => area(c) - area(a))[0];
  const q = pick(n => n[2] > 0.5) ?? pick(n => n[1] > 0.5) ?? look.quads[0];
  const t = q.tile, a = book.atlas;
  const sx = t.u0 * a.width, sy = t.v0 * a.height, sw = (t.u1 - t.u0) * a.width, sh = (t.v1 - t.v0) * a.height;
  g.imageSmoothingEnabled = false;
  g.drawImage(sheetFor(book), sx, sy, sw, sh, 0, 0, canvas.width, canvas.height);
  const tint = q.tint ?? 0xffffff;
  if (tint !== 0xffffff) {
    g.globalCompositeOperation = 'multiply';
    g.fillStyle = '#' + tint.toString(16).padStart(6, '0');
    g.fillRect(0, 0, canvas.width, canvas.height);
    g.globalCompositeOperation = 'destination-in';
    g.drawImage(sheetFor(book), sx, sy, sw, sh, 0, 0, canvas.width, canvas.height);
    g.globalCompositeOperation = 'source-over';
  }
  return true;
}
