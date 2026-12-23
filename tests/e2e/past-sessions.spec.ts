import { expect, test, type Page } from "@playwright/test";
import { PROJECT, SESSION_STORE_FILE, SETTINGS_FILE, installFakeCore } from "./fake";

const MOD = "ControlOrMeta";
const AGENT = "section[data-pane='agent']";
const DAY = 24 * 60 * 60;

const file = (page: Page) =>
  page.evaluate(
    (key) => JSON.parse(localStorage.getItem(key) ?? "null"),
    SETTINGS_FILE,
  );

/** Two sessions of the app's own on disk: one changed yesterday, one left
    for ten days. */
async function withTwo(page: Page, settings: Record<string, unknown> = {}) {
  const now = Math.floor(Date.now() / 1000);
  await installFakeCore(page, {
    open: [PROJECT],
    settings,
    transcripts: [
      { id: "fresh-1", modified: now - DAY, size: 100, title: "fresh work" },
      { id: "stale-1", modified: now - 10 * DAY, size: 100, title: "stale work" },
    ],
  });
  await page.addInitScript(
    ({ project }) => {
      localStorage.setItem(
        "chord.mine",
        JSON.stringify({ [project]: ["fresh-1", "stale-1"] }),
      );
    },
    { project: PROJECT },
  );
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();
}

for (const source of ["desktop", "usage logs"]) {
  test(`a relay project excludes finished starts from Earlier with ${source}`, async ({ page }) => {
    const host = "chord://lab";
    const project = host + PROJECT;
    const ids = ["ordinary", "child", "before"];
    await installFakeCore(page, {
      open: [project],
      transcripts: [...ids, "outside"].map(id => ({ id, title: id, modified: Math.floor(Date.now() / 1000), size: 100 })),
    });
    await page.addInitScript(({ project, file, ids, source }) => {
      localStorage.setItem(file, JSON.stringify({
        mine: { [project]: ids },
        tokens: { ordinary: { project, token: "same" }, child: { project, token: "same" } },
        ...(source === "desktop"
          ? { desktop: { rows: { open: [] }, waiting: {}, starters: { child: "gone", fresh: "gone" } } }
          : { usageStarters: ["child", "fresh"] }),
        continuations: { fresh: { from: "before", back: null, took: "before" } },
      }));
    }, { project, file: SESSION_STORE_FILE + "@" + host, ids, source });
    await page.goto("/");
    const past = page.getByTestId("past-session");
    await expect(past).toHaveCount(1);
    await expect(past).toContainText("ordinary");
    await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
    await page.getByTestId("earlier-fold").click();
    const earlier = page.getByTestId("resume-row");
    await expect(earlier).toHaveCount(1);
    await expect(earlier).toContainText("outside");
    for (const id of ["child", "before"]) {
      await page.getByTestId("resume-filter").fill(id);
      await expect(earlier).toContainText(id);
      await expect(earlier.getByTestId("resume-starter")).toBeVisible();
    }
  });
}

test("a relay project combines starts and keeps an explicitly detached conversation visible", async ({ page }) => {
  const host = "chord://lab";
  const project = host + PROJECT;
  const children = ["fresh", "from another desktop", "local child"];
  const ids = ["earlier by hand", "by hand", ...children];
  await installFakeCore(page, {
    open: [project],
    transcripts: ids.map(id => ({ id, title: id, modified: Math.floor(Date.now() / 1000), size: 100 })),
  });
  await page.addInitScript(({ project, file, ids }) => {
    localStorage.setItem(file, JSON.stringify({
      mine: { [project]: ids },
      tokens: Object.fromEntries(["earlier by hand", "by hand", "fresh"].map(id => [id, { project, token: "kid" }])),
      desktop: {
        rows: { open: [] }, waiting: {}, starters: { "local child": "lead" },
        detached: { "earlier by hand": "kid", "by hand": "kid" },
      },
      usageStarters: ["fresh", "from another desktop"],
      continuations: {
        "by hand": { from: "earlier by hand", back: null, took: "earlier by hand" },
        fresh: { from: "by hand", back: null, took: "by hand" },
      },
    }));
  }, { project, file: SESSION_STORE_FILE + "@" + host, ids });
  await page.goto("/");
  const past = page.getByTestId("past-session");
  await expect(past).toHaveCount(1);
  await expect(past).toContainText("by hand");
  await expect(past).not.toContainText("earlier by hand");
  await expect(page.getByTestId("earlier-fold")).toHaveCount(0);
  await page.getByTestId("project-more").click();
  await page.getByTestId("project-menu-past").click();
  await expect(page.getByTestId("resume-row")).toHaveCount(0);
  await page.getByTestId("resume-filter").fill("from another");
  await expect(page.getByTestId("resume-row")).toHaveCount(1);
  await expect(page.getByTestId("resume-starter")).toBeVisible();
});

