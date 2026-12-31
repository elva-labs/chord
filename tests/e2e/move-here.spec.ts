import { listMachines } from "./machineFixtures";
import { expect, test, type Page } from "@playwright/test";
import type { FakeIntegrated } from "../fakeIntegrated";
import type { SessionHereRow } from "../../src/lib/core";
import { installFakeCore, startNew } from "./fake";

// Moving another machine's session here: from the tag beside its name, from
// its row's menu, and from the one line above the composer, which says all
// there is to say until the session is here.

const CHORD = "/home/ada/chord";
const IDENTITY = { remote: "github.com/elva-labs/chord" };
const THERE = "chord://m-juniper/Users/ada/chord";
const NOW = Date.now();
const SEEN = Math.floor(NOW / 1000) - 40 * 60;
/** Set to a folder, the tests leave a screenshot of each state there. */
const SHOTS = process.env.CHORD_MOVE_SHOTS;

const work = {
  branch: "tide-times",
  head: "4c1e9a2f00112233",
  upstream: "fedcba9876543210",
  remote: true,
  fetched: true,
  unavailable: false,
  unpushed: 2,
  changed: { count: 1, files: [{ path: "src/tides.ts", mark: "changed" }] },
};

const tide = {
  token: "t-tide",
  project: "p-chord",
  title: "Tide times",
  harness: "claude-code",
  harnessAccount: null,
  started: NOW - 3 * 3_600_000,
  lastTurn: NOW - 12 * 60_000,
  machineId: "m-juniper",
  machine: "Juniper",
  turn: "idle",
  turnAt: null,
  work,
  workAt: NOW - 12 * 60_000,
  worktree: null,
  notes: { brief: null, notes: [], items: [] },
};
const berth = { ...tide, token: "t-berth", title: "Search by berth", machineId: "m-willow", machine: "Willow" };

const heldSession: SessionHereRow = {
  token: tide.token, project: THERE, title: tide.title, harness: tide.harness,
  conversation: "conv-tide", harnessAccount: null, started: tide.started, lastTurn: tide.lastTurn,
  running: false, cwd: null, starter: null, run: null, model: null, mode: null, unread: false,
  terminal: false, waits: null, effort: null, profile: null, readsOnly: false,
};

const continued = {
  outcome: "continued",
  token: tide.token,
  harness: "claude-code",
  harnessAccount: null,
  placed: { conversation: {}, session: "placed-1", receipt: {} },
  folder: CHORD,
  project: CHORD,
  checkout: CHORD,
  worktree: false,
  branch: "tide-times",
  head: "4c1e9a2f00112233",
  kept: null,
  machineId: "m-juniper",
  machine: "Juniper",
  unpushed: 2,
  changed: 1,
  workAt: null,
  leftOut: [],
  leftOutMore: 0,
  workNotCarried: null,
  fromPlatform: "macos",
  projectRootThere: "/Users/ada/chord",
};

const movedHere = {
  token: tide.token,
  machineId: "m-juniper",
  machine: "Juniper",
  at: NOW,
  checkout: CHORD,
  worktree: false,
  branch: "tide-times",
  kept: null,
  returning: false,
  undo: true,
  title: tide.title,
  continued,
};

const checks = (lines: unknown[] = []) => ({
  token: tide.token,
  machineId: "m-juniper",
  machine: "Juniper",
  harness: "claude-code",
  harnessAccount: null,
  project: CHORD,
  into: "checkout",
  places: [],
  lines,
  canContinue: true,
  warned: lines.length > 0,
  unsure: null,
});


type Standing = "online" | "asleep" | "closed";

const relayWith = (state: Standing) => ({
  relay: { state: "connected" },
  machines: [
    {
      device: "d-juniper", machine: "m-juniper", name: "Juniper", platform: "macos",
      state: state === "closed" ? "online" : state, choosable: state === "online", chordVersion: "1.0.0", lastSeen: SEEN,
    },
  ],
});

const set = (page: Page, fields: Record<string, unknown>) =>
  page.evaluate((fields) => Object.assign(window, fields), fields);

const overview = () => ({
  signedIn: true,
  login: "ada",
  keys: "held",
  sync: { state: "running" },
  lastSynced: Date.now(),
  machineName: "Birch",
});

