import { expect, test, type Page } from "@playwright/test";
import type { FakeIntegrated } from "../fakeIntegrated";
import type { SessionHereRow } from "../../src/lib/core";
import { installFakeCore } from "./fake";

// A session of a machine that cannot be opened reads as the last copy the
// account holds of it, read only, and opens live in the copy's place once
// its machine is back.

const CHORD = "/home/ada/chord";
const IDENTITY = { remote: "github.com/elva-labs/chord" };
const THERE = "chord://m-juniper/Users/ada/chord";
const COPY_DIR = "/tmp/chord-copy-1/account";
/** The afternoon of a day, so no time in a test falls on the day before. */
const NOW = new Date(2026, 9, 14, 15, 0).getTime();
const AT = new Date(2026, 9, 14, 14, 20).getTime();
test.use({ locale: "en-GB" });

/** Set to a folder, the tests leave a screenshot of each state there. */
const SHOTS = process.env.CHORD_COPY_SHOTS;

const tide = {
  token: "t-tide",
  project: "p-chord",
  title: "Tide times",
  harness: "claude-code",
  harnessAccount: null,
  started: NOW - 3 * 3_600_000,
  lastTurn: AT,
  machineId: "m-juniper",
  machine: "Juniper",
  turn: "idle",
  turnAt: null,
  work: null,
  workAt: null,
  worktree: null,
  notes: { brief: null, notes: [], items: [] },
  copy: { head: "h-1", at: AT } as { head: string; at: number } | null,
};
const berth = { ...tide, token: "t-berth", title: "Search by berth", machineId: "m-willow", machine: "Willow", copy: null };

const held: SessionHereRow = {
  token: tide.token, project: THERE, title: tide.title, harness: tide.harness,
  conversation: "conv-tide", harnessAccount: null, started: tide.started, lastTurn: tide.lastTurn,
  running: false, cwd: null, starter: null, run: null, model: null, mode: null, unread: false,
  terminal: false, waits: null, effort: null, profile: null, readsOnly: false,
};

const here = (head = "h-1", session = "copy-tide", at = AT) => ({
  state: "here", agent: "claude-code", project: CHORD, cwd: CHORD, session, configDir: COPY_DIR, head, at,
});

/** `connecting` is this machine's own connection to the relay dropped. */
type Relay = "online" | "asleep" | "closed" | "connecting";
const relayWith = (state: Relay) => ({
  relay: { state: state === "connecting" ? "connecting" : "connected" },
  machines: [{
    device: "d-juniper", machine: "m-juniper", name: "Juniper", platform: "macos",
    state: state === "connecting" ? "online" : state, choosable: state === "online" || state === "connecting", chordVersion: "1.0.0", lastSeen: Math.floor(NOW / 1000) - 40 * 60,
  }],
});

type Written = Parameters<FakeIntegrated["transcript"]>[1];
type W = {
  __integrated: FakeIntegrated;
  __accountCalls: [string, ...unknown[]][];
  __lastCopy: Record<string, unknown>;
  __lastCopyHeld: (() => void)[];
  __setRelay: (read: unknown) => void;
  __setAccountOverview: (overview: unknown) => void;
  __continueChecks: Record<string, unknown>;
  __relayOpenHold?: Promise<void>;
  __letOpen: () => void;
  __remoteCalls: string[];
  __settingsChanged: (settings: unknown) => void;
};

const SAID = "The tide table now follows the harbour you pick, and falls back to the nearest one with data.";

/** One turn as the mockup has it: what was asked, two steps, the answer. */
const short: Written = [
  { at: AT - 4000, event: { type: "message", message: "m-1", text: "Show today's tide times when I press a harbour", images: [], parent: null } },
  { at: AT - 3000, event: { type: "turnStarted", messages: ["m-1"] } },
  ...[["Edit", "edit", { file_path: `${CHORD}/src/map/TidePanel.tsx`, old_string: "a", new_string: "b" }], ["Bash", "execute", { command: "npm test -- tides" }]].flatMap(([name, kind, input], i) => [
    { at: AT - 2000, event: { type: "toolStarted", call: `c-${i}`, parent: null, name, kind } },
    { at: AT - 2000, event: { type: "toolInput", call: `c-${i}`, parent: null, delta: null, input, truncated: false } },
    { at: AT - 2000, event: { type: "toolFinished", call: `c-${i}`, parent: null, output: "", error: false, truncated: false, changes: [] } },
  ]),
  { at: AT - 1000, event: { type: "text", block: "b-1", parent: null, text: SAID, done: true } },
  { at: AT, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 3000, usage: null } },
] as unknown as Written;

