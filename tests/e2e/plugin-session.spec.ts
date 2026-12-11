import { expect, test, type Page } from "@playwright/test";
import { CHATS_FOLDER, PROJECT, columnsAtRest, installFakeCore, startNew, sessionRowOf } from "./fake";

/**
 * What a plugin shows for one session: a section in the changes pane only
 * while that session is shown, rows that open to their facts, and a mark on
 * the session's row. In both looks.
 */

const ROW = "[data-testid='session-row']";
const CHANGES = "section[data-pane='changes']";

/** Set to a folder, the test leaves its screenshots there. */
const SHOTS = process.env.PLUGIN_SESSION_SHOTS;

/** A nameless row reads "New session", so "session N" is found by its number. */
const row = (page: Page, name: string) =>
  sessionRowOf(page, Number(name.replace("session ", "")));

/** Two terminal sessions, the second on screen, and their tokens. */
async function two(page: Page, look: "modern" | "terminal") {
  await installFakeCore(page, { open: [PROJECT], settings: { look } });
  await page.goto("/");
  await page.getByTestId("new-session").click();
  await startNew(page);
  await expect(row(page, "session 1")).toContainText("running");
  await page.getByTestId("new-session").click();
  await startNew(page);
  await expect(page.locator(ROW)).toHaveCount(2);
  return page.evaluate(() =>
    ((window as unknown as { __spawns: { token: string }[] }).__spawns).map((spawn) => spawn.token),
  );
}

const FACTS = [
  { label: "lint", text: "passed", state: "ok" },
  { label: "test", text: "running for 2m", state: "busy" },
  { label: "review", text: "changes requested", state: "failed" },
];

/** A section a plugin sends for one session, or the project when null. */
async function pushSection(page: Page, session: string | null, title: string) {
  await page.evaluate(
    ({ project, session, title }) =>
      (window as unknown as { __pluginSection: (event: unknown) => void }).__pluginSection({
        source: "src-1",
        plugin: "github",
        section: "Pull request",
        title,
        project,
        session,
        rows: [
          {
            id: "pr-12",
            label: "#12 Add session marks",
            detail: "2 checks, 1 review",
            state: "failed",
            actions: [{ id: "open", label: "Open", input: null }],
            default: "open",
            facts: [
              { label: "lint", text: "passed", state: "ok" },
              { label: "test", text: "running for 2m", state: "busy" },
              { label: "review", text: "changes requested", state: "failed" },
            ],
          },
          {
            id: "pr-14",
            label: "#14 Tidy the docs",
            detail: "draft",
            state: "waiting",
            actions: [],
            facts: [{ label: "draft", text: null, state: "waiting" }],
          },
        ],
        actions: [],
      }),
    { project: PROJECT, session, title },
  );
}

async function pushMark(page: Page, session: string, mark: Record<string, unknown>) {
  await page.evaluate(
    ({ project, session, mark }) =>
      (window as unknown as { __pluginMark: (event: unknown) => void }).__pluginMark({
        source: "src-1",
        plugin: "github",
        project,
        session,
        ...mark,
      }),
    { project: PROJECT, session, mark },
  );
}

const action = (id: string, label: string) => ({ id, label, input: null });

/** Rows whose text and actions are all longer than a narrow pane has room for. */
const CROWDED = [
  {
    id: "two",
    label: "#14137 docs(sdvp): add the SDK workspace and ten use cases",
    detail: "docs/issue-12583-sdk-workspace-use-cases · ready to merge",
    actions: [action("open", "Open on GitHub"), action("merge", "Merge")],
  },
  { id: "none", label: "#9 A row with no actions and a long title", detail: "docs/a-branch-name-longer-than-the-pane-is-wide", actions: [] },
  { id: "bare", label: "#10 A row with no second line and a long title", detail: null, actions: [action("open", "Open on GitHub")] },
  {
    id: "three",
    label: "#11 Three actions on one row",
    detail: "feat/three-actions · checks running",
    actions: [action("open", "Open on GitHub"), action("merge", "Merge"), action("close", "Close")],
  },
  {
    id: "long",
    label: "#12 An action label without an end",
    detail: "fix/long-label · draft",
    actions: [action("long", "Open this pull request ".repeat(20)), action("merge", "Merge")],
  },
].map((row) => ({ ...row, state: "ok", default: null }));