const setOverview = (page: Page) =>
  page.evaluate(
    (overview) => (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview(overview),
    overview(),
  );

async function setup(
  page: Page,
  { look = "modern", state = "online", one = tide, held = heldSession, fake = {}, missing = false, notesOn = true }: {
    look?: string;
    missing?: boolean;
    notesOn?: boolean;
    state?: Standing;
    one?: Record<string, unknown>;
    held?: SessionHereRow | null;
    fake?: Record<string, unknown>;
  } = {},
) {
  await installFakeCore(page, {
    open: missing ? [] : [CHORD],
    keepIntegrated: true,
    keepWorkspace: true,
    projectIdentities: { [CHORD]: { identity: IDENTITY } },
    settings: { integrated: ["claude-code"], notesOn, look },
  });
  await page.addInitScript(({ relay, held, fake }) => {
    localStorage.setItem("fake.relay", JSON.stringify(relay));
    if (held !== null) (window as unknown as { __heldRows: unknown[] }).__heldRows = [held];
    Object.assign(window, fake);
  }, {
    relay: relayWith(state),
    held,
    fake: { __continueChecks: { [tide.token]: checks() }, __continueOutcome: { [tide.token]: continued }, ...fake },
  });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await setOverview(page);
  await listMachines(page, [one, berth], IDENTITY);
  return rowOf(page);
}

const rowOf = (page: Page) => page.getByTestId("elsewhere-row").filter({ hasText: tide.title });
const line = (page: Page) => page.getByTestId("move-line").filter({ visible: true });
const dialog = (page: Page) => page.getByTestId("move-dialog");
const says = (page: Page) => page.getByTestId("move-text").filter({ visible: true });
const composer = (page: Page) => page.getByTestId("composer-input").filter({ visible: true });

const SAID = "The tide table now follows the harbour you pick, and falls back to the nearest one with data.";
const said = (page: Page) => page.getByTestId("conversation").filter({ visible: true }).getByText(SAID);

/** Holds the core's move until [`letGo`]. */
const holdMove = (page: Page) =>
  page.evaluate(() => {
    const w = window as unknown as { __continueHold?: Promise<void>; __letGo?: () => void };
    w.__continueHold = new Promise((resolve) => (w.__letGo = resolve));
  });
const letGo = (page: Page) => page.evaluate(() => (window as unknown as { __letGo: () => void }).__letGo());

const accountCalls = (page: Page) =>
  page.evaluate(() => (window as unknown as { __accountCalls: [string, ...unknown[]][] }).__accountCalls);
const named = async (page: Page, name: string) => (await accountCalls(page)).filter(([one]) => one === name);

async function shoot(page: Page, name: string) {
  if (SHOTS === undefined) return;
  for (const appearance of ["light", "dark"]) {
    await page.evaluate(
      (appearance) =>
        (window as unknown as { __settingsChanged: (settings: unknown) => void }).__settingsChanged({ appearance }),
      appearance,
    );
    await expect(page.locator("html")).toHaveAttribute("data-theme", appearance);
    await page.screenshot({ path: `${SHOTS}/${name}-${appearance}.png`, animations: "disabled" });
  }
}

/** Opens the session live on Juniper, with a turn that ended. */
async function openLive(page: Page) {
  await page.evaluate(({ texts, conversation }) => {
    const agent = (window as unknown as { __integrated: FakeIntegrated }).__integrated;
    const at = Date.now() - 600_000;
    for (const session of [conversation, "placed-1"])
      agent.transcript(session, texts.flatMap((text, i) => [
        { at, event: { type: "turnStarted" as const, messages: [] } },
        { at, event: { type: "text" as const, block: `b${i}`, parent: null, text, done: true } },
        { at, event: { type: "turnEnded" as const, outcome: "done" as const, error: null, totalCostUsd: null, durationMs: 1000, usage: null } },
      ]));
  }, { texts: [SAID], conversation: "conv-tide" });
  await rowOf(page).click();
  await expect(composer(page)).toBeFocused();
  await expect(said(page)).toBeVisible();
}

const moveFromTag = async (page: Page) => {
  await page.getByTestId("elsewhere-machine").filter({ visible: true }).click();
  await page.getByTestId("machine-move-here").click();
};
const moveFromRow = async (page: Page) => {
  await rowOf(page).click({ button: "right" });
  await page.getByTestId("session-menu-move-here").click();
};

test("the session opens live in its own row, with no second project, and its tag holds Move here", async ({ page }) => {
  await setup(page);
  await openLive(page);
  await expect(page.getByTestId("project-head")).toHaveCount(1);
  await expect(page.getByTestId("project-head")).not.toContainText("ada");
  await expect(page.getByTestId("run-began")).toContainText("Resumed on Juniper");
  await expect(page.locator(".session.on [data-testid=elsewhere-row]")).toHaveText(/Tide times/);
  await expect(line(page)).toHaveCount(0);
  const tag = page.getByTestId("elsewhere-machine").filter({ visible: true });
  await expect(tag).toHaveText("Juniper");
  await tag.click();
  await expect(page.getByTestId("machine-move-here")).toBeFocused();
  await shoot(page, "05-tag");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("machine-menu")).toHaveCount(0);
  await expect(tag).toBeFocused();
});

