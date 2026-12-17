import { defineConfig } from "vitest/config";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { svelteTesting } from "@testing-library/svelte/vite";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { phoneAliases } from "./vite.config.ts";

const here = path.dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  root: here,
  tsconfig: path.join(here, "tsconfig.json"),
  plugins: [svelte({ compilerOptions: { hmr: false } }), svelteTesting()],
  resolve: {
    alias: phoneAliases,
    conditions: ["browser"],
  },
  test: {
    environment: "jsdom",
    globals: true,
    setupFiles: ["./tests/setup.ts"],
    include: ["tests/unit/**/*.test.ts"],
  },
});