type Box = { x: number; y: number; width: number; height: number };

const intersects = (a: Box, b: Box) =>
  a.x < b.x + b.width - 0.5 && b.x < a.x + a.width - 0.5 && a.y < b.y + b.height - 0.5 && b.y < a.y + a.height - 0.5;

/** Hovers every row and holds its actions to a place of their own. */
async function actionsKeepClear(page: Page) {
  const pane = (await page.locator(CHANGES).boundingBox())!;
  const rows = page.getByTestId("plugin-row");
  for (const given of CROWDED) {
    const line = rows.and(page.locator(`[data-row='${given.id}']`));
    await page.mouse.move(0, 0);
    await line.scrollIntoViewIfNeeded();
    const rest = (await line.boundingBox())!;
    await line.hover();
    const hovered = (await line.boundingBox())!;
    expect(hovered.height).toBeCloseTo(rest.height, 1);

    const texts = [(await line.locator(".media-caption").boundingBox())!];
    if (given.detail !== null) {
      const meta = line.locator(".media-meta");
      texts.push((await meta.boundingBox())!);
      expect(texts[1].height).toBeLessThan(20);
      await expect(meta).toHaveCSS("text-overflow", "ellipsis");
      await expect(meta).toHaveCSS("white-space", "nowrap");
    }
    for (const text of texts) expect(text.width).toBeGreaterThan(20);

    const buttons = line.getByTestId("plugin-row-action");
    await expect(buttons).toHaveCount(given.actions.length);
    const boxes: Box[] = [];
    for (const button of await buttons.all()) {
      await expect(button).toBeVisible();
      const box = (await button.boundingBox())!;
      for (const other of [...texts, ...boxes]) expect(intersects(box, other), `${given.id} ${JSON.stringify({ box, other })}`).toBe(false);
      expect(box.width).toBeGreaterThan(12);
      expect(box.x).toBeGreaterThanOrEqual(hovered.x);
      expect(box.x + box.width).toBeLessThanOrEqual(pane.x + pane.width + 0.5);
      expect(box.y).toBeGreaterThanOrEqual(hovered.y - 0.5);
      expect(box.y + box.height).toBeLessThanOrEqual(hovered.y + hovered.height + 0.5);
      boxes.push(box);
    }
    if (SHOTS !== undefined && given.id === "two") {
      const name = await page.evaluate(() => (window as unknown as { __shot: string }).__shot);
      await page.locator(CHANGES).screenshot({ path: `${SHOTS}/${name}.png` });
    }
  }
}

async function drag(page: Page, name: string, by: number) {
  const box = (await page.getByRole("separator", { name }).boundingBox())!;
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + by, y, { steps: 5 });
  await page.mouse.up();
  await columnsAtRest(page);
}

