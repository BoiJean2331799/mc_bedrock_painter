import { defineConfig } from "vite";

// Tauri serves the built files; during `tauri dev` it opens this dev server instead.
export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  // three.js alone is about 530 kB; it loads only when the 3D view opens.
  build: { target: "es2022", outDir: "dist", emptyOutDir: true, chunkSizeWarningLimit: 800 },
});
