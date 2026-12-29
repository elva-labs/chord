import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

/**
 * The changes pane, for a session that directs others.
 *
 * Any session that started others has them in a section at the foot of the
 * tree's column. The sessions are real ones: a start call is pushed at the
 * window through the fake core and allowed, as the conduct spec does, and
 * the section is read off the pane afterwards.
 */

/** A second open project. Starts there need their own answer. */
const OTHER = "/home/ada/dev/other";

const AGENT = "section[data-pane='agent']";
const SESSIONS = "section[data-pane='sessions']";

interface Answer {
  id: string;
  content: string | null;
  error: string | null;
}

const answers = (page: Page) =>
  page.evaluate(
    () =>
      (window as unknown as { __conductAnswers?: Answer[] }).__conductAnswers ??
      [],
  );

const answerTo = async (page: Page, id: string) =>
  (await answers(page)).find((answer) => answer.id === id) ?? null;

/** A hook event from one of them, as the core reports it. */
async function event(page: Page, session: string, kind: string) {
  await page.evaluate(
    ({ session, kind }) =>
      (
        window as unknown as {
          __sessionEvent?: (event: { sessionId: string; kind: string }) => void;
        }
      ).__sessionEvent?.({ sessionId: session, kind }),
    { session, kind },
  );
}

const header = (page: Page) => page.locator("section[data-pane='changes']").locator("header");

/** What the pty was written to, as the fake core kept it. */
const written = (page: Page) =>
  page.evaluate(
    () =>
      (window as unknown as { __written?: [string, string][] }).__written ?? [],
  );

/** A worktree under a project, as the core answers with one. */
function tree(name: string, state: { merged: boolean; dirty: boolean }, project = PROJECT) {
  return {
    path: `${project}/.worktrees/${name}`,
    name,
    branch: name,
    merged: state.merged,
    dirty: state.dirty,
  };
}

/** A worktree where a start makes one, under a project. */
function madeTree(name: string, state: { merged: boolean; dirty: boolean }, project = PROJECT) {
  return { ...tree(name, state, project), path: `${project}/.claude/worktrees/${name}` };
}

async function putTrees(page: Page, trees: unknown[], project = PROJECT) {
  await page.evaluate(
    ({ project, trees }) => {
      (window as unknown as { __worktrees: unknown }).__worktrees = { [project]: trees };
    },
    { project, trees },
  );
}

/** The tree's cursor walked up from the column's last row to the row
    wanted, each step waited on. */
async function cursorUpTo(page: Page, want: string | RegExp) {
  const tree = page.getByTestId("file-tree");
  const on = async () => (await tree.getAttribute("aria-activedescendant")) ?? "";
  const reached = (at: string) => (typeof want === "string" ? at === want : want.test(at));
  await page.keyboard.press("End");
  await expect.poll(on).toBe("browser-fold");
  for (let step = 0; step < 40; step++) {
    const at = await on();
    if (reached(at)) return;
    await page.keyboard.press("ArrowUp");
    await expect.poll(on).not.toBe(at);
  }
  throw new Error(`the cursor never reached ${String(want)}`);
}

/** The worktrees a project still has, by name. */
const treeNames = (page: Page, project = PROJECT) =>
  page.evaluate(
    (project) =>
      ((window as unknown as { __worktrees: Record<string, { name: string }[]> }).__worktrees[project] ?? []).map(
        (tree) => tree.name,
      ),
    project,
  );

/**
 * The board for any session.
 *
 * A session that started others has them in a section at the foot of the
 * tree's column, beside Processes and Browser, with the controls to stop
 * them, send them a line, take back a project and clean up worktrees. The
 * calls come from the demo project's own session, as a session there
 * makes them.
 */

/** Plan, then Work, then a Review that sends the work back three times at
    most. */
const PLAN_WORK_REVIEW = {
  name: "Plan, work, review",
  orchestrator: { agent: "claude-code", model: "fable" },
  steps: [
    { kind: "work", name: "Plan", models: [{ agent: "claude-code", model: "opus" }], parallel: 1 },
    { kind: "work", name: "Work", models: [{ agent: "claude-code", model: "sonnet" }], parallel: 2 },
    {
      kind: "review",
      name: "Review",
      models: [{ agent: "claude-code", model: "opus" }],
      reviewerApproves: true,
      orchestratorAgrees: true,
      backTo: "Work",
      limit: 3,
    },
  ],
};

const section = (page: Page) => page.getByTestId("board-section");
const boardRows = (page: Page) => page.getByTestId("board-row");
const boardRow = (page: Page, name: string) => boardRows(page).filter({ hasText: name });

let calls = 0;

/** A call from the demo project's own session, answered before this
    returns, with its answer; the first start is allowed from then on. */
async function call(page: Page, tool: string, args: Record<string, unknown>) {
  const id = `d-${++calls}`;
  await page.evaluate(
    ({ project, id, tool, args }) =>
      (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
        id,
        tool,
        arguments: args,
        cwd: project,
        session: "session-1",
      }),
    { project: PROJECT, id, tool, args },
  );
  const allow = page.getByTestId("conduct-allow");
  await expect
    .poll(async () => {
      if (await allow.isVisible()) await allow.click();
      return (await answerTo(page, id)) !== null;
    })
    .toBe(true);
  const answer = (await answerTo(page, id))!;
  expect(answer.error).toBeNull();
  return answer.content ?? "";
}

/** Starts a session for the demo project's own and answers with its id. */
async function startOne(page: Page, args: Record<string, unknown>) {
  const content = await call(page, "start", { project: PROJECT, ...args });
  return /Started session (\S+)/.exec(content)![1];
}

