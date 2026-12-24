import { expect, test, type Locator, type Page } from "@playwright/test";
import type { AccountAppearance, AccountSettings } from "../../src/phone";
import { relayHistory, relaySnapshot } from "../conversations";
import { NOW, STUDIO, mockupList } from "../lists";
import { drawTextSize, heard, installFakePhone, moveInsets, sizeText, type FakePhone } from "./fake";

/** What holds on an iPhone alone. The page has the bridge the app puts on
    the window, as every spec in WebKit does. */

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

const inset = (page: Page, side: string) =>
  page.evaluate((side) => document.documentElement.style.getPropertyValue(`--inset-${side}`), side);

test("the page follows the bridge: the safe area, the keyboard and the bars", async ({ page }) => {
  await open(page, { insets: { top: 0, right: 0, bottom: 21, left: 62 } });
  await expect(page.getByTestId("welcome")).toBeVisible();
  expect([await inset(page, "left"), await inset(page, "right"), await inset(page, "bottom")]).toEqual(["62px", "0px", "21px"]);

  // Turned over, the phone's notch is on the other side, as wide as before.
  await moveInsets(page, { top: 0, right: 62, bottom: 21, left: 0 });
  await expect.poll(() => inset(page, "right")).toBe("62px");
  expect(await inset(page, "left")).toBe("0px");

  await page.evaluate(() => (window.ChordSystem as unknown as { keyboardCovers(height: number): void }).keyboardCovers(229));
  await expect.poll(() => inset(page, "keyboard")).toBe("229px");

  expect((await heard(page)).bars).toEqual([false]);
  await page.emulateMedia({ colorScheme: "dark" });
  await expect.poll(async () => (await heard(page)).bars).toEqual([false, true]);
});