test("shows the received page when an added harness cannot finish listing", async ({ page }) => {
  await installFakeCore(page, {
    open: [PROJECT], agents: ["opencode"], policies: null,
    transcripts: [{ id: "partial", agent: "opencode", title: "Work already listed", modified: Math.floor(Date.now() / 1000), size: 100 }],
  });
  await page.addInitScript(project => {
    Object.assign(window, { __historyUnread: ["opencode"] });
    localStorage.setItem("chord.mine", JSON.stringify({ [project]: ["partial"] }));
  }, PROJECT);
  await page.goto("/");
  const row = page.getByTestId("past-session");
  await expect(row).toContainText("Work already listed");
  await expect(row).toBeInViewport();
});

test("archiving from a long history brings the next folded session into view", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  const transcripts = Array.from({ length: 350 }, (_, i) => ({
    id: `past-${i}`,
    title: `Work item ${i}.`,
    modified: now - DAY - i,
    size: 100,
  }));
  await installFakeCore(page, { open: [PROJECT], transcripts });
  await page.addInitScript(
    (mine) => localStorage.setItem("chord.mine", JSON.stringify(mine)),
    { [PROJECT]: transcripts.map((entry) => entry.id) },
  );
  await page.goto("/");
  const rows = page.getByTestId("past-session");
  await expect(rows).toHaveText([/Work item 0\./, /Work item 1\./]);
  await rows.first().hover();
  await page.getByTestId("archive-past").first().click();
  await expect(rows).toHaveText([/Work item 1\./, /Work item 2\./]);
  await expect(rows.last()).toBeInViewport();
});

test("lists every past session of its own until a span is chosen", async ({ page }) => {
  await withTwo(page);
  await expect(page.getByTestId("past-session")).toHaveCount(2);
  await expect(page.getByTestId("earlier-fold")).toHaveCount(0);

  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-sessions").click();
  await expect(page.getByTestId("past-sessions")).toHaveValue("forever");
  await page.getByTestId("past-sessions").selectOption("week");
  await expect.poll(async () => (await file(page)).pastSessions).toBe("week");
  await page.keyboard.press("Escape");

  // The stale one is behind the fold, counted there, and still ours to
  // bring back by widening the span.
  await expect(page.getByTestId("past-session")).toHaveCount(1);
  await expect(page.getByTestId("past-session")).toContainText("fresh work");
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");

  await page.keyboard.press(`${MOD}+,`);
  await page.getByTestId("settings-tab-sessions").click();
  await page.getByTestId("past-sessions").selectOption("month");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("past-session")).toHaveCount(2);
});

test("reads the span from the machine's settings", async ({ page }) => {
  await withTwo(page, { pastSessions: "week" });
  await expect(page.getByTestId("past-session")).toHaveCount(1);
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
});