/** `turns` turns, a minute apart, each a few lines long. */
const long = (turns: number): Written =>
  Array.from({ length: turns }, (_, i) => {
    const at = AT - (turns - i) * 60_000;
    return [
      { at, event: { type: "message", message: `m-${i}`, text: `Question ${i}`, images: [], parent: null } },
      { at: at + 1000, event: { type: "turnStarted", messages: [`m-${i}`] } },
      { at: at + 2000, event: { type: "text", block: `b-${i}`, parent: null, text: `Answer ${i}.\n\n${"It goes on. ".repeat(10 + (i % 7) * 25)}`, done: true } },
      { at: at + 3000, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 2000, usage: null } },
    ];
  }).flat() as unknown as Written;

const overview = (one: Record<string, unknown>) => ({
  signedIn: true, login: "ada", keys: "held", sync: { state: "running" }, lastSynced: NOW, machineName: "Birch",
  projects: [{ id: "p-chord", identity: IDENTITY, name: "chord", sync: true, never: [] }],
  elsewhere: [one, berth],
});
const list = (page: Page, one: Record<string, unknown>) =>
  page.evaluate((said) => (window as unknown as W).__setAccountOverview(said), overview(one));
const relay = (page: Page, state: Relay) =>
  page.evaluate((read) => (window as unknown as W).__setRelay(read), relayWith(state));
const calls = (page: Page, name: string) =>
  page.evaluate((name) => (window as unknown as W).__accountCalls.filter(([one]) => one === name), name);
const row = (page: Page) => page.getByTestId("elsewhere-row").filter({ hasText: tide.title });
const says = (page: Page) => page.getByTestId("move-text").filter({ visible: true });
const thread = (page: Page) => page.getByTestId("away-view").getByTestId("thread");

async function open(
  page: Page,
  { state = "asleep", one = tide, copy = here(), items = short, hold = false, clock = false }: {
    state?: "asleep" | "closed"; one?: Record<string, unknown>; copy?: unknown; items?: Written; hold?: boolean; clock?: boolean;
  } = {},
) {
  // With `clock` the test moves the time itself.
  if (clock) await page.clock.install({ time: NOW });
  else await page.clock.setFixedTime(NOW);
  await installFakeCore(page, {
    open: [CHORD], keepIntegrated: true, keepWorkspace: true,
    projectIdentities: { [CHORD]: { identity: IDENTITY } },
    settings: { integrated: ["claude-code"] },
  });
  await page.addInitScript(({ relay, held, copy, hold }) => {
    localStorage.setItem("fake.relay", JSON.stringify(relay));
    Object.assign(window, { __heldRows: [held], __lastCopy: { [held.token]: copy }, __lastCopyHold: hold });
  }, { relay: relayWith(state), held, copy, hold });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate(({ items, dir }) => {
    const agent = (window as unknown as W).__integrated;
    agent.transcript("copy-tide", items, "claude-code", dir);
    agent.transcript("conv-tide", items);
  }, { items, dir: COPY_DIR });
  await list(page, one);
  const fold = page.getByTestId("elsewhere-fold");
  if ((await fold.getAttribute("aria-expanded")) !== "true") await fold.click();
  await row(page).click();
  await expect(page.getByTestId("away-view")).toBeVisible();
}

async function shoot(page: Page, name: string) {
  if (SHOTS === undefined) return;
  for (const appearance of ["light", "dark"]) {
    await page.evaluate((appearance) => (window as unknown as W).__settingsChanged({ appearance }), appearance);
    await expect(page.locator("html")).toHaveAttribute("data-theme", appearance);
    await page.screenshot({ path: `${SHOTS}/${name}-${appearance}.png`, animations: "disabled" });
  }
}

test("a sleeping machine's session reads as its last copy, and nothing is claimed or sent", async ({ page }) => {
  await open(page);
  await expect(thread(page)).toContainText(SAID);
  await expect(says(page)).toHaveText(/^Juniper is asleep, and this is its copy from 14:20\.$/);
  await expect(page.getByTestId("move-info")).toHaveCount(0);
  await expect(page.getByTestId("move-here")).toBeEnabled();
  await expect(page.getByTestId("away-composer")).toHaveAttribute("aria-disabled", "true");
  await expect(page.getByTestId("composer-input").filter({ visible: true })).toHaveCount(0);
  const box = (await thread(page).boundingBox())!;
  const line = (await page.getByTestId("move-line").boundingBox())!;
  expect(box.height).toBeGreaterThan(300);
  expect(line.y).toBeGreaterThanOrEqual(box.y + box.height - 1);
  await shoot(page, "11-asleep");
  expect((await calls(page, "lastCopy")).map((call) => call.slice(2))).toEqual([[tide.token, CHORD]]);
  for (const name of ["continueChecks", "continue", "sessionHold"]) expect(await calls(page, name)).toHaveLength(0);
  const made = await page.evaluate(() => (window as unknown as W).__integrated.calls.map((call) => call.method));
  expect(made).not.toContain("start");
  expect(made).not.toContain("send");
});