for (const look of ["modern", "terminal"] as const) {
  test.describe(`in the ${look} look`, () => {
    test("shows a session's section only while that session is shown", async ({ page }) => {
      const [first, second] = await two(page, look);
      await pushSection(page, null, "Project's");
      await pushSection(page, first, "Session 1's");
      const fold = page.getByTestId("plugin-fold");

      // The second session is shown: the project's section stands.
      await expect(fold).toHaveCount(1);
      await expect(fold).toContainText("Project's");

      // The first is shown: its own section stands in for the project's.
      await row(page, "session 1").click();
      await expect(fold).toHaveCount(1);
      await expect(fold).toContainText("Session 1's");

      // A section for the second session never shows beside the first's.
      await pushSection(page, second, "Session 2's");
      await expect(fold).toContainText("Session 1's");
      await row(page, "session 2").click();
      await expect(fold).toContainText("Session 2's");
    });

    test("opens rows to their facts, several at once, by pointer and keys", async ({ page }) => {
      const [, second] = await two(page, look);
      await pushSection(page, second, "Pull request");
      await page.getByTestId("plugin-fold").click();
      const rows = page.getByTestId("plugin-row");
      await expect(rows).toHaveCount(2);
      await expect(page.getByTestId("plugin-facts")).toHaveCount(0);

      // A click opens a row with facts instead of running its default.
      await rows.first().locator(".media-row").click();
      const facts = rows.first().getByTestId("plugin-fact");
      await expect(facts).toHaveCount(FACTS.length);
      for (const [at, fact] of FACTS.entries()) {
        await expect(facts.nth(at)).toContainText(fact.label);
        await expect(facts.nth(at)).toContainText(fact.text);
        await expect(facts.nth(at)).toHaveAttribute("data-state", fact.state);
      }
      expect(
        await page.evaluate(() => (window as unknown as { __pluginActions?: unknown[] }).__pluginActions ?? []),
      ).toEqual([]);

      // The facts sit under their row, inside the pane, indented past its dot.
      const line = (await rows.first().locator(".media-row").boundingBox())!;
      const list = (await rows.first().getByTestId("plugin-facts").boundingBox())!;
      const pane = (await page.locator(CHANGES).boundingBox())!;
      expect(list.y).toBeGreaterThanOrEqual(line.y + line.height - 1);
      const rowDot = (await rows.first().locator(".media-row .dot").boundingBox())!;
      const factDot = (await facts.first().locator(".dot").boundingBox())!;
      expect(factDot.x).toBeGreaterThan(rowDot.x);
      expect(list.x + list.width).toBeLessThanOrEqual(pane.x + pane.width + 1);
      await expect(facts.first()).toBeVisible();

      // A second row opens beside the first, which stays open.
      await rows.nth(1).locator(".media-row").click();
      await expect(page.getByTestId("plugin-facts")).toHaveCount(2);
      if (SHOTS !== undefined) await page.screenshot({ path: `${SHOTS}/facts-${look}.png` });

      // With the cursor on the last row: Left closes it, Right opens it.
      await page.getByTestId("file-tree").focus();
      await page.keyboard.press("End");
      await expect(rows.last()).toHaveClass(/cursor/);
      await page.keyboard.press("ArrowLeft");
      await expect(rows.last().getByTestId("plugin-facts")).toHaveCount(0);
      await expect(rows.first().getByTestId("plugin-facts")).toHaveCount(1);
      await expect(rows.last()).toHaveClass(/cursor/);
      await page.keyboard.press("ArrowRight");
      await expect(rows.last().getByTestId("plugin-facts")).toHaveCount(1);
      await page.keyboard.press("Enter");
      await expect(rows.last().getByTestId("plugin-facts")).toHaveCount(0);
    });

    test("keeps a row's actions off its text, at any width", async ({ page }) => {
      await two(page, look);
      await page.evaluate(
        ({ project, rows }) =>
          (window as unknown as { __pluginSection: (event: unknown) => void }).__pluginSection({
            source: "src-1",
            plugin: "github",
            section: "Pull requests",
            title: "Pull requests",
            detail: null,
            project,
            session: null,
            rows,
            actions: [],
          }),
        { project: PROJECT, rows: CROWDED },
      );
      await page.getByTestId("plugin-fold").click();
      await columnsAtRest(page);
      const shot = (width: string) =>
        page.evaluate((name) => ((window as unknown as { __shot: string }).__shot = name), `${width}-${look}`);

      await shot("normal");
      await actionsKeepClear(page);

      // The pane at its least width.
      await drag(page, "Resize changes", 600);
      await shot("narrow");
      await actionsKeepClear(page);

      // The tree column beside an open file, at its least width.
      await page.locator("[data-testid='file-tree']").getByText("mod.rs", { exact: true }).click();
      await columnsAtRest(page);
      await drag(page, "Resize the file tree", -600);
      await shot("tree");
      await actionsKeepClear(page);
    });

    test("marks a watched session's row with an eye and a word, inside the row however narrow", async ({ page }) => {
      const [first] = await two(page, look);
      await pushMark(page, first, {
        icon: "watch",
        count: 1,
        state: "failed",
        word: "check failed",
        label: "Watching #42: a check failed, test",
      });
      const mark = row(page, "session 1").getByTestId("plugin-mark");
      await expect(mark).toHaveText("check failed");
      await expect(mark.getByTestId("plugin-mark-word")).toBeVisible();
      await expect(mark.locator("svg")).toBeVisible();
      await expect(mark).toHaveAttribute("title", "Watching #42: a check failed, test");
      await expect(mark).toHaveAttribute("data-state", "failed");
      // The word follows the icon on one line, and the mark stays inside the
      // row, below its name, at the sessions pane's least width as well.
      const inside = async () => {
        const box = (await row(page, "session 1").boundingBox())!;
        const label = (await row(page, "session 1").locator(".label").boundingBox())!;
        const icon = (await mark.locator("svg").boundingBox())!;
        const word = (await mark.getByTestId("plugin-mark-word").boundingBox())!;
        expect(word.x).toBeGreaterThanOrEqual(icon.x + icon.width);
        expect(Math.abs(word.y + word.height / 2 - (icon.y + icon.height / 2))).toBeLessThan(3);
        const whole = (await mark.boundingBox())!;
        expect(whole.y).toBeGreaterThanOrEqual(label.y + label.height - 1);
        expect(whole.x).toBeGreaterThanOrEqual(box.x);
        expect(whole.x + whole.width).toBeLessThanOrEqual(box.x + box.width + 1);
        expect(whole.y + whole.height).toBeLessThanOrEqual(box.y + box.height + 1);
      };
      await inside();
      await page.setViewportSize({ width: 640, height: 800 });
      await columnsAtRest(page);
      await inside();
      if (SHOTS !== undefined) await page.locator("section[data-pane='sessions']").screenshot({ path: `${SHOTS}/watch-mark-${look}.png` });
    });

    test("marks a session's row quietly, on its second line", async ({ page }) => {
      const [first, second] = await two(page, look);
      await pushMark(page, first, { icon: "pull-request", count: 2, state: "failed", label: "2 pull requests, 1 failing" });
      await pushMark(page, second, { icon: "pull-request", count: 1, state: "ok" });

      const failing = row(page, "session 1").getByTestId("plugin-mark");
      const fine = row(page, "session 2").getByTestId("plugin-mark");
      await expect(failing).toBeVisible();
      await expect(failing).toHaveText("2");
      await expect(failing).toHaveAttribute("data-state", "failed");
      await expect(failing).toHaveAttribute("title", "2 pull requests, 1 failing");
      await expect(fine).toHaveAttribute("title", "github: 1");

      // The mark sits on the second line, inside the row, below its name,
      // and takes little of its width.
      const box = (await row(page, "session 1").boundingBox())!;
      const label = (await row(page, "session 1").locator(".label").boundingBox())!;
      const mark = (await failing.boundingBox())!;
      expect(mark.y).toBeGreaterThanOrEqual(label.y + label.height - 1);
      expect(mark.x).toBeGreaterThanOrEqual(box.x);
      expect(mark.x + mark.width).toBeLessThanOrEqual(box.x + box.width + 1);
      expect(mark.y + mark.height).toBeLessThanOrEqual(box.y + box.height + 1);
      expect(mark.width).toBeLessThan(box.width / 3);

      // Failing is tinted; ok stays the quiet colour of the line.
      const colour = (mark: typeof failing) => mark.evaluate((el) => getComputedStyle(el).color);
      const note = await row(page, "session 2")
        .locator(".second")
        .evaluate((el) => getComputedStyle(el).color);
      expect(await colour(fine)).toBe(note);
      expect(await colour(failing)).not.toBe(note);
      if (SHOTS !== undefined) await page.locator("section[data-pane='sessions']").screenshot({ path: `${SHOTS}/marks-${look}.png` });

      // No icon takes the mark away, and its line with it.
      await pushMark(page, first, { icon: null });
      await expect(failing).toHaveCount(0);
      await expect(fine).toHaveCount(1);

      // A row draws two marks at most, the one waiting on the user among them.
      await pushMark(page, second, { plugin: "linear", icon: "issue", count: 3, state: "waiting" });
      await pushMark(page, second, { plugin: "sentry", icon: "dot", count: null, state: "ok" });
      await expect(fine).toHaveCount(2);
      expect(await fine.evaluateAll((marks) => marks.map((mark) => mark.getAttribute("data-plugin")))).toEqual([
        "src-1/github",
        "src-1/linear",
      ]);
    });
  });
}