// The history clock reads the projects in use every minute, and the ones
// under Inactive every five, and all of them when the window comes back
// into view: work done outside the app in an inactive project wakes it.
test("reads an inactive project's history on a slower clock", async ({ page }) => {
  const OLD = "/home/ada/dev/old";
  await page.clock.install();
  await installFakeCore(page, {
    open: [PROJECT, OLD],
    used: { [PROJECT]: 0, [OLD]: 30 * DAY * 1000 },
  });
  await page.goto("/");
  await expect(page.getByTestId("inactive-fold")).toHaveText(/1 project/);
  const reads = () =>
    page.evaluate(() => (window as unknown as { __historyReads?: string[][] }).__historyReads?.flat() ?? []);
  const clear = () =>
    page.evaluate(() => {
      (window as unknown as { __historyReads?: string[][] }).__historyReads = [];
    });
  const focus = () => page.evaluate(() => window.dispatchEvent(new Event("focus")));
  const blur = () => page.evaluate(() => window.dispatchEvent(new Event("blur")));

  await blur();
  await focus();
  await expect.poll(reads).toContain(OLD);
  await clear();
  await page.clock.runFor(61_000);
  await expect.poll(reads).toContain(PROJECT);
  expect(await reads()).not.toContain(OLD);
  await page.clock.runFor(5 * 60_000);
  await expect.poll(reads).toContain(OLD);

  await clear();
  await blur();
  await focus();
  await expect.poll(reads).toContain(OLD);
});

// Under a project come the sessions running, the ones left open at the
// last quit, and then the past ones, each kind latest first and every name
// starting at one edge. The tail of the quiet rows waits behind a fold;
// open, the fold stays where it was with those rows under it, and closes
// them away again.
test("lists the past sessions last, behind a fold that opens and closes", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  const HOUR = 60 * 60;
  const rows: [string, number][] = [
    ["in-front", 0],
    ["left-1", 1],
    ["past-1", 2],
    ["left-2", 3],
    ["past-2", 4],
    ["left-3", 5],
  ];
  await installFakeCore(page, {
    open: [PROJECT],
    transcripts: rows.map(([id, hours]) => ({ id, modified: now - hours * HOUR, size: 100, title: id })),
  });
  await page.addInitScript(
    ({ project, ids }) => {
      if (localStorage.getItem("chord.open") !== null) return;
      localStorage.setItem("chord.mine", JSON.stringify({ [project]: ids }));
      localStorage.setItem(
        "chord.open",
        JSON.stringify({
          open: ids
            .filter((id: string) => !id.startsWith("past"))
            .map((id: string) => ({ project, id, agent: "claude-code", startIn: null, model: null })),
          active: "in-front",
        }),
      );
    },
    { project: PROJECT, ids: rows.map(([id]) => id) },
  );
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");

  const fold = page.getByTestId("earlier-fold");
  await expect(fold).toHaveText("Earlier · 3");
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByTestId("past-session")).toHaveCount(0);

  await fold.click();
  await expect(fold).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByTestId("past-session")).toHaveCount(2);
  // Read once the rows have finished coming in, not while they move.
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          document
            .getAnimations()
            .filter((motion) => motion.playState === "running" && motion.effect?.getTiming().iterations !== Infinity)
            .length,
      ),
    )
    .toBe(0);
  const drawn = await page.evaluate(() =>
    [...document.querySelectorAll("[data-row^='session:'], [data-row^='past:'], [data-row^='more:']")].map((row) => {
      const name = row.querySelector(".label, .fold-text")!;
      return {
        name: name.textContent!.trim(),
        left: name.getBoundingClientRect().left,
        top: row.getBoundingClientRect().top,
      };
    }),
  );
  expect(drawn.map((row) => row.name)).toEqual([
    "in-front",
    "left-1",
    "left-2",
    "Earlier · 3",
    "left-3",
    "past-1",
    "past-2",
  ]);
  for (let at = 1; at < drawn.length; at += 1) expect(drawn[at].top).toBeGreaterThan(drawn[at - 1].top);
  const names = drawn.filter((row) => !row.name.startsWith("Earlier"));
  for (const row of names) expect(row.left).toBeCloseTo(names[0].left, 0);

  await fold.click();
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByTestId("past-session")).toHaveCount(0);
  await expect(page.getByTestId("session-row")).toHaveCount(3);
});