test("a machine closed to others shows the copy too, with where to change it", async ({ page }) => {
  await open(page, { state: "closed" });
  await expect(thread(page)).toContainText(SAID);
  await expect(says(page)).toHaveText(/^Juniper is not open to your other machines, and this is its copy from .+\.$/);
  await expect(page.getByTestId("move-info")).toBeVisible();
  await shoot(page, "11-closed");
});

test("a copy cut off in a turn says how far it goes, and draws nothing as live", async ({ page }) => {
  await open(page, { one: { ...tide, turn: "cutOff" }, items: short.slice(0, -1) });
  await expect(thread(page)).toContainText(SAID);
  await expect(says(page)).toHaveText(/^Juniper fell asleep during a turn, so this goes on from .+\.$/);
  await expect(page.getByTestId("stop").filter({ visible: true })).toHaveCount(0);
  await shoot(page, "12-cut");
});

for (const [why, text, buttons] of [
  ["notSynced", "Juniper is asleep, and its conversation has not reached your account.", []],
  ["removed", "Juniper is asleep, and your account no longer holds its conversation.", []],
  ["damaged", "Juniper is asleep, and its copy in your account is damaged.", []],
  ["newer", "Juniper is asleep, and its copy needs a newer Chord or agent than this machine has.", []],
  ["changing", "Juniper is asleep, and its copy in your account did not match its record.", ["copy-again", "move-here"]],
  ["unreached", "Juniper is asleep, and your account cannot be reached to read its copy.", ["copy-again", "move-here"]],
] as const)
  test(`a copy that is ${why} says so on its line`, async ({ page }) => {
    await open(page, { copy: { state: "none", why, reason: null } });
    await expect(says(page)).toHaveText(text);
    for (const button of ["copy-again", "move-here"])
      await expect(page.getByTestId(button)).toHaveCount((buttons as readonly string[]).includes(button) ? 1 : 0);
    await expect(page.getByTestId("away-hint")).toBeVisible();
    // The row's menu and the tag offer the move just where the line does.
    const movable = (buttons as readonly string[]).includes("move-here") ? 1 : 0;
    await expect(page.getByTestId("elsewhere-machine")).toBeEnabled({ enabled: movable === 1 });
    await row(page).click({ button: "right" });
    await expect(page.getByTestId("session-menu-move-here")).toHaveCount(movable);
  });

test("a session with no copy offers no move where its machine could not be opened either", async ({ page }) => {
  await open(page, { one: { ...tide, copy: null } });
  await page.evaluate(() => localStorage.setItem("fake.relayOpenFails", "it stopped answering"));
  await relay(page, "online");
  await expect(says(page)).toHaveText("Couldn't open Juniper: it stopped answering. Its conversation has not reached your account.");
  await expect(page.getByTestId("move-here")).toHaveCount(0);
  await expect(page.getByTestId("elsewhere-machine")).toBeDisabled();
});

test("Move here asks about a turn running on a machine whose line does not say so", async ({ page }) => {
  await open(page, { state: "closed", one: { ...tide, turn: "running" } });
  await expect(thread(page)).toContainText(SAID);
  await page.evaluate(() => {
    const line = { kind: "runningThere", id: "running", level: "warn", text: "A turn runs there." };
    (window as unknown as W).__continueChecks = {
      "t-tide": {
        token: "t-tide", machineId: "m-juniper", machine: "Juniper", harness: "claude-code", harnessAccount: null, project: "/home/ada/chord",
        into: "checkout", places: [], lines: [line], canContinue: true, warned: true, unsure: null,
      },
    };
  });
  await page.getByTestId("move-here").click();
  await expect(says(page)).toHaveText(/^Juniper was in a turn when it was last heard from, so this goes on from 14:20\.$/);
  await expect(page.getByTestId("move-go")).toBeVisible();
  expect(await calls(page, "continue")).toHaveLength(0);
});