/** Starts a session in the second project, which asks once and is then
    allowed from then on, and answers with its id. */
async function startElsewhere(page: Page, args: Record<string, unknown>) {
  return startOne(page, { project: OTHER, ...args });
}

/** The demo project's own session, the first row in the pane. */
async function toStarter(page: Page) {
  await page.locator(SESSIONS).getByTestId("session-row").first().click();
  await expect(section(page)).toBeVisible();
}

/** The same with the section opened, which stays open from then on. */
async function toBoard(page: Page) {
  await toStarter(page);
  const fold = page.getByTestId("board-fold");
  if ((await fold.getAttribute("aria-expanded")) === "false") await fold.click();
  await expect(fold).toHaveAttribute("aria-expanded", "true");
}

/** Whether a count is on the one line of the folded header in sight: one
    without room there wraps below it. */
const countShown = (page: Page, text: string) =>
  page.getByTestId("board-counts").evaluate((counts, text) => {
    const box = counts.getBoundingClientRect();
    const one = [...counts.children].find((child) => child.textContent?.trim() === text)?.getBoundingClientRect();
    return one !== undefined && one.top >= box.top - 0.5 && one.bottom <= box.bottom + 0.5 && one.left >= box.left - 0.5;
  }, text);

/** Widens the count that says what runs until both counts no longer fit
    beside the title, since how much fits depends on the machine's fonts. */
async function widenRunning(page: Page) {
  const running = page.locator('[data-testid="board-counts"] > span:not(.asking)');
  for (let wider = 0; wider <= 160 && (await countShown(page, "1 running")); wider += 4)
    await running.evaluate((node, wider) => (node.style.paddingLeft = `${wider}px`), wider);
}

const layoutKept = (page: Page) =>
  page.evaluate(() => JSON.parse(localStorage.getItem("chord.layout") ?? "{}") as Record<string, unknown>);

/** The demo project's own session on screen, following the workflow when
    asked to, with nothing started yet. */
