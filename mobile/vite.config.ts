import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { fileURLToPath } from "node:url";
import process from "node:process";

// Un iPhone sur le même réseau charge l'écran depuis ce Mac pendant le développement.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  root: fileURLToPath(new URL(".", import.meta.url)),
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  build: { emptyOutDir: true },
  server: {
    port: 1450,
    strictPort: true,
    host: host || false,
    // L'app reprend la logique et les couleurs de celle du Mac (../src).
    fs: { allow: [".."] },
    watch: { ignored: ["**/src-tauri/**"] },
  },
});