test("a session with no copy in the account says so without asking for one", async ({ page }) => {
  await open(page, { one: { ...tide, copy: null } });
  await expect(says(page)).toHaveText("Juniper is asleep, and its conversation has not reached your account.");
  expect(await calls(page, "lastCopy")).toHaveLength(0);
});

test("a copy that could not be read is read again when asked", async ({ page }) => {
  await open(page, { copy: { state: "none", why: "unreached", reason: "The network is down" } });
  await page.getByTestId("move-info").hover();
  await expect(page.getByRole("tooltip")).toContainText("The network is down");
  await page.evaluate((copy) => ((window as unknown as W).__lastCopy = { "t-tide": copy }), here());
  await page.getByTestId("copy-again").click();
  await expect(thread(page)).toContainText(SAID);
});

test("leaving while the copy is read lets go of it", async ({ page }) => {
  await open(page, { hold: true });
  await expect(page.getByTestId("away-reading")).toBeVisible();
  const [[, id]] = await calls(page, "lastCopy");
  await page.getByTestId("elsewhere-row").filter({ hasText: berth.title }).click();
  await expect.poll(async () => (await calls(page, "lastCopyDone")).map(([, one]) => one)).toContain(id);
  await page.evaluate(() => (window as unknown as W).__lastCopyHeld.forEach((go) => go()));
  await expect(page.getByTestId("away-view")).not.toContainText(SAID);
});

/** Scrolls the thread to the row that holds `text`, a little into it, as
    a reader does, and answers how far it stands from the thread's top. */
async function readTo(page: Page, text: string) {
  const row = page.locator("[data-row]").filter({ visible: true }).filter({ hasText: text });
  await thread(page).hover();
  await expect(async () => {
    if ((await row.count()) === 0) await page.mouse.wheel(0, -900);
    await expect(row).toHaveCount(1, { timeout: 100 });
  }).toPass();
  const top = (await thread(page).boundingBox())!.y;
  await page.mouse.wheel(0, (await row.boundingBox())!.y - top + 40);
  await expect.poll(async () => Math.abs((await row.boundingBox())!.y - top + 40)).toBeLessThan(3);
  return (await row.boundingBox())!.y - top;
}
const standsAt = async (page: Page, view: string, text: string) => {
  const holder = page.getByTestId("thread").filter({ visible: true });
  const row = holder.locator("[data-row]").filter({ hasText: text });
  if ((await page.getByTestId("away-view").count()) !== (view === "copy" ? 1 : 0) || (await row.count()) !== 1) return Infinity;
  return (await row.boundingBox())!.y - (await holder.boundingBox())!.y;
};

for (const turns of [20, 100])
  test(`the live session takes the place of a copy of ${turns} turns where the reader was`, async ({ page }) => {
    await open(page, { items: long(turns) });
    const text = `Answer ${turns - 12}.`;
    const was = await readTo(page, text);
    await relay(page, "online");
    await expect(page.getByTestId("composer-input").filter({ visible: true })).toBeVisible();
    await expect.poll(async () => Math.abs((await standsAt(page, "live", text)) - was)).toBeLessThan(3);
    await expect.poll(() => calls(page, "lastCopyDone")).toHaveLength(1);
  });

test("a newer copy takes the place of the one on screen where the reader was", async ({ page }) => {
  await open(page, { items: long(30) });
  const was = await readTo(page, "Answer 18.");
  await page.evaluate(({ items, dir, copy }) => {
    const w = window as unknown as W;
    w.__integrated.transcript("copy-newer", items, "claude-code", dir);
    w.__lastCopy = { "t-tide": copy };
  }, { items: [...long(30), ...short], dir: COPY_DIR, copy: here("h-2", "copy-newer") });
  await list(page, { ...tide, copy: { head: "h-2", at: AT + 60_000 } });
  await expect.poll(() => calls(page, "lastCopyDone")).toHaveLength(1);
  await expect.poll(async () => Math.abs((await standsAt(page, "copy", "Answer 18.")) - was)).toBeLessThan(3);
});

