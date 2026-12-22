import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, remoteCalls, startNew } from "./fake";

const CHORD = "/home/ada/chord";
const IDENTITY = { remote: "github.com/elva-labs/chord" };
const STUDIO = "chord://m-studio";
const THERE = `${STUDIO}/Users/ada/chord`;
const NOW = Date.now();
const SEEN = Math.floor(NOW / 1000) - 40 * 60;

const relayOn = {
  token: "t-relay",
  project: "p-chord",
  title: "Relay frame queue limits",
  harness: "claude-code",
  harnessAccount: null,
  started: NOW - 3_600_000,
  lastTurn: NOW - 12 * 60_000,
  machineId: "m-studio",
  machine: "Studio",
  turn: "idle",
  turnAt: null,
  work: null,
  workAt: null,
  worktree: null,
  notes: { brief: null, notes: [], items: [] },
};
const think = { ...relayOn, token: "t-think", title: "Linux keyring fallback", machineId: "m-think", machine: "ThinkPad" };

function studio(state: string, choosable: boolean) {
  return {
    relay: { state: "connected" },
    machines: [
      { device: "d-studio", machine: "m-studio", name: "Studio", platform: "macos", state, choosable, chordVersion: "1.0.0", lastSeen: SEEN },
    ],
  };
}

async function setup(page: Page, relay: unknown, held: string[] = []) {
  await installFakeCore(page, {
    open: [CHORD],
    held,
    projectIdentities: { [CHORD]: { identity: IDENTITY } },
    settings: { integrated: ["claude-code"] },
  });
  await page.addInitScript(
    ({ relay, there }) => {
      localStorage.setItem("fake.relay", JSON.stringify(relay));
      // Studio's own session store lists the session under its project,
      // and its history holds the conversation.
      localStorage.setItem(
        "fake.sessions@chord://m-studio",
        JSON.stringify({ tokens: { "conv-relay": { token: "t-relay", project: there } } }),
      );
      localStorage.setItem(
        "fake.past",
        JSON.stringify({ [there]: [{ id: "conv-relay", modified: Date.now() / 1000 - 720, size: 10, title: "Relay frame queue limits" }] }),
      );
    },
    { relay, there: THERE },
  );
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate(
    (overview) => (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview(overview),
    {
      signedIn: true,
      login: "ada",
      keys: "held",
      sync: { state: "running" },
      lastSynced: Date.now(),
      projects: [{ id: "p-chord", identity: IDENTITY, name: "chord", sync: true, never: [] }],
      elsewhere: [relayOn, think],
    },
  );
  await page.getByTestId("elsewhere-fold").click();
  return page.getByTestId("elsewhere-row").filter({ hasText: relayOn.title });
}

const filled = (page: Page, testid: string) =>
  page.getByTestId(testid).evaluate((button) => getComputedStyle(button).backgroundColor);

test("Move to this machine opens the card, which can still open the live session", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await row.click({ button: "right" });
  const move = page.getByTestId("session-menu-move-here");
  await expect(move).toHaveText("Move to this machine…");
  await move.click();
  await expect(page.getByTestId("session-menu")).toHaveCount(0);
  expect(await remoteCalls(page)).not.toContain("relay open d-studio");
  const ways = page.getByTestId("elsewhere-card").locator(".ways button");
  await expect(ways).toHaveText(["Open on Studio", "Continue here", "Go on from its notes"]);
  await expect(page.getByTestId("open-on")).toHaveClass(/\bpri\b/);
  await expect(page.getByTestId("continue-here")).not.toHaveClass(/\bpri\b/);
  expect(await filled(page, "open-on")).not.toBe(await filled(page, "continue-here"));
  await expect(page.getByTestId("open-on-line")).toHaveCount(0);

  await page.getByTestId("open-on").click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
});

async function noChecks(page: Page) {
  const calls = await page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
  expect(calls.some(([name]) => name === "continueChecks")).toBe(false);
}