test("the row's menu moves the session, and keeps what an open one can do", async ({ page }) => {
  const row = await setup(page);
  await row.click({ button: "right" });
  const items = page.getByTestId("session-menu").getByRole("menuitem");
  await expect(items).toHaveText(["Mark as unread", "Move here"]);
  await page.keyboard.press("Escape");

  await openLive(page);
  await row.click({ button: "right" });
  await expect(items.nth(1)).toHaveText("Move here");
  await expect(items.filter({ hasText: "Mark as unread" })).toHaveCount(1);
  await shoot(page, "04-row-menu");
  await page.getByTestId("session-menu-unread").click();
  await expect(row.locator(".label")).toHaveClass(/unread/);
});

test("it moves here with nothing asked, says how far it is, and can go back until the first message", async ({ page }) => {
  await setup(page, {
    fake: {
      __movesHere: [movedHere],
      __continueProgress: [{ step: "commits", state: "loading", count: 6 * 1024 * 1024, total: 18 * 1024 * 1024 }],
    },
  });
  await openLive(page);
  await holdMove(page);
  await moveFromTag(page);
  await expect(says(page)).toHaveText(/^Moving here from Juniper…\s+6 of 18 MB$/);
  await expect(rowOf(page)).toContainText("Moving here");
  await expect(said(page)).toBeVisible();
  await shoot(page, "06-moving");

  await letGo(page);
  const end = page.getByTestId("moved-here").filter({ visible: true });
  await expect(end).toContainText("Moved here from Juniper");
  await expect(line(page)).toHaveCount(0);
  await expect(rowOf(page)).toHaveCount(0);
  await expect(page.getByTestId("elsewhere-machine")).toHaveCount(0);
  await expect(page.getByTestId("project-head")).toHaveCount(1);
  await expect(page.locator(".session.on [data-testid=session-row]")).toHaveText(/Tide times/);
  await shoot(page, "07-done");

  await composer(page).fill("Go on.");
  await composer(page).press("Enter");
  await expect(page.getByTestId("moved-here-undo")).toHaveCount(0);
  await expect(end).toBeVisible();
  expect(await named(page, "stayHere")).toHaveLength(1);
});

test("Undo moves it back, and says that files changed here stay", async ({ page }) => {
  await setup(page, { fake: { __movesHere: [movedHere], __moveBackLeft: "src/tides.ts" } });
  await openLive(page);
  await moveFromRow(page);
  await page.getByTestId("moved-here-undo").click();
  await expect(says(page)).toHaveText("Moved back to Juniper. Files changed here stay.");
  await expect(rowOf(page)).toHaveCount(1);
  await expect(page.getByTestId("session-row").filter({ hasText: tide.title })).toHaveCount(0);
  await shoot(page, "07-undone");
  await page.getByTestId("move-dismiss").click();
  await expect(line(page)).toHaveCount(0);
});

test("a way back the account does not answer keeps the session shut until it does", async ({ page }) => {
  await setup(page, { fake: { __movesHere: [movedHere], __moveBackUnsure: "The account could not be reached." } });
  await openLive(page);
  await moveFromRow(page);
  await page.getByTestId("moved-here-undo").click();
  await expect(says(page)).toHaveText("Moving back to Juniper…");
  await expect(line(page).getByTestId("move-info")).toBeVisible();
  await expect(composer(page)).not.toBeEditable();
  await expect(page.getByTestId("moved-here-undo")).toHaveCount(0);
  await shoot(page, "07-returning");

  await page.evaluate(() => delete (window as unknown as { __moveBackUnsure?: string }).__moveBackUnsure);
  await expect(line(page)).toHaveCount(0, { timeout: 15_000 });
  await expect(page.getByTestId("session-row").filter({ hasText: tide.title })).toHaveCount(0);
});