test("the copy stays on screen and the keyboard where it is while the machine opens", async ({ page }) => {
  await open(page);
  await expect(thread(page)).toContainText(SAID);
  await page.keyboard.press("ControlOrMeta+1");
  const nav = page.getByTestId("sessions-nav");
  await expect(nav).toBeFocused();
  await page.evaluate(() => localStorage.setItem("fake.relayOpenFails", "it stopped answering"));
  await relay(page, "online");
  await expect(says(page)).toContainText("Couldn't open Juniper: it stopped answering. This is its copy from");
  await expect(thread(page)).toContainText(SAID);
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  await expect(nav).toBeFocused();
  // Away and back once more, it opens by itself again.
  await relay(page, "asleep");
  await expect(says(page)).toContainText("Juniper is asleep");
  await page.evaluate(() => localStorage.removeItem("fake.relayOpenFails"));
  await relay(page, "online");
  await expect(page.getByTestId("away-view")).toHaveCount(0);
  await expect(page.getByTestId("composer-input").filter({ visible: true })).toBeVisible();
});

/** The account holds a newer copy, which reads as `items`, or not at all. */
async function newer(page: Page, items: Written | null, copy: unknown = here("h-2", "copy-newer", AT + 60_000)) {
  await page.evaluate(({ items, dir, copy }) => {
    const w = window as unknown as W;
    if (items !== null) w.__integrated.transcript("copy-newer", items, "claude-code", dir);
    w.__lastCopy = { "t-tide": copy };
  }, { items, dir: COPY_DIR, copy });
  await list(page, { ...tide, copy: { head: "h-2", at: AT + 60_000 } });
}

test("a newer copy that cannot be read leaves the one on screen, with its own time and a retry", async ({ page }) => {
  await open(page);
  await expect(thread(page)).toContainText(SAID);
  await newer(page, null, { state: "none", why: "damaged", reason: null });
  await expect(says(page)).toHaveText("Juniper is asleep, and this is its copy from 14:20. A newer copy could not be read.");
  await expect(thread(page)).toContainText(SAID);
  await expect(page.getByTestId("move-here")).toHaveCount(0);
  await shoot(page, "13-newer-unread");
  await newer(page, short);
  await page.getByTestId("copy-again").focus();
  await page.keyboard.press("Enter");
  await expect(says(page)).toHaveText("Juniper is asleep, and this is its copy from 14:21.");
  await expect(page.getByTestId("move-here")).toBeVisible();
  // The button went with the line; the keyboard stays in the view.
  await expect(page.getByTestId("away-view")).toBeFocused();
});

/** A turn whose one command wrote many lines, under a question of its own. */
const printed = (from: number): Written => [
  { at: from, event: { type: "message", message: `p-${from}`, text: "Run the tests", images: [], parent: null } },
  { at: from, event: { type: "turnStarted", messages: [`p-${from}`] } },
  { at: from, event: { type: "toolStarted", call: `p-${from}`, parent: null, name: "Bash", kind: "execute" } },
  { at: from, event: { type: "toolInput", call: `p-${from}`, parent: null, delta: null, input: { command: "npm test" }, truncated: false } },
  { at: from, event: { type: "toolFinished", call: `p-${from}`, parent: null, output: Array.from({ length: 200 }, (_, i) => `line ${i}`).join("\n"), error: false, truncated: false, changes: [] } },
  { at: from, event: { type: "text", block: `p-${from}`, parent: null, text: "They pass.", done: true } },
  { at: from, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 1000, usage: null } },
] as unknown as Written;

test("a newer copy leaves the keyboard, what is unfolded and its scroll as they were", async ({ page }) => {
  const items = printed(AT - 60_000);
  await open(page, { items });
  const view = thread(page);
  // Every fold down to the output stands open.
  await expect(async () => {
    const shut = view.locator("[aria-expanded=false]");
    while ((await shut.count()) > 0) await shut.first().click();
    await expect(view.getByText("line 0", { exact: false }).first()).toBeVisible({ timeout: 200 });
  }).toPass();
  const inner = () =>
    view.evaluate((root) => {
      const box = [...root.querySelectorAll<HTMLElement>("*")].find((el) => el.scrollHeight > el.clientHeight + 40 && getComputedStyle(el).overflowY === "auto");
      return box === undefined ? null : (box.dataset.probe = "1", box.scrollTop);
    });
  expect(await inner()).not.toBeNull();
  const box = view.locator("[data-probe]");
  await box.evaluate((el) => (el.scrollTop = 300));
  const fold = view.locator("[aria-expanded=true]").last();
  await fold.focus();
  await fold.evaluate((el) => (el.dataset.held = "1"));
  const unfolded = await view.locator("[aria-expanded=true]").count();
  await newer(page, [...items, ...short]);
  await expect(says(page)).toContainText("14:21");
  await expect(view).toContainText(SAID);
  await expect(view.locator("[data-held]")).toBeFocused();
  expect(await box.evaluate((el) => el.scrollTop)).toBe(300);
  expect(await view.locator("[aria-expanded=true]").count()).toBeGreaterThanOrEqual(unfolded);
});