test("a press opens the picked conversation without continuing checks", async ({ page }) => {
  const pick = await setup(page, studio("online", true));
  await pick.click();
  // Studio's project is listed as any opened project is, with the session
  // selected in it.
  const heads = page.getByTestId("project-head");
  await expect(heads).toHaveCount(2);
  await expect(heads.getByTestId("project-host")).toHaveText("Studio");
  const row = page.getByTestId("session-row").filter({ hasText: "Relay frame queue limits" });
  await expect(row).toHaveCount(1);
  await expect(page.locator(".session.on [data-testid=session-row]")).toHaveText(/Relay frame queue limits/);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await noChecks(page);
  expect(await remoteCalls(page)).toContain("relay open d-studio");
  const started = () => page.evaluate(() => {
    const { calls } = (window as unknown as { __integrated: { calls: { method: string; options?: unknown }[] } }).__integrated;
    return calls.find((call) => call.method === "start")?.options;
  });
  await expect.poll(started).toMatchObject({ project: THERE, session: "conv-relay" });
  // The fold keeps only what is not on screen as a live row.
  await expect(page.getByTestId("elsewhere-fold")).toContainText("On other machines · 1");
  await expect(page.getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(page.getByTestId("elsewhere-row")).toHaveText(/Linux keyring fallback/);
});

test("a failed opening shows the card and says why", async ({ page }) => {
  const row = await setup(page, studio("online", true));
  await page.evaluate(() => localStorage.setItem("fake.relayOpenFails", "it stopped answering"));
  await row.click();
  await expect(page.getByTestId("open-on-failed")).toHaveText(
    "Couldn't open Studio: it stopped answering. Try again, or continue here.",
  );
  await expect(page.getByTestId("elsewhere-card")).toBeVisible();
  await expect(page.getByTestId("open-on")).toBeEnabled();
  await expect(page.getByTestId("project-head")).toHaveCount(1);
});

test("a machine closed to others has no Open on, only the quiet line", async ({ page }) => {
  const row = await setup(page, studio("closed", false));
  await row.click();
  await expect(page.getByTestId("open-on")).toHaveCount(0);
  await expect(page.getByTestId("continue-here")).toHaveClass(/\bpri\b/);
  await expect(page.getByTestId("open-on-line")).toHaveText(
    "Studio doesn't let other machines open it. To open it from here, turn it on there: Settings › Remote machines › Let your other machines open this one.",
  );
});

test("an asleep machine keeps Open on off beside Continue here, saying when it was last seen", async ({ page }) => {
  const row = await setup(page, studio("asleep", false));
  await row.click();
  const ways = page.getByTestId("elsewhere-card").locator(".ways button");
  await expect(ways).toHaveText(["Continue here", "Open on Studio", "Go on from its notes"]);
  await expect(page.getByTestId("open-on")).toBeDisabled();
  await expect(page.getByTestId("continue-here")).toHaveClass(/\bpri\b/);
  await expect(page.getByTestId("open-on-line")).toHaveText(/^Studio is asleep, last seen .+\. Open on Studio comes back when it wakes\.$/);
  // The line stands in line with the buttons above it.
  const left = async (testid: string) => (await page.getByTestId(testid).boundingBox())!.x;
  expect(await left("open-on-line")).toBe(await left("continue-here"));
});

function looking() {
  const read = studio("offline", false);
  return { ...read, machines: [{ ...read.machines[0], looking: true }] };
}

async function found(page: Page) {
  await page.evaluate(
    (read) => (window as unknown as { __setRelay: (read: unknown) => void }).__setRelay(read),
    studio("online", true),
  );
}

test("a pick waits quietly for discovery and opens when the machine answers", async ({ page }) => {
  const row = await setup(page, looking());
  await row.click();
  await expect(page.getByTestId("elsewhere-opening").getByRole("status")).toHaveText("Opening on Studio…");
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await found(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await noChecks(page);
});

test("Cancel returns to the previous view and ignores discovery", async ({ page }) => {
  const row = await setup(page, looking());
  await row.click();
  await page.getByTestId("elsewhere-cancel").click();
  await found(page);
  await expect(page.getByTestId("start-agent")).toBeVisible();
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  expect(await remoteCalls(page)).not.toContain("relay open d-studio");
});

test("returning to a local session while the project opens leaves it in front", async ({ page }) => {
  const row = await setup(page, studio("online", true), [THERE]);
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const local = page.getByTestId("composer-input");
  await local.fill("Keep this draft");
  await row.click();
  await page.waitForFunction((path) => (window as unknown as { __describing: (path: string) => boolean }).__describing(path), THERE);
  await expect(page.getByTestId("elsewhere-opening")).toBeVisible();
  await expect(local).toBeHidden();
  await expect(page.getByTestId("elsewhere-cancel")).toBeFocused();
  await expect(page.getByTestId("elsewhere-card")).toHaveCount(0);
  await page.getByTestId("session-row").click();
  await expect(page.getByTestId("elsewhere-opening")).toHaveCount(0);
  await page.evaluate((path) => (window as unknown as { __describe: (path: string) => void }).__describe(path), THERE);
  await expect(page.getByTestId("project-head")).toHaveCount(2);
  await expect(local).toBeFocused();
  await expect(local).toHaveValue("Keep this draft");
  await noChecks(page);
});

test("the keyboard opens the row menu or the session itself", async ({ page }) => {
  await setup(page, studio("online", true));
  await page.getByTestId("sessions-nav").focus();
  await page.keyboard.press("End");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Shift+F10");
  await expect(page.getByTestId("session-menu-move-here")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await noChecks(page);
});