test("a session going back when this machine signed out starts here once confirmed", async ({ page }) => {
  const why = "This machine is not syncing with the account";
  await setup(page, { fake: { __movesHere: [movedHere], __moveBackUnsure: why } });
  await openLive(page);
  await moveFromRow(page);
  await page.getByTestId("moved-here-undo").click();
  await expect(says(page)).toHaveText("Moving back to Juniper…");
  // Each change of the account is heard at once.
  const account = (cannot: string, fields: Record<string, unknown>) =>
    page.evaluate(({ cannot, told }) => {
      const w = window as unknown as { __moveBackAnyway?: string; __setAccountOverview: (o: unknown) => void };
      w.__moveBackAnyway = cannot;
      w.__setAccountOverview(told);
    }, { cannot, told: { ...overview(), ...fields } });
  await account("otherAccount", { login: "someone-else" });
  await expect(says(page)).toHaveText("It may be back on Juniper. Sign in to the account it moved here in to find out.");
  await shoot(page, "07-anyway-other");
  await account("deleted", { signedIn: false, login: null, sync: { state: "off" } });
  await expect(says(page)).toHaveText("It may be back on Juniper. The account it moved here in was deleted, so Chord cannot find out.");
  await shoot(page, "07-anyway-deleted");
  await account("signedOut", { signedIn: false, login: null, signInRanOut: true, sync: { state: "off" } });
  await expect(says(page)).toHaveText("It may be back on Juniper. Sign in to your account again to find out.");
  await account("signedOut", { signedIn: false, login: null, sync: { state: "off" } });
  await expect(says(page)).toHaveText("It may be back on Juniper. Sign in to your account to find out.");
  await expect(composer(page)).not.toBeEditable();
  const button = page.getByTestId("move-anyway");
  await expect(button).toBeInViewport();
  await shoot(page, "07-anyway");
  await button.click();
  const ask = page.getByTestId("move-anyway-ask");
  await expect(ask).toBeInViewport();
  await expect(ask).toContainText("The account cannot tell whether it is back on Juniper. If it is, it can then run on both machines.");
  await expect(page.getByTestId("move-anyway-ask-cancel")).toBeFocused();
  await shoot(page, "07-anyway-ask");
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  expect(await named(page, "startHereAnyway")).toHaveLength(0);

  await button.click();
  await page.getByTestId("move-anyway-ask-confirm").click();
  await expect(line(page)).toHaveCount(0);
  await expect(composer(page)).toBeEditable();
  expect(await named(page, "startHereAnyway")).toHaveLength(1);
});

test("a session that moved here as the window reloaded has its row", async ({ page }) => {
  await setup(page, { fake: { __movedHere: [movedHere] } });
  const row = page.getByTestId("session-row").filter({ hasText: tide.title });
  await expect(row).toHaveCount(1);
  await expect(rowOf(page)).toHaveCount(0);
});

test("notes off before the first start resumes a pending arrival whole", async ({ page }) => {
  await setup(page, { notesOn: false, fake: {
    __movedHere: [{ ...movedHere, continued: { ...continued, switchFromNotes: true } }],
  } });
  await page.getByTestId("session-row").filter({ hasText: tide.title }).click();
  await expect(page.getByTestId("moved-here").filter({ visible: true })).toContainText("Whole conversation resumed");
  await expect(composer(page)).toBeEditable();
});