async function begin(page: Page, workflow = false, look = "modern") {
  calls = 0;
  await installFakeCore(page, {
    open: [PROJECT, OTHER],
    settings: {
      agentsOn: false,
      look,
      workflows: { list: [PLAN_WORK_REVIEW], default: workflow ? PLAN_WORK_REVIEW.name : null, overrides: {} },
    },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("file-tree")).toBeVisible();
}

test.describe("the board for any session", () => {

  test("stands at the tree's foot once the session has started one", async ({ page }) => {
    await begin(page);
    // Nothing started: the tree and its sections as ever, and no board.
    await expect(page.getByTestId("processes-section")).toBeVisible();
    await expect(section(page)).toHaveCount(0);

    await startElsewhere(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await toBoard(page);

    // The changes stay where they are, the section under the tree, above
    // Processes and Browser, and the pane is headed Changes as ever.
    await expect(header(page)).toContainText("Changes");
    await expect(page.getByTestId("file-tree")).toBeVisible();
    await expect(page.getByTestId("board-fold")).toHaveText(/Sessions it started \(1\)/);
    const tree = (await page.getByTestId("file-tree").boundingBox())!;
    const board = (await section(page).boundingBox())!;
    const processes = (await page.getByTestId("processes-section").boundingBox())!;
    expect(board.y).toBeGreaterThanOrEqual(tree.y + tree.height - 1);
    expect(processes.y).toBeGreaterThanOrEqual(board.y + board.height - 1);

    // A row with its project, its state and how long since it changed.
    await expect(boardRows(page)).toHaveCount(1);
    await expect(boardRows(page).first().getByTestId("board-name")).toHaveText("Fix the cache");
    await expect(boardRows(page).first().getByTestId("board-detail")).toHaveText("other · running, now");
    await expect(page.getByTestId("board-allowed-project")).toHaveText("other");

    // The session it started has started none: no section on its screen.
    await boardRows(page).first().getByTestId("board-open").click();
    await expect(page.locator(AGENT)).toHaveClass(/focused/);
    await expect(page.getByTestId("file-tree")).toBeVisible();
    await expect(section(page)).toHaveCount(0);
  });

  test("says each session's step and round as the run's chip and the rail do", async ({ page }) => {
    await begin(page, true);
    await startOne(page, { prompt: "Fix it", step: "Work", name: "Fix the cache" });
    await event(page, "session-2", "prompt");
    await event(page, "session-2", "stop");
    await startOne(page, { prompt: "Review it", step: "Review", work: "session-2", name: "Review the cache fix" });
    await event(page, "session-3", "prompt");
    await toBoard(page);

    await expect(boardRow(page, "Fix the cache").getByTestId("board-detail")).toHaveText("Work · idle, now");
    await expect(boardRow(page, "Review the cache fix").getByTestId("board-detail")).toHaveText(
      "Review, round 1 of 4 · running, now",
    );
    // The rail says the same round, short, and the chip names the step.
    await expect(
      page.getByTestId("started-session").filter({ hasText: "Review the cache fix" }).getByTestId("started-role"),
    ).toHaveText("Review, 1 of 4");
    await expect(page.getByTestId("run-words")).toHaveText("Review, round 1 of 4");

    // It asks: the row says so in the accent, its step and round kept.
    await event(page, "session-3", "permission");
    await expect(boardRow(page, "Review the cache fix").getByTestId("board-detail")).toHaveText(
      "Review, round 1 of 4 · asking, now",
    );
    await expect(boardRow(page, "Review the cache fix").getByTestId("board-dot")).toHaveClass(/permission/);
  });

  test("is folded until it is opened, and never opens by itself", async ({ page }) => {
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await startOne(page, { prompt: "Bump the client", name: "Bump the client" });
    await startOne(page, { prompt: "Write the changelog", name: "Write the changelog" });
    for (const id of ["session-2", "session-3", "session-4"]) await event(page, id, "prompt");
    await event(page, "session-4", "stop");
    await toStarter(page);
    const fold = page.getByTestId("board-fold");
    const counts = page.getByTestId("board-counts");
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await expect(boardRows(page)).toHaveCount(0);
    // The header counts as the starter's own line does, and has no Stop
    // all while what it stops is out of sight.
    await expect(counts).toHaveText("2 running");
    await expect(counts.locator(".ring")).toHaveCount(0);
    await expect(page.getByTestId("orchestrator-summary")).toHaveText("2 running, 1 done");
    await expect(page.getByTestId("board-stop-all")).toHaveCount(0);

    // One asks: the header says so with the list's ring, and stays folded
    // where it stood.
    const before = (await section(page).boundingBox())!;
    await event(page, "session-2", "permission");
    await expect(counts).toHaveText(/^1 running\s*1 asking$/);
    await expect(counts.locator(".ring")).toBeVisible();
    await expect(fold).toHaveAccessibleDescription(/1 running\s*1 asking/);
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await expect(boardRows(page)).toHaveCount(0);
    expect(await section(page).boundingBox()).toEqual(before);

    // Opened, the rows have the list's marks and words, and Stop all
    // stands where the counts were.
    await fold.click();
    await expect(boardRows(page)).toHaveCount(3);
    await expect(counts).toHaveCount(0);
    await expect(page.getByTestId("board-stop-all")).toBeVisible();
    for (const [name, said] of [["Fix the cache", "asking, now"], ["Bump the client", "running, now"], ["Write the changelog", "idle, now"]]) {
      await expect(boardRow(page, name).getByTestId("board-detail")).toHaveText(said);
      const look = (node: Element) => {
        const style = getComputedStyle(node);
        return [style.backgroundColor, style.borderTopColor, style.boxShadow, style.animationDuration];
      };
      const listed = page.locator(SESSIONS).getByTestId("started-session").filter({ hasText: name }).locator(".dot");
      expect(await boardRow(page, name).getByTestId("board-dot").evaluate(look)).toEqual(await listed.evaluate(look));
      // The row says it in words, so its dot says nothing on hover.
      await expect(boardRow(page, name).getByTestId("board-dot")).not.toHaveAttribute("title");
    }

    // Left open, it is open after another session was on screen.
    await expect.poll(async () => (await layoutKept(page)).startedOpened).toBe(true);
    await page.locator(SESSIONS).getByTestId("started-session").filter({ hasText: "Fix the cache" }).click();
    await expect(section(page)).toBeHidden();
    await toStarter(page);
    await expect(boardRows(page)).toHaveCount(3);

    // Folded again, it stays so when another asks.
    await fold.click();
    await expect(boardRows(page)).toHaveCount(0);
    await event(page, "session-3", "permission");
    await expect(counts).toHaveText("2 asking");
    await expect(boardRows(page)).toHaveCount(0);
  });

  test("draws one that waits for a secret with the ring in the list too", async ({ page }) => {
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await event(page, "session-2", "prompt");
    await toBoard(page);
    const listed = page.locator(SESSIONS).getByTestId("started-session").locator(".dot");
    const drawn = boardRows(page).getByTestId("board-dot");
    await expect(listed).not.toHaveClass(/permission/);
    await page.evaluate(
      (cwd) =>
        (window as unknown as { __secretRequest: (r: unknown) => void }).__secretRequest({
          id: "s-1",
          name: "DB_PASSWORD",
          why: "To read the database",
          cwd,
          session: "session-2",
        }),
      PROJECT,
    );
    await expect(boardRows(page).getByTestId("board-detail")).toHaveText("asking, now");
    await expect(drawn).toHaveClass(/permission/);
    await expect(listed).toHaveClass(/permission/);
    const look = (node: Element) => {
      const style = getComputedStyle(node);
      return [style.backgroundColor, style.borderTopColor, style.boxShadow];
    };
    expect(await drawn.evaluate(look)).toEqual(await listed.evaluate(look));
    // The starter's own row, folded, has it as a small dot.
    await page.locator(SESSIONS).getByTestId("collapse-started").click();
    await expect(page.getByTestId("started-dots").locator(".dot")).toHaveClass(/permission/);
  });

  test("gives the keyboard back when folded over a field or a question", async ({ page }) => {
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await toBoard(page);
    const tree = page.getByTestId("file-tree");
    const fold = page.getByTestId("board-fold");
    await boardRows(page).first().hover();
    await boardRows(page).first().getByTestId("board-send").click();
    await expect(page.getByTestId("board-send-field")).toBeFocused();
    await fold.click();
    await expect(boardRows(page)).toHaveCount(0);
    await expect(tree).toBeFocused();
    await expect(tree).toHaveAttribute("aria-activedescendant", "started-fold");
    await page.keyboard.press("ArrowDown");
    await expect(tree).toHaveAttribute("aria-activedescendant", "processes-fold");

    await fold.click();
    await page.getByTestId("board-stop-all").click();
    await expect(page.getByTestId("board-stop-all-ask-cancel")).toBeFocused();
    await fold.click();
    await expect(boardRows(page)).toHaveCount(0);
    await expect(tree).toBeFocused();
  });

  test("opens and folds from the keyboard, and Delete on the folded header asks nothing", async ({ page }) => {
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await toStarter(page);
    const tree = page.getByTestId("file-tree");
    await tree.focus();
    await cursorUpTo(page, "started-fold");
    await page.keyboard.press("Delete");
    await page.keyboard.press("Enter");
    await expect(boardRows(page)).toHaveCount(1);
    await expect(page.getByTestId("board-stop-all-ask")).toHaveCount(0);
    await expect(tree).toBeFocused();
    await page.keyboard.press("ArrowLeft");
    await expect(boardRows(page)).toHaveCount(0);
    await page.keyboard.press("ArrowRight");
    await expect(boardRows(page)).toHaveCount(1);
    await page.keyboard.press("Delete");
    await expect(page.getByTestId("board-stop-all-ask-cancel")).toBeFocused();
  });

  test("keeps its title and what asks whole in the narrowest pane", async ({ page }) => {
    // The narrowest the pane goes.
    await page.addInitScript(() =>
      localStorage.setItem("chord.layout", JSON.stringify({ changes: 260, changesDragged: true })),
    );
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await startOne(page, { prompt: "Bump the client", name: "Bump the client" });
    await event(page, "session-2", "prompt");
    await event(page, "session-2", "permission");
    await event(page, "session-3", "prompt");
    await toStarter(page);
    const counts = page.getByTestId("board-counts");
    await expect(counts.getByText("1 asking")).toBeVisible();
    await widenRunning(page);
    // The count that needs nothing of you gives way to the title.
    await expect.poll(() => countShown(page, "1 asking")).toBe(true);
    await expect.poll(() => countShown(page, "1 running")).toBe(false);
    const box = (await counts.boundingBox())!;
    const head = (await section(page).boundingBox())!;
    // Where the app draws the window's own buttons, the pane keeps 60px for them.
    expect(head.width).toBeLessThanOrEqual(320);
    expect(box.x + box.width).toBeLessThanOrEqual(head.x + head.width + 0.5);
    const title = page.getByTestId("board-fold").locator(".fold-title");
    expect(await title.evaluate((node) => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(0);
    // With none asking, there is room for what runs.
    await counts.locator("span:not(.asking)").first().evaluate((node) => (node.style.paddingLeft = ""));
    await event(page, "session-2", "prompt");
    await expect.poll(() => countShown(page, "2 running")).toBe(true);
  });

  for (const { width, both } of [
    { width: 320, both: false },
    { width: 360, both: true },
  ])
    test(`keeps its title whole in the terminal look at ${width} pixels`, async ({ page }) => {
      await page.addInitScript(
        (width) => localStorage.setItem("chord.layout", JSON.stringify({ changes: width, changesDragged: true })),
        width,
      );
      await begin(page, false, "terminal");
      await expect(page.locator("html")).not.toHaveAttribute("data-look");
      await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
      await startOne(page, { prompt: "Bump the client", name: "Bump the client" });
      await event(page, "session-2", "prompt");
      await event(page, "session-2", "permission");
      await event(page, "session-3", "prompt");
      await toStarter(page);
      const counts = page.getByTestId("board-counts");
      await expect(counts.getByText("1 asking")).toBeVisible();
      if (!both) await widenRunning(page);
      await expect.poll(() => countShown(page, "1 asking")).toBe(true);
      await expect.poll(() => countShown(page, "1 running")).toBe(both);
      const title = page.getByTestId("board-fold").locator(".fold-title");
      expect(await title.evaluate((node) => node.scrollWidth - node.clientWidth)).toBeLessThanOrEqual(0);
    });

  test("acts on the session each row shows", async ({ page }) => {
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await startOne(page, { prompt: "Bump the client", name: "Bump the client" });
    await toBoard(page);
    await expect(boardRows(page)).toHaveCount(2);

    // Send on the second row opens the field under that row, and the line
    // reaches that session's terminal.
    await boardRow(page, "Bump the client").hover();
    await boardRow(page, "Bump the client").getByTestId("board-send").click();
    const field = page.getByTestId("board-send-field");
    await expect(field).toBeFocused();
    await expect(boardRow(page, "Bump the client").getByTestId("board-send-field")).toBeVisible();
    await field.fill("run the unit tests");
    await field.press("Enter");
    await expect(field).toHaveCount(0);
    await expect
      .poll(async () => (await written(page)).slice(-2))
      .toEqual([
        ["pty-3", "run the unit tests"],
        ["pty-3", "\r"],
      ]);
    // The keyboard is back on the tree, whose cursor walks the section.
    await expect(page.getByTestId("file-tree")).toBeFocused();

    // Stop on the first row asks, then stops that one, and the other stays.
    await boardRow(page, "Fix the cache").hover();
    await boardRow(page, "Fix the cache").getByTestId("board-stop").click();
    await page.getByTestId("board-stop-ask-confirm").click();
    await expect(boardRows(page)).toHaveCount(1);
    await expect(boardRows(page).first()).toContainText("Bump the client");
  });

  test("has no × at work: Stop asks first, and × on one that ended moves it to Done", async ({ page }) => {
    const killed = () => page.evaluate(() => (window as unknown as { __killed?: string[] }).__killed ?? []);
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await startOne(page, { prompt: "Bump the client", name: "Bump the client" });
    await event(page, "session-2", "prompt");
    await toBoard(page);
    const row = boardRow(page, "Fix the cache");
    await row.hover();
    await expect(row.getByRole("button", { name: /×/ })).toHaveCount(0);
    await expect(row.getByTestId("board-done")).toHaveCount(0);
    await expect(row.getByTestId("board-stop")).toHaveText("Stop");
    await row.getByTestId("board-stop").click();
    await expect(row.getByTestId("board-stop-ask")).toContainText("Stop “Fix the cache”?");
    expect(await killed()).toEqual([]);
    await page.getByTestId("board-stop-ask-cancel").click();
    await expect(boardRows(page)).toHaveCount(2);
    expect(await killed()).toEqual([]);

    await page.evaluate(() => (window as unknown as { __endPty: (event: unknown) => void }).__endPty({ id: "pty-2", code: 0 }));
    await expect(row.getByTestId("board-stop")).toHaveCount(0);
    await row.hover();
    await row.getByTestId("board-done").click();
    await expect(boardRows(page)).toHaveCount(1);
    await expect(page.getByTestId("finished-fold")).toHaveText("Done · 1");
    expect(await killed()).toEqual([]);
  });

  /** A starter with an in-Chord session it started for each name, with half
      a thought in its composer. */
  async function halfThoughts(page: Page, names: string[]) {
    calls = 0;
    await installFakeCore(page, {
      settings: { agentsOn: false, integrated: ["claude-code"] },
      transcripts: names.map((title, at) => ({ id: `integrated-session-${at + 2}`, title, modified: Math.floor(Date.now() / 1000), size: 100 })),
    });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await expect(activeComposer(page)).toBeEnabled();
    for (const [at, name] of names.entries()) {
      await page.evaluate(
        ({ project, name, id }) =>
          (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
            id, tool: "start", arguments: { project, prompt: name, name }, cwd: project, session: "integrated-session-1",
          }),
        { project: PROJECT, name, id: `h-${at}` },
      );
      await expect.poll(() => answerTo(page, `h-${at}`)).not.toBeNull();
      await page.getByTestId("started-session").filter({ hasText: name }).click();
      await activeComposer(page).fill(`half a thought for ${name}`);
    }
    await toBoard(page);
    await expect(boardRows(page)).toHaveCount(names.length);
  }

  const activeComposer = (page: Page) => page.locator("[data-testid='conversation'].active").getByTestId("composer-input");

  /** Has each stop fail, or wait for `__letStop`. */
  const stops = (page: Page, how: "fail" | "wait") =>
    page.evaluate((how) => {
      type Stop = (id: string) => unknown;
      const win = window as unknown as { __integrated: { stop: Stop }; __stop?: Stop; __letStop: () => void };
      const stop = (win.__stop ??= win.__integrated.stop.bind(win.__integrated));
      const held = new Promise<void>((done) => (win.__letStop = done));
      win.__integrated.stop = async (id: string) => {
        if (how === "fail") throw "the machine did not answer";
        await held;
        return stop(id);
      };
    }, how);

  test("Stop, Stop all and the starter's own stop keep what was typed to a session", async ({ page }) => {
    const names = ["Fix the cache", "Bump the client", "Write the docs"];
    await halfThoughts(page, names);
    await boardRow(page, names[0]).hover();
    await boardRow(page, names[0]).getByTestId("board-stop").click();
    await page.getByTestId("board-stop-ask-confirm").click();
    await expect(boardRows(page)).toHaveCount(2);

    await page.evaluate(
      ({ project }) =>
        (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
          id: "own-stop", tool: "stop", arguments: { session: "integrated-session-3" }, cwd: project, session: "integrated-session-1",
        }),
      { project: PROJECT },
    );
    await expect(boardRows(page)).toHaveCount(1);

    await page.getByTestId("board-stop-all").click();
    await page.getByTestId("board-stop-all-ask-confirm").click();
    await expect(section(page)).toHaveCount(0);
    // The section goes with its rows, and the keyboard stays in the pane.
    await expect(page.getByTestId("file-tree")).toBeFocused();

    for (const name of names) {
      await page.getByTestId("project-more").first().click();
      await page.getByTestId("project-menu-past").click();
      await page.getByTestId("resume-filter").fill(name);
      await page.getByTestId("resume-row").filter({ hasText: name }).click();
      await expect(activeComposer(page)).toHaveValue(`half a thought for ${name}`);
    }
  });

  test("a stop that fails leaves the row, which says so, and it says Stopping meanwhile", async ({ page }) => {
    await halfThoughts(page, ["Fix the cache", "Bump the client"]);
    await stops(page, "fail");
    const row = boardRow(page, "Fix the cache");
    await row.hover();
    await row.getByTestId("board-stop").click();
    await page.getByTestId("board-stop-ask-confirm").click();
    await expect(row.getByRole("alert")).toHaveText("It did not stop. It goes on as it was.");
    await expect(boardRows(page)).toHaveCount(2);
    await expect(page.getByTestId("started-session")).toHaveCount(2);

    await stops(page, "wait");
    await row.hover();
    await row.getByTestId("board-stop").click();
    await page.getByTestId("board-stop-ask-confirm").click();
    await expect(row.getByRole("alert")).toHaveCount(0);
    await expect(row.getByTestId("board-detail")).toContainText("Stopping");
    await expect(row.getByTestId("board-stop")).toHaveCount(0);
    await expect(row.getByTestId("board-send")).toBeDisabled();
    await expect(page.locator(SESSIONS).getByTestId("session-stopping")).toHaveText("Stopping");
    await page.evaluate(() => (window as unknown as { __letStop: () => void }).__letStop());
    await expect(boardRows(page)).toHaveCount(1);
  });

  test("keeps a line half written to a session until its stop is confirmed", async ({ page }) => {
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await event(page, "session-2", "prompt");
    await toBoard(page);
    const row = boardRow(page, "Fix the cache");
    const field = row.getByTestId("board-send-field");
    await row.hover();
    await row.getByTestId("board-send").click();
    await field.fill("run the unit");
    await row.getByTestId("board-stop").click();
    await page.getByTestId("board-stop-ask-cancel").click();
    await expect(field).toHaveValue("run the unit");
    await expect(field).toBeFocused();
    await page.getByTestId("board-stop-all").click();
    await page.getByTestId("board-stop-all-ask-cancel").click();
    await expect(field).toHaveValue("run the unit");
    await row.getByTestId("board-stop").click();
    await page.getByTestId("board-stop-ask-confirm").click();
    await expect(field).toHaveCount(0);
  });

  test("a finished session still running has × beside Stop, and × alone where both do not fit", async ({ page }) => {
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await event(page, "session-2", "prompt");
    await toBoard(page);
    const row = boardRow(page, "Fix the cache");
    await row.hover();
    await expect(row.getByTestId("board-done")).toHaveCount(0);
    await event(page, "session-2", "stop");
    await expect(row.getByTestId("board-done")).toBeVisible();
    await expect(row.getByTestId("board-stop")).toBeVisible();
    // Beside both there is still room for the name.
    const name = (await row.getByTestId("board-name").boundingBox())!;
    expect((await row.getByTestId("board-send").boundingBox())!.x - name.x).toBeGreaterThan(40);

    // Beside an open file the column can be drawn as narrow as it goes.
    await page.getByTestId("file-tree").getByText("lib.rs").click();
    const splitter = page.getByRole("separator", { name: "Resize the file tree" });
    const handle = (await splitter.boundingBox())!;
    await page.mouse.move(handle.x + handle.width / 2, handle.y + 200);
    await page.mouse.down();
    await page.mouse.move(handle.x - 300, handle.y + 200, { steps: 5 });
    await page.mouse.up();
    await row.hover();
    await expect(row.getByTestId("board-stop")).toBeHidden();
    await row.getByTestId("board-done").click();
    await expect(page.getByTestId("finished-fold")).toHaveText("Done · 1");
    expect(await page.evaluate(() => (window as unknown as { __killed?: string[] }).__killed ?? [])).toEqual([]);
  });

  test("sends an integrated session the line as your message", async ({ page }) => {
    calls = 0;
    await installFakeCore(page, { settings: { integrated: ["claude-code"] } });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await expect(page.locator("[data-testid='conversation'].active").getByTestId("composer-input")).toBeEnabled();
    await page.evaluate(
      ({ project }) =>
        (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
          id: "i-1",
          tool: "start",
          arguments: { project, prompt: "Fix the flaky cache test", name: "Fix the cache" },
          cwd: project,
          session: "integrated-session-1",
        }),
      { project: PROJECT },
    );
    await expect.poll(() => answerTo(page, "i-1")).not.toBeNull();
    await toBoard(page);
    await expect(boardRows(page)).toHaveCount(1);

    await boardRows(page).first().hover();
    await boardRows(page).first().getByTestId("board-send").click();
    await page.getByTestId("board-send-field").fill("run the unit tests");
    await page.getByTestId("board-send-field").press("Enter");
    await expect
      .poll(async () =>
        (
          await page.evaluate(
            () =>
              (window as unknown as { __integrated: { calls: { method: string; id: string; text?: string }[] } })
                .__integrated.calls,
          )
        )
          .filter((call) => call.method === "send" && call.id === "int-2")
          .at(-1)?.text,
      )
      .toBe("run the unit tests");
  });

  test("hides the board after stopping all sessions even with a project answer", async ({ page }) => {
    await begin(page);
    await startElsewhere(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await startElsewhere(page, { prompt: "Bump the client", name: "Bump the client" });
    await toBoard(page);

    await page.getByTestId("board-stop-all").click();
    const ask = page.getByTestId("board-stop-all-ask");
    await expect(ask).toContainText("Stop all 2 sessions it started?");
    await expect(page.getByTestId("board-stop-all-ask-cancel")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(ask).toHaveCount(0);
    await expect(boardRows(page)).toHaveCount(2);

    await page.getByTestId("board-stop-all").click();
    await page.getByTestId("board-stop-all-ask-confirm").click();
    await expect(boardRows(page)).toHaveCount(0);
    await expect(section(page)).toHaveCount(0);
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-sessions").click();
    await expect(page.getByTestId("start-answer")).toContainText("Allowed without asking · Default account");
  });

  test("removes the project answer while the started session keeps the board open", async ({ page }) => {
    await begin(page);
    await startElsewhere(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await toBoard(page);
    await expect(page.getByTestId("board-allowed")).toContainText("Starts allowed from demo in");
    await page.getByTestId("board-revoke").click();
    await expect(page.getByTestId("board-allowed")).toHaveCount(0);
    await expect(boardRows(page)).toHaveCount(1);
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-sessions").click();
    await expect(page.getByTestId("ask-start-outside")).toBeVisible();
    await expect(page.getByTestId("start-answer")).toHaveCount(0);
  });

  test("cleans up only the worktrees its own starts made, once asked", async ({ page }) => {
    await begin(page);
    await startElsewhere(page, { prompt: "Fix the flaky cache test", name: "Fix the cache", worktree: true });
    await startElsewhere(page, { prompt: "Bump the client", name: "Bump the client", worktree: true });
    // Beside its two, a tree another session's start made and one the user
    // made, both merged and clean.
    await putTrees(
      page,
      [
        madeTree("fix-the-cache", { merged: true, dirty: false }, OTHER),
        madeTree("bump-the-client", { merged: true, dirty: true }, OTHER),
        madeTree("theirs", { merged: true, dirty: false }, OTHER),
        madeTree("users-own", { merged: true, dirty: false }, OTHER),
      ],
      OTHER,
    );
    await toBoard(page);
    // Its sessions still run in theirs: nothing is left behind yet.
    await expect(page.getByTestId("board-trees")).toHaveCount(0);

    await page.getByTestId("board-stop-all").click();
    await page.getByTestId("board-stop-all-ask-confirm").click();
    await expect(boardRows(page)).toHaveCount(0);
    await expect(page.getByTestId("board-trees")).toContainText("2 worktrees left behind");
    // Reading a tree takes a status of all of it, so no other is asked for.
    const read = await page.evaluate(() => (window as unknown as { __worktreeReads?: string[][] }).__worktreeReads ?? []);
    expect([...new Set(read.flat())].sort()).toEqual(["bump-the-client", "fix-the-cache"]);

    await page.getByTestId("board-clean").click();
    const ask = page.getByTestId("board-clean-ask");
    await expect(ask).toContainText("Clean up 1 worktree?");
    await expect(ask).toContainText("fix-the-cache goes, with its branch");
    await expect(ask).toContainText("1 stays");
    await expect(ask).not.toContainText("theirs");
    await expect(ask).not.toContainText("users-own");
    await page.getByTestId("board-clean-ask-confirm").click();

    await expect(page.getByTestId("board-trees")).toContainText("1 kept: uncommitted work");
    await expect(page.getByTestId("board-clean")).toBeDisabled();
    expect(await treeNames(page, OTHER)).toEqual(["bump-the-client", "theirs", "users-own"]);

    // With what it was allowed taken back, the section stays for the tree
    // its start left, and goes with it.
    await page.getByTestId("board-revoke").click();
    await expect(page.getByTestId("board-trees")).toBeVisible();
  });

  test("says what is in a worktree now, after another session was on screen", async ({ page }) => {
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache", worktree: true });
    await startOne(page, { prompt: "Help", name: "Helper" });
    await putTrees(page, [madeTree("fix-the-cache", { merged: true, dirty: false })]);
    await toBoard(page);
    await boardRow(page, "Fix the cache").hover();
    await boardRow(page, "Fix the cache").getByTestId("board-stop").click();
    await page.getByTestId("board-stop-ask-confirm").click();
    await expect(page.getByTestId("board-trees")).toContainText("1 worktree left behind");
    await expect(page.getByTestId("board-clean")).toBeEnabled();

    // The helper, in the same checkout, made no worktree. Meanwhile the
    // one left behind is worked in, which no watcher says.
    await boardRow(page, "Helper").click();
    await expect(section(page)).toHaveCount(0);
    await putTrees(page, [madeTree("fix-the-cache", { merged: true, dirty: true })]);
    await toBoard(page);
    await expect(page.getByTestId("board-clean")).toBeDisabled();

    // And the other way round, once the work is committed.
    await boardRow(page, "Helper").click();
    await expect(section(page)).toHaveCount(0);
    await putTrees(page, [madeTree("fix-the-cache", { merged: true, dirty: false })]);
    await toBoard(page);
    await expect(page.getByTestId("board-clean")).toBeEnabled();
  });

  test("is walked by the tree's cursor, as its neighbours are", async ({ page }) => {
    await begin(page);
    await startElsewhere(page, { prompt: "Old fix", name: "Old fix", worktree: true });
    await startElsewhere(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await putTrees(page, [madeTree("old-fix", { merged: true, dirty: false }, OTHER)], OTHER);
    await toBoard(page);
    await boardRow(page, "Old fix").hover();
    await boardRow(page, "Old fix").getByTestId("board-stop").click();
    await page.getByTestId("board-stop-ask-confirm").click();
    await expect(page.getByTestId("board-trees")).toContainText("1 worktree left behind");
    const tree = page.getByTestId("file-tree");
    await tree.focus();
    // The rows are no tab stops: the tree's cursor runs on into them.
    expect(await page.getByTestId("board-open").getAttribute("tabindex")).toBe("-1");
    expect(await page.getByTestId("board-stop-all").getAttribute("tabindex")).toBe("-1");

    const cursorOn = () => tree.getAttribute("aria-activedescendant");
    await page.keyboard.press("End");
    // The last row of the column is the browser's header; up from it is
    // Processes, then the worktrees line, the project allowed and the row.
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("ArrowUp");
    await expect.poll(cursorOn).toBe("started-trees");
    await page.keyboard.press("ArrowUp");
    await expect.poll(cursorOn).toMatch(/^started-allowed-/);
    await page.keyboard.press("ArrowUp");
    await expect.poll(cursorOn).toMatch(/^started-row-/);
    await expect(boardRows(page).first()).toHaveCSS("box-shadow", /inset/);

    // Enter on the worktrees line asks first, with Cancel taking the
    // keyboard; Escape gives it back to the tree.
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("board-clean-ask-cancel")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(tree).toBeFocused();

    // Left folds the section from any row in it, leaving the cursor on its
    // header; Right opens it again.
    await page.keyboard.press("ArrowLeft");
    await expect(page.getByTestId("board-fold")).toHaveAttribute("aria-expanded", "false");
    await expect.poll(cursorOn).toBe("started-fold");
    await page.keyboard.press("ArrowRight");
    await expect(boardRows(page)).toHaveCount(1);

    // Enter on a row goes to its session.
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect(page.locator(AGENT)).toHaveClass(/focused/);
    await expect(section(page)).toHaveCount(0);
  });

  test("keeps the cursor on its row while sessions stop and start around it", async ({ page }) => {
    await begin(page);
    await startElsewhere(page, { prompt: "First", name: "First" });
    const second = await startElsewhere(page, { prompt: "Second", name: "Second" });
    await startElsewhere(page, { prompt: "Third", name: "Third" });
    await toBoard(page);
    const tree = page.getByTestId("file-tree");
    await tree.focus();
    const cursorOn = () => tree.getAttribute("aria-activedescendant");
    const idOf = (name: string) => boardRow(page, name).getAttribute("id");
    const walkTo = (want: string | RegExp) => cursorUpTo(page, want);

    await walkTo((await idOf("Second"))!);
    // The one above it stops: the cursor stays on Second.
    await call(page, "stop", { session: "session-2" });
    await expect(boardRows(page)).toHaveCount(2);
    await expect.poll(cursorOn).toBe(await idOf("Second"));
    // A file changes in the tree above the section: still on Second, and
    // Enter goes to it.
    await page.evaluate(() =>
      (window as unknown as { __disk: { write: (file: string, text: string) => void } }).__disk.write(
        "aaa-new.txt",
        "new",
      ),
    );
    await expect(page.getByTestId("file-tree")).toContainText("aaa-new.txt");
    await expect.poll(cursorOn).toBe(await idOf("Second"));

    // On the project it is allowed in, a session starting adds a row above
    // it: the cursor stays on the allowed line.
    await walkTo(/^started-allowed-/);
    await startElsewhere(page, { prompt: "Fourth", name: "Fourth" });
    await expect(boardRows(page)).toHaveCount(3);
    await expect.poll(cursorOn).toMatch(/^started-allowed-/);

    // The row under it goes: the cursor takes the row that took its place.
    await walkTo((await idOf("Third"))!);
    await call(page, "stop", { session: "session-4" });
    await expect.poll(cursorOn).toBe(await idOf("Fourth"));
    expect(second).toBe("session-3");
    await page.keyboard.press("Enter");
    await expect(page.locator(AGENT)).toHaveClass(/focused/);
    await expect(page.locator(`${SESSIONS} .session.kid.on`)).toContainText("Fourth");
  });

  test("sends, stops one and stops them all from the keyboard, asking first", async ({ page }) => {
    await begin(page);
    await startOne(page, { prompt: "Fix the flaky cache test", name: "Fix the cache" });
    await startOne(page, { prompt: "Bump the client", name: "Bump the client" });
    await toBoard(page);
    const tree = page.getByTestId("file-tree");
    await tree.focus();
    const cursorOn = () => tree.getAttribute("aria-activedescendant");
    const bump = (await boardRow(page, "Bump the client").getAttribute("id"))!;
    await cursorUpTo(page, bump);
    // The buttons say their keys.
    await expect(boardRow(page, "Bump the client").getByTestId("board-send")).toHaveAttribute(
      "title",
      "Send this session a line (Shift+Enter)",
    );

    // Shift+Enter opens that row's field; Enter sends the line to it.
    await page.keyboard.press("Shift+Enter");
    const field = boardRow(page, "Bump the client").getByTestId("board-send-field");
    await expect(field).toBeFocused();
    await page.keyboard.type("run the unit tests");
    await page.keyboard.press("Enter");
    await expect
      .poll(async () => (await written(page)).slice(-2))
      .toEqual([
        ["pty-3", "run the unit tests"],
        ["pty-3", "\r"],
      ]);
    await expect(tree).toBeFocused();
    await expect.poll(cursorOn).toBe(bump);

    // Delete asks before stopping it, with Cancel holding the keyboard.
    await page.keyboard.press("Delete");
    const ask = boardRow(page, "Bump the client").getByTestId("board-stop-ask");
    await expect(ask).toContainText("Stop “Bump the client”?");
    await expect(page.getByTestId("board-stop-ask-cancel")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(ask).toHaveCount(0);
    await expect(tree).toBeFocused();
    await expect(boardRows(page)).toHaveCount(2);
    await page.keyboard.press("Delete");
    await page.getByTestId("board-stop-ask-confirm").click();
    await expect(boardRows(page)).toHaveCount(1);
    await expect(boardRows(page).first()).toContainText("Fix the cache");

    // Delete on the header asks to stop them all.
    await tree.focus();
    await cursorUpTo(page, "started-fold");
    await page.keyboard.press("Delete");
    await expect(page.getByTestId("board-stop-all-ask")).toContainText("Stop the session it started?");
    await expect(page.getByTestId("board-stop-all-ask-cancel")).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(boardRows(page)).toHaveCount(1);
  });

  test("is no Tab stop of its own when its rows scroll", async ({ page }) => {
    await page.setViewportSize({ width: 1200, height: 560 });
    await begin(page);
    for (let i = 0; i < 6; i++) await startOne(page, { prompt: `Task ${i}`, name: `Task ${i}` });
    await toBoard(page);
    const list = section(page).locator("ul.rows");
    await expect.poll(() => list.evaluate((node) => node.scrollHeight > node.clientHeight)).toBe(true);
    await page.getByTestId("file-tree").focus();
    for (let i = 0; i < 3; i++) {
      await page.keyboard.press("Tab");
      await expect(list).not.toBeFocused();
    }
  });

  test("draws a name the agent chose as it is, cut to what a row holds", async ({ page }) => {
    await begin(page);
    await startOne(page, { prompt: "Fix it", name: `Fix \u202eehcac the ${"long ".repeat(40)}` });
    await toBoard(page);
    // The override is written out, never obeyed, and the name keeps to one
    // line, cut at the row's end.
    const name = boardRows(page).first().getByTestId("board-name");
    await expect(name).toContainText("Fix ⟨U+202E⟩ehcac the long");
    const fit = await name.evaluate((node) => ({
      height: node.getBoundingClientRect().height,
      cut: node.scrollWidth > node.clientWidth,
    }));
    expect(fit.height).toBeLessThan(20);
    expect(fit.cut).toBe(true);
    // A button names it in quotes.
    await expect(boardRows(page).first().getByTestId("board-stop")).toHaveAttribute(
      "aria-label",
      /^Stop “Fix ⟨U\+202E⟩ehcac the long .*”$/,
    );
  });
});
