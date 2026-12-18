// Unpacking with the browser's own DecompressionStream (also built into Node 22), so no library is needed.

async function run(format: CompressionFormat, bytes: Uint8Array): Promise<Uint8Array> {
  const stream = new Blob([bytes as BlobPart]).stream().pipeThrough(new DecompressionStream(format));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

/** zlib data, as inside PNG files */
export const inflateZlib = (bytes: Uint8Array) => run('deflate', bytes);
/** raw deflate data, as inside .zip and .mcpack files */
export const inflateRaw = (bytes: Uint8Array) => run('deflate-raw' as CompressionFormat, bytes);
