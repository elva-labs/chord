import { expect, test, type Page } from "@playwright/test";
import { STARTERS } from "../../src/lib/teamStarters";
import { PROJECT, SETTINGS_FILE, installFakeCore, startNew } from "./fake";

// The one-time hints: one line in the gap above the composer, a few quiet
// seconds after its moment, that nothing moves for and that never comes
// back once it was seen, clicked or closed.

type Call = { method: string; id?: string; options?: Record<string, unknown>; text?: string };
interface Fake {
  calls: Call[];
  startTurn: (id: string) => void;
  tool: (id: string, name: string, input: unknown, output: string, more: object) => void;
  emit: (id: string, event: object) => void;
  endTurn: (id: string) => void;
}

const FILES = ["src/a.ts", "src/b.ts", "src/c.ts", "src/d.ts", "src/e.ts"];
const hint = (page: Page) => page.getByTestId("hint");
const input = (page: Page) => page.getByTestId("composer-input");
const chip = (page: Page) => page.locator("[data-testid='agent-chip']:visible");
const calls = (page: Page) => page.evaluate(() => (window as unknown as { __integrated: Fake }).__integrated.calls);
const starts = async (page: Page) => (await calls(page)).filter((call) => call.method === "start");
const sends = async (page: Page) => (await calls(page)).filter((call) => call.method === "send");

const kept = (page: Page) =>
  page.evaluate((file) => JSON.parse(localStorage.getItem(file) ?? "{}") as { hintsShown?: string[] }, SETTINGS_FILE);

const failures: string[] = [];
test.beforeEach(({ page }) => {
  failures.length = 0;
  page.on("pageerror", (error) => failures.push(String(error)));
});
test.afterEach(() => expect(failures).toEqual([]));

interface Setup {
  settings?: Record<string, unknown>;
  /** The files not committed. */
  dirty?: string[];
  /** Somebody new to Chord. */
  fresh?: boolean;
}

/** A conversation under way in a window whose clock the test moves. */
async function open(page: Page, { settings = {}, dirty = FILES, fresh = false }: Setup = {}) {
  await installFakeCore(page, {
    open: [PROJECT],
    settings: { integrated: ["claude-code"], teams: STARTERS, ...settings },
    fixture: { files: dirty, status: dirty.map((path) => ({ path, status: "M", add: 4, del: 1, binary: false })), diffs: {} },
  } as Parameters<typeof installFakeCore>[1]);
  if (!fresh) await page.addInitScript(() => localStorage.setItem("chord.firstConversations", "5"));
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await input(page).fill("Build the invoice page");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await sends(page)).length).toBe(1);
  await page.clock.install();
}

/** One turn that changes `files` and ends saying `said`. */
async function turn(page: Page, said: string, files: string[] = FILES) {
  await page.evaluate(() => {
    const f = (window as unknown as { __integrated: Fake }).__integrated;
    f.startTurn(f.calls.filter((call) => call.method === "start").at(-1)!.id!);
  });
  await expect(page.getByTestId("stop")).toBeVisible();
  await page.evaluate(
    ([said, files, project]) => {
      const f = (window as unknown as { __integrated: Fake }).__integrated;
      const id = f.calls.filter((call) => call.method === "start").at(-1)!.id!;
      for (const file of files)
        f.tool(id, "Edit", { file_path: `${project}/${file}` }, "ok", {
          kind: "edit",
          changes: [{ path: `${project}/${file}`, kind: "update", to: null, content: null, truncated: false, hunks: [] }],
        });
      f.emit(id, { type: "text", block: crypto.randomUUID(), parent: null, text: said, done: true });
      f.endTurn(id);
    },
    [said, files, PROJECT] as const,
  );
  await expect(page.getByTestId("agent-text").last()).toContainText(said.slice(0, 5));
}

const DONE = "The invoice page is done. Nothing is committed yet.";
const box = async (page: Page, id: string) => (await page.getByTestId(id).last().boundingBox())!;

