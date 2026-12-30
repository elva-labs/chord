import { expect, test, type Page } from "@playwright/test";
import { NOW, STUDIO, mockupList } from "../lists";
import { relayDone, relaySnapshot } from "../conversations";
import { heard, installFakePhone, tellGate, type FakePhone } from "./fake";

const NEVER_ASKED = { services: true, enabled: false, asked: false, blocked: [] };

async function open(page: Page, options: FakePhone = {}) {
  await page.clock.install({ time: NOW });
  await installFakePhone(page, {
    sessions: mockupList(),
    system: NEVER_ASKED,
    hints: { on: null, shown: [] },
    insets: { top: 24, right: 0, bottom: 24, left: 0, keyboard: 0 },
    accountSettings: {
      name: "Sample Person", login: "sample", picture: null,
      devices: [{ id: "phone", name: "Sample Pixel", current: true, added: 1797292800, lastSeen: 0, addedBy: STUDIO, platform: "android" }],
      notifications: { choices: { on: false, machines: [], projects: {} }, projects: [] },
    },
    conversations: { relay: { snapshot: relaySnapshot(false), history: relayDone() } },
    ...options,
  });
  await page.goto("/");
  await expect(page.getByTestId("sessions")).toBeVisible();
}
async function toRelay(page: Page) {
  await page.getByText("Bound the relay").first().click();
  await expect(page.getByTestId("conversation-card")).toHaveAttribute("data-phase", "open");
}
async function send(page: Page, text: string) {
  await page.getByTestId("composer-field").fill(text);
  await page.getByTestId("send").click();
  await expect(page.getByTestId("conversation-card").getByText(text)).toBeVisible();
}
const hint = (page: Page) => page.getByTestId("hint");
const told = async (page: Page) => (await heard(page)).hints?.shown ?? [];
const top = async (page: Page, id: string) => (await page.getByTestId(id).boundingBox())!.y;

test("the hint comes with a sent message and leads to the notifications", async ({ page }) => {
  await open(page);
  await toRelay(page);
  await expect(hint(page)).toHaveCount(0);
  await send(page, "Also run the relay tests");
  await expect(hint(page)).toHaveText("Get a notification when it is done");
  const [row, composer] = [(await hint(page).boundingBox())!, (await page.getByTestId("composer").boundingBox())!];
  expect(row.height).toBe(48);
  expect(Math.abs(row.y + row.height - composer.y)).toBeLessThan(1);
  // The message stands over the row, not under it.
  const said = (await page.getByText("Also run the relay tests").boundingBox())!;
  expect(said.y + said.height).toBeLessThanOrEqual(row.y);
  for (const button of ["hint-do", "hint-dismiss"])
    expect((await page.getByTestId(button).boundingBox())!.height).toBe(48);

  await page.getByTestId("hint-do").click();
  await expect(page.getByTestId("notifications")).toContainText("When a session needs you");
  expect(await told(page)).toEqual(["phoneNotifications"]);
  await page.getByTestId("back").click();
  await send(page, "And tell me what failed");
  await expect(hint(page)).toHaveCount(0);
});

test("writing sends the hint away, its row stays, and too short a look does not count", async ({ page }) => {
  await open(page);
  await toRelay(page);
  await send(page, "First words");
  await expect(hint(page)).toBeVisible();
  await page.clock.runFor(4000);
  const before = [await top(page, "composer"), await top(page, "hint")];
  await page.getByTestId("composer-field").fill("S");
  await expect(hint(page)).toHaveCSS("opacity", "0");
  await expect(hint(page)).toHaveAttribute("inert", "");
  expect([await top(page, "composer"), await top(page, "hint")]).toEqual(before);
  await page.clock.runFor(5000);
  expect(await told(page)).toEqual([]);

  await send(page, "Second words");
  await expect(hint(page)).toHaveCSS("opacity", "1");
  await page.clock.runFor(5000);
  await expect.poll(() => told(page)).toEqual(["phoneNotifications"]);
  await expect(hint(page)).toHaveCSS("opacity", "1");
  await send(page, "Third words");
  await expect(hint(page)).toHaveCount(0);
});

test("the first message of a session started here brings it too", async ({ page }) => {
  const sessions = mockupList();
  sessions.machines[0].phoneStart = true;
  await open(page, { sessions, lostStart: "new" });
  await page.getByTestId("new-session-button").click();
  await page.getByTestId("new-message").fill("Check the timetable");
  await page.getByTestId("start-session").click();
  await expect(page.getByRole("alert")).toContainText("connection closed");
  await page.getByTestId("start-session").click();
  await expect(page.getByTestId("conversation-card")).toContainText("Check the timetable");
  await expect(hint(page)).toBeVisible();
  // Coming back to it is no message sent.
  await page.getByTestId("composer-field").fill("S");
  await expect(hint(page)).toHaveCSS("opacity", "0");
  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await tellGate(page, { state: "open", ask: false });
  await expect(page.getByTestId("composer-field")).toHaveValue("S");
  await expect(hint(page)).toHaveCount(0);
});