// The fold counts the sessions this window does not list as well. Open, it
// ends on a row that opens the dialog to resume them from.
for (const look of ["modern", "terminal"] as const) {
  test(`counts the sessions the window does not list, and opens the resume dialog from the fold, in the ${look} look`, async ({ page }) => {
    const now = Math.floor(Date.now() / 1000);
    const HOUR = 60 * 60;
    const own = ["in-front", "left-1", "past-1", "left-2", "past-2", "left-3"];
    await installFakeCore(page, {
      open: [PROJECT],
      settings: { look },
      transcripts: [...own, "elsewhere-1"].map((id, hours) => ({
        id,
        modified: now - hours * HOUR,
        size: 100,
        title: id,
      })),
    });
    await page.addInitScript(
      ({ project, ids }) => {
        if (localStorage.getItem("chord.open") !== null) return;
        localStorage.setItem("chord.mine", JSON.stringify({ [project]: ids }));
        localStorage.setItem(
          "chord.open",
          JSON.stringify({
            open: ids
              .filter((id: string) => !id.startsWith("past"))
              .map((id: string) => ({ project, id, agent: "claude-code", startIn: null, model: null })),
            active: "in-front",
          }),
        );
      },
      { project: PROJECT, ids: own },
    );
    await page.goto("/");
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");

    const fold = page.getByTestId("earlier-fold");
    await expect(fold).toHaveText("Earlier · 4");
    await expect(page.getByTestId("earlier-sessions")).toHaveCount(0);
    await fold.click();
    await expect(fold).toHaveAttribute("aria-expanded", "true");
    await expect(page.getByTestId("earlier-sessions")).toHaveText("1 more from before…");
    // Both lines sit in a session row's columns: the glyph centred under
    // the dots, the words where the names start.
    const dot = await page.locator("[data-ordinal] .dot").first().boundingBox();
    const name = await page.locator("[data-ordinal] .first .label").first().boundingBox();
    for (const line of [fold, page.getByTestId("earlier-sessions")]) {
      const glyph = await line.locator(".chev").boundingBox();
      const words = await line.locator(".fold-text").boundingBox();
      expect(Math.abs(glyph!.x + glyph!.width / 2 - (dot!.x + dot!.width / 2))).toBeLessThanOrEqual(1);
      expect(Math.abs(words!.x - name!.x)).toBeLessThanOrEqual(1);
    }
    await page.getByTestId("earlier-sessions").click();
    await expect(page.getByTestId("resume")).toBeVisible();
    await expect(page.getByTestId("resume-filter")).toBeFocused();
  });
}

test("resumes a past session in the worktree the app made for it as its own", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  const tree = `${PROJECT}/.claude/worktrees/fix-it`;
  await installFakeCore(page, {
    open: [PROJECT],
    transcripts: [
      { id: "made-1", modified: now - DAY, size: 100, title: "made for it", cwd: tree },
      { id: "visit-1", modified: now - 2 * DAY, size: 100, title: "only ran there", cwd: tree },
    ],
  });
  await page.addInitScript(
    ({ project, tree }) => {
      localStorage.setItem("chord.mine", JSON.stringify({ [project]: ["made-1", "visit-1"] }));
      localStorage.setItem("chord.trees", JSON.stringify({ starter: [{ project, path: tree, id: "made-1" }] }));
    },
    { project: PROJECT, tree },
  );
  await page.goto("/");
  await expect(page.getByTestId("past-session")).toHaveCount(2);

  const spawned = () =>
    page.evaluate(() =>
      ((window as unknown as { __spawns?: { session?: string; cwd?: string; madeWorktree?: boolean }[] }).__spawns ?? []).map(
        ({ session, cwd, madeWorktree }) => ({ session, cwd, madeWorktree: madeWorktree === true }),
      ),
    );
  await page.getByTestId("past-session").filter({ hasText: "made for it" }).click();
  await expect.poll(spawned).toEqual([{ session: "made-1", cwd: tree, madeWorktree: true }]);
  await page.getByTestId("past-session").filter({ hasText: "only ran there" }).click();
  await expect.poll(async () => (await spawned()).at(-1)).toEqual({ session: "visit-1", cwd: tree, madeWorktree: false });
});