test("a team's review is offered in the gap above the composer, and nothing moves", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  await page.clock.runFor(2000);
  await expect(hint(page)).toHaveCount(0);
  const [text, field] = [await box(page, "agent-text"), await box(page, "composer")];
  await page.clock.runFor(1500);
  await expect(hint(page)).toHaveText("Have a team review this before you commit");
  await page.clock.runFor(300);
  expect(await box(page, "agent-text")).toEqual(text);
  expect(await box(page, "composer")).toEqual(field);
  const line = await box(page, "hint");
  expect(line.height).toBe(18);
  expect(line.y).toBeGreaterThanOrEqual(text.y + text.height);
  expect(line.y + line.height).toBeLessThanOrEqual(field.y);
  // Between its words and its cross the line lets the pointer through.
  const behind = await page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest("[data-testid='hint']") === null, [
    line.x + line.width / 2 + 60,
    line.y + 9,
  ]);
  expect(behind).toBe(true);
});

test("seen for five seconds it never comes again, and leaves at the first letter", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  await page.clock.runFor(3500);
  await expect(hint(page)).toBeVisible();
  await page.clock.runFor(4000);
  expect((await kept(page)).hintsShown ?? []).toEqual([]);
  await page.clock.runFor(1500);
  await expect.poll(async () => (await kept(page)).hintsShown).toEqual(["team"]);
  await expect(hint(page)).toBeVisible();
  await input(page).pressSequentially("T");
  await page.clock.runFor(500);
  await expect(hint(page)).toHaveCount(0);
  await input(page).fill("");
  await page.clock.runFor(10_000);
  await expect(hint(page)).toHaveCount(0);
});

test("one that left sooner was not shown, and comes again", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  await page.clock.runFor(3500);
  await expect(hint(page)).toBeVisible();
  await input(page).fill("T");
  await page.clock.runFor(8000);
  await expect(hint(page)).toHaveCount(0);
  expect((await kept(page)).hintsShown ?? []).toEqual([]);
  await input(page).fill("");
  await page.clock.runFor(3500);
  await expect(hint(page)).toBeVisible();
});

test("dismissed by the keyboard it never comes back, and the cursor is in the field", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  await page.clock.runFor(3500);
  await page.getByTestId("hint-do").focus();
  await page.keyboard.press("Tab");
  await expect(page.getByTestId("hint-dismiss")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(input(page)).toBeFocused();
  await page.clock.runFor(500);
  await expect(hint(page)).toHaveCount(0);
  await expect.poll(async () => (await kept(page)).hintsShown).toEqual(["team"]);
});

test("clicked, the request and the team wait in the field until they are sent", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  await page.clock.runFor(3500);
  await page.getByTestId("hint-do").click();
  await expect(input(page)).toHaveValue("Have this change reviewed, and fix what the review finds.");
  await expect(input(page)).toBeFocused();
  await expect(chip(page)).toHaveText("Solo with a review");
  // Nothing has happened yet: no restart, no line, no run.
  expect(await starts(page)).toHaveLength(1);
  await expect(page.getByTestId("team-line")).toHaveCount(0);
  await expect(page.getByTestId("gate-line")).toHaveCount(0);

  await input(page).press("End");
  await input(page).pressSequentially(" Look at the totals.");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await page.clock.runFor(1000);
  await expect.poll(async () => (await sends(page)).length).toBe(2);
  const all = await calls(page);
  const start = all.findLastIndex((call) => call.method === "start");
  const send = all.findLastIndex((call) => call.method === "send");
  expect(all[start].options).toMatchObject({ team: "Solo with a review", fromHere: true });
  expect(send).toBeGreaterThan(start);
  await expect(input(page)).toHaveValue("");
  await expect(page.getByTestId("team-line")).toContainText("Leads Solo with a review from here");
  await expect(page.getByTestId("user-message").last()).toContainText("Look at the totals.");
});

test("emptying the field or picking No agent takes the waiting team away", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  await page.clock.runFor(3500);
  await page.getByTestId("hint-do").click();
  await expect(chip(page)).toHaveText("Solo with a review");
  await chip(page).click();
  await page.getByTestId("agent-option").filter({ hasText: "No agent" }).click();
  await expect(chip(page)).toHaveCount(0);
  await input(page).fill("");
  await input(page).fill("Thanks");
  await page.keyboard.press("Enter");
  await page.clock.runFor(1000);
  await expect.poll(async () => (await sends(page)).length).toBe(2);
  expect(await starts(page)).toHaveLength(1);
});

