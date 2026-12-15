import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { readFileSync } from "node:fs";
import process from "node:process";

const host = process.env.TAURI_DEV_HOST;

/**
 * Aperçu sans Tauri (docs/captures.html) : les maquettes de démo demandées avec `?inspect=1`
 * reçoivent le script de retouche, comme le fait le serveur du canevas (src-tauri/src/canvas/server.rs).
 */
function demoRetouch(): Plugin {
  return {
    name: "willy-demo-retouch",
    apply: "serve",
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const [path, query = ""] = (req.url ?? "").split("?");
        if (!path.startsWith("/docs/demo-design/") || path.includes("..") || !path.endsWith(".html") || !query.split("&").includes("inspect=1")) return next();
        const root = server.config.root;
        const page = readFileSync(`${root}${path}`, "utf8");
        const script = `<script id="__willy_inspect">${readFileSync(`${root}/src-tauri/src/canvas/inspect.js`, "utf8")}</script>`;
        const at = page.toLowerCase().lastIndexOf("</body>");
        res.setHeader("Content-Type", "text/html; charset=utf-8");
        res.end(at < 0 ? page + script : page.slice(0, at) + script + page.slice(at));
      });
    },
  };
}

// https://tauri.app/start/frontend/vite/
export default defineConfig(() => ({
  plugins: [react(), tailwindcss(), demoRetouch()],
  clearScreen: false,
  build: {
    rolldownOptions: {
      output: {
        // Bibliothèques du premier écran (React, Markdown, API Tauri) à part du code de l'app ; xterm
        // reste avec les terminaux, chargés à la demande (src/lazy.tsx).
        codeSplitting: {
          groups: [{ name: (id: string) => (id.includes("node_modules") && !id.includes("@xterm") ? "vendor" : null) }],
        },
      },
    },
  },
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
}));