test("go to finds a past session by a word only its name has, and choosing it resumes it", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  await installFakeCore(page, {
    open: [PROJECT],
    transcripts: [
      { id: "old-1", modified: now - 10 * DAY, size: 100, title: "Zanzibar invoice export" },
      { id: "other-1", modified: now - DAY, size: 100, title: "Something else" },
    ],
  });
  await page.addInitScript(
    ({ project }) => localStorage.setItem("chord.mine", JSON.stringify({ [project]: ["other-1"] })),
    { project: PROJECT },
  );
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();

  await page.keyboard.press(`${MOD}+P`);
  await expect(page.getByTestId("palette")).toBeVisible();
  await expect(page.locator("[data-testid='palette-row'][data-kind='past']")).toHaveCount(0);
  await page.getByTestId("palette-field").fill("zanzibar");
  const row = page.locator("[data-testid='palette-row'][data-kind='past']");
  await expect(row).toHaveCount(1);
  await expect(row).toContainText("Zanzibar invoice export");

  await page.keyboard.press("Enter");
  await expect(page.getByTestId("palette")).toHaveCount(0);
  await expect
    .poll(() =>
      page.evaluate(
        () => ((window as unknown as { __spawns?: { session?: string }[] }).__spawns ?? []).map(({ session }) => session),
      ),
    )
    .toContain("old-1");
});

// A row left from the last quit whose conversation went on from its notes
// comes back under the new conversation's id, and is still called by the
// name it had; one nothing names reads New session, never shown by its id.
test("names a row left from the last quit by the conversation it went on from, and reads New session for one nothing names", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  await installFakeCore(page, {
    open: [PROJECT],
    transcripts: [
      { id: "aaaa1111-went-on", modified: now - 60, size: 100, title: "Pick this up from the notes" },
      { id: "bbbb2222-first", modified: now - 3600, size: 100, title: "Login flow rework" },
    ],
  });
  await page.addInitScript(
    ({ project }) => {
      if (localStorage.getItem("chord.open") !== null) return;
      const ids = ["aaaa1111-went-on", "cccc3333-nameless"];
      localStorage.setItem("chord.mine", JSON.stringify({ [project]: ids }));
      localStorage.setItem("chord.wentOn", JSON.stringify({ "aaaa1111-went-on": "bbbb2222-first" }));
      localStorage.setItem(
        "chord.open",
        JSON.stringify({
          open: ids.map((id) => ({ project, id, agent: "claude-code", startIn: null, model: null })),
          active: null,
        }),
      );
    },
    { project: PROJECT },
  );
  await page.goto("/");
  const labels = page.locator("[data-testid='session-row'] .label");
  await expect(labels).toHaveCount(2);
  await expect(labels.filter({ hasText: "Login flow rework" })).toBeVisible();
  await expect(labels.filter({ hasText: /^New session$/ })).toBeVisible();
  await expect(page.locator("[data-testid='session-row']").filter({ hasText: /aaaa1111|bbbb2222|cccc3333/ })).toHaveCount(0);
});