for (const [why, setup, files, said] of [
  ["somebody else's file is not committed", { dirty: [...FILES, "notes.md"] }, FILES, DONE],
  ["fewer than five files changed", { dirty: FILES.slice(1) }, FILES.slice(1), DONE],
  ["the answer asks something", {}, FILES, "It is done. Shall I commit it?"],
  ["hints are off", { settings: { hints: false } }, FILES, DONE],
  ["it was shown on another device", { settings: { hintsShown: ["team"] } }, FILES, DONE],
  ["agents and teams are off", { settings: { agentsOn: false } }, FILES, DONE],
  ["the user set up a team", { settings: { teams: [...STARTERS, { ...STARTERS[0], name: "Mine" }] } }, FILES, DONE],
  ["the user is new to Chord", { fresh: true }, FILES, DONE],
] as [string, Setup, string[], string][])
  test(`no team is offered when ${why}`, async ({ page }) => {
    await open(page, setup);
    await turn(page, said, files);
    await page.clock.runFor(10_000);
    await expect(hint(page)).toHaveCount(0);
  });

test("the hint is over on every device for whoever set up a team", async ({ page }) => {
  await open(page, { settings: { teams: [...STARTERS, { ...STARTERS[0], name: "Mine" }] } });
  await turn(page, DONE);
  await expect.poll(async () => (await kept(page)).hintsShown).toEqual(["team"]);
});

test("picking a team by hand ends its hint", async ({ page }) => {
  await open(page, { dirty: [] });
  await turn(page, "Done.", []);
  expect((await kept(page)).hintsShown ?? []).toEqual([]);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  await page.getByTestId("agent-option").filter({ hasText: "Solo with a review" }).click();
  await expect(page.getByTestId("team-line")).toContainText("Leads Solo with a review");
  await expect.poll(async () => (await kept(page)).hintsShown).toEqual(["team"]);
});

test("one that could not be written stays over after a restart, and is written then", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  await page.clock.runFor(3500);
  await page.evaluate(() => ((window as unknown as { __refuseSettings?: string }).__refuseSettings = "The disk is full"));
  await page.getByTestId("hint-dismiss").click();
  await expect(hint(page)).toHaveCount(0);
  expect((await kept(page)).hintsShown ?? []).toEqual([]);
  await page.reload();
  await expect.poll(async () => (await kept(page)).hintsShown).toEqual(["team"]);
});

const settings = (page: Page) => page.evaluate(() => (window as unknown as { __openSettings: () => void }).__openSettings());

test("none comes while something is open over the conversation", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  await settings(page);
  await expect(page.getByTestId("settings-close")).toBeVisible();
  await page.clock.runFor(10_000);
  await expect(hint(page)).toHaveCount(0);
  await page.getByTestId("settings-close").click();
  await page.clock.runFor(3500);
  await expect(hint(page)).toBeVisible();
});

test("time under something open does not count", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  await page.clock.runFor(3500);
  await expect(hint(page)).toBeVisible();
  await settings(page);
  await expect(page.getByTestId("settings-close")).toBeVisible();
  await page.clock.runFor(10_000);
  expect((await kept(page)).hintsShown ?? []).toEqual([]);
  await page.getByTestId("settings-close").click();
  await page.clock.runFor(6000);
  await expect.poll(async () => (await kept(page)).hintsShown).toEqual(["team"]);
});

test("none comes under the pointer", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  const field = await box(page, "composer");
  await page.mouse.move(field.x + 40, field.y - 10);
  await page.clock.runFor(10_000);
  await expect(hint(page)).toHaveCount(0);
  await page.mouse.move(field.x + 40, field.y - 200);
  await page.clock.runFor(3500);
  await expect(hint(page)).toBeVisible();
});

