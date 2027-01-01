import { defineConfig } from "@playwright/test";
import { devPort, phonePort } from "../../dev-port.js";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

process.env.CHORD_DEV_PORT ||= "15840";
// With CHORD_SERVED set, several runs share dev servers that are already up.
const { port } = devPort();
if ([port, phonePort()].includes(1420)) throw new Error("Choose a dedicated recording port");
const baseURL = `http://localhost:${port}`;
export default defineConfig({
  testMatch: process.env.CHORD_FILM || (process.env.CHORD_TAKES ? "minute.ts" : "scenes.ts"),
  workers: 1,
  preserveOutput: "failures-only",
  reporter: "list",
  timeout: 120000,
  outputDir: mkdtempSync(join(tmpdir(), "chord-shots-")),
  use: { baseURL, deviceScaleFactor: 2, viewport: { width: 1060, height: 650 }, actionTimeout: 8000 },
  webServer: [
    { cwd: process.cwd(), command: "npm run dev", url: baseURL, reuseExistingServer: !!process.env.CHORD_SERVED },
    { cwd: process.cwd(), command: "npm run phone:dev", url: `http://localhost:${phonePort()}`, reuseExistingServer: !!process.env.CHORD_SERVED },
  ],
});
