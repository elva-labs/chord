import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";
import { devPort } from "./dev-port.js";
import { kitConfig } from "./kit-config.js";

const host = process.env.TAURI_DEV_HOST;

// The dev server's port. CHORD_DEV_PORT overrides it for browser test runs
// from a second checkout; the HMR port is the one after it.
const { port } = devPort();

// Every CodeMirror package the editor loads is named here, so the dev server
// bundles them all before the first page is served and the editor's language
// packages, which load on demand, never meet a bundle made after the page
// began. Pages that mix two bundles load @codemirror/state twice, and the
// editor refuses its extensions. One copy of each core package is resolved
// for every importer.
const codemirror = [
  "@codemirror/commands",
  "@codemirror/lang-cpp",
  "@codemirror/lang-css",
  "@codemirror/lang-go",
  "@codemirror/lang-html",
  "@codemirror/lang-java",
  "@codemirror/lang-javascript",
  "@codemirror/lang-json",
  "@codemirror/lang-markdown",
  "@codemirror/lang-python",
  "@codemirror/lang-rust",
  "@codemirror/lang-sql",
  "@codemirror/lang-xml",
  "@codemirror/lang-yaml",
  "@codemirror/language",
  "@codemirror/legacy-modes/mode/clike",
  "@codemirror/legacy-modes/mode/css",
  "@codemirror/legacy-modes/mode/dockerfile",
  "@codemirror/legacy-modes/mode/javascript",
  "@codemirror/legacy-modes/mode/lua",
  "@codemirror/legacy-modes/mode/powershell",
  "@codemirror/legacy-modes/mode/ruby",
  "@codemirror/legacy-modes/mode/shell",
  "@codemirror/legacy-modes/mode/swift",
  "@codemirror/legacy-modes/mode/toml",
  "@codemirror/search",
  "@codemirror/state",
  "@codemirror/view",
  "@lezer/highlight",
];

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [sveltekit(kitConfig)],

  optimizeDeps: { include: codemirror },
  resolve: {
    // The phone app shares these files and resolves $lib its own way, so the
    // name is an alias of each build and not a subpath import.
    alias: { $lib: fileURLToPath(new URL("./src/lib", import.meta.url)) },
    dedupe: ["@codemirror/state", "@codemirror/view", "@codemirror/language", "@lezer/common", "@lezer/highlight"],
  },

  // The webviews the app runs in all speak ES2022. Lowering the syntax for
  // older engines rewrites xterm's `x ||= {}` into a form the bundler then
  // tree-shakes wrongly, leaving an assignment to a variable it removed,
  // and the terminal dies on the first DECRQM query a TUI sends.
  build: {
    target: "es2022",
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: port + 1,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