test("none comes while the end of the thread is out of sight", async ({ page }) => {
  await open(page);
  await turn(page, `${Array.from({ length: 80 }, (_, line) => `Step ${line} is done.`).join("\n\n")}\n\n${DONE}`);
  const thread = page.getByTestId("thread");
  const text = await thread.boundingBox();
  await page.mouse.move(text!.x + text!.width / 2, text!.y + 100);
  await page.mouse.wheel(0, -600);
  await expect.poll(() => thread.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeGreaterThan(300);
  await page.clock.runFor(10_000);
  await expect(hint(page)).toHaveCount(0);
  await page.mouse.wheel(0, 5000);
  await expect.poll(() => thread.evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight)).toBeLessThan(2);
  await page.clock.runFor(3500);
  await expect(hint(page)).toBeVisible();
});

/** Follows the last answer's link in the usual browser, and comes back. */
async function followLink(page: Page) {
  await page.getByTestId("agent-text").last().getByRole("link").click();
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
}

test("back from a page on this machine, the browser beside the conversation is offered", async ({ page }) => {
  await open(page, { dirty: [] });
  await turn(page, "It runs at [the preview](http://localhost:5173/).", []);
  await page.clock.runFor(4000);
  await expect(hint(page)).toHaveCount(0);
  await followLink(page);
  await page.clock.runFor(3500);
  await expect(hint(page)).toHaveText("Open localhost:5173 beside this conversation");
  await page.getByTestId("hint-do").click();
  await expect(page.getByTestId("browser-address")).toHaveValue(/localhost:5173/);
  await expect.poll(async () => (await kept(page)).hintsShown).toEqual(["browser"]);
});

for (const look of ["modern", "terminal"])
  test(`its words fit whole in a narrow pane, ${look}`, async ({ page }) => {
    await open(page, { dirty: [], settings: { look } });
    await turn(page, "It runs at [the preview](http://127.0.0.1:51730/).", []);
    await followLink(page);
    await page.clock.runFor(3500);
    const words = page.getByTestId("hint-do");
    await expect(words).toHaveText("Open 127.0.0.1:51730 beside this conversation");
    await hint(page).evaluate((el) => (el.parentElement!.parentElement!.style.width = "332px"));
    await expect.poll(async () => (await box(page, "hint")).width).toBe(332);
    expect(await words.evaluate((el) => [el.scrollWidth <= el.clientWidth, getComputedStyle(el).fontSize])).toEqual([true, expect.any(String)]);
    const [text, cross] = [await box(page, "hint-do"), await box(page, "hint-dismiss")];
    expect(text.x + text.width).toBeLessThanOrEqual(cross.x);
    if (process.env.CHORD_SHOTS) await page.screenshot({ path: `${process.env.CHORD_SHOTS}/${test.info().project.name}-${look}-narrow.png` });
  });

test("a page elsewhere brings nothing", async ({ page }) => {
  await open(page, { dirty: [] });
  await turn(page, "Read [the guide](https://example.com/).", []);
  await followLink(page);
  await page.clock.runFor(10_000);
  await expect(hint(page)).toHaveCount(0);
});

test("one hint a day, and the next one the day after", async ({ page }) => {
  await open(page);
  await turn(page, DONE);
  await page.clock.runFor(3500);
  await page.getByTestId("hint-dismiss").click();
  await turn(page, "It runs at [the preview](http://localhost:5173/).", []);
  await followLink(page);
  await page.clock.runFor(10_000);
  await expect(hint(page)).toHaveCount(0);
  await page.clock.fastForward("24:00:00");
  await followLink(page);
  await page.clock.runFor(3500);
  await expect(hint(page)).toHaveText("Open localhost:5173 beside this conversation");
});

test("the switch in Settings turns hints off", async ({ page }) => {
  await open(page);
  await page.evaluate(() => (window as unknown as { __openSettings?: () => void }).__openSettings?.());
  await page.getByTestId("settings-tab-notifications").click();
  const hints = page.getByTestId("hints");
  await expect(hints).toHaveAttribute("aria-checked", "true");
  await expect(hints).toHaveAccessibleName("Hints");
  await expect(hints).toHaveAccessibleDescription("A line now and then about something Chord can do. Each shows once.");
  await hints.click();
  await expect(hints).toHaveAttribute("aria-checked", "false");
  await expect
    .poll(() => page.evaluate((file) => (JSON.parse(localStorage.getItem(file) ?? "{}") as { hints?: boolean }).hints, SETTINGS_FILE))
    .toBe(false);
});
