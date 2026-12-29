// A sheet or a menu belongs to the control that opened it. Only a lock or a
// restart brings one back.
import { expect, test, type Page } from "@playwright/test";
import { ASKS_TO_RUN, READY, relayHistory, relaySnapshot } from "../conversations";
import { machine, session, STUDIO } from "../lists";
import type { SessionsList } from "../../src/phone";
import type { Job } from "../../src/projects.svelte";
import { heard, installFakePhone, setSessions, tellEvent, tellGate, type FakePhone } from "./fake";

const walk = session("walk", "Walk", { held: true });
const list = (sessions = [walk], over = {}): SessionsList => ({
  inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "Studio", over)], sessions,
});
const modes = { ...READY, modes: [{ value: "default", name: "Ask", description: null }, { value: "bypassPermissions", name: "Bypass", description: null }] };
function options(): FakePhone {
  const snapshot = relaySnapshot(false);
  return { sessions: list(), conversations: { walk: {
    snapshot: { ...snapshot, ready: modes, settings: { ...snapshot.settings, mode: "default" } },
    history: relayHistory(),
  } } };
}
async function open(page: Page, phone = options()) {
  await installFakePhone(page, phone);
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("composer-field")).toBeVisible();
}
async function openSheet(page: Page, sheet: "compact" | "confirm") {
  await page.getByTestId("composer-controls").click();
  const controls = page.getByTestId("controls-sheet");
  if (sheet === "compact") await controls.getByRole("button", { name: "Compact" }).click();
  else {
    await controls.getByRole("button", { name: /Permission mode/ }).click();
    await page.getByTestId("mode-sheet").getByRole("button", { name: /Bypass/ }).click();
  }
  await expect(page.getByTestId(`${sheet}-sheet`)).toBeVisible();
}
/** Taps Allow twice at one spot, the second time once the composer has come up
    and before taps are taken again, and tells what the computer was asked to
    do. WebKit drops a tap that arrives while its target is being replaced. */
async function allowTwice(page: Page) {
  const allow = page.getByTestId("choice-allow");
  await expect(allow).toBeEnabled();
  await expect(page.locator("[data-testid$=-sheet]")).toHaveCount(0);
  const box = (await allow.boundingBox())!;
  await page.evaluate(() => {
    const taps = window as unknown as { taps: number };
    taps.taps = 0;
    // A tap that is not taken can go by without any mouse event.
    window.addEventListener("touchstart", () => { taps.taps += 1; }, true);
  });
  await holdRest(page);
  await page.touchscreen.tap(box.x + 30, box.y + box.height / 2);
  await expect(page.getByTestId("composer-field")).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("data-rest", "answer");
  await page.touchscreen.tap(box.x + 30, box.y + box.height / 2);
  await expect.poll(() => page.evaluate(() => (window as unknown as { taps: number }).taps)).toBe(2);
  await expect(page.locator("[role=dialog], dialog[open]")).toHaveCount(0);
  await expect(page.getByTestId("composer-field")).not.toBeFocused();
  await letGo(page);
  return (await heard(page)).calls.map(call => call.method).filter(method => /answer|reply|compact|configure|interrupt|send/.test(method));
}

for (const sheet of ["compact", "confirm"] as const) {
  test(`a double tap on Allow presses nothing else, with the ${sheet} sheet open before`, async ({ page }) => {
    await open(page);
    await openSheet(page, sheet);
    await tellEvent(page, ASKS_TO_RUN);
    expect(await allowTwice(page)).toEqual(["integrated_answer"]);
  });

  test(`a request asked while locked takes the place of the ${sheet} sheet`, async ({ page }) => {
    await open(page);
    await openSheet(page, sheet);
    await tellGate(page, { state: "locked", ask: false });
    await expect(page.getByTestId("locked")).toBeVisible();
    await tellEvent(page, ASKS_TO_RUN);
    await tellGate(page, { state: "open", ask: false });
    expect(await allowTwice(page)).toEqual(["integrated_answer"]);
  });
}

/** Keeps the half second without taps from ending until it is let go, so a
    slow machine cannot tap too late. */
async function holdRest(page: Page) {
  await page.evaluate(() => {
    const real = window.setTimeout;
    const held: (() => void)[] = [];
    window.setTimeout = ((run: () => void, after?: number, ...rest: unknown[]) =>
      after === 500 ? (held.push(run), 0) : real(run, after, ...rest)) as typeof window.setTimeout;
    (window as unknown as { letGo: () => void }).letGo = () => {
      window.setTimeout = real;
      for (const run of held) run();
    };
  });
}
const letGo = (page: Page) => page.evaluate(() => (window as unknown as { letGo: () => void }).letGo());
const pressed = async (page: Page) => (await heard(page)).calls.map(call => call.method).filter(method => /answer|interrupt|send/.test(method));

