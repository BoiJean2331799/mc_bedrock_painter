// The structure editor's window. It is the structure editor page as it was built on its own,
// with saving moved to the app's save dialog, a button that sends the structure to the map and
// one that downloads the vanilla textures.
import { Channel, invoke } from "@tauri-apps/api/core";

(globalThis as any).bedrockPainter = {
  save: (name: string, data: Uint8Array) =>
    invoke<string | null>("save_editor_file", { name, data: Array.from(data) }),
  toMap: (name: string, data: Uint8Array) =>
    invoke<string>("structure_from_editor", { name, data: Array.from(data) }),
  // Mojang's vanilla block textures, fetched from Mojang's bedrock-samples on GitHub.
  downloadTextures: async (onProgress: (done: number, total: number) => void) => {
    const progress = new Channel<[number, number]>();
    progress.onmessage = ([done, total]) => onProgress(done, total);
    return new Uint8Array(await invoke<ArrayBuffer>("download_textures", { onProgress: progress }));
  },
};

// After `bedrockPainter` is set: the editor reads it when it starts.
await import("./structure-editor/editor/web/main.ts");
