import { defineConfig } from "@playwright/test";
import { devPort } from "../../dev-port.js";
const { port } = devPort();
const origin = `http://localhost:${port}`;
export default defineConfig({
  testDir: ".", testMatch: "capture.ts", workers: 1, retries: 0, timeout: 120000,
  outputDir: "../../test-results/quick-chats-capture",
  use: { baseURL: origin, viewport: { width: 1280, height: 800 }, deviceScaleFactor: 2, reducedMotion: "reduce" },
  webServer: { command: "npm run dev", url: origin, reuseExistingServer: false, timeout: 120000 },
});