test("Welcome offers the scan and the typed code, clear of the notch and the home indicator", async ({ page }) => {
  await open(page);
  await expect(page.getByTestId("scan")).toBeEnabled();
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

for (const scheme of ["light", "dark"] as const) {
  test(`a see-through card has an edge and a drop on a colour background, ${scheme === "light" ? "by day" : "by night"}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page, signedIn({ appearance: DUSK }));
    await expect(page.locator("html")).toHaveAttribute("data-cards", "");
    const edged = (card: Locator) => expect(card).toHaveCSS("box-shadow", /rgba\(.+\) 0px 0px 0px 0\.5px, rgba\(0, 0, 0, 0\.08\) 0px 2px 8px 0px/);
    await page.getByTestId("settings-button").click();
    await edged(page.getByTestId("settings").locator("section").first());
    await page.getByTestId("back").click();
    await page.getByTestId("session-row").filter({ hasText: "Bound the relay" }).click();
    await edged(page.locator(".conversation .card"));
  });
}

test("Settings says what an iPhone has and offers notifications", async ({ page }) => {
  await open(page, signedIn());
  await page.getByTestId("settings-button").click();
  const settings = page.getByTestId("settings");
  await expect(settings).toContainText("Its key is kept in the iPhone keychain.");
  await expect(settings).toContainText(/for iPhone\./);
  await expect(settings).not.toContainText("Android");
  await page.getByTestId("settings-notifications").click();
  await expect(page.getByTestId("notifications")).toContainText("A session needs you");
});

test("one permission follows opt-in and the phone keeps its choices across a refusal", async ({ page }) => {
  await open(page, signedIn({
    system: { enabled: false, blocked: [], services: true },
    accountSettings: { ...ACCOUNT, notifications: { choices: { on: false, machines: [], projects: {} }, projects: [] } },
  }));
  await page.getByTestId("settings-button").click();
  await page.getByTestId("settings-notifications").click();
  await expect(page.getByText("When a session needs you")).toBeVisible();
  await expect(page.locator("body")).not.toHaveAttribute("data-prompt", "requested");
  await page.getByTestId("notification-enable").click();
  await expect(page.locator("body")).toHaveAttribute("data-prompt", "requested");
  await expect(page.getByTestId("notification-blocked")).toHaveCount(1);
  await page.getByText("Open Settings", { exact: true }).click();
  await expect(page.locator("body")).toHaveAttribute("data-channel", "");
  await page.evaluate(() => (window.ChordSystem as unknown as { notices(on: boolean, id: string): void }).notices(true, ""));
  await expect(page.getByTestId("notification-blocked")).toHaveCount(0);
  for (const name of ["Questions", "Permissions", "Finished turns"])
    await expect(page.getByRole("switch", { name })).toBeChecked();
});

test("a cold notification tap survives a cancelled unlock", async ({ page }) => {
  await open(page, signedIn({ gate: "locked", unlocks: ["cancelled"], resolutions: [{
    machine: STUDIO, token: "relay", request: null, title: "Relay", project: null, name: null,
  }] }));
  await expect(page.getByTestId("locked")).toBeVisible();
  await expect(page.getByTestId("conversation-title")).toHaveCount(0);
  expect(await page.evaluate(() => window.ChordSystem?.pendingNotice?.())).toBe("opaque");
  await page.getByTestId("unlock").click();
  await expect(page.getByTestId("conversation-title")).toContainText("Bound the relay");
  await expect.poll(() => page.evaluate(() => window.ChordSystem?.pendingNotice?.())).toBe("");
  expect(await page.evaluate(() => {
    const bridge = window.ChordSystem as unknown as { notices(on: boolean, id: string): void };
    bridge.notices(true, "opaque");
    return window.ChordSystem?.pendingNotice?.();
  })).toBe("");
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

/** What a press lands on: the button of that place, by its words. */
const pressed = (page: Page, x: number, y: number) =>
  page.evaluate(([x, y]) => {
    const under = document.elementFromPoint(x, y)?.closest("button, label, input");
    return under?.getAttribute("aria-label") ?? under?.textContent?.trim() ?? null;
  }, [x, y]);

/** The rows of the page a press on this button lands on, down its middle. */
const reach = (locator: Locator) =>
  locator.evaluate((button) => {
    const own = button.getBoundingClientRect();
    const x = own.x + own.width / 2;
    const rows = [];
    for (let y = Math.floor(own.y - 40); y < own.bottom + 40; y += 1)
      if (button.contains(document.elementFromPoint(x, y + 0.5))) rows.push(y);
    return { from: rows[0], to: rows.at(-1)! + 1, rows: rows.length };
  });

test("messages waiting for sessions that are gone keep their presses off each other and off Search", async ({ page }) => {
  const boxes = ["one", "two"].map((token) => ({
    machine: STUDIO, token, text: "", images: [], missingImages: false, doubts: [],
    unsent: [{ id: token, at: NOW, text: "Later", images: [], state: "waiting", error: null, alike: 0, doubtful: false, asked: false }],
  }));
  await open(page, signedIn({ outgoing: JSON.stringify({ version: 1, boxes }) }));
  const waiting = page.getByTestId("outgoing-session");
  await expect(waiting).toHaveCount(2);
  const [first, second] = [await reach(waiting.nth(0)), await reach(waiting.nth(1))];
  for (const one of [first, second]) expect(one.rows).toBeGreaterThanOrEqual(47);
  expect(second.from).toBeGreaterThanOrEqual(first.to);
  const search = await box(page.locator(".search"));
  expect(second.to).toBeLessThanOrEqual(search.y + 1);
  expect(await pressed(page, search.x + search.width / 2, search.y + 2)).toBe("Search sessions and projects");
});

test("a chip's presses end where Search ends, and the banner keeps its own apart", async ({ page }) => {
  await open(page, signedIn());
  const chip = page.getByTestId("machine-chip").first();
  const over = await reach(chip);
  expect(over.rows).toBeGreaterThanOrEqual(47);
  const search = await box(page.locator(".search"));
  expect(over.from).toBeGreaterThanOrEqual(search.y + search.height);

  await page.evaluate(async () => {
    const path = "/src/notifications.svelte.ts";
    const { message } = await import(/* @vite-ignore */ path);
    message("Notification details unavailable.", () => {});
  });
  const banner = page.getByTestId("notice-message");
  const [whole, dismiss, again] = await Promise.all(
    [banner, banner.getByRole("button", { name: "Dismiss" }), banner.getByRole("button", { name: "Try again" })].map(box),
  );
  expect((await reach(chip)).to).toBeLessThanOrEqual(whole.y);
  const middle = whole.y + whole.height / 2;
  const right = whole.x + whole.width;
  expect(await pressed(page, right - 47, middle)).toBe("Dismiss");
  expect(await pressed(page, right - 1, whole.y + 1)).toBe("Dismiss");
  expect(await pressed(page, again.x + again.width - 1, middle)).toBe("Try again");
  expect(again.x + again.width).toBeLessThanOrEqual(right - 48);
  expect(dismiss.width).toBe(28);
});

test("back puts the view menu away", async ({ page }) => {
  await open(page, signedIn());
  await page.getByTestId("view-button").click();
  await expect(page.getByTestId("view-menu")).toBeVisible();
  await page.goBack();
  await expect(page.getByTestId("view-menu")).toHaveCount(0);
  await expect(page.getByTestId("sessions")).toBeVisible();
  // A choice puts it away too, and leaves nothing to go back over.
  await page.getByTestId("view-button").click();
  await page.getByTestId("view-group-project").click();
  await expect(page.getByTestId("view-menu")).toHaveCount(0);
  await page.getByTestId("settings-button").click();
  await page.goBack();
  await expect(page.getByTestId("sessions")).toBeVisible();
});

test("the page tells when text is selected, and goes back only with none", async ({ page }) => {
  await open(page, signedIn());
  await page.getByTestId("session-row").filter({ hasText: "Bound the relay" }).click();
  const field = page.getByTestId("composer-field");
  await field.fill("some words");
  const back = () => page.evaluate(() => (window.ChordSystem as unknown as { back(): void }).back());
  await field.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(0, 4));
  await expect.poll(async () => (await heard(page)).selecting).toBe(true);
  await back();
  await expect(page.getByTestId("conversation")).toBeVisible();
  await field.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(4, 4));
  await expect.poll(async () => (await heard(page)).selecting).toBe(false);
  await back();
  await expect(page.getByTestId("conversation")).toHaveCount(0);
});

test("on its side, an attached image leaves the controls and the words in sight", async ({ page }) => {
  await page.setViewportSize(LOW);
  await open(page, signedIn({ insets: LOW_KEYBOARD }));
  await page.getByTestId("session-row").filter({ hasText: "Bound the relay" }).click();
  const field = page.getByTestId("composer-field");
  const picked = page.waitForEvent("filechooser");
  await page.getByTestId("attach").click();
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
  await (await picked).setFiles({ name: "one.png", mimeType: "image/png", buffer: Buffer.from(png, "base64") });
  await expect(page.getByTestId("remove-image")).toBeVisible();
  await field.fill("one\ntwo\nthree\nfour\nfive\nsix\nseven");
  const floor = LOW.height - LOW_KEYBOARD.keyboard;
  for (const id of ["send", "attach", "composer-controls"]) {
    const control = await box(page.getByTestId(id));
    expect(control.y + control.height, id).toBeLessThanOrEqual(floor);
    expect(control.height, id).toBe(48);
  }
  for (const seen of [field, page.getByTestId("composer-images")]) {
    const part = await box(seen);
    expect(part.height).toBeGreaterThanOrEqual(24);
    expect(part.y + part.height).toBeLessThanOrEqual((await box(page.getByTestId("send"))).y);
    expect(part.y).toBeGreaterThanOrEqual((await box(page.getByTestId("back"))).y + 40);
  }
});

test("turned on its side with the keyboard up, the field shows the line being written", async ({ page }) => {
  await open(page, signedIn());
  await page.getByTestId("session-row").filter({ hasText: "Bound the relay" }).click();
  const field = page.getByTestId("composer-field");
  await field.click();
  await field.fill("one\ntwo\nthree\nfour\nfive\nsix\nseven");
  expect((await box(field)).height).toBe(168);
  await page.setViewportSize(LOW);
  await moveInsets(page, LOW_KEYBOARD);
  await expect.poll(async () => (await box(field)).height).toBeLessThan(100);
  await expect.poll(() => field.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(2);
});

test("on its side, a sheet's close button keeps clear of the notch", async ({ page }) => {
  await page.setViewportSize({ width: 956, height: 440 });
  await open(page, signedIn({ insets: { top: 0, right: 62, bottom: 21, left: 0 } }));
  await page.getByTestId("session-row").filter({ hasText: "Bound the relay" }).click();
  await page.getByTestId("composer-controls").click();
  const close = await box(page.getByRole("button", { name: "Close Composer controls" }));
  expect(close.x + close.width).toBeLessThanOrEqual(956 - 62);
});

const textSize = (page: Page) => page.evaluate(() => document.documentElement.style.getPropertyValue("--text-size"));

test("the page's text is told the share the iPhone's text size is of the standard one", async ({ page }) => {
  await open(page);
  expect(await textSize(page)).toBe("100%");
  await sizeText(page, 23);
  await expect.poll(() => textSize(page)).toBe("135%");
  await sizeText(page, 14);
  await expect.poll(() => textSize(page)).toBe("82%");
  // The sizes for accessibility count as the largest of the others.
  await sizeText(page, 53);
  await expect.poll(() => textSize(page)).toBe("135%");
});

for (const [name, viewport, insets] of [
  ["a small iPhone", { width: 375, height: 667 }, { top: 20, right: 0, bottom: 0, left: 0 }],
  ["a small iPhone on its side", LOW, LOW_KEYBOARD],
] as const) {
  test(`the largest text keeps the page in ${name}`, async ({ page }) => {
    await page.setViewportSize(viewport);
    await open(page, signedIn({ insets, textSize: 23 }));
    const row = page.getByTestId("session-row").filter({ hasText: "Bound the relay" });
    const title = row.getByText("Bound the relay");
    const before = (await box(title)).height;
    await drawTextSize(page);
    await expect.poll(async () => (await box(title)).height / before).toBeCloseTo(1.35, 1);
    const within = async () => expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(viewport.width);
    await within();
    // The mark stands at the middle of the title's line.
    const [mark, line] = [await box(row.locator(".dot")), await box(title)];
    expect(Math.abs(mark.y + mark.height / 2 - line.y - line.height / 2)).toBeLessThan(2);

    await row.click();
    const field = page.getByTestId("composer-field");
    await field.fill("one line");
    await expect.poll(async () => (await box(field)).height).toBeGreaterThan(32);
    await within();
    const floor = viewport.height - ("keyboard" in insets ? insets.keyboard : 0);
    for (const id of ["send", "attach", "composer-controls"]) {
      const control = await box(page.getByTestId(id));
      expect(control.y + control.height, id).toBeLessThanOrEqual(floor);
      expect((await box(field)).y + (await box(field)).height, id).toBeLessThanOrEqual(control.y + 1);
    }
  });
}
