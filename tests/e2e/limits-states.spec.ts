import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, installFakeCore, startNew, startWith } from "./fake";

// Why an account's figures are missing or old, and reading them again by
// hand, against the fake core's account limits: the bar stays calm, with a
// quiet mark or a small clock, and the popover says the reason, what Chord
// does next, and offers Refresh wherever a read cannot start a sign-in.

const WORK = {
  list: { Work: { directories: { "claude-code": "~/.claude-work", codex: "~/.codex-work" } } },
  everywhere: null,
  overrides: { [PROJECT]: "Work" },
};
const CLAUDE = "claude-code ~/.claude-work";
const AGY = "antigravity ";
const HOUR = 3600;

type Failure = { kind: string; words?: string; at?: number };
type State = {
  reading?: boolean;
  failure?: Failure | null;
  nextReadIn?: number | null;
  refreshIn?: number | null;
  waits?: "turn" | null;
};

/** What a machine answers for an account, with times in seconds from now:
    figures read `age` ago, or none, and where its reads stand. */
function told(agent: string, figures: { age: number; plan?: string | null } | null, state: State) {
  return { agent, figures, state };
}

/** Puts an answer on the fake machine for `key`, as held now, or as what a
    read by hand comes to with `refreshed`. */
async function hold(page: Page, key: string, answer: ReturnType<typeof told>, refreshed = false) {
  await page.evaluate(
    ({ key, answer, refreshed }) => {
      const now = Math.floor(Date.now() / 1000);
      const { agent, figures, state } = answer;
      const limits =
        figures === null
          ? null
          : {
              type: "limits",
              agent,
              plan: figures.plan === undefined ? "max_20x" : figures.plan,
              windows: [
                { kind: "session", model: null, percent: 34, resetsAt: now + 2 * 3600, severity: null },
                { kind: "weekly", model: null, percent: 61, resetsAt: now + 3 * 86_400, severity: null },
              ],
              readAt: now - figures.age,
              takenAt: now - figures.age,
            };
      const at = (seconds: number | null | undefined) => (seconds === null || seconds === undefined ? null : now + seconds);
      const full = {
        limits,
        state: {
          reading: state.reading ?? false,
          failure: state.failure ? { at: now, ...state.failure } : null,
          nextReadAt: at(state.nextReadIn),
          refreshAt: at(state.refreshIn),
          waits: state.waits ?? null,
        },
      };
      const w = window as unknown as {
        __accountLimits?: Record<string, unknown>;
        __limitsStates?: Record<string, unknown>;
        __limitsRefreshed?: Record<string, unknown>;
      };
      if (refreshed) (w.__limitsRefreshed ??= {})[key] = full;
      else {
        (w.__accountLimits ??= {})[key] = full;
        if (w.__limitsStates !== undefined) delete w.__limitsStates[key];
      }
    },
    { key, answer, refreshed },
  );
}

/** Opens the window with a terminal session under Work, of Claude Code or
    of what the palette's `choices` pick, its machine holding `answer` for
    the account. */
async function open(page: Page, key: string, answer: ReturnType<typeof told>, ...choices: string[]) {
  await installFakeCore(page, {
    open: [PROJECT],
    settings: { accounts: WORK, ...NO_WORKFLOW },
    agents: ["claude-code", "codex", "antigravity"],
  });
  await page.goto("/");
  await hold(page, key, answer);
  await page.getByTestId("start-agent").click();
  if (choices.length === 0) await startNew(page);
  else await startWith(page, ...choices);
  await expect(page.locator("section[data-pane='agent'] .xterm")).toBeVisible();
}

const group = (page: Page) => page.getByTestId("account-group");
const mark = (page: Page) => page.getByTestId("limits-mark");
const clock = (page: Page) => page.getByTestId("limits-stale");
const popover = (page: Page) => page.getByTestId("allowance-popover");
const why = (page: Page) => page.getByTestId("allowance-why");
const foot = (page: Page) => page.getByTestId("allowance-updated");
const refresh = (page: Page) => page.getByTestId("limits-refresh");

