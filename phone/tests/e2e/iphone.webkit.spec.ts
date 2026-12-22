import { readFileSync } from "node:fs";
import { expect, test, type Locator, type Page } from "@playwright/test";
import type { AccountAppearance, AccountSettings } from "../../src/phone";
import { relayHistory, relaySnapshot } from "../conversations";
import { NOW, STUDIO, mockupList } from "../lists";
import { installFakePhone, moveInsets, type FakePhone } from "./fake";

/** The page as an iPhone shows it: in WebKit, with the bridge the app puts
    on the window. The fake phone moves the insets, as a browser has no
    notch and no keyboard of its own. */
const BRIDGE = readFileSync(new URL("../../src-tauri/src/iphone_bridge.js", import.meta.url), "utf8");

const box = async (locator: Locator) => (await locator.boundingBox())!;

const NOTCH = { top: 62, right: 0, bottom: 34, left: 0 };
const LOW = { width: 667, height: 375 };
const LOW_KEYBOARD = { top: 0, right: 0, bottom: 0, left: 0, keyboard: 208 };

const DUSK: AccountAppearance = {
  look: {
    look: "modern",
    palette: "indigo",
    backgrounds: { indigo: { dots: [{ hue: 282, chroma: 0.85 }, { hue: 352, chroma: 0.8 }], harmony: "free", strength: 0.6, grain: 0.3 } },
    cards: { indigo: 0.2 },
  },
  themes: [],
};

const ACCOUNT: AccountSettings = {
  name: "Sample Person",
  login: "sample",
  picture: null,
  notifications: { choices: { on: true, machines: [], projects: {} }, projects: [] } as unknown as AccountSettings["notifications"],
  devices: [{ id: "phone", name: "iPhone", current: true, added: 1797292800, lastSeen: 0, addedBy: STUDIO, platform: "ios" }],
};

async function open(page: Page, options: FakePhone = {}) {
  await page.addInitScript(() => {
    const told: boolean[] = [];
    Object.assign(window, {
      __BARS__: told,
      webkit: { messageHandlers: { chordBars: { postMessage: (dark: boolean) => told.push(dark) } } },
    });
  });
  // The bridge needs the document's element, which the app's web view has
  // made by the time it runs it and a browser's init script does not.
  await page.route("/", async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, body: (await response.text()).replace("<head>", () => `<head><script>${BRIDGE}</script>`) });
  });
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { insets: NOTCH, ...options });
  await page.goto("/");
}

const signedIn = (over: FakePhone = {}): FakePhone => ({
  sessions: mockupList(),
  accountSettings: ACCOUNT,
  conversations: { relay: { snapshot: relaySnapshot(), history: relayHistory() } },
  ...over,
});

test("the bridge tells the insets, and the page when the keyboard moves", async ({ page }) => {
  await open(page);
  const heard = await page.evaluate(() => {
    const bridge = window.ChordSystem as unknown as { insets(): string; bars(dark: boolean): void; keyboardCovers(height: number): void };
    let events = 0;
    window.addEventListener("chord-insets", () => (events += 1));
    const before = JSON.parse(bridge.insets());
    bridge.keyboardCovers(300);
    bridge.keyboardCovers(300);
    const after = JSON.parse(bridge.insets());
    bridge.bars(true);
    return { before, after, events, bars: (window as unknown as { __BARS__: boolean[] }).__BARS__ };
  });
  expect(heard.before).toEqual({ top: 0, right: 0, bottom: 0, left: 0, keyboard: 0 });
  expect(heard.after).toEqual({ ...heard.before, keyboard: 300 });
  expect(heard.events).toBe(1);
  expect(heard.bars).toEqual([true]);
});

test("Welcome offers the typed code alone, clear of the notch and the home indicator", async ({ page }) => {
  await open(page);
  await expect(page.getByTestId("scan")).toHaveCount(0);
  const typed = await box(page.getByTestId("type-code"));
  await expect(page.getByTestId("welcome")).toHaveCSS("padding-top", `${NOTCH.top + 24}px`);
  expect(typed.y + typed.height).toBeLessThanOrEqual((await box(page.getByTestId("welcome"))).height - NOTCH.bottom);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(page.viewportSize()!.width);
});

test("a row holds no text to select, and the search beside it is typed into", async ({ page }) => {
  await open(page, signedIn());
  const row = page.getByTestId("session-row").first();
  await expect(row).toBeVisible();
  const selected = (locator: Locator) => locator.evaluate((el) => getComputedStyle(el).getPropertyValue("-webkit-user-select"));
  expect(await selected(row)).toBe("none");
  const search = page.getByTestId("sessions-search");
  expect(await selected(search)).toBe("text");
  await search.click();
  await page.keyboard.type("flaky");
  await expect(search).toHaveValue("flaky");
  await expect(page.getByTestId("session-row")).toHaveCount(1);
});

test("a list longer than the screen keeps its background to the end", async ({ page }) => {
  await open(page, signedIn({ appearance: DUSK }));
  const list = page.getByTestId("sessions");
  await expect(page.locator("html")).toHaveAttribute("data-background-rested", /.*/);
  await page.getByTestId("inactive-fold").click();
  await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
  await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(0);
  const ground = await list.evaluate((el) => {
    const layer = getComputedStyle(el, "::before");
    return { position: layer.position, height: parseFloat(layer.height), screen: window.innerHeight, own: getComputedStyle(el).backgroundImage };
  });
  expect(ground.position).toBe("fixed");
  expect(ground.height).toBeCloseTo(ground.screen, 0);
  expect(ground.own).toBe("none");
});

test("Settings says what an iPhone has and offers no notifications", async ({ page }) => {
  await open(page, signedIn());
  await page.getByTestId("settings-button").click();
  const settings = page.getByTestId("settings");
  await expect(settings).toContainText("Its key is kept in the iPhone keychain.");
  await expect(settings).toContainText(/for iPhone\./);
  await expect(settings).not.toContainText("Android");
  await expect(page.getByTestId("settings-notifications")).toHaveCount(0);
});

test("on its side, the phone's name is typed over the keyboard", async ({ page }) => {
  await page.setViewportSize(LOW);
  await open(page, signedIn({ insets: LOW_KEYBOARD }));
  await page.getByTestId("settings-button").click();
  await page.getByTestId("rename-phone").click();
  const dialog = await box(page.getByRole("dialog"));
  expect(dialog.y).toBeGreaterThanOrEqual(0);
  for (const name of ["Cancel", "Save"]) {
    const button = await box(page.getByRole("button", { name, exact: true }));
    expect(button.y + button.height).toBeLessThanOrEqual(LOW.height - LOW_KEYBOARD.keyboard);
  }
});

test("on its side, a long message scrolls in a field between the top bar and the keyboard", async ({ page }) => {
  await page.setViewportSize(LOW);
  await open(page, signedIn({ insets: { ...LOW_KEYBOARD, keyboard: 0 } }));
  await page.getByTestId("session-row").filter({ hasText: "Bound the relay" }).click();
  const field = page.getByTestId("composer-field");
  await field.fill("one\ntwo\nthree\nfour\nfive");
  await moveInsets(page, LOW_KEYBOARD);
  const composer = page.getByTestId("composer");
  await expect.poll(async () => (await box(composer)).y + (await box(composer)).height).toBeLessThanOrEqual(LOW.height - LOW_KEYBOARD.keyboard);
  const back = await box(page.getByTestId("back"));
  expect((await box(composer)).y).toBeGreaterThanOrEqual(back.y + back.height);
  expect(await field.evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
});