// A quiet row that waits on the user stands with the rows in view however
// old it is, counts toward the two that stand, and folds like the rest once
// it is read.
test("keeps an unread quiet row out of the fold until it is read", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  const HOUR = 60 * 60;
  const own = ["in-front", "left-1", "left-2", "left-3", "left-4"];
  await installFakeCore(page, {
    open: [PROJECT],
    transcripts: own.map((id, hours) => ({ id, modified: now - hours * HOUR, size: 100, title: id })),
  });
  await page.addInitScript(
    ({ project, ids }) => {
      if (localStorage.getItem("chord.open") !== null) return;
      localStorage.setItem("chord.mine", JSON.stringify({ [project]: ids }));
      localStorage.setItem(
        "chord.open",
        JSON.stringify({
          open: ids.map((id: string) => ({ project, id, agent: "claude-code", startIn: null, model: null })),
          active: "in-front",
          waiting: true,
        }),
      );
      localStorage.setItem(
        "chord.waiting",
        JSON.stringify({ "left-4": { unread: true, note: null, notice: null, at: Date.now() - 9 * 24 * 3600 * 1000 } }),
      );
    },
    { project: PROJECT, ids: own },
  );
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");

  const names = () => page.locator("[data-row^='session:'] .label").allTextContents().then((all) => all.map((name) => name.trim()));
  const fold = page.getByTestId("earlier-fold");
  await expect(fold).toHaveText("Earlier · 2");
  expect(await names()).toEqual(["in-front", "left-1", "left-4"]);

  await page.locator("[data-row^='session:']", { hasText: "left-4" }).click({ button: "right" });
  await page.getByTestId("session-menu-read").click();
  await expect.poll(names).toEqual(["in-front", "left-1", "left-2"]);
  await expect(fold).toHaveText("Earlier · 2");
});

// A quiet row left from the last quit whose record keeps no time has none
// until its project's history is read. It is not drawn before then, so no
// row stands as New session, now, and then folds once its time is known.
test("draws a quiet row left from the last quit once its history gives it a time", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  const HOUR = 60 * 60;
  const own = ["in-front", "left-1", "left-2", "left-3", "left-4"];
  await installFakeCore(page, {
    open: [PROJECT],
    transcripts: own.map((id, hours) => ({ id, modified: now - hours * HOUR, size: 100, title: id })),
  });
  await page.addInitScript(
    ({ project, ids }) => {
      const w = window as unknown as { __historyHeld?: Promise<void>; __listHistory?: () => void };
      w.__historyHeld = new Promise((resolve) => (w.__listHistory = resolve));
      if (localStorage.getItem("chord.open") !== null) return;
      localStorage.setItem("chord.mine", JSON.stringify({ [project]: ids }));
      localStorage.setItem(
        "chord.open",
        JSON.stringify({
          open: ids.map((id: string) => ({ project, id, agent: "claude-code", startIn: null, model: null })),
          active: "in-front",
          waiting: true,
        }),
      );
      localStorage.setItem(
        "chord.waiting",
        JSON.stringify({ "left-4": { unread: true, note: null, notice: null, at: Date.now() - 9 * 24 * 3600 * 1000 } }),
      );
    },
    { project: PROJECT, ids: own },
  );
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { __historyReads?: string[][] }).__historyReads?.flat() ?? []))
    .toContain(PROJECT);

  // The running row and the unread one stand; the read ones wait for a time.
  const rows = page.locator("[data-row^='session:']");
  await expect(rows).toHaveCount(2);
  await expect(page.getByTestId("earlier-fold")).toHaveCount(0);

  await page.evaluate(() => (window as unknown as { __listHistory: () => void }).__listHistory());
  const names = () => rows.locator(".label").allTextContents().then((all) => all.map((name) => name.trim()));
  await expect.poll(names).toEqual(["in-front", "left-1", "left-4"]);
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 2");
});