/** A colour as the browser computes it from a theme token. */
function token(page: Page, name: string): Promise<string> {
  return page.evaluate((name) => {
    const probe = document.createElement("span");
    probe.style.color = `var(${name})`;
    document.querySelector("[data-testid='status-bar']")!.append(probe);
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  }, name);
}

/** Whether an element is drawn inside the window, with some size. */
async function shown(page: Page, testid: string): Promise<boolean> {
  return page.evaluate((testid) => {
    const node = document.querySelector<HTMLElement>(`[data-testid='${testid}']`);
    if (node === null) return false;
    const box = node.getBoundingClientRect();
    return box.width > 0 && box.height > 0 && box.right <= window.innerWidth && box.bottom <= window.innerHeight;
  }, testid);
}

test("fresh figures say nothing on the bar, and Refresh reads again from the keyboard", async ({ page }) => {
  await open(page, CLAUDE, told("claude-code", { age: 3 * 60 }, {}));
  await expect(page.getByTestId("limit-figure")).toHaveText(["5h34%", "Week61%"]);
  await expect(mark(page)).toHaveCount(0);
  await expect(clock(page)).toHaveCount(0);

  await group(page).focus();
  await page.keyboard.press("Enter");
  await expect(popover(page)).toBeFocused();
  await expect(why(page)).toHaveCount(0);
  await expect(foot(page)).toHaveText("Updated 3 min ago");
  await expect(refresh(page)).toHaveText("Refresh");
  await expect(refresh(page)).toHaveAttribute("aria-disabled", "false");
  // Refresh stands at the right of the foot, inside the popover.
  const pop = (await popover(page).boundingBox())!;
  const button = (await refresh(page).boundingBox())!;
  expect(button.x + button.width).toBeGreaterThan(pop.x + pop.width - 24);
  expect(button.x + button.width).toBeLessThanOrEqual(pop.x + pop.width);

  // Tab reaches Refresh; Enter reads, and the popover stays to show it.
  await page.keyboard.press("Tab");
  await expect(refresh(page)).toBeFocused();
  await page.evaluate(() => ((window as unknown as { __holdRefresh: boolean }).__holdRefresh = true));
  await hold(page, CLAUDE, told("claude-code", { age: 0 }, { refreshIn: 60 }), true);
  await page.keyboard.press("Enter");
  await expect(refresh(page)).toHaveText("Reading");
  await expect(refresh(page)).toHaveAttribute("aria-disabled", "true");
  await page.evaluate(() => (window as unknown as { __releaseRefresh: () => void }).__releaseRefresh());
  await expect(foot(page)).toHaveText("Updated just now");
  await expect(popover(page)).toBeVisible();
  // What it came to is said to a screen reader.
  await expect(page.getByTestId("allowance-heard")).toHaveText("Updated just now");
  await expect(page.getByTestId("allowance-heard")).toHaveAttribute("aria-live", "polite");
  // Within a minute of a read it rests, greyed, and says why on hover.
  await expect(refresh(page)).toHaveText("Refresh");
  await expect(refresh(page)).toHaveAttribute("aria-disabled", "true");
  await expect(refresh(page)).toHaveAttribute("title", "Read under a minute ago");
  const asked = await page.evaluate(() => (window as unknown as { __refreshAsked: unknown[] }).__refreshAsked);
  expect(asked).toMatchObject([{ project: PROJECT, agent: "claude-code", configDir: "/home/ada/.claude-work" }]);
  // A press while it rests reads nothing.
  await refresh(page).click({ force: true });
  expect(await page.evaluate(() => (window as unknown as { __refreshAsked: unknown[] }).__refreshAsked.length)).toBe(1);
  // Shift Tab goes back to the popover, Tab on to the bar.
  await page.keyboard.press("Shift+Tab");
  await expect(popover(page)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(popover(page)).toHaveCount(0);
});

test("old figures the newer read failed to replace carry a clock, and a refresh that works ends it", async ({ page }) => {
  const late = { kind: "late" };
  await open(page, CLAUDE, told("claude-code", { age: 2 * HOUR }, { failure: late, nextReadIn: 8 * 60 }));
  await expect(page.getByTestId("limit-figure")).toHaveText(["5h34%", "Week61%"]);
  await expect(clock(page)).toBeVisible();
  expect(await shown(page, "limits-stale")).toBe(true);
  await expect(group(page)).toHaveAttribute("title", "Figures from 2 hours ago. The newer read failed.");
  // The clock and the figures keep the bar's quiet inks.
  expect(await clock(page).evaluate((node) => getComputedStyle(node).color)).toBe(await token(page, "--status-quiet"));
  await group(page).click();
  await expect(page.getByTestId("allowance-row")).toHaveCount(2);
  await expect(why(page)).toHaveText("The newer read failed: Claude Code did not answer in time.");
  await expect(foot(page)).toHaveText("Figures from 2 hours ago. Tries again in 8 min.");
  await expect(refresh(page)).toHaveAttribute("aria-disabled", "false");

  // A read by hand that works ends the clock and the reason.
  await hold(page, CLAUDE, told("claude-code", { age: 0 }, {}), true);
  await refresh(page).click();
  await expect(why(page)).toHaveCount(0);
  await expect(clock(page)).toHaveCount(0);
  await expect(foot(page)).toHaveText("Updated just now");
});

test("recent figures the newer read failed to replace show no clock, and the popover says it", async ({ page }) => {
  const late = { kind: "late" };
  await open(page, CLAUDE, told("claude-code", { age: 9 * 60 }, { failure: late, nextReadIn: 60 }));
  await expect(page.getByTestId("limit-figure")).toHaveText(["5h34%", "Week61%"]);
  await expect(clock(page)).toHaveCount(0);
  await group(page).click();
  await expect(why(page)).toHaveText("The newer read failed: Claude Code did not answer in time.");
  await expect(foot(page)).toHaveText("Updated 9 min ago. Tries again in 1 min.");
});

test("each failure with no figures is a quiet mark, its reason in the popover, and a refresh that fails says the new one", async ({ page }) => {
  await open(page, CLAUDE, told("claude-code", null, { failure: { kind: "noPlan" }, nextReadIn: 8 * 60 }));
  await expect(page.getByTestId("account-readout")).toHaveText("login: Work");
  await expect(mark(page)).toBeVisible();
  expect(await shown(page, "limits-mark")).toBe(true);
  await expect(page.getByTestId("limit-figure")).toHaveCount(0);
  // Nothing shouts: the mark is in the bar's quiet ink, not a warning tone.
  expect(await mark(page).evaluate((node) => getComputedStyle(node).color)).toBe(await token(page, "--status-quiet"));
  await expect(group(page)).toHaveAttribute("title", "No plan limits to show");
  await group(page).click();
  await expect(page.getByTestId("allowance-account")).toHaveText("Work login");
  await expect(page.getByTestId("allowance-plan")).toContainText("Claude Code");
  await expect(why(page)).toHaveText(
    "This account has no plan limits to show. A login with an API key or a cloud provider has none, nor has Claude Code with no login; sign in with /login to see a plan's.",
  );
  // A state of the login, not a failure: no retry to wait for.
  await expect(foot(page)).toHaveText("");
  await expect(refresh(page)).toBeVisible();
  // The foot keeps its rule under the reason.
  expect(await foot(page).evaluate((node) => getComputedStyle(node.parentElement!).borderTopWidth)).not.toBe("0px");

  const kinds: [Failure, string, string][] = [
    [
      { kind: "noFolder" },
      "Usage not read: nobody has signed in to Claude Code with this account",
      "Nobody has signed in to Claude Code with this account yet. Its folder, /home/ada/.claude-work, is not there.",
    ],
    [
      { kind: "missing" },
      "Usage not read: claude was not found",
      "Claude Code was not found. Chord looks for claude on the PATH your login shell sets up.",
    ],
    [
      { kind: "tooOld" },
      "Usage not read: this Claude Code cannot report its usage",
      "This Claude Code cannot report its usage. Update Claude Code to see it here.",
    ],
    [
      { kind: "unknown" },
      "Usage not read: Claude Code answered in a way Chord does not read",
      "Claude Code answered in a way this version of Chord does not read, likely after an update of claude. A newer Chord should read it.",
    ],
    [{ kind: "late" }, "Usage not read: Claude Code did not answer in time", "Claude Code did not answer in time."],
    [
      { kind: "failed", words: "Overloaded" },
      "Usage not read: Claude Code could not read it",
      "Claude Code could not read the usage: Overloaded.",
    ],
  ];
  for (const [failure, hover, words] of kinds) {
    await hold(page, CLAUDE, told("claude-code", null, { failure, nextReadIn: 2 * 60 }), true);
    await refresh(page).click();
    await expect(why(page)).toHaveText(words);
    await expect(group(page)).toHaveAttribute("title", hover);
    await expect(mark(page)).toBeVisible();
    await expect(popover(page)).toBeVisible();
    await expect(foot(page)).toHaveText(/^Tries again in 2 min/);
  }
  // No text the window draws holds a long dash.
  await expect(popover(page)).not.toContainText(/[–—]/);
});

test("Antigravity CLI before its first turn and after a sign-out answer is a quiet mark with no Refresh", async ({ page }) => {
  await open(page, AGY, told("antigravity", null, { waits: "turn" }), "Work", "Antigravity CLI");
  await expect(mark(page)).toBeVisible();
  await expect(group(page)).toHaveAttribute("title", "Read after the first finished turn");
  await group(page).click();
  await expect(page.getByTestId("allowance-plan")).toContainText("Antigravity CLI");
  await expect(why(page)).toHaveText(
    "Not read yet. Chord reads it once a session of this account finishes a turn, since reading it without a sign-in opens a Google sign-in page.",
  );
  await expect(foot(page)).toHaveText("Read after the first finished turn");
  await expect(refresh(page)).toHaveCount(0);
  // The keyboard has nothing to reach in it: Tab leaves for the bar.
  await page.keyboard.press("Tab");
  await expect(popover(page)).toHaveCount(0);
  await expect(group(page)).toBeFocused();

  await page.reload();
  await hold(page, AGY, told("antigravity", null, { waits: "turn", failure: { kind: "signedOut" } }));
  await page.getByTestId("start-agent").click();
  await startWith(page, "Work", "Antigravity CLI");
  await expect(mark(page)).toBeVisible();
  await expect(group(page)).toHaveAttribute("title", "Usage not read: not signed in to Antigravity CLI");
  await group(page).click();
  await expect(why(page)).toHaveText("Antigravity CLI is not signed in. Run agy in a terminal to sign in.");
  await expect(foot(page)).toHaveText("Reads again after a session of this account finishes a turn");
  await expect(refresh(page)).toHaveCount(0);
  const asked = await page.evaluate(() => (window as unknown as { __refreshAsked?: unknown[] }).__refreshAsked ?? []);
  expect(asked).toEqual([]);
});

test("Antigravity CLI shows its plan tier in the allowance popover", async ({ page }) => {
  await open(page, AGY, told("antigravity", { age: 60, plan: "Google AI Pro" }, {}), "Work", "Antigravity CLI");
  await expect(page.getByTestId("limit-figure")).toHaveCount(2);
  await group(page).click();
  await expect(page.getByTestId("allowance-popover")).toBeVisible();
  await expect(page.getByTestId("allowance-plan")).toContainText("Google AI Pro");
});
