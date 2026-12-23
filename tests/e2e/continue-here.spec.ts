import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, SETTINGS_FILE } from "./fake";

// Continuing another machine's session here, from its card: the checks as
// lines with their ways out, Continue here running its steps in the
// buttons' place, how a run that stops says what became of it, the state
// where the home could not be read, and the line told to the agent with
// the first message after.

const CHORD = "/home/ada/chord";
const IDENTITY = { remote: "github.com/elva-labs/chord" };
const now = Date.now();

const session = {
  token: "away-1",
  project: "p-chord",
  title: "Storage meter",
  harness: "claude-code",
  harnessAccount: null,
  started: now - 3 * 3_600_000,
  lastTurn: now - 2 * 3_600_000,
  machineId: "d2",
  machine: "Mac mini",
  turn: "idle",
  turnAt: null,
  work: {
    branch: "storage-meter",
    head: "4c1e9a2f00112233",
    upstream: "fedcba9876543210",
    remote: true,
    fetched: true,
    unavailable: false,
    unpushed: 2,
    changed: { count: 1, files: [{ path: "src/lib/meter.ts", mark: "changed" }] },
  },
  workAt: now - 2 * 3_600_000,
  worktree: null,
  notes: { brief: null, notes: [], items: [] },
};

const checkout = {
  into: "checkout",
  folder: CHORD,
  branch: "storage-meter",
  reuse: { how: "create" },
  changesHere: false,
  busy: false,
};
const worktree = {
  into: "worktree",
  folder: `${CHORD}/.claude/worktrees/storage-meter`,
  branch: "storage-meter",
  reuse: { how: "create" },
  changesHere: false,
  busy: false,
};

function checks(fields: Record<string, unknown> = {}) {
  return {
    token: "away-1",
    machineId: "d2",
    machine: "Mac mini",
    harness: "claude-code",
    harnessAccount: null,
    project: CHORD,
    into: "checkout",
    places: [checkout, worktree],
    lines: [
      {
        kind: "workGoes",
        into: "checkout",
        folder: CHORD,
        branch: "storage-meter",
        reuse: { how: "create" },
        level: "info",
        text: "The work goes into this checkout, on a new branch storage-meter.",
      },
    ],
    canContinue: true,
    warned: false,
    unsure: null,
    ...fields,
  };
}

const continued = {
  outcome: "continued",
  token: "away-1",
  harness: "claude-code",
  harnessAccount: null,
  placed: { conversation: {}, session: "placed-1", receipt: {} },
  folder: CHORD,
  project: CHORD,
  checkout: CHORD,
  worktree: false,
  branch: "storage-meter",
  head: "4c1e9a2f00112233",
  kept: null,
  machineId: "d2",
  machine: "Mac mini",
  unpushed: 2,
  changed: 1,
  workAt: null,
  leftOut: [{ path: "data/fixtures.bin", reason: "tooLarge", size: 48 * 1024 * 1024 }],
  leftOutMore: 0,
  workNotCarried: null,
  fromPlatform: "macos",
  projectRootThere: "/Users/sam/chord",
};

type Fake = Record<string, unknown>;

function set(page: Page, fields: Fake) {
  return page.evaluate((fields) => Object.assign(window, fields), fields);
}

function accountCalls(page: Page): Promise<unknown[][]> {
  return page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
}