test("a copy that begins elsewhere is laid anew, and the keyboard stays in the view", async ({ page }) => {
  await open(page);
  await expect(thread(page)).toContainText(SAID);
  await thread(page).focus();
  await newer(page, printed(AT + 30_000));
  await expect(thread(page)).toContainText("They pass.");
  await expect(page.getByTestId("away-view")).toBeFocused();
});

for (const [what, held] of [["thread", thread], ["button on its line", (page: Page) => page.getByTestId("move-here")]] as const)
  test(`the live session takes the keyboard from the copy's ${what}`, async ({ page }) => {
    await open(page);
    await expect(thread(page)).toContainText(SAID);
    await held(page).focus();
    await expect(held(page)).toBeFocused();
    await relay(page, "online");
    await expect(page.getByTestId("away-view")).toHaveCount(0);
    await expect(page.getByTestId("composer-input").filter({ visible: true })).toBeFocused();
  });

const opened = (page: Page) =>
  page.evaluate(() => (window as unknown as W).__remoteCalls.filter((call) => call.startsWith("relay open")).length);

test("an opening its machine went away from is tried again by itself, and one refused is not", async ({ page }) => {
  await open(page);
  await expect(thread(page)).toContainText(SAID);
  await page.evaluate(() => {
    const w = window as unknown as W;
    w.__relayOpenHold = new Promise((go) => (w.__letOpen = go));
    localStorage.setItem("fake.relayOpenFails", "the connection was lost");
  });
  await relay(page, "online");
  await expect.poll(() => opened(page)).toBe(1);
  await relay(page, "asleep");
  await expect(row(page)).toContainText("Asleep");
  await relay(page, "online");
  await expect(row(page)).not.toContainText("Asleep");
  // The request from before the machine went away fails only now. The next
  // one is refused with the machine there, and stays with its line.
  await page.evaluate(() => (window as unknown as W).__letOpen());
  await expect(says(page)).toContainText("Couldn't open Juniper: the connection was lost.");
  expect(await opened(page)).toBe(2);
  await expect(thread(page)).toContainText(SAID);
});

const fails = (page: Page, why: string | null) =>
  page.evaluate((why) => (why === null ? localStorage.removeItem("fake.relayOpenFails") : localStorage.setItem("fake.relayOpenFails", why)), why);
const REFUSED = "Couldn't open Juniper: the connection was lost.";

test("an opening that failed just before the relay was seen to drop is tried again by itself", async ({ page }) => {
  await open(page);
  await expect(thread(page)).toContainText(SAID);
  await fails(page, "the connection was lost");
  await relay(page, "online");
  await expect(says(page)).toContainText(REFUSED);
  await relay(page, "connecting");
  await expect(says(page)).toContainText("Looking for Juniper.");
  await fails(page, null);
  await relay(page, "online");
  await expect(page.getByTestId("away-view")).toHaveCount(0);
  await expect(page.getByTestId("composer-input").filter({ visible: true })).toBeVisible();
  expect(await opened(page)).toBe(2);
});

test("a connection that keeps dropping is given a wait, and one only looked for says what failed", async ({ page }) => {
  await open(page, { clock: true });
  await expect(thread(page)).toContainText(SAID);
  await page.clock.pauseAt(NOW + 60_000);
  await fails(page, "the connection was lost");
  for (const tries of [1, 2]) {
    await relay(page, "online");
    await expect.poll(() => opened(page)).toBe(tries);
    await expect(says(page)).toContainText(REFUSED);
    await relay(page, "connecting");
    await expect(says(page)).toContainText("Looking for Juniper.");
  }
  // Back at once, it waits and says why, then opens by itself.
  await relay(page, "online");
  await expect(says(page)).toContainText(REFUSED);
  expect(await opened(page)).toBe(2);
  await page.clock.runFor(2000);
  await expect.poll(() => opened(page)).toBe(3);
  await expect(says(page)).toContainText(REFUSED);
  await relay(page, "connecting");
  await expect(says(page)).toContainText("Looking for Juniper.");
  await page.clock.runFor(20_000);
  await expect(says(page)).toContainText(REFUSED);
  await expect(thread(page)).toContainText(SAID);
  await fails(page, null);
  await relay(page, "online");
  await expect(page.getByTestId("away-view")).toHaveCount(0);
});
