import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { phonePort } from "../dev-port.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const host = process.env.TAURI_DEV_HOST;
const port = phonePort();
/** The phone's tsconfig, for the desktop's files too: theirs extends one
    the desktop's SvelteKit writes. */
const tsconfig = path.join(here, "tsconfig.json");

/**
 * The phone app on plain Vite. `$lib` is the desktop's `src/lib`, for its
 * style sheets and the components the two share, apart from `$lib/core`,
 * which is the phone's own core.
 */
export const phoneAliases = [
  { find: /^\$lib\/components\/conversation\/McpApp\.svelte$/, replacement: path.join(here, "src/components/McpApp.svelte") },
  { find: /^\$lib\/core$/, replacement: path.join(here, "src/core.ts") },
  { find: "$lib", replacement: path.join(here, "../src/lib") },
];

export default defineConfig({
  root: here,
  tsconfig,
  optimizeDeps: { rolldownOptions: { tsconfig } },
  plugins: [svelte()],
  resolve: { alias: phoneAliases },
  // The Android 11 Google APIs x86_64 image ships WebView 83.
  build: {
    target: process.env.TAURI_ENV_PLATFORM === "android" ? "chrome83" : "es2022",
    outDir: "dist",
    emptyOutDir: true,
  },
  clearScreen: false,
  server: {
    port,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: port + 1 } : undefined,
    fs: { allow: [path.join(here, ".."), path.dirname(path.dirname(fileURLToPath(import.meta.resolve("vite/package.json"))))] },
    watch: { ignored: ["**/src-tauri/**"] },
  },
});