/** A project agent installed beside the eight shipped. */
async function withInstalled(page: Page) {
  await page.addInitScript((project) => {
    (window as unknown as { __installedAgents: unknown[] }).__installedAgents = [
      {
        source: "project",
        harness: "claude-code",
        name: "pr-checker",
        description: "Checks a pull request.",
        model: null,
        effort: null,
        readsOnly: true,
        text: "You check pull requests.",
        path: `${project}/.claude/agents/pr-checker.md`,
      },
      {
        source: "project",
        harness: "claude-code",
        name: "Pull request reviewer for the payments service and its many migrations",
        description: "Reviews the payments service.",
        model: null,
        effort: null,
        readsOnly: false,
        text: "You review the payments service.",
        path: `${project}/.claude/agents/payments.md`,
      },
    ];
  }, PROJECT);
}

/** A plugin asks to start a review of a pull request. */
async function askReview(page: Page, request: string) {
  await page.waitForFunction(() => "__pluginStart" in window);
  await page.evaluate(
    ({ project, request }) =>
      (window as unknown as { __pluginStart: (event: unknown) => void }).__pluginStart({
        source: "src-1",
        plugin: "github",
        project,
        request,
        prompt: "Review pull request #12: Add session marks",
        name: "Review #12",
        purpose: "review",
        agent: "Reviewer",
      }),
    { project: PROJECT, request },
  );
}