test("an open session of another machine stops there, and does not while it moves", async ({ page }) => {
  const row = await setup(page);
  await openLive(page);
  await row.click({ button: "right" });
  const menu = page.getByTestId("session-menu");
  await expect(menu.getByTestId("session-menu-stop")).toHaveText("Stop session");
  await page.keyboard.press("Escape");

  await holdMove(page);
  await moveFromTag(page);
  await expect(says(page)).toHaveText(/^Moving here from Juniper…/);
  await row.click({ button: "right" });
  await expect(menu.getByTestId("session-menu-stop")).toHaveCount(0);
  await expect(menu.getByTestId("session-menu-reopen")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await letGo(page);
  await expect(line(page)).toHaveCount(0);
});

test("a move waits for the turn there, can be cancelled, and Move now interrupts it", async ({ page }) => {
  await setup(page, { one: { ...tide, turn: "running" }, fake: { __waitForMove: true, __loseMoveNow: true, __movesHere: [movedHere] } });
  await openLive(page);
  await moveFromTag(page);
  await expect(says(page)).toHaveText("Moves here when this turn ends.");
  await expect(rowOf(page)).toContainText("Moves here when it is done");
  await expect(composer(page)).toBeEditable();
  await shoot(page, "08-turn");
  await page.getByTestId("move-cancel").click();
  await expect(line(page)).toHaveCount(0);
  await expect(composer(page)).toBeFocused();
  expect(await named(page, "continue")).toHaveLength(0);

  await moveFromTag(page);
  await page.getByTestId("move-now").click();
  await expect(page.getByTestId("moved-here").filter({ visible: true })).toBeVisible();
  const holds = (await named(page, "sessionHold")).map(([, , request]) => request as { now?: boolean });
  expect(holds.filter((request) => request.now)).toEqual([
    expect.objectContaining({ takesCommandResults: true }),
    expect.objectContaining({ takesCommandResults: true }),
  ]);
});

const leftOut = {
  kind: "leftOut", id: "left", level: "warn",
  files: [{ path: "tides.sqlite", reason: "tooLarge", size: 210 * 1024 * 1024 }], more: 0,
  text: "tides.sqlite stays on Juniper.",
};

test("Move here asks for the mapped working folder before an offer exists", async ({ page }) => {
  const folder = CHORD + "/pkg";
  await setup(page, {
    held: { ...heldSession, cwd: THERE + "/pkg" },
    fake: { __continueChecks: {}, __moveFolders: { "/Users/ada/chord/pkg": folder } },
  });
  await page.evaluate(path => (window as unknown as { __integrated: FakeIntegrated }).__integrated.untrusted.add(path), folder);
  await openLive(page);
  await moveFromTag(page);
  await expect(dialog(page).getByTestId("move-trust-target").locator(".plain")).toHaveText(folder);
  expect(await named(page, "sessionHold")).toHaveLength(0);
});

test("a file left behind is asked about, and Move without goes on", async ({ page }) => {
  await setup(page, { fake: { __continueChecks: { [tide.token]: checks([leftOut]) } } });
  await openLive(page);
  await moveFromTag(page);
  await expect(line(page)).toHaveCount(0);
  await expect(dialog(page)).toContainText("tides.sqlite");
  await expect(dialog(page).getByTestId("move-go")).toHaveText("Move without it");
  await shoot(page, "09-left");
  await dialog(page).getByTestId("move-cancel").click();
  await expect(line(page)).toHaveCount(0);

  await moveFromTag(page);
  await dialog(page).getByTestId("move-go").click();
  await expect(page.getByTestId("moved-here").filter({ visible: true })).toBeVisible();
  const [, choice] = (await named(page, "continue"))[0] as [string, { warnings: string[] }];
  expect(choice.warnings).toContain("left");
});

for (const look of ["modern", "terminal"]) {
  test(`a missing account offers sign-in and a named alternative in ${look}`, async ({ page }) => {
    const text = "The Claude Code account Work is not on this machine. Add it, or pick another.";
    const missing = { kind: "noAccount", id: "account", level: "refuse", account: "Work", text };
    await setup(page, { look, fake: { __goingOn: { context: 99_999 }, __continueChecks: { [tide.token]: checks([missing]) } } });
    await openLive(page);
    await moveFromTag(page);
    await expect(dialog(page)).toContainText(text);
    await expect(dialog(page)).not.toContainText("The Work account is not on this machine.");
    await expect(dialog(page)).toContainText("With Default, the whole conversation comes along.");
    await expect(dialog(page).getByTestId("move-go")).toHaveText("Sign in…");
    await expect(dialog(page)).toContainText("Move here with the Default account?");
    await expect(dialog(page).getByTestId("move-other")).toHaveClass(/primary/);
    await expect(dialog(page).getByTestId("move-go")).toHaveClass(/quiet/);
    await expect(dialog(page).getByTestId("move-other")).toBeEnabled();
    await shoot(page, `two-way-${look}`);
    await dialog(page).getByTestId("move-go").click();
    await expect(page.getByTestId("settings-tab-harnesses")).toHaveAttribute("aria-current", "page");
    await expect(page.getByTestId("account-add-open")).toBeInViewport();
    await expect(dialog(page)).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(says(page)).toHaveText("Moves here once the Work account is added.");
    await expect(rowOf(page)).toContainText("Move waiting");
    await expect(dialog(page)).toHaveCount(0);
    await shoot(page, `waiting-${look}`);
    await line(page).getByTestId("move-reopen").click();
    await set(page, {
      __continueChecks: { [tide.token]: checks() },
      __continueOutcome: { [tide.token]: { ...continued, switchFromNotes: false } },
    });
    await dialog(page).getByTestId("move-other").click();
    await expect(page.getByTestId("moved-here").filter({ visible: true })).toContainText("Whole conversation resumed");
    await expect(said(page)).toBeVisible();
    const [, choice] = (await named(page, "continue"))[0] as [string, { account: string }];
    expect(choice.account).not.toBe("Work");
  });
}

test("a move that fails says where the session is, and it can be tried again", async ({ page }) => {
  await setup(page, {
    fake: { __continueOutcome: { [tide.token]: { outcome: "failed", step: "files", reason: "The disk is full", left: null } } },
  });
  await openLive(page);
  await moveFromTag(page);
  await expect(says(page)).toHaveText("It could not move here, so it is still on Juniper.");
  await expect(composer(page)).toBeEditable();
  await shoot(page, "13-failed");
  await set(page, { __continueOutcome: { [tide.token]: continued }, __movesHere: [movedHere] });
  await page.getByTestId("move-again").click();
  await expect(page.getByTestId("moved-here").filter({ visible: true })).toBeVisible();
});

test("a session of a sleeping machine says so on one line, and stays there", async ({ page }) => {
  const row = await setup(page, { state: "asleep" });
  await row.click();
  await expect(page.getByText("Juniper is asleep.", { exact: true })).toBeVisible();
  await expect(page.getByTestId("move-here")).toHaveCount(0);
  expect(await named(page, "sessionHold")).toHaveLength(0);
});

test("a machine whose Chord cannot hold a session keeps it", async ({ page }) => {
  await setup(page, { fake: { __holdLegacy: true } });
  await openLive(page);
  await moveFromTag(page);
  await expect(line(page)).toHaveAttribute("data-phase", "failed");
  expect(await named(page, "continue")).toHaveLength(0);
});

test("moving from the row leaves what is in front alone but for its own line", async ({ page }) => {
  await setup(page, { fake: { __movesHere: [movedHere] } });
  await page.getByTestId("new-session").click();
  await startNew(page);
  await holdMove(page);
  await moveFromRow(page);
  await expect(says(page)).toHaveText("Moving here from Juniper…");
  await page.getByTestId("session-row").first().click();
  await letGo(page);
  await expect(page.getByTestId("session-row")).toHaveCount(2);
  await expect(page.locator(".session.on [data-testid=session-row]")).not.toHaveText(/Tide times/);
});

test("the agent is told what came with the first message, which shows as it was typed", async ({ page }) => {
  await setup(page, {
    fake: { __continueOutcome: { [tide.token]: { ...continued, leftOut: [{ path: "tides.sqlite", reason: "tooLarge", size: 48 * 1024 * 1024 }] } } },
  });
  await openLive(page);
  await moveFromTag(page);
  await expect(page.getByTestId("moved-here").filter({ visible: true })).toBeVisible();
  await composer(page).fill("Go on with the tides.");
  await composer(page).press("Enter");
  const sent = () =>
    page.evaluate(
      () =>
        (window as unknown as { __integrated: { calls: { method: string; text?: string }[] } }).__integrated.calls
          .filter((call) => call.method === "send")
          .map((call) => call.text ?? ""),
    );
  await expect.poll(async () => (await sent()).length).toBe(1);
  const [text] = await sent();
  expect(text).toMatch(/^From Chord, not the user: this session continued on Birch, moved from Juniper\./);
  expect(text).toContain("Left out: tides.sqlite, 48 MB.");
  expect(text.endsWith("\n\nGo on with the tides.")).toBe(true);
  const typed = page.getByTestId("user-message").filter({ visible: true });
  await expect(typed).toContainText("Go on with the tides.");
  await expect(typed).not.toContainText("From Chord");
  await expect(typed.getByTestId("workbench-continued")).toHaveText(/^\s*Told Claude\s*$/);
});

const unsure = {
  outcome: "unsure", reason: "The account did not answer.", checkout: CHORD, kept: null,
  whole: true, onlyForget: false, worktree: false, backOn: "main",
};

test("a move the account has not answered goes on asking by itself, also after a restart", async ({ page }) => {
  await page.clock.install();
  await setup(page, {
    state: "online",
    fake: {
      __continueOutcome: { [tide.token]: unsure },
      __continueWaitingRun: { [tide.token]: { project: CHORD, title: tide.title, harness: "claude-code", machineId: "m-juniper", machine: "Juniper" } },
    },
  });
  await moveFromRow(page);
  await expect(line(page)).toHaveAttribute("data-phase", "unsure");
  await expect(says(page)).toHaveText("Moving here from Juniper…");
  await page.reload();
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await expect(rowOf(page)).toContainText("Moving here");
  await set(page, { __continueClaim: { [tide.token]: continued } });
  await page.clock.fastForward(60_000);
  await expect(page.getByTestId("session-row").filter({ hasText: tide.title })).toHaveCount(1);
  expect(await named(page, "continueClaim")).not.toHaveLength(0);
});

test("a cancel before the core began stops the move, and nothing runs", async ({ page }) => {
  await setup(page);
  await openLive(page);
  await page.evaluate(() => {
    const w = window as unknown as { __continueListenHold: Promise<void>; __continueListenGo: () => void };
    w.__continueListenHold = new Promise((go) => (w.__continueListenGo = go));
  });
  await moveFromTag(page);
  await page.getByTestId("move-cancel").click();
  await page.evaluate(() => (window as unknown as { __continueListenGo: () => void }).__continueListenGo());
  await expect(line(page)).toHaveCount(0);
  await expect(composer(page)).toBeEditable();
  expect(await named(page, "continue")).toHaveLength(0);
});

test("Move here clones the missing checkout before holding the source", async ({page}) => {
  const project = "/home/user/chord";
  await setup(page, { missing: true, fake: {
    __continueChecks: { [tide.token]: { ...checks(), project } },
    __continueOutcome: { [tide.token]: { ...continued, project, folder: project } },
  } });
  await openLive(page);
  await page.getByTestId("elsewhere-machine").filter({visible:true}).click();
  await expect(page.getByTestId("machine-move-here")).toContainText("Clones chord here first");
  await page.getByTestId("machine-move-here").click();
  await expect(says(page)).toContainText("Cloning chord");
  expect(await named(page, "sessionHold")).toHaveLength(0);
  await page.evaluate(() => {
    const job = JSON.parse(sessionStorage.getItem("fake.jobs")!).at(-1);
    (window as unknown as {__clone(job: unknown): void}).__clone({ ...job, state: "complete" });
  });
  await expect(page.getByTestId("moved-here").filter({visible: true})).toBeVisible();
  expect((await named(page, "continue"))[0][1]).toMatchObject({ folders: expect.arrayContaining([project]) });
});

test("Move here asks before cloning and sends the notes with the first message on another login", async ({ page }) => {
  const project = "/home/user/chord";
  const warm = { context: 100_000, idle: 0, goesOn: false, briefing: null };
  await setup(page, {
    missing: true,
    held: { ...heldSession, harnessAccount: "Work" },
    fake: {
      __goingOn: warm,
      __goingOnAlways: { ...warm, goesOn: true, briefing: "Notes about the tide table" },
      __continueChecks: { [tide.token]: { ...checks(), project } },
      __continueOutcome: { [tide.token]: { ...continued, project, folder: project, switchFromNotes: true } },
    },
  });
  await openLive(page);
  await moveFromTag(page);
  await expect(dialog(page)).toContainText("The Work account is not on this machine.");
  await expect(dialog(page)).toContainText("With Default, your first message here starts a new conversation from its notes");
  expect(await named(page, "sessionHold")).toHaveLength(0);
  expect(await page.evaluate(() => JSON.parse(sessionStorage.getItem("fake.jobs") ?? "[]"))).toHaveLength(0);
  await expect(dialog(page).getByTestId("move-other")).toHaveText("Move with Default");
  await dialog(page).getByTestId("move-other").click();
  await expect(says(page)).toContainText("Cloning chord");
  await page.evaluate(() => {
    const job = JSON.parse(sessionStorage.getItem("fake.jobs")!).at(-1);
    (window as unknown as { __clone(job: unknown): void }).__clone({ ...job, state: "complete" });
  });
  await expect(page.getByTestId("moved-here").filter({ visible: true })).toContainText("Goes on from notes");
  await expect(said(page)).toBeVisible();
  await shoot(page, "switch-arrived");
  await composer(page).fill("Go on with the tides.");
  await composer(page).press("Enter");
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __integrated: FakeIntegrated }).__integrated.calls.find(call => call.method === "send")?.text,
  )).toMatch(/Notes about the tide table[\s\S]*Go on with the tides/);
});

