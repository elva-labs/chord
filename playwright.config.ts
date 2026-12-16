import { defineConfig, devices } from "@playwright/test";
import { devPort, phonePort } from "./dev-port.js";

/**
 * End-to-end tests run against the real Vite dev server in a real browser.
 *
 * This is the tier that verifies the app as a user meets it: panes drag, the
 * keyboard model holds, layout survives a restart. It stops at the Tauri IPC
 * boundary, which has nothing behind it until phase 1; when the PTY lands, a
 * second tier on tauri-driver drives the packaged binary. See tests/e2e/README.
 */
// CHORD_DEV_PORT moves the dev server off the default port. When it is
// set, a server already answering there is an error, never a server to reuse.
const { port, custom: customPort } = devPort();
const origin = `http://localhost:${port}`;
const phoneOrigin = `http://localhost:${phonePort()}`;

export default defineConfig({
  testDir: "./tests/e2e",
  // The dev server compiles the app on the first page that asks for it;
  // this asks once, before any test runs.
  globalSetup: "./tests/e2e/warm.ts",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  retries: process.env.CI ? 2 : 0,
  // A CI runner has four cores; two workers leave room for the dev server.
  workers: process.env.CI ? 2 : undefined,
  reporter: process.env.CI ? [["github"], ["html", { open: "never" }]] : [["list"]],
  use: {
    baseURL: origin,
    trace: "on-first-retry",
    screenshot: "only-on-failure",
  },
  projects: [
    {
      name: "chromium",
      use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 } },
    },
    // WebKit is the app's own webview on macOS, where Tab passes over a
    // control unless it is made a stop; what depends on that runs there too.
    // A spec named .webkit runs in both, and one that holds only in WebKit
    // skips itself in Chromium.
    {
      name: "webkit",
      testMatch: /\.webkit\.spec\.ts$/,
      use: { ...devices["Desktop Safari"], viewport: { width: 1440, height: 900 } },
    },
    // The phone app, on its own dev server, at a phone's size: Android's
    // WebView is Chromium.
    {
      name: "phone",
      testDir: "./phone/tests/e2e",
      use: {
        ...devices["Desktop Chrome"],
        baseURL: phoneOrigin,
        viewport: { width: 412, height: 915 },
        deviceScaleFactor: 2.625,
        isMobile: true,
        hasTouch: true,
      },
    },
  ],
  webServer: [
    {
      command: "npm run dev",
      url: origin,
      reuseExistingServer: !process.env.CI && !customPort,
      timeout: 120_000,
    },
    {
      command: "npm run phone:dev",
      url: phoneOrigin,
      reuseExistingServer: !process.env.CI && !customPort,
      timeout: 120_000,
    },
  ],
});