for (const [appearance, look] of [
  ["dark", "terminal"],
  ["light", "modern"],
] as const) {
  test(`asks which agent a plugin's review works as, beside its model, and remembers the pick (${appearance}, ${look})`, async ({ page }) => {
    await withInstalled(page);
    await installFakeCore(page, { open: [PROJECT], settings: { appearance, look, integrated: ["claude-code"] } });
    await page.goto("/");
    await askReview(page, "req-1");
    const ask = page.getByTestId("conduct-ask");
    const role = ask.getByTestId("conduct-agent");
    const model = ask.getByTestId("conduct-model");
    await expect(ask).toBeVisible();

    // The plugin's suggestion, on the agent's own model, with every agent
    // and none to pick from.
    await expect(role).toHaveValue("chord:Reviewer");
    await expect(model).toHaveValue("claude-code:opus");
    const options = await role.locator("option").allTextContents();
    expect(options[0]).toBe("No agent");
    expect(options).toContain("Security reviewer");
    expect(options).toContain("pr-checker");

    // Both selects sit on one line, the agent's first, in the card's own type.
    const roleBox = (await role.boundingBox())!;
    const modelBox = (await model.boundingBox())!;
    expect(Math.abs(roleBox.y - modelBox.y)).toBeLessThan(2);
    expect(roleBox.x).toBeLessThan(modelBox.x);
    expect(await role.evaluate((el) => getComputedStyle(el).font)).toBe(await model.evaluate((el) => getComputedStyle(el).font));
    // A long title in the list keeps the agent's select inside the card.
    const cardBox = (await ask.boundingBox())!;
    expect(roleBox.x + roleBox.width).toBeLessThanOrEqual(cardBox.x + cardBox.width);
    expect(modelBox.x + modelBox.width).toBeLessThanOrEqual(cardBox.x + cardBox.width);
    // The reviewer reads only, and the card says so with the composer's lock.
    await expect(ask.getByTestId("conduct-agent-lock")).toHaveAttribute("title", /^Reads only: file edits are refused/);
    if (SHOTS !== undefined) await ask.screenshot({ path: `${SHOTS}/start-card-${appearance}-${look}.png` });

    // Picked, the long title is cut short inside the select.
    await role.selectOption("project:Pull request reviewer for the payments service and its many migrations");
    const longBox = (await role.boundingBox())!;
    expect(longBox.x + longBox.width).toBeLessThanOrEqual(cardBox.x + cardBox.width);
    expect(Math.abs(longBox.y - (await model.boundingBox())!.y)).toBeLessThan(2);
    if (SHOTS !== undefined) await ask.screenshot({ path: `${SHOTS}/start-card-long-${appearance}-${look}.png` });
    await expect(ask.getByTestId("conduct-agent-lock")).toHaveCount(0);

    await role.selectOption("chord:Security reviewer");
    await expect(model).toHaveValue("claude-code:opus");
    await ask.getByTestId("conduct-once").click();
    await expect(ask).toHaveCount(0);

    // The session starts out of sight, working as the agent picked.
    const started = page.locator(ROW).filter({ hasText: "Review #12" });
    await expect(started).toHaveCount(1);
    await started.click();
    await expect
      .poll(async () =>
        (await page.evaluate(() => (window as unknown as { __integrated: { calls: { method: string; text?: string }[] } }).__integrated.calls))
          .find((call) => call.method === "send")?.text ?? "",
      )
      .toMatch(/^From Chord, not the user: from this message on, work as the agent "Security reviewer"/);
    const said = page.getByTestId("user-message").first();
    await expect(said).toHaveAttribute("data-from", "plugin");
    await expect(said.locator(".bubble > p")).toHaveText("Review pull request #12: Add session marks");
    await expect(said.getByTestId("workbench-agent")).toContainText("As Security reviewer");

    // The next review begins as the one picked last.
    await askReview(page, "req-2");
    await expect(role).toHaveValue("chord:Security reviewer");
    await ask.getByTestId("conduct-no").click();
  });
}