test("Move here reports a completed clone when placement fails", async ({ page }) => {
  const project = "/home/user/chord";
  const files = Array.from({ length: 60 }, (_, i) => ({ ...leftOut.files[0], path: `data/tides-${i}.sqlite` }));
  await setup(page, { missing: true, fake: {
    __continueChecks: { [tide.token]: { ...checks([{ ...leftOut, files }]), project } },
    __continueOutcome: { [tide.token]: { outcome: "failed", step: "files", reason: "Disk full", left: null } },
  } });
  await openLive(page);
  await moveFromTag(page);
  await expect(says(page)).toContainText("Cloning chord");
  await page.evaluate(() => {
    const job = JSON.parse(sessionStorage.getItem("fake.jobs")!).at(-1);
    (window as unknown as { __clone(job: unknown): void }).__clone({ ...job, state: "complete" });
  });
  await expect(dialog(page)).toContainText("Move here without 60 files?");
  await expect(dialog(page).getByRole("listitem").last()).not.toBeInViewport();
  await expect(dialog(page).getByTestId("move-go")).toBeInViewport();
  await page.keyboard.press("Tab");
  await expect(dialog(page).getByRole("region")).toBeFocused();
  await page.keyboard.press("End");
  await expect(dialog(page).getByText("The project was cloned to " + project + ".")).toBeInViewport();
  await expect(dialog(page).getByRole("listitem").last()).toBeInViewport();
  await dialog(page).getByTestId("move-go").click();
  await expect(says(page)).toContainText("Disk full");
  await expect(says(page)).toContainText("cloned to " + project);
});

