import { defineConfig } from "vite";

// Tauri serves the built files; during `tauri dev` it opens this dev server instead.
export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { target: "es2022", outDir: "dist", emptyOutDir: true },
});