test("opens a plugin's web address in the user's browser", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await page.waitForFunction(() => "__pluginOpenUrl" in window);
  await page.evaluate((project) => {
    (window as unknown as { __pluginOpenUrl: (event: unknown) => void }).__pluginOpenUrl({
      source: "src-1",
      plugin: "github",
      project,
      url: "https://example.com/pull/12",
    });
  }, PROJECT);
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { __openedUrls?: string[] }).__openedUrls ?? []))
    .toEqual(["https://example.com/pull/12"]);
});

test("brings the hooks up to date at once when a plugin that hears commands is turned on or off", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { hooks: { everywhere: true, overrides: {} } } });
  await page.goto("/");
  await page.waitForFunction(() => "__pluginHears" in window);
  type Hooks = { __hookCalls?: { kind: string; project: string }[]; __hookStatus?: unknown };
  const calls = () => page.evaluate(() => (window as unknown as Hooks).__hookCalls ?? []);
  // The hooks are wanted, so the project and the chats folder are brought
  // to them first, each once.
  const both = [CHATS_FOLDER, PROJECT].map((project) => ({ kind: "install", project }));
  const sorted = async () => (await calls()).sort((a, b) => a.project.localeCompare(b.project));
  await expect.poll(sorted).toEqual(both);

  // The hooks on disk lack the shell hook the plugin now needs.
  const hears = (hears: boolean, outdated: boolean) =>
    page.evaluate(
      ({ hears, outdated }) => {
        const w = window as unknown as Hooks & { __pluginHears: (event: unknown) => void };
        w.__hookCalls = [];
        w.__hookStatus = { installed: true, outdated, settings: "", events: "" };
        w.__pluginHears({ hears });
      },
      { hears, outdated },
    );
  await hears(true, true);
  await expect.poll(sorted).toEqual(both);

  // Already as wanted, nothing is written.
  await hears(false, false);
  await page.waitForTimeout(200);
  expect(await calls()).toEqual([]);
});