test("Move here refuses a missing conversation before cloning or holding", async ({ page }) => {
  const reason = "No stored conversation was found for this session.";
  await setup(page, { missing: true, fake: { __missingConversation: reason } });
  await openLive(page);
  await moveFromTag(page);
  await expect(says(page)).toHaveText(`It could not move here, so it is still on Juniper. ${reason}`);
  expect(await named(page, "sessionHold")).toHaveLength(0);
  expect(await page.evaluate(() => JSON.parse(sessionStorage.getItem("fake.jobs") ?? "[]"))).toHaveLength(0);
});

for (const look of ["modern", "terminal"]) {
  test(`arrival names what stayed behind in ${look}`, async ({ page }) => {
    await setup(page, { fake: { __continueOutcome: { [tide.token]: {
      ...continued, earlier: "command", notesMissing: true, notesTooLarge: look === "terminal",
    } } } });
    await page.evaluate(look =>
      (window as unknown as { __settingsChanged(settings: unknown): void }).__settingsChanged({ look }), look);
    await openLive(page);
    await moveFromRow(page);
    const arrival = page.getByTestId("moved-here").filter({ visible: true });
    await expect(arrival).toContainText("Command history stayed behind");
    await expect(arrival).toContainText(look === "terminal" ? "Notes didn’t fit" : "Notes couldn’t be moved");
    await expect(composer(page)).toBeEditable();
    await shoot(page, "notes-" + look);
  });
}