async function open(page: Page, fake: Fake = {}, one: Record<string, unknown> = session, integrated = ["claude-code"]) {
  await installFakeCore(page, {
    open: [CHORD],
    settings: { integrated },
    integrable: ["claude-code", "codex"],
    projectIdentities: { [CHORD]: { identity: IDENTITY } },
  });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await set(page, { __continueChecks: { "away-1": checks() }, ...fake });
  await page.evaluate(
    (overview) =>
      (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview(overview),
    {
      signedIn: true,
      login: "maja-lind",
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now(),
      machineName: "Studio MacBook",
      projects: [{ id: "p-chord", identity: IDENTITY, name: "chord", sync: true, never: [] }],
      elsewhere: [one],
    },
  );
  await page.getByTestId("elsewhere-row").first().click({ button: "right" });
  await page.getByTestId("session-menu-move-here").click();
  await expect(page.getByTestId("elsewhere-card")).toBeVisible();
}

test("the checks show as lines, and the switch sends the work to a new worktree", async ({ page }) => {
  await open(page, {
    __continueChecksInto: {
      "away-1": {
        auto: checks(),
        worktree: checks({
          into: "worktree",
          lines: [
            {
              kind: "workGoes",
              into: "worktree",
              folder: worktree.folder,
              branch: "storage-meter",
              reuse: { how: "create" },
              level: "info",
              text: "The work goes into a new worktree.",
            },
          ],
        }),
      },
    },
  });
  const card = page.getByTestId("elsewhere-card");
  const line = card.getByTestId("continue-check");
  await expect(line).toHaveCount(1);
  await expect(line).toHaveAttribute("data-level", "info");
  await expect(line).toContainText("This checkout · clean");
  await expect(card.getByTestId("continue-here")).toHaveText("Continue here");
  await expect(card.getByTestId("continue-here")).toBeEnabled();

  await card.getByTestId("continue-check-change").click();
  await expect.poll(() => accountCalls(page)).toContainEqual(["continueChecks", "away-1", [CHORD], "worktree", null]);
  await expect(line).toContainText("worktree");
  await card.getByTestId("continue-here").click();
  await expect
    .poll(async () => (await accountCalls(page)).find((call) => call[0] === "continue")?.[1])
    .toMatchObject({ token: "away-1", into: "worktree", warnings: [] });
});

test("a warning reads Continue anyway, and a refusal turns the button off with its way out", async ({ page }) => {
  await open(page, {
    __continueChecks: {
      "away-1": checks({
        warned: true,
        lines: [
          ...checks().lines,
          {
            kind: "version",
            from: "1.0.0-beta.17",
            here: "1.0.0-beta.18",
            level: "warn",
            text: "It ran on another version.",
            id: "version:1.0.0-beta.17",
          },
        ],
      }),
    },
    __continueOutcome: { "away-1": { outcome: "cancelled", step: "conversation", left: null } },
  });
  const card = page.getByTestId("elsewhere-card");
  await expect(card.getByTestId("continue-here")).toHaveText("Continue anyway");
  await expect(card.locator("[data-testid='continue-check'][data-level='warn']")).toContainText(
    "It ran on version 1.0.0-beta.17",
  );
  // Going on sends the warnings the card showed, so one that comes up
  // after refuses.
  await card.getByTestId("continue-here").click();
  await expect
    .poll(async () => (await accountCalls(page)).find((call) => call[0] === "continue")?.[1])
    .toMatchObject({ warnings: ["version:1.0.0-beta.17"] });
});

test("a refusal turns the button off and offers its way out", async ({ page }) => {
  await open(page, {
    __continueChecks: {
      "away-1": checks({
        canContinue: false,
        lines: [
          ...checks().lines,
          { kind: "noAccount", account: "work", level: "refuse", text: "The Claude Code account work is not on this machine." },
        ],
      }),
    },
  });
  const card = page.getByTestId("elsewhere-card");
  await expect(card.locator("[data-testid='continue-check'][data-level='refuse']")).toContainText(
    "The account work is not here",
  );
  await expect(card.getByTestId("continue-here")).toBeDisabled();
  await expect(card.getByTestId("continue-check-account")).toBeVisible();
});

test("continuing shows its steps with Cancel, and a cancel says what was undone", async ({ page }) => {
  await open(page, {
    __continueProgress: [
      { step: "conversation", state: "started", count: null, remote: null },
      { step: "conversation", state: "done", count: 52_000, remote: null },
      { step: "commits", state: "fetching", count: null, remote: "origin" },
    ],
    __continueOutcome: { "away-1": { outcome: "cancelled", step: "commits", left: null } },
  });
  await page.evaluate(() => {
    (window as unknown as { __setRelay: (read: unknown) => void }).__setRelay({
      relay: { state: "connected" },
      machines: [{
        machine: "d2", device: "mini", name: "Mac mini", platform: "macos",
        state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: 0,
      }],
    });
  });
  await expect(page.getByTestId("open-on")).toBeEnabled();
  await page.evaluate(() => {
    const w = window as unknown as { __continueHold: Promise<void>; __continueLetGo: () => void };
    w.__continueHold = new Promise((go) => (w.__continueLetGo = go));
  });
  const card = page.getByTestId("elsewhere-card");
  await card.getByTestId("continue-here").click();
  await expect(card.getByTestId("continue-steps")).toBeVisible();
  await page.getByTestId("project-head").click();
  await expect(card).toHaveCount(0);
  await page.getByTestId("elsewhere-row").click();
  await expect(card.getByTestId("continue-steps")).toBeVisible();
  await expect(card.getByTestId("continue-here")).toHaveCount(0);
  await expect(card.locator("[data-testid='continue-step'][data-step='conversation']")).toHaveAttribute(
    "data-state",
    "done",
  );
  await expect(card.locator("[data-testid='continue-step'][data-step='commits']")).toContainText("Fetching from origin");
  await card.getByTestId("continue-cancel").click();
  // The cancel names the attempt it stops.
  const attempt = (await accountCalls(page)).find((call) => call[0] === "continue")?.[2];
  expect(typeof attempt).toBe("string");
  await expect.poll(() => accountCalls(page)).toContainEqual(["continueCancel", attempt]);
  await page.evaluate(() => (window as unknown as { __continueLetGo: () => void }).__continueLetGo());

  await expect(card.getByTestId("continue-steps")).toHaveCount(0);
  await expect(card.getByTestId("continue-ended")).toContainText("Cancelled.");
  await expect(card.getByTestId("continue-here")).toBeVisible();
});

test("what placing the conversation costs, read once it came, shows on the card before going on", async ({ page }) => {
  const cost = {
    kind: "placing",
    harness: "codex",
    level: "warn",
    text: "A message was taken back on the other machine. To continue here, Codex deletes its copy and reads the conversation again: what it kept for it here, such as its name, pins and logs, is lost, even if you undo, and it lists only the turns since the message taken back.",
    id: "placing-cost",
  };
  await open(
    page,
    {
      __continueChecks: { "away-1": checks({ harness: "codex" }) },
      __continueOutcome: { "away-1": { outcome: "refused", lines: [cost] } },
    },
    { ...session, harness: "codex" },
  );
  await page.evaluate(() => {
    const w = window as unknown as { __continueHold: Promise<void>; __continueLetGo: () => void };
    w.__continueHold = new Promise((go) => (w.__continueLetGo = go));
  });
  const card = page.getByTestId("elsewhere-card");
  await expect(card.getByTestId("continue-here")).toHaveText("Continue here");
  await card.getByTestId("continue-here").click();
  // The checks read after the run stopped hold the cost.
  await set(page, { __continueChecks: { "away-1": checks({ harness: "codex", warned: true, lines: [...checks().lines, cost] }) } });
  await page.evaluate(() => (window as unknown as { __continueLetGo: () => void }).__continueLetGo());
  await expect(card.getByTestId("continue-ended")).toContainText(
    "A warning came up once its conversation was read. Nothing was done here.",
  );
  const line = card.locator("[data-testid='continue-check'][data-level='warn']");
  await expect(line).toContainText("Continuing loses what Codex here kept of it");
  await line.getByTestId("info-tip-trigger").hover();
  await expect(page.getByTestId("info-tip")).toContainText("such as its name, pins and logs, is lost");
  await expect(card.getByTestId("continue-here")).toHaveText("Continue anyway");
  await card.getByTestId("continue-here").click();
  await expect
    .poll(async () => (await accountCalls(page)).filter((call) => call[0] === "continue").at(-1)?.[1])
    .toMatchObject({ warnings: ["placing-cost"] });
});

test("another machine taking it first says so", async ({ page }) => {
  await open(page, {
    __continueOutcome: { "away-1": { outcome: "moved", machineId: "d3", machine: "Linux box", left: null } },
  });
  const card = page.getByTestId("elsewhere-card");
  await card.getByTestId("continue-here").click();
  await expect(card.getByTestId("continue-ended")).toContainText("Linux box took it first.");
});

test("continued, the row becomes a session here and the agent is told what came", async ({ page }) => {
  await open(page, { __continueOutcome: { "away-1": continued } });
  await page.getByTestId("elsewhere-card").getByTestId("continue-here").click();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await expect(page.locator("[data-testid='session-row']").filter({ hasText: "Storage meter" })).toHaveCount(1);

  const field = page.locator("[data-testid='composer-input']:visible");
  await field.fill("Go on with the meter.");
  await field.press("Enter");
  const sent = () =>
    page.evaluate(
      () =>
        (window as unknown as { __integrated: { calls: { method: string; text?: string }[] } }).__integrated.calls
          .filter((call) => call.method === "send")
          .at(-1)?.text ?? "",
    );
  await expect.poll(sent).toMatch(/^From Chord, not the user: this session continued on Studio MacBook, moved from Mac mini\./);
  const text = await sent();
  expect(text).toContain("Left out: data/fixtures.bin, 48 MB.");
  expect(text.endsWith("\n\nGo on with the meter.")).toBe(true);
  const told = () =>
    page.evaluate(
      () =>
        (window as unknown as { __integrated: { calls: { method: string; text?: string }[] } }).__integrated.calls.filter(
          (call) => call.method === "send" && (call.text ?? "").includes("this session continued on"),
        ).length,
    );
  expect(await told()).toBe(1);

  // The thread shows the message as typed, and the line as a quiet one under it.
  const said = page.locator("[data-testid='user-message']:visible");
  await expect(said).toContainText("Go on with the meter.");
  await expect(said).not.toContainText("From Chord");
  await expect(said.getByTestId("workbench-continued")).toHaveText(/^\s*Told Claude\s*$/);
  const box = await said.getByTestId("workbench-continued").boundingBox();
  expect(box?.width ?? 0).toBeGreaterThan(40);
});

test("continued under an agent whose sessions run in a terminal, it opens as a conversation and tells the line", async ({ page }) => {
  await open(page, { __continueOutcome: { "away-1": continued } }, session, []);
  await page.getByTestId("elsewhere-card").getByTestId("continue-here").click();
  await expect(page.locator("[data-testid='session-row']").filter({ hasText: "Storage meter" })).toHaveCount(1);

  const field = page.locator("[data-testid='composer-input']:visible");
  await field.fill("Go on with the meter.");
  await field.press("Enter");
  const sent = () =>
    page.evaluate(
      () =>
        (window as unknown as { __integrated: { calls: { method: string; text?: string }[] } }).__integrated.calls
          .filter((call) => call.method === "send")
          .at(-1)?.text ?? "",
    );
  await expect.poll(sent).toMatch(/^From Chord, not the user: this session continued on Studio MacBook, moved from Mac mini\./);
  expect((await sent()).endsWith("\n\nGo on with the meter.")).toBe(true);
});

test("a Codex session continued here, its sessions run in a terminal, resumes its own thread in the conversation view and tells Codex the line", async ({ page }) => {
  await open(
    page,
    {
      __continueChecks: { "away-1": checks({ harness: "codex" }) },
      __continueOutcome: { "away-1": { ...continued, harness: "codex", placed: { conversation: {}, session: "thread-1", receipt: {} } } },
    },
    { ...session, harness: "codex" },
    [],
  );
  await page.getByTestId("elsewhere-card").getByTestId("continue-here").click();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await expect(page.locator("[data-testid='session-row']").filter({ hasText: "Storage meter" })).toHaveCount(1);

  const starts = () =>
    page.evaluate(() =>
      (window as unknown as { __integrated: { calls: { method: string; options?: { agent: string; session?: string } }[] } }).__integrated.calls
        .filter((call) => call.method === "start")
        .map((call) => ({ agent: call.options?.agent, session: call.options?.session })),
    );
  const field = page.locator("[data-testid='composer-input']:visible");
  await field.fill("Go on with the meter.");
  await field.press("Enter");
  const sent = () =>
    page.evaluate(
      () =>
        (window as unknown as { __integrated: { calls: { method: string; text?: string }[] } }).__integrated.calls
          .filter((call) => call.method === "send")
          .at(-1)?.text ?? "",
    );
  await expect.poll(sent).toMatch(/^From Chord, not the user: this session continued on Studio MacBook, moved from Mac mini\./);
  expect((await sent()).endsWith("\n\nGo on with the meter.")).toBe(true);
  const said = page.locator("[data-testid='user-message']:visible");
  await expect(said.getByTestId("workbench-continued")).toHaveText(/^\s*Told Codex\s*$/);
  expect(await starts()).toEqual([{ agent: "codex", session: "thread-1" }]);
});

test("unsure, Claim tries again and continues", async ({ page }) => {
  await open(page, {
    __continueOutcome: {
      "away-1": { outcome: "unsure", reason: "offline", checkout: CHORD, kept: null, whole: true, onlyForget: false, worktree: false, backOn: "main" },
    },
    __continueClaim: { "away-1": continued },
  });
  const card = page.getByTestId("elsewhere-card");
  await card.getByTestId("continue-here").click();
  await expect(card.getByTestId("continue-unsure")).toBeVisible();
  await expect(card.getByTestId("continue-here")).toHaveCount(0);
  await card.getByTestId("continue-claim").click();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await expect(page.locator("[data-testid='session-row']").filter({ hasText: "Storage meter" })).toHaveCount(1);
});

test("unsure, an undo that stops partway offers to undo again or keep it as it is", async ({ page }) => {
  await open(page, {
    __continueOutcome: {
      "away-1": { outcome: "unsure", reason: "offline", checkout: CHORD, kept: "chord-kept-1", whole: true, onlyForget: false, worktree: false, backOn: "main" },
    },
    __continueUndo: { "away-1": { left: "The files could not be put back.", worktree: false, backOn: "main" } },
  });
  const card = page.getByTestId("elsewhere-card");
  await card.getByTestId("continue-here").click();
  await expect(card.getByTestId("continue-claim")).toBeVisible();
  await card.getByTestId("continue-undo").click();
  await expect(card.getByTestId("continue-unsure-left")).toHaveText("The files could not be put back.");
  await expect(card.getByTestId("continue-claim")).toHaveCount(0);
  await expect(card.getByTestId("continue-keep")).toBeVisible();

  await card.getByTestId("continue-keep").click();
  await expect.poll(() => accountCalls(page)).toContainEqual(["continueForget", "away-1"]);
  await expect(card.getByTestId("continue-ended")).toContainText("Kept as it is.");
  await expect(card.getByTestId("continue-ended")).toContainText("chord-kept-1");
});

test("unsure, an undo the core refuses before it changed anything offers only to let it go", async ({ page }) => {
  const refused = "The checkout has staged changes since continuing laid the work. Look it over, then let it go.";
  await open(page, {
    __continueOutcome: {
      "away-1": { outcome: "unsure", reason: "offline", checkout: CHORD, kept: null, whole: true, onlyForget: false, worktree: false, backOn: "main" },
    },
    __continueUndo: { "away-1": { left: refused, worktree: false, backOn: "main" } },
    __continueUndoWaiting: { "away-1": { onlyForget: true, reason: refused } },
  });
  const card = page.getByTestId("elsewhere-card");
  await card.getByTestId("continue-here").click();
  await card.getByTestId("continue-undo").click();
  await expect(card.getByTestId("continue-unsure-text")).toContainText(refused);
  await expect(card.getByTestId("continue-claim")).toHaveCount(0);
  await expect(card.getByTestId("continue-undo")).toHaveCount(0);
  await expect(card.getByTestId("continue-keep")).toHaveText("Let it go");

  await card.getByTestId("continue-keep").click();
  await expect.poll(() => accountCalls(page)).toContainEqual(["continueForget", "away-1"]);
  await expect(card.getByTestId("continue-ended")).toContainText("Kept as it is.");
  await expect
    .poll(() => page.evaluate(() => JSON.parse(sessionStorage.getItem("fake.continueWaiting") ?? "[]").length))
    .toBe(0);
});

test("a run left unsure waits on its row after a restart, with no account", async ({ page }) => {
  await open(page, {
    __continueOutcome: {
      "away-1": { outcome: "unsure", reason: "offline", checkout: CHORD, kept: null, whole: true, onlyForget: false, worktree: false, backOn: "main" },
    },
    __continueWaitingRun: {
      "away-1": { project: CHORD, title: "Storage meter", harness: "claude-code", machineId: "d2", machine: "Mac mini" },
    },
  });
  await page.getByTestId("elsewhere-card").getByTestId("continue-here").click();
  await expect(page.getByTestId("continue-unsure")).toBeVisible();

  // The window starts again and the account tells nothing of the session.
  await page.reload();
  await expect(page.getByTestId("status-bar")).toBeVisible();
  const row = page.getByTestId("elsewhere-row").filter({ hasText: "Storage meter" });
  await expect(row).toContainText("Continuing waits on you");
  await row.click();
  const card = page.getByTestId("elsewhere-card");
  await expect(card.getByTestId("continue-unsure")).toBeVisible();
  await expect(card.getByTestId("continue-claim")).toBeVisible();
  await expect(card.getByTestId("continue-undo")).toBeVisible();
  await expect(card.getByTestId("continue-here")).toHaveCount(0);

  await card.getByTestId("continue-undo").click();
  await expect(card.getByTestId("continue-ended")).toContainText("Undone.");
  await expect(card.getByTestId("continue-ended")).toContainText("main");
});

test("a run whose record could not be read back offers only to let it go", async ({ page }) => {
  await open(page, {
    __continueWaiting: [
      {
        token: "away-1",
        project: CHORD,
        title: "Storage meter",
        harness: "claude-code",
        harnessAccount: null,
        machineId: "d2",
        machine: "Mac mini",
        waiting: { reason: "Its record could not be read.", checkout: CHORD, kept: null, whole: false, onlyForget: true, worktree: false, backOn: null },
      },
    ],
  });
  const card = page.getByTestId("elsewhere-card");
  await expect(card.getByTestId("continue-unsure")).toBeVisible();
  await expect(card.getByTestId("continue-claim")).toHaveCount(0);
  await expect(card.getByTestId("continue-undo")).toHaveCount(0);
  await expect(card.getByTestId("continue-keep")).toHaveText("Let it go");
  await card.getByTestId("continue-keep").click();
  await expect.poll(() => accountCalls(page)).toContainEqual(["continueForget", "away-1"]);
});

test("a cancel before the run went stops it in the window, and nothing runs", async ({ page }) => {
  await open(page, { __continueOutcome: { "away-1": continued } });
  await page.evaluate(() => {
    const w = window as unknown as { __continueListenHold: Promise<void>; __continueListenGo: () => void };
    w.__continueListenHold = new Promise((go) => (w.__continueListenGo = go));
  });
  const card = page.getByTestId("elsewhere-card");
  await card.getByTestId("continue-here").click();
  await card.getByTestId("continue-cancel").click();
  await page.evaluate(() => (window as unknown as { __continueListenGo: () => void }).__continueListenGo());
  await expect(card.getByTestId("continue-ended")).toContainText("Nothing was done here.");
  const calls = await accountCalls(page);
  expect(calls.filter((call) => call[0] === "continue")).toHaveLength(0);
  await expect(page.locator("[data-testid='session-row']").filter({ hasText: "Storage meter" })).toHaveCount(0);
});

test("a run whose progress cannot be heard does not start", async ({ page }) => {
  await open(page, { __continueOutcome: { "away-1": continued }, __continueListenFails: "no events" });
  const card = page.getByTestId("elsewhere-card");
  await card.getByTestId("continue-here").click();
  await expect(card.getByTestId("continue-ended")).toContainText("no events");
  expect((await accountCalls(page)).filter((call) => call[0] === "continue")).toHaveLength(0);
});

test("a turn running there offers to tell when it stops", async ({ page }) => {
  await open(page, {
    __continueChecks: {
      "away-1": checks({
        warned: true,
        lines: [...checks().lines, { kind: "runningThere", since: now - 60_000, level: "warn", text: "A turn is running there." }],
      }),
    },
  },
  { ...session, turn: "running", turnAt: now - 60_000 },
  );
  const watch = page.getByTestId("elsewhere-card").getByTestId("continue-watch");
  await expect(watch).toHaveText(/Tell me when it stops/);
  await watch.click();
  await expect(watch).toHaveAttribute("aria-pressed", "true");
  await watch.click();
  await expect(watch).toHaveAttribute("aria-pressed", "false");
});

test("an account repaired under the same name reads the checks again", async ({ page }) => {
  await open(page);
  const reads = async () => (await accountCalls(page)).filter((call) => call[0] === "continueChecks").length;
  await expect(page.getByTestId("elsewhere-card").getByTestId("continue-here")).toBeEnabled();
  const before = await reads();
  const repair = (dir: string) =>
    page.evaluate(
      ({ key, dir }) => {
        const next = JSON.parse(localStorage.getItem(key) ?? "{}");
        next.accounts = { list: { work: { directories: { "claude-code": dir } } }, everywhere: null, overrides: {} };
        localStorage.setItem(key, JSON.stringify(next));
        (window as unknown as { __settingsChanged: (settings: unknown) => void }).__settingsChanged(next);
      },
      { key: SETTINGS_FILE, dir },
    );
  await repair("/home/ada/.claude-work-old");
  await expect.poll(reads).toBeGreaterThan(before);
  const named = await reads();
  // The same name with its directory put right is read again.
  await repair("/home/ada/.claude-work");
  await expect.poll(reads).toBeGreaterThan(named);
});

test("an armed move waits for Move now before asking the account for the session", async ({ page }) => {
  await open(page, {
    __continueOutcome: { "away-1": { outcome: "cancelled", step: "commits", left: null } },
  });
  await page.evaluate(() => {
    (window as unknown as { __setRelay: (read: unknown) => void }).__setRelay({
      relay: { state: "connected" },
      machines: [{
        machine: "d2", device: "mini", name: "Mac mini", platform: "macos",
        state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: 0,
      }],
    });
  });
  await expect(page.getByTestId("open-on")).toBeEnabled();
  await page.evaluate(() => { (window as unknown as { __waitForMove: boolean }).__waitForMove = true; });
  await page.getByTestId("continue-here").click();
  const armed = page.getByTestId("move-armed");
  await expect(armed).toBeVisible();
  await expect(armed.getByRole("status")).toHaveText("Moves here when this turn ends.");
  await expect(armed.getByRole("button", { name: "Cancel" })).toBeInViewport();
  expect((await accountCalls(page)).some(([name]) => name === "continue")).toBe(false);
  await armed.getByRole("button", { name: "Move now" }).click();
  await expect(armed).toBeHidden();
  await expect.poll(async () => (await accountCalls(page)).some(([name]) => name === "continue")).toBe(true);
});
