import { defineConfig, devices } from "@playwright/test";
import { devPort, phonePort } from "../dev-port.js";

/**
 * The phone app's page in a real browser against a fake core, on the
 * phone's own dev server. It runs in Chromium at a phone's size, as
 * Android's WebView is Chromium.
 */
// CHORD_DEV_PORT moves the dev server off the default port. When it is
// set, a server already answering there is an error, never a server to reuse.
const { custom: customPort } = devPort();
const origin = `http://localhost:${phonePort()}`;

export default defineConfig({
  testDir: "./tests/e2e",
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  retries: process.env.CI ? 2 : 0,
  workers: process.env.CI ? 2 : undefined,
  reporter: process.env.CI ? [["github"], ["html", { open: "never" }]] : [["list"]],
  use: {
    baseURL: origin,
    trace: "on-first-retry",
    screenshot: "only-on-failure",
  },
  projects: [
    {
      name: "phone",
      use: {
        ...devices["Desktop Chrome"],
        viewport: { width: 412, height: 915 },
        deviceScaleFactor: 2.625,
        isMobile: true,
        hasTouch: true,
      },
    },
  ],
  webServer: {
    command: "npm run dev",
    url: origin,
    reuseExistingServer: !process.env.CI && !customPort,
    timeout: 120_000,
  },
});