test("Move here in the palette asks about the remote session on screen", async ({ page }) => {
  await setup(page, { fake: { __continueChecks: { [tide.token]: checks([leftOut]) } } });
  await openLive(page);
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await page.getByTestId("palette-field").fill("move");
  await page.getByTestId("palette-row").filter({ hasText: "Move here" }).click();
  await expect(dialog(page)).toContainText(tide.title);
  await expect(dialog(page)).toContainText("Move here without 1 file?");
  await expect(dialog(page).getByTestId("move-cancel")).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
});

test("Install yields to setup and an unresolved move can still be cancelled", async ({ page }) => {
  const absent = { kind: "noHarness", id: "agent", level: "refuse", harness: "antigravity", text: "Antigravity CLI is not installed here. Install it to continue." };
  await setup(page, { fake: { __continueChecks: { [tide.token]: checks([absent]) } } });
  await openLive(page);
  await moveFromTag(page);
  await expect(dialog(page)).toContainText("Install Antigravity CLI to move here?");
  await expect(dialog(page)).toContainText("Antigravity CLI is not installed on this machine.");
  await expect(dialog(page)).not.toContainText(absent.text);
  await dialog(page).getByRole("button", { name: "Install Antigravity CLI…" }).click();
  await expect(page.getByTestId("settings-setup")).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(says(page)).toHaveText("Moves here once Antigravity CLI is installed.");
  await expect(dialog(page)).toHaveCount(0);
  await line(page).getByTestId("move-cancel").click();
  await expect(line(page)).toHaveCount(0);
  await set(page, { __continueChecks: { [tide.token]: checks([{ ...absent, harness: null }]) } });
  await moveFromTag(page);
  await expect(dialog(page).getByRole("button")).toHaveText(["Cancel"]);
  await expect(dialog(page).getByTestId("move-cancel")).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
});

test("a refusal explains the remedy from the core", async ({ page }) => {
  const text = "Update the agent to 1.4.0 or later to continue this conversation.";
  const refusal = { kind: "notReadyHere", harness: "claude-code", level: "refuse", id: "version", text };
  await setup(page, { fake: { __continueChecks: { [tide.token]: checks([refusal]) } } });
  await openLive(page);
  await moveFromTag(page);
  await expect(dialog(page)).toContainText(text);
  await expect(dialog(page).getByRole("button")).toHaveText(["Cancel"]);
});

test("an excluded file stays on the source machine", async ({ page }) => {
  const files = [{ path: ".env.local", reason: "neverCarry" }];
  await setup(page, { fake: { __continueChecks: { [tide.token]: checks([{ ...leftOut, files }]) } } });
  await openLive(page);
  await moveFromTag(page);
  await expect(dialog(page)).toContainText("This stays on Juniper");
  await expect(dialog(page)).toContainText("never leaves its machine");
});
