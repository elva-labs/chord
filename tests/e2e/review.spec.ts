import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// Code review in a Codex session, against the fake core: `/review` and the
// plus open the picker of what to review over the composer, each target
// asks the core to review it, and the review's start, its card and how it
// ended are drawn in the thread. The fake's project has three files not
// committed, 20 lines added and 49 taken out, on a feature branch three
// commits on top of main. The handle of the first session is int-1.

const H = "int-1";

type Call = { method: string; [field: string]: unknown };
const calls = (page: Page): Promise<Call[]> =>
  page.evaluate(() => (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls);
const reviews = async (page: Page) =>
  (await calls(page)).filter((call) => call.method === "review").map((call) => call.target);

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

async function open(page: Page, harness: "codex" | "claude-code" = "codex") {
  await installFakeCore(page, {
    open: [PROJECT],
    agents: [harness],
    integrable: [harness],
    settings: { integrated: [harness] },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(input(page)).toBeFocused();
}

const input = (page: Page) => page.getByTestId("composer-input");
const picker = (page: Page) => page.getByTestId("review-picker");
const targets = (page: Page) => page.getByTestId("review-target");
const marked = (page: Page) => page.locator("[data-testid='review-target'][aria-selected='true']");

/** Opens the picker from `/review` in the slash menu. */
async function pick(page: Page) {
  await input(page).click();
  await page.keyboard.type("/revi");
  await expect(page.getByTestId("slash-menu")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(picker(page)).toBeVisible();
}

test("/review opens the targets in the menu's place, and Escape goes back to the commands", async ({ page }) => {
  await open(page);
  await input(page).click();
  await page.keyboard.type("/rev");
  const command = page.getByTestId("slash-menu-row").filter({ hasText: "/review" });
  await expect(command).toContainText("Review code changes with Codex");
  await expect(command).toContainText("[instructions]");
  await page.keyboard.press("Tab");

  await expect(picker(page)).toBeVisible();
  await expect(page.getByTestId("slash-menu")).toHaveCount(0);
  await expect(input(page)).toHaveValue("/review");
  await expect(page.getByTestId("review-picker-head")).toHaveText("Review with Codex");
  await expect(targets(page)).toHaveText([
    /Uncommitted changes, Staged, unstaged and untracked files 3 files \+20\s+−49$/,
    /Against a base branch, invoice-csv against main, by default 3 commits\s*→$/,
    /A commit, One of the recent commits on invoice-csv\s*→$/,
    /Custom instructions, Say what Codex should look at\s*→$/,
  ]);
  await expect(marked(page)).toHaveAttribute("data-target", "uncommitted");
  await expect(picker(page)).toContainText("esc back to the commands");

  // Over the composer, as wide as it is at most, and in the pane.
  const [box, composer] = await Promise.all([picker(page).boundingBox(), page.getByTestId("composer").boundingBox()]);
  expect(box!.y + box!.height).toBeLessThanOrEqual(composer!.y);
  expect(box!.x).toBeGreaterThanOrEqual(composer!.x - 1);
  expect(box!.y).toBeGreaterThan(0);

  await page.keyboard.press("ArrowDown");
  await expect(marked(page)).toHaveAttribute("data-target", "base");
  await page.keyboard.press("Escape");
  await expect(picker(page)).toHaveCount(0);
  await expect(page.getByTestId("slash-menu")).toBeVisible();
  await expect(page.getByTestId("slash-menu-row").first()).toContainText("/review");
  await expect(input(page)).toBeFocused();
  await expect(input(page)).toHaveValue("/review");
  expect(await reviews(page)).toEqual([]);
});

test("the changes not committed are reviewed at once, then the card offers Fix these and Show changes", async ({
  page,
}) => {
  await open(page);
  await pick(page);
  await page.keyboard.press("Enter");
  await expect(picker(page)).toHaveCount(0);
  await expect(input(page)).toHaveValue("");
  expect(await reviews(page)).toEqual([{ type: "uncommittedChanges" }]);

  // Reviewing: the line in the thread, the pane's bar and the row.
  const started = page.getByTestId("review-started");
  await expect(started).toHaveText(/^Review started · uncommitted changes\s*\d/);
  await expect(page.locator("section[data-pane='agent'] .meta")).toHaveText("Codex · Reviewing");
  await expect(page.getByTestId("session-review")).toHaveText("Reviewing uncommitted changes");
  await expect(page.getByTestId("now")).toHaveText("Reviewing");
  await expect(page.getByTestId("stop")).toBeVisible();
  // The line stands above the run.
  const [line, run] = await Promise.all([started.boundingBox(), page.getByTestId("agent-run").last().boundingBox()]);
  expect(line!.y + line!.height).toBeLessThanOrEqual(run!.y);

  await agent(
    page,
    `f.emit("${H}", { type: "reviewed", review: "The export writes the rows.\\n\\n- [P1] Names with commas break the row \`src/export/csv.ts:42\`" }); f.endTurn("${H}");`,
  );
  const card = page.getByTestId("review-card");
  await expect(card).toBeVisible();
  await expect(page.getByTestId("review-card-target")).toHaveText("· uncommitted changes");
  await expect(page.getByTestId("review-text")).toContainText("Names with commas break the row");
  // The priority mark is a tag in the first level's tone, ahead of the
  // finding's words, and the brackets are gone.
  const tag = card.getByTestId("review-priority");
  await expect(tag).toHaveText("P1");
  await expect(tag).toBeVisible();
  await expect(page.getByTestId("review-text")).not.toContainText("[P1]");
  const [tagRight, wordsLeft, wordsTop, tagTop] = await tag.evaluate((el) => {
    const words = document.createRange();
    words.selectNodeContents(el.nextSibling!);
    const [box, text] = [el.getBoundingClientRect(), words.getBoundingClientRect()];
    return [box.right, text.left, text.top, box.top];
  });
  expect(tagRight).toBeLessThanOrEqual(wordsLeft);
  expect(Math.abs(tagTop - wordsTop)).toBeLessThan(6);
  const tone = await tag.evaluate((el) => {
    const probe = document.createElement("span");
    probe.style.color = "var(--del)";
    el.parentElement!.append(probe);
    const del = getComputedStyle(probe).color;
    probe.remove();
    return [getComputedStyle(el).color, del];
  });
  expect(tone[0]).toBe(tone[1]);
  await expect(page.locator("section[data-pane='agent'] .meta")).toHaveCount(0);
  await expect(page.getByTestId("session-review")).toHaveCount(0);
  // At the end of its turn, under the line.
  const drawn = await card.boundingBox();
  expect(drawn!.y).toBeGreaterThan(line!.y);

  await page.getByTestId("review-fix").click();
  await expect(input(page)).toHaveValue("Fix the issues the review of uncommitted changes found.");
  await expect(input(page)).toBeFocused();
  expect((await calls(page)).filter((call) => call.method === "send")).toEqual([]);

  await page.getByTestId("review-changes").click();
  const viewer = page.getByTestId("viewer");
  await expect(viewer).toBeVisible();
  await expect(viewer).toHaveAttribute("data-view", "diff");
  await expect(viewer.locator(".bar .path")).toHaveText("src/cache/mod.rs");
  await expect(page.getByTestId("changes-range")).toHaveCount(0);
});

/** The files the changes pane's tree lists, by path. */
const listedFiles = (page: Page) =>
  page
    .getByTestId("file-tree")
    .locator("[role='treeitem']:not([aria-expanded]) .name")
    .evaluateAll((names) => names.map((name) => name.getAttribute("data-path")));
const WORKING_TREE = ["src/cache/mod.rs", "src/lib.rs", "src/token_cache.rs"];

/** Reviews a target from the picker's step, then ends the review with a
    finding, and presses Show changes on its card. */
async function reviewAndShow(page: Page, step: "base" | "commit") {
  await pick(page);
  await targets(page).filter({ hasText: step === "base" ? "Against a base branch" : "A commit" }).click();
  await expect(picker(page)).toHaveAttribute("data-step", step);
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("review-started")).toBeVisible();
  await agent(page, `f.emit("${H}", { type: "reviewed", review: "- [P2] Dates use the browser's time zone" }); f.endTurn("${H}");`);
  await expect(page.getByTestId("review-card")).toBeVisible();
  await page.getByTestId("review-changes").click();
}

test("Show changes on a branch's review lists the branch's own changes, with the way back to the working tree", async ({
  page,
}) => {
  await open(page);
  await reviewAndShow(page, "base");
  expect(await reviews(page)).toEqual([{ type: "baseBranch", branch: "main" }]);

  const range = page.getByTestId("changes-range");
  await expect(range).toBeVisible();
  await expect(page.getByTestId("changes-range-said")).toHaveText("Changes against main");
  await expect.poll(() => listedFiles(page)).toEqual(["src/export/csv.ts", "src/export/download.ts"]);
  const viewer = page.getByTestId("viewer");
  await expect(viewer).toHaveAttribute("data-view", "diff");
  await expect(viewer.locator(".bar .path")).toHaveText("src/export/csv.ts");
  await expect(viewer).toContainText("// src/export/csv.ts in main...HEAD");
  // The second file's diff is the range's too.
  await page.getByTestId("file-tree").locator(".name[data-path='src/export/download.ts']").click();
  await expect(viewer.locator(".bar .path")).toHaveText("src/export/download.ts");
  await expect(viewer).toContainText("// src/export/download.ts in main...HEAD");
  // The notice stands above the tree, across the pane.
  const [notice, tree] = await Promise.all([range.boundingBox(), page.getByTestId("file-tree").boundingBox()]);
  expect(notice!.y + notice!.height).toBeLessThanOrEqual(tree!.y);

  await page.getByTestId("changes-range-back").click();
  await expect(range).toHaveCount(0);
  await expect.poll(() => listedFiles(page)).toEqual(WORKING_TREE);
});

test("Show changes on a commit's review lists that commit's changes", async ({ page }) => {
  await open(page);
  await reviewAndShow(page, "commit");
  await expect(page.getByTestId("changes-range-said")).toHaveText("Commit 4e1a9c2");
  await expect.poll(() => listedFiles(page)).toEqual(["src/export/csv.ts"]);
  await expect(page.getByTestId("viewer")).toContainText("// src/export/csv.ts in 4e1a9c2");

  // The scope's own way also puts the working tree back.
  await page.getByTestId("changes-menu").click();
  await page.getByTestId("menu-scope-changed").click();
  await expect(page.getByTestId("changes-range")).toHaveCount(0);
  await expect.poll(() => listedFiles(page)).toEqual(WORKING_TREE);
});

test("a review read back after a resume shows its changes by the agent's words, and custom instructions show none", async ({
  page,
}) => {
  await open(page);
  // As history tells it: no target asked by this window.
  await agent(
    page,
    `f.emit("${H}", { type: "turnStarted", messages: [] });
     f.emit("${H}", { type: "reviewStarted", target: "commit b07d3f1: Add the export button" });
     f.emit("${H}", { type: "reviewed", review: "- [P3] The whole export is built in memory" });
     f.endTurn("${H}");`,
  );
  await expect(page.getByTestId("review-card-target")).toHaveText("· commit b07d3f1");
  await page.getByTestId("review-changes").click();
  await expect(page.getByTestId("changes-range-said")).toHaveText("Commit b07d3f1");
  await expect(page.getByTestId("viewer")).toContainText("// src/export/csv.ts in b07d3f1");

  await input(page).fill("/review look at the date format");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("review-started")).toHaveCount(2);
  await agent(page, `f.emit("${H}", { type: "reviewed", review: "- [P2] Dates use the browser's time zone" }); f.endTurn("${H}");`);
  await expect(page.getByTestId("review-card")).toHaveCount(2);
  await expect(page.getByTestId("review-card").last().getByTestId("review-fix")).toBeVisible();
  await expect(page.getByTestId("review-card").last().getByTestId("review-changes")).toHaveCount(0);
});

test("a base branch is picked from its own list, filtered by what is typed", async ({ page }) => {
  await open(page);
  await pick(page);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(picker(page)).toHaveAttribute("data-step", "base");
  const filter = page.getByTestId("review-filter");
  await expect(filter).toBeFocused();
  await expect(filter).toHaveAttribute("placeholder", "Filter branches");
  const branches = page.getByTestId("review-branch");
  await expect(branches).toHaveText([
    /main\s*default, invoice-csv has 3 commits on top of it 3 commits$/,
    /release\/2\.4, invoice-csv has 11 commits on top of it 11 commits$/,
    /date-picker-tz, invoice-csv has 5 commits on top of it 5 commits$/,
  ]);
  await expect(picker(page)).toContainText("esc back to the targets");

  // Escape goes back a step, and the branch step opens afresh.
  await page.keyboard.press("Escape");
  await expect(picker(page)).toHaveAttribute("data-step", "targets");
  await expect(marked(page)).toHaveAttribute("data-target", "base");
  await page.keyboard.press("Enter");

  await page.keyboard.type("rel");
  await expect(branches).toHaveCount(1);
  await page.keyboard.type("zz");
  await expect(page.getByTestId("review-empty")).toHaveText(/No branch matches\s+relzz\./);
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Enter");
  await expect(picker(page)).toHaveCount(0);
  expect(await reviews(page)).toEqual([{ type: "baseBranch", branch: "release/2.4" }]);
  await expect(page.getByTestId("review-started")).toHaveText(/^Review started · changes against 'release\/2\.4'/);
});

test("a commit is picked by hash or subject, and goes with its subject as the title", async ({ page }) => {
  await open(page);
  await pick(page);
  await targets(page).filter({ hasText: "A commit" }).click();
  await expect(picker(page)).toHaveAttribute("data-step", "commit");
  const commits = page.getByTestId("review-commit");
  await expect(commits).toHaveText([
    /4e1a9c2 Write filtered invoice rows as CSV, 22m ago/,
    /b07d3f1 Add the export button to the invoices toolbar, 1h ago/,
    /9c52e80 Share the invoice filter with the export, 3h ago/,
  ]);
  await page.keyboard.type("filter");
  await expect(commits).toHaveCount(2);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  expect(await reviews(page)).toEqual([
    {
      type: "commit",
      sha: "9c52e80d1f3b5d7f9a1c3e5b7d9f1b3d5f7a9c1e",
      title: "Share the invoice filter with the export",
    },
  ]);
});

test("custom instructions come from a form in the picker's place, or from words after /review", async ({ page }) => {
  await open(page);
  await pick(page);
  await page.keyboard.press("ArrowUp");
  await expect(marked(page)).toHaveAttribute("data-target", "custom");
  await page.keyboard.press("Enter");
  const words = page.getByTestId("review-words");
  await expect(words).toBeFocused();
  await expect(picker(page)).toContainText("Codex reviews the project by these words.");
  await expect(page.getByTestId("review-start")).toBeDisabled();
  const [box, composer] = await Promise.all([picker(page).boundingBox(), page.getByTestId("composer").boundingBox()]);
  expect(box!.y + box!.height).toBeLessThanOrEqual(composer!.y);

  // Cancel puts it away, with nothing asked.
  await page.getByTestId("review-cancel").click();
  await expect(picker(page)).toHaveCount(0);
  expect(await reviews(page)).toEqual([]);

  await page.getByTestId("composer-input").fill("");
  await pick(page);
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await page.keyboard.type("Check that the CSV escapes commas");
  await page.keyboard.press("Enter");
  await expect(picker(page)).toHaveCount(0);
  expect(await reviews(page)).toEqual([{ type: "custom", instructions: "Check that the CSV escapes commas" }]);
  await agent(page, `f.endTurn("${H}");`);

  // The same, typed after the command, opens no picker.
  await input(page).fill("/review look at the date format");
  await page.keyboard.press("Enter");
  await expect(picker(page)).toHaveCount(0);
  await expect(input(page)).toHaveValue("");
  expect(await reviews(page)).toEqual([
    { type: "custom", instructions: "Check that the CSV escapes commas" },
    { type: "custom", instructions: "look at the date format" },
  ]);
  expect((await calls(page)).filter((call) => call.method === "send")).toEqual([]);
});

test("a target with nothing to review is greyed out, saying why, and the mark starts past it", async ({ page }) => {
  await open(page);
  await page.evaluate(() => {
    const w = window as unknown as { __fixture: { fixture: { status: unknown[] } }; __reviewTargets: unknown };
    w.__fixture.fixture.status = [];
    w.__reviewTargets = {
      branch: "main",
      defaultBranch: "main",
      branches: [{ name: "release/2.4", ahead: 0 }],
      commits: [{ sha: "9c52e80d1f3b5d7f9a1c3e5b7d9f1b3d5f7a9c1e", subject: "Merge the export", time: 0 }],
    };
  });
  await pick(page);
  await expect(targets(page)).toHaveText([
    /Uncommitted changes, Nothing uncommitted\s*$/,
    /Against a base branch, On main, the default branch\s*$/,
    /A commit, One of the recent commits on main\s*→$/,
    /Custom instructions/,
  ]);
  await expect(marked(page)).toHaveAttribute("data-target", "commit");
  const off = targets(page).first();
  await expect(off).toHaveAttribute("aria-disabled", "true");
  expect(Number(await off.evaluate((el) => getComputedStyle(el).opacity))).toBeLessThan(1);
  // The arrows pass over it, and a click on it does nothing.
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(marked(page)).toHaveAttribute("data-target", "commit");
  await off.click({ force: true });
  await expect(picker(page)).toHaveAttribute("data-step", "targets");
  expect(await reviews(page)).toEqual([]);
});

test("on a detached head a base branch is still offered, and with no commits yet both say so", async ({ page }) => {
  await open(page);
  await page.evaluate(() => {
    const w = window as unknown as { __reviewTargets: unknown };
    w.__reviewTargets = {
      branch: null,
      defaultBranch: "main",
      branches: [
        { name: "main", ahead: 2 },
        { name: "release/2.4", ahead: 4 },
      ],
      commits: [{ sha: "9c52e80d1f3b5d7f9a1c3e5b7d9f1b3d5f7a9c1e", subject: "Merge the export", time: 0 }],
    };
  });
  await pick(page);
  await expect(targets(page)).toHaveText([
    /Uncommitted changes/,
    /Against a base branch, HEAD against main, by default 2 commits\s*→$/,
    /A commit, One of the recent commits\s*→$/,
    /Custom instructions/,
  ]);
  await expect(targets(page).nth(1)).not.toHaveAttribute("aria-disabled", "true");
  await targets(page).nth(1).click();
  await expect(page.getByTestId("review-branch").first()).toContainText("HEAD has 2 commits on top of it");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await expect(picker(page)).toHaveCount(0);

  await input(page).fill("");
  await page.evaluate(() => {
    const w = window as unknown as { __reviewTargets: unknown };
    w.__reviewTargets = { branch: null, defaultBranch: null, branches: [], commits: [] };
  });
  await pick(page);
  await expect(targets(page)).toHaveText([
    /Uncommitted changes/,
    /Against a base branch, No commits yet\s*$/,
    /A commit, No commits yet\s*$/,
    /Custom instructions/,
  ]);
});

test("a review that finds nothing is quiet, and one stopped ends on a line with no card", async ({ page }) => {
  await open(page);
  await pick(page);
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("review-started")).toBeVisible();
  await agent(page, `f.emit("${H}", { type: "reviewed", review: "No issues found. The changes quote the fields." }); f.endTurn("${H}");`);
  const card = page.getByTestId("review-card");
  await expect(card).toBeVisible();
  await expect(card).toHaveAttribute("data-clean", "");
  await expect(page.getByTestId("review-fix")).toHaveCount(0);
  await expect(page.getByTestId("review-changes")).toHaveCount(0);

  await pick(page);
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("review-started")).toHaveCount(2);
  await page.getByTestId("stop").click();
  const stopped = page.getByTestId("review-stopped");
  await expect(stopped).toHaveText(/^Review stopped\s*\d/);
  await expect(page.getByTestId("review-card")).toHaveCount(1);
  await expect(page.getByTestId("turn-outcome")).toHaveCount(0);
  const [line, last] = await Promise.all([stopped.boundingBox(), page.getByTestId("review-started").last().boundingBox()]);
  expect(line!.y).toBeGreaterThan(last!.y);
});

test("the plus offers Review beside Goal, opening the same picker", async ({ page }) => {
  await open(page);
  await page.locator("[data-testid='more-chip']:visible").click();
  const offered = page.getByTestId("more-option").filter({ hasText: "Review" });
  await expect(offered).toContainText("Codex reviews changes, a branch or a commit");
  await offered.click();
  await expect(picker(page)).toBeVisible();
  await expect(picker(page)).toContainText("esc close");
  await expect(input(page)).toHaveValue("");
  await page.keyboard.press("Escape");
  await expect(picker(page)).toHaveCount(0);
  await expect(input(page)).toBeFocused();
});

test("Claude Code's own /review is still sent as its command", async ({ page }) => {
  await open(page, "claude-code");
  await page.locator("[data-testid='more-chip']:visible").click();
  await expect(page.getByTestId("more-option").filter({ hasText: "Review" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await input(page).click();
  await page.keyboard.type("/review");
  await page.keyboard.press("Enter");
  await expect(picker(page)).toHaveCount(0);
  await page.keyboard.press("Enter");
  const sent = (await calls(page)).filter((call) => call.method === "send").map((call) => call.text);
  expect(sent).toEqual(["/review "]);
});
