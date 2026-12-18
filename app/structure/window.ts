// The structure editor's window. It is the structure editor page as it was built on its own,
// with saving moved to the app's save dialog and a button that sends the structure to the map.
import { invoke } from "@tauri-apps/api/core";

(globalThis as any).bedrockPainter = {
  save: (name: string, data: Uint8Array) =>
    invoke<string | null>("save_editor_file", { name, data: Array.from(data) }),
  toMap: (name: string, data: Uint8Array) =>
    invoke<string>("structure_from_editor", { name, data: Array.from(data) }),
};

// After `bedrockPainter` is set: the editor reads it when it starts.
await import("./structure-editor/editor/web/main.ts");