test("hands over legacy window storage to the core store and restores from it across reloads", async ({ page }) => {
  const now = Math.floor(Date.now() / 1000);
  await installFakeCore(page, {
    open: [PROJECT],
    transcripts: [
      { id: "kept-1", modified: now - 60, size: 100, title: "raw one" },
      { id: "kept-2", modified: now - 120, size: 100, title: "raw two" },
    ],
  });
  await page.addInitScript(
    ({ project, storeKey }) => {
      if (localStorage.getItem(storeKey) !== null) return;
      localStorage.setItem("chord.mine", JSON.stringify({ [project]: ["kept-1", "kept-2"] }));
      localStorage.setItem("chord.names", JSON.stringify({ "kept-1": "Handed name", "kept-2": "Second name" }));
      localStorage.setItem("chord.tokens", JSON.stringify({ "kept-1": { token: "tok-handed", project } }));
    },
    { project: PROJECT, storeKey: SESSION_STORE_FILE },
  );
  await page.goto("/");
  await expect(page.getByTestId("past-session")).toHaveCount(2);
  await expect(page.getByTestId("past-session").first()).toContainText("Handed name");

  // Core store received the one-time handover.
  await expect
    .poll(() =>
      page.evaluate((key) => JSON.parse(localStorage.getItem(key) ?? "null"), SESSION_STORE_FILE),
    )
    .toMatchObject({
      mine: { [PROJECT]: ["kept-1", "kept-2"] },
      names: { "kept-1": "Handed name", "kept-2": "Second name" },
      tokens: { "kept-1": { token: "tok-handed", project: PROJECT } },
    });

  // Clearing legacy window keys and reloading restores rows and names from the core store.
  await page.evaluate(() => {
    for (const key of ["chord.mine", "chord.names", "chord.ownNames", "chord.placeholderNames", "chord.tokens"]) {
      localStorage.removeItem(key);
    }
  });
  await page.reload();
  await expect(page.getByTestId("past-session")).toHaveCount(2);
  await expect(page.getByTestId("past-session").first()).toContainText("Handed name");

  // Disowning a row persists to the core store and keeps it in Earlier after reload.
  await page.getByRole("button", { name: "Archive Second name" }).click({ force: true });
  await expect(page.getByTestId("past-session")).toHaveCount(1);
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
  await expect
    .poll(() =>
      page.evaluate(
        ({ key, project }) => JSON.parse(localStorage.getItem(key) ?? "null")?.mine?.[project],
        { key: SESSION_STORE_FILE, project: PROJECT },
      ),
    )
    .toEqual(["kept-1"]);

  await page.reload();
  await expect(page.getByTestId("past-session")).toHaveCount(1);
  await expect(page.getByTestId("past-session")).toContainText("Handed name");
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
});

test("keeps names learned during an answer burst visible across reload", async ({ page }) => {
  await withTwo(page);
  await expect(page.getByTestId("past-session")).toHaveCount(2);
  await page.evaluate((key) => {
    const data = JSON.parse(localStorage.getItem(key)!);
    const receive = (window as unknown as { __sessionStoreChanged: (event: { data: unknown }) => void }).__sessionStoreChanged;
    for (let i = 0; i < 30; i++) {
      data.revision = (data.revision ?? 0) + 1;
      data.names["fresh-1"] = `Learned title ${i}`;
      data.versions = { ...data.versions, "fresh-1": (data.versions?.["fresh-1"] ?? 0) + 1 };
      receive({ data: structuredClone(data) });
    }
    localStorage.setItem(key, JSON.stringify(data));
  }, SESSION_STORE_FILE);
  await expect(page.getByTestId("past-session").filter({ hasText: "Learned title 29" })).toBeVisible();
  await page.reload();
  await expect(page.getByTestId("past-session")).toHaveCount(2);
  await expect(page.getByTestId("past-session").filter({ hasText: "Learned title 29" })).toBeVisible();
});