test("time with something over the conversation does not count", async ({ page }) => {
  await open(page);
  await toRelay(page);
  await send(page, "First words");
  await expect(hint(page)).toBeVisible();
  await page.getByTestId("composer-controls").click();
  await expect(page.getByTestId("controls-sheet")).toBeVisible();
  await page.clock.runFor(8000);
  expect(await told(page)).toEqual([]);
});

test("dismissing it moves nothing and ends it", async ({ page }) => {
  await open(page);
  await toRelay(page);
  await send(page, "First words");
  const before = await top(page, "composer");
  await page.getByTestId("hint-dismiss").click();
  await expect(hint(page)).toHaveCSS("opacity", "0");
  expect(await top(page, "composer")).toBe(before);
  // A tap leaves the keyboard as it is.
  await expect(page.getByTestId("composer-field")).toBeFocused();
  expect(await told(page)).toEqual(["phoneNotifications"]);
});

test("one the account was not told of stays over, and is told after the next unlock", async ({ page }) => {
  await open(page);
  await toRelay(page);
  await send(page, "First words");
  const refuse = (is: boolean) => page.evaluate((is) => ((window as unknown as { __REFUSE_HINTS__: boolean }).__REFUSE_HINTS__ = is), is);
  const unlock = async () => {
    await tellGate(page, { state: "locked", ask: false });
    await expect(page.getByTestId("locked")).toBeVisible();
    await tellGate(page, { state: "open", ask: false });
    await expect(page.getByTestId("composer-field")).toBeVisible();
  };
  await refuse(true);
  await page.getByTestId("hint-dismiss").click();
  await expect(hint(page)).toHaveCSS("opacity", "0");
  await page.clock.fastForward("24:00:00");
  await unlock();
  await send(page, "Second words");
  await expect(hint(page)).toHaveCount(0);
  expect(await told(page)).toEqual([]);
  await refuse(false);
  await unlock();
  await expect.poll(() => told(page)).toEqual(["phoneNotifications"]);
});

for (const [why, options] of [
  ["Chord is blocked", { system: { ...NEVER_ASKED, asked: true } }],
  ["the app cannot tell whether anyone was asked", { system: { ...NEVER_ASKED, asked: undefined } }],
  ["it was shown on another device", { hints: { on: null, shown: ["phoneNotifications"] } }],
  ["hints are off", { hints: { on: false, shown: [] } }],
  ["the account's hints were not read", { hints: undefined }],
] as [string, FakePhone][]) {
  test(`no hint where ${why}`, async ({ page }) => {
    await open(page, options);
    await toRelay(page);
    await send(page, "First words");
    await expect(hint(page)).toHaveCount(0);
  });
}

test("no hint on a phone on its side", async ({ page }) => {
  await page.setViewportSize({ width: 844, height: 390 });
  await open(page);
  await toRelay(page);
  await send(page, "First words");
  await expect(hint(page)).toHaveCount(0);
});

test("whoever opened the notifications page never sees the hint", async ({ page }) => {
  await open(page);
  await page.getByTestId("settings-button").click();
  await page.getByTestId("settings-notifications").click();
  await expect(page.getByTestId("notifications")).toBeVisible();
  await expect.poll(() => told(page)).toEqual(["phoneNotifications"]);
  await page.getByTestId("back").click();
  await page.getByTestId("back").click();
  await toRelay(page);
  await send(page, "First words");
  await expect(hint(page)).toHaveCount(0);
});

test("the switch in Settings turns hints off for the account", async ({ page }) => {
  await open(page);
  await page.getByTestId("settings-button").click();
  const row = page.getByRole("switch", { name: "Hints" });
  await expect(row).toBeChecked();
  await expect(row).toContainText("A line now and then about something Chord can do. Each shows once.");
  await row.click();
  await expect(row).not.toBeChecked();
  await expect.poll(async () => (await heard(page)).hints?.on).toBe(false);
  await page.getByTestId("back").click();
  await toRelay(page);
  await send(page, "First words");
  await expect(hint(page)).toHaveCount(0);
});

for (const look of ["modern", "terminal"] as const) {
  for (const mode of ["light", "dark"] as const) {
    test(`the hint and its switch fit, ${mode}, ${look}`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: mode });
      await page.setViewportSize({ width: 360, height: 740 });
      await open(page, { appearance: { look: { look, palette: "teal" }, themes: [] } });
      const shots = process.env.CHORD_PHONE_SHOTS;
      const name = `${test.info().project.name}-${look}-${mode}`;
      await page.getByTestId("settings-button").click();
      await expect(page.getByTestId("settings-hints")).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
      if (shots) await page.screenshot({ path: `${shots}/${name}-settings.png`, scale: "css" });
      await page.getByTestId("back").click();
      await toRelay(page);
      await send(page, "Also run the relay tests");
      const words = page.getByTestId("hint-do");
      await expect(words).toBeVisible();
      expect(await words.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
      if (shots) await page.screenshot({ path: `${shots}/${name}-hint.png`, scale: "css" });
    });
  }
}