for (const [button, running] of [["Stop", true], ["Send", false]] as const) {
  test(`a quick tap on ${button} after Allow does nothing, wherever it is`, async ({ page }) => {
    const phone = options();
    phone.conversations!.walk.snapshot = relaySnapshot(running);
    await open(page, phone);
    if (!running) await page.getByTestId("composer-field").fill("Half a thought");
    const last = page.getByTestId("composer").getByRole("button", { name: button });
    const box = (await last.boundingBox())!;
    const spot = [box.x + box.width / 2, box.y + box.height / 2] as const;
    await tellEvent(page, ASKS_TO_RUN);
    await expect(page.getByTestId("choice-allow")).toBeEnabled();
    await holdRest(page);
    await page.getByTestId("choice-allow").tap();
    await expect(last).toBeVisible();
    expect((await last.boundingBox())!.y).toBeCloseTo(box.y, 0);
    await page.touchscreen.tap(...spot);
    // The bar at the top has not moved, and still takes taps.
    await page.getByTestId("top-menu").tap();
    await expect(page.getByTestId("session-menu")).toBeVisible();
    expect(await pressed(page)).toEqual(["integrated_answer"]);
    await letGo(page);
    await page.goBack();
    await expect(page.getByTestId("session-menu")).toHaveCount(0);
    await last.tap();
    await expect.poll(() => pressed(page)).toEqual(["integrated_answer", running ? "integrated_interrupt" : "integrated_send"]);
  });
}

test("a second tap on Unlock presses nothing in the sheet that comes back", async ({ page }) => {
  await open(page);
  await openSheet(page, "compact");
  const cancel = page.getByTestId("compact-sheet").getByRole("button", { name: "Cancel" });
  const box = (await cancel.boundingBox())!;
  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await holdRest(page);
  await tellGate(page, { state: "open", ask: false });
  await expect(cancel).toBeVisible();
  await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2);
  await expect(cancel).toBeVisible();
  await letGo(page);
  await cancel.tap();
  await expect(page.getByTestId("compact-sheet")).toHaveCount(0);
});

test("a request asked before a restart takes the place of the sheet", async ({ page, context }) => {
  await open(page);
  await openSheet(page, "compact");
  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await page.close();
  const next = await context.newPage();
  const phone = options();
  phone.conversations!.walk.snapshot!.requests = [ASKS_TO_RUN as never];
  await installFakePhone(next, phone);
  await next.goto("/");
  expect(await allowTwice(next)).toEqual(["integrated_answer"]);
});

test("a row's menu does not open again as its session comes back", async ({ page }) => {
  const other = session("other", "Other", { held: true });
  await installFakePhone(page, { sessions: list([walk, other]) });
  await page.goto("/");
  const row = page.locator('[data-testid="session-row"][data-token="walk"]');
  await row.dispatchEvent("contextmenu");
  await expect(page.getByTestId("session-menu")).toBeVisible();
  await setSessions(page, list([other]));
  await expect(row).toHaveCount(0);
  await expect(page.getByTestId("session-menu")).toHaveCount(0);
  await setSessions(page, list([walk, other]));
  await expect(row).toBeVisible();
  await expect(page.getByTestId("session-menu")).toHaveCount(0);
  await row.dispatchEvent("contextmenu");
  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await tellGate(page, { state: "open", ask: false });
  await expect(page.getByTestId("session-menu")).toBeVisible();
});

test("a conversation's menu does not open again as its session comes back", async ({ page }) => {
  await open(page);
  await page.getByTestId("top-menu").click();
  await expect(page.getByTestId("session-menu")).toBeVisible();
  await setSessions(page, list([]));
  await expect(page.getByTestId("conversation-gone")).toBeVisible({ timeout: 10_000 });
  await expect(page.getByTestId("session-menu")).toHaveCount(0);
  await setSessions(page, list());
  await expect(page.getByTestId("conversation-gone")).toHaveCount(0);
  await expect(page.getByTestId("session-menu")).toHaveCount(0);
});

test("the view menu is closed after a notification took its place", async ({ page }) => {
  await installFakePhone(page, { ...options(), tapped: "", system: { services: true, enabled: true, blocked: [] },
    resolutions: [{ machine: STUDIO, token: "walk", request: null, name: null, title: "Walk", project: null }] });
  await page.goto("/");
  await page.getByTestId("view-button").click();
  await expect(page.getByTestId("view-menu")).toBeVisible();
  await page.evaluate(() => {
    const system = window.ChordSystem as unknown as { notices?(on: boolean, id: string): void; pendingNotice(): string | null; consumedNotice(): void };
    if (system.notices) return system.notices(true, "opaque");
    let id: string | null = "opaque";
    system.pendingNotice = () => id;
    system.consumedNotice = () => { id = null; };
    window.dispatchEvent(new Event("chord-notifications"));
  });
  await expect(page.getByTestId("conversation")).toBeVisible();
  await page.goBack();
  await expect(page.getByTestId("sessions")).toBeVisible();
  await expect(page.getByTestId("view-menu")).toHaveCount(0);
});

test("the question to cancel a clone goes with the clone", async ({ page }) => {
  const clone: Job = {
    at: Date.now() - 180_000, id: "job", path: "/dev", project: "/dev/recipes", name: "recipes", state: "cloning", percent: 71,
    text: "Add a page for soups", url: "team/recipes", agent: "claude-code", token: null, kind: null,
    agents: [{ value: "claude-code", name: "Claude Code" }], signedOut: false,
  };
  const making = (jobs: Job[]) => list([walk], { phoneStart: true, phoneMakeProjects: true, projectJobs: jobs });
  await installFakePhone(page, { sessions: making([clone]) });
  await page.goto("/");
  await page.getByTestId("clone-progress").click();
  await expect(page.getByTestId("cancel-clone")).toBeVisible();
  await setSessions(page, making([{ ...clone, state: "failed", kind: "unreachable" }]));
  await expect(page.getByTestId("cancel-clone")).toHaveCount(0);
  await setSessions(page, making([clone]));
  await expect(page.getByTestId("clone-progress")).toBeVisible();
  await expect(page.getByTestId("cancel-clone")).toHaveCount(0);
});