for (const scheme of ["light", "dark"] as const) {
  test("a starter keeps its finished sessions separate from Earlier in " + scheme, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    const main = ["Polish the checkout flow", "Update shipping labels", "Review the catalogue", "Check tax rates", "Add express delivery", "Import gift cards"];
    const children = ["Check receipt links", "Review translations"];
    const now = Math.floor(Date.now() / 1000);
    await installFakeCore(page, {
      open: [PROJECT],
      transcripts: [...main, ...children].map((title, index) => ({
        id: "session-" + index, title, size: 100, modified: now - index * DAY,
      })),
    });
    await page.addInitScript(({ project, main, children }) => {
      localStorage.setItem("chord.mine", JSON.stringify({ [project]: [...main, ...children].map((_, i) => "session-" + i) }));
      localStorage.setItem("chord.tokens", JSON.stringify({ "session-0": { project, token: "lead" } }));
      localStorage.setItem("chord.started", JSON.stringify({
        lead: children.map((name, i) => ({
          id: "session-" + (main.length + i), project, left: "done", name, agent: "claude-code", account: null, worktree: null,
        })),
      }));
    }, { project: PROJECT, main, children });
    await page.goto("/");
    const fold = page.getByTestId("earlier-fold");
    const done = page.getByTestId("finished-fold");
    const shoot = async (state: string) => {
      if (process.env.CHORD_EARLIER_SHOTS)
        await page.screenshot({ animations: "disabled", path: `${process.env.CHORD_EARLIER_SHOTS}/desktop-${scheme}-${state}.png` });
    };
    await expect(fold).toHaveText("Earlier · 4");
    await expect(done).toHaveText("Done · 2");
    await expect(page.getByTestId("past-session")).toHaveCount(2);
    await page.evaluate(() => document.fonts.ready);
    await shoot("folded");
    await fold.click();
    await expect(page.getByTestId("past-session")).toHaveCount(6);
    await expect(page.getByTestId("finished-session")).toHaveCount(0);
    await done.click();
    await expect(page.getByTestId("finished-session")).toHaveText(children);
    await shoot("open");
  });
}

test("Go to finds a finished child by name and shows who started it", async ({ page }) => {
  await installFakeCore(page, {
    open: [PROJECT],
    transcripts: [
      { id: "lead", title: "Billing", modified: Math.floor(Date.now() / 1000), size: 12 },
      { id: "kid", title: "Verify invoices", modified: Math.floor(Date.now() / 1000), size: 12 },
    ],
  });
  await page.addInitScript(project => {
    localStorage.setItem("chord.mine", JSON.stringify({ [project]: ["lead", "kid"] }));
    localStorage.setItem("chord.tokens", JSON.stringify({ lead: { token: "lead-token", project } }));
    localStorage.setItem("chord.names", JSON.stringify({ lead: "Billing" }));
    localStorage.setItem("chord.started", JSON.stringify({
      "lead-token": [{ project, id: "kid", left: "done", agent: "claude-code", worktree: null, name: null }],
    }));
  }, PROJECT);
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();
  await page.keyboard.press(`${MOD}+P`);
  const result = page.getByTestId("palette-row").filter({ hasText: "Verify invoices" });
  await expect(page.getByTestId("palette-field")).toBeVisible();
  await expect(result).toHaveCount(0);
  await page.getByTestId("palette-field").fill("invoices");
  await expect(result).toContainText("Started by Billing");
  await result.click();
  await expect(page.getByTestId("palette")).toBeHidden();
});

test("a local manual reopen stays visible in remote history alongside the child record", async ({ page }) => {
  const host = "chord://lab";
  const project = host + PROJECT;
  await installFakeCore(page, {
    open: [project],
    transcripts: ["first", "fresh"].map(id => ({ id, title: id, modified: Math.floor(Date.now() / 1000), size: 12 })),
  });
  await page.addInitScript(({ file, host, project }) => {
    localStorage.setItem(file, JSON.stringify({
      desktop: { rows: { open: [] }, waiting: {}, remoteDetached: { [project]: { first: "kid" } } },
    }));
    localStorage.setItem(file + "@" + host, JSON.stringify({
      mine: { [project]: ["first", "fresh"] },
      tokens: { first: { project, token: "kid" }, fresh: { project, token: "kid" } },
      continuations: { fresh: { from: "first", back: null, took: "first" } },
      usageStarters: ["fresh"],
    }));
  }, { file: SESSION_STORE_FILE, host, project });
  await page.goto("/");
  await expect(page.getByTestId("past-session")).toHaveCount(1);
  await expect(page.getByTestId("past-session")).toContainText("first");
});
