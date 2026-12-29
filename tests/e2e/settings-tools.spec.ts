import { expect, test, type Page } from "@playwright/test";
import { PROJECT, SETTINGS_FILE, installFakeCore } from "./fake";

/**
 * The tools an agent reads and changes the workbench's own settings with.
 *
 * The core carries a call to the window as a request. A change is put to
 * the user, and made only if they allow it, with an undo offered after.
 * Here the request is pushed straight at the handler the app registered,
 * and the answers are read back off the fake.
 */

const AGENT = "section[data-pane='agent']";
const MOD = "ControlOrMeta";

interface Answer {
  id: string;
  content: string | null;
  error: string | null;
}

async function push(
  page: Page,
  request: { id: string; tool: string; arguments?: Record<string, unknown> },
) {
  await page.evaluate(
    ({ project, request }) =>
      (
        window as unknown as { __settingsRequest: (call: unknown) => void }
      ).__settingsRequest({
        id: request.id,
        tool: request.tool,
        arguments: request.arguments ?? {},
        cwd: project,
        session: null,
      }),
    { project: PROJECT, request },
  );
}

const answerTo = async (page: Page, id: string): Promise<Answer | null> =>
  (
    await page.evaluate(
      () =>
        (window as unknown as { __settingsAnswers?: Answer[] })
          .__settingsAnswers ?? [],
    )
  ).find((answer) => answer.id === id) ?? null;

const file = (page: Page) =>
  page.evaluate(
    (key) => JSON.parse(localStorage.getItem(key) ?? "null"),
    SETTINGS_FILE,
  );

test.beforeEach(async ({ page }) => {
  await installFakeCore(page, { settings: {} });
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();
});

test("reads the settings for the agent without asking the user", async ({
  page,
}) => {
  await push(page, { id: "r-1", tool: "settings" });
  await expect.poll(() => answerTo(page, "r-1")).not.toBeNull();
  const answer = (await answerTo(page, "r-1"))!;
  expect(answer.error).toBeNull();
  expect(answer.content).toContain("palette: teal");
  expect(answer.content).toContain("review: d");
  await expect(page.getByTestId("settings-ask")).toHaveCount(0);
});

test("puts a change to the user, makes it when allowed, and offers an undo", async ({
  page,
}) => {
  await push(page, {
    id: "c-1",
    tool: "settings_change",
    arguments: { palette: "amber", look: "terminal", reason: "The user asked for warmer colours." },
  });
  const ask = page.getByTestId("settings-ask");
  await expect(ask).toBeVisible();
  await expect(ask).toContainText("wants to change settings");
  await expect(page.getByTestId("settings-ask-reason")).toHaveText(
    "The user asked for warmer colours.",
  );
  const rows = page.getByTestId("settings-ask-change");
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toContainText("Look");
  await expect(rows.nth(0)).toContainText("Modern");
  await expect(rows.nth(0)).toContainText("Terminal");
  await expect(rows.nth(1)).toContainText("Palette");
  await expect(rows.nth(1)).toContainText("Amber");

  // Nothing has changed while the user decides, and the agent is waiting.
  await expect(page.locator("html")).not.toHaveAttribute("data-palette", /.+/);
  expect(await answerTo(page, "c-1")).toBeNull();

  // With no conversation on screen, the ask floats low in the agent pane's
  // middle, inside it.
  const box = (await ask.boundingBox())!;
  const pane = (await page.locator('section[data-pane="agent"]').boundingBox())!;
  expect(box.y + box.height).toBeLessThanOrEqual(pane.y + pane.height);
  expect(box.y + box.height).toBeGreaterThan(pane.y + pane.height - 80);
  expect(Math.abs(box.x + box.width / 2 - (pane.x + pane.width / 2))).toBeLessThan(2);
  expect(box.width).toBeGreaterThan(200);

  await page.getByTestId("settings-allow").click();
  await expect(ask).toHaveCount(0);
  await expect(page.locator("html")).toHaveAttribute("data-palette", "amber");
  await expect(page.locator("html")).not.toHaveAttribute("data-look", /.+/);
  await expect.poll(async () => (await file(page)).palette).toBe("amber");
  expect((await file(page)).look).toBe("terminal");
  await expect.poll(() => answerTo(page, "c-1")).not.toBeNull();
  const answer = (await answerTo(page, "c-1"))!;
  expect(answer.error).toBeNull();
  expect(answer.content).toMatch(/allowed the change/);

  // Undo puts back what the change moved, in the window and in the file.
  const undo = page.getByTestId("settings-undo");
  await expect(undo).toBeVisible();
  await expect(undo).toContainText("An agent changed the settings");
  await page.getByTestId("settings-undo-button").click();
  await expect(undo).toHaveCount(0);
  await expect(page.locator("html")).not.toHaveAttribute("data-palette", /.+/);
  await expect(page.locator("html")).toHaveAttribute("data-look", "modern");
  await expect.poll(async () => (await file(page)).palette).toBe("teal");
  expect((await file(page)).look).toBe("modern");
});

test("keeps an ask wider than the agent pane from its left edge, not over its neighbour", async ({
  page,
}) => {
  await push(page, {
    id: "c-3",
    tool: "settings_change",
    arguments: { appearance: "dark" },
  });
  const ask = page.getByTestId("settings-ask");
  await expect(ask).toBeVisible();
  // The agent pane stands away from the window's left edge, narrower than
  // the card.
  await page.addStyleTag({
    content: `section[data-pane='agent'] { max-width: 420px !important; margin-left: 300px !important; }
      div.over[data-card] { width: 600px !important; max-width: none !important; }`,
  });
  const pane = (await page.locator(AGENT).boundingBox())!;
  expect(pane.width).toBeLessThan(600);
  await expect
    .poll(async () => Math.round((await ask.boundingBox())!.x - pane.x))
    .toBe(24);
});

test("changes nothing when the user declines, and tells the agent", async ({
  page,
}) => {
  await push(page, {
    id: "c-2",
    tool: "settings_change",
    arguments: { appearance: "dark" },
  });
  const ask = page.getByTestId("settings-ask");
  await expect(ask.locator("[data-choice]")).toHaveText(["1Allow", "3Don't allow"]);
  await expect(page.getByTestId("settings-allow")).not.toHaveAttribute("aria-disabled", "true");
  await ask.locator(".what").click();
  await expect(ask).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(ask).not.toBeFocused();
  await expect(ask).toBeVisible();
  await ask.locator(".what").click();
  await expect(ask).toBeFocused();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Space");
  await page.keyboard.press("2");
  await expect(ask.getByTestId("choice-means")).toHaveText("There is no 2 here. Don't allow is 3.");
  await page.keyboard.press("3");
  await expect(ask).toHaveCount(0);
  // The keyboard goes back to the session.
  await expect.poll(() => page.evaluate(() => document.activeElement?.closest("[data-pane='agent']") != null)).toBe(true);
  await expect.poll(() => answerTo(page, "c-2")).not.toBeNull();
  expect((await answerTo(page, "c-2"))!.error).toBe(
    "The user declined the change. Nothing changed.",
  );
  await expect(page.locator("html")).not.toHaveAttribute("data-theme", /.+/);
  await expect(page.getByTestId("settings-undo")).toHaveCount(0);
  expect(await file(page)).not.toHaveProperty("appearance", "dark");
});

test("refuses a change that will not do without troubling the user", async ({
  page,
}) => {
  await push(page, {
    id: "c-3",
    tool: "settings_change",
    arguments: { hooks: { everywhere: false } },
  });
  await expect.poll(() => answerTo(page, "c-3")).not.toBeNull();
  expect((await answerTo(page, "c-3"))!.error).toMatch(/user's to change/);
  await push(page, {
    id: "c-4",
    tool: "settings_change",
    arguments: { keys: { review: "c" } },
  });
  await expect.poll(() => answerTo(page, "c-4")).not.toBeNull();
  expect((await answerTo(page, "c-4"))!.error).toMatch(/stays with the agent/);
  await expect(page.getByTestId("settings-ask")).toHaveCount(0);
});

test("a chord changed by an agent works at once", async ({ page }) => {
  await push(page, {
    id: "k-1",
    tool: "settings_change",
    arguments: { keys: { review: "g" } },
  });
  const rows = page.getByTestId("settings-ask-change");
  await expect(rows).toHaveCount(1);
  await expect(rows.first()).toContainText("Open or close the file viewer");
  await page.getByTestId("settings-allow").click();
  await expect.poll(async () => (await file(page)).keys.review).toEqual({
    key: "g",
    shift: false,
    alt: false,
  });

  await page.locator(AGENT).click();
  await page.keyboard.press(`${MOD}+g`);
  await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
  await page.keyboard.press("Escape");
  await page.keyboard.press(`${MOD}+d`);
  await expect(page.getByTestId("shell")).not.toHaveAttribute("data-mode", "reviewing");
});

test("asks one change at a time", async ({ page }) => {
  await push(page, { id: "q-1", tool: "settings_change", arguments: { palette: "rose" } });
  await push(page, { id: "q-2", tool: "settings_change", arguments: { palette: "mono" } });
  const row = page.getByTestId("settings-ask-change");
  await expect(row).toContainText("Rose");
  await page.getByTestId("settings-allow").click();
  // The second is read against the settings the first left.
  await expect(row).toContainText("Mono");
  await expect(row.locator(".from")).toHaveText("Rose");
  // The word offering the first one's undo waits while a question is up.
  await expect(page.getByTestId("settings-undo")).toHaveCount(0);
  await page.getByTestId("settings-decline").click();
  await expect(page.getByTestId("settings-undo")).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("data-palette", "rose");
  await expect.poll(() => answerTo(page, "q-2")).not.toBeNull();
  expect((await answerTo(page, "q-1"))!.error).toBeNull();
  expect((await answerTo(page, "q-2"))!.error).toMatch(/declined/);
});

test.describe("workflows", () => {
  const quick = {
    name: "Quick fix",
    orchestrator: { agent: "claude-code", model: "opus" },
    steps: [{ kind: "work", name: "Fix", models: [], parallel: 2 }],
  };

  test("are read with the settings, and a change is put to the user as what it makes of them", async ({
    page,
  }) => {
    await push(page, { id: "w-1", tool: "settings" });
    await expect.poll(() => answerTo(page, "w-1")).not.toBeNull();
    expect((await answerTo(page, "w-1"))!.content).toContain('"name": "Build and review"');

    await push(page, {
      id: "w-2",
      tool: "settings_change",
      arguments: { workflow: quick, reason: "For small fixes." },
    });
    const ask = page.getByTestId("settings-ask");
    await expect(ask).toBeVisible();
    const row = page.getByTestId("settings-ask-change");
    await expect(row).toHaveCount(1);
    await expect(row).toContainText("Workflow Quick fix");
    await expect(row).toContainText("Opus directs Fix (any model, 2 at once)");
    // Nothing is made while the user decides.
    expect((await file(page)).workflows).toBeUndefined();
    expect(await answerTo(page, "w-2")).toBeNull();

    await page.getByTestId("settings-allow").click();
    await expect.poll(async () => (await file(page)).workflows.list.map((w: { name: string }) => w.name)).toEqual([
      "Build and review",
      "Direct",
      "Quick fix",
    ]);
    await expect.poll(() => answerTo(page, "w-2")).not.toBeNull();
    expect((await answerTo(page, "w-2"))!.error).toBeNull();

  });

  test("one that will not do is refused without troubling the user", async ({ page }) => {
    await push(page, {
      id: "w-3",
      tool: "settings_change",
      arguments: { workflow: { ...quick, steps: [] } },
    });
    await expect.poll(() => answerTo(page, "w-3")).not.toBeNull();
    expect((await answerTo(page, "w-3"))!.error).toContain("at least one step");
    await expect(page.getByTestId("settings-ask")).toHaveCount(0);
  });
});

test.describe("a harness manifest", () => {
  const KESTREL = {
    id: "kestrel",
    product: "Kestrel Code",
    binary: "kestrel",
    docs: "https://kestrel.example/docs",
    terminal: { new: [], resume: ["--resume", "{session}"] },
    conversation: { protocol: "acp", args: ["acp"] },
  };
  /** Kestrel with every key it might have, longer than the file's box. */
  const LONG = {
    ...KESTREL,
    version: ["--version"],
    oldest: "0.9.0",
    efforts: ["low", "medium", "high"],
    install: "npm install -g kestrel",
    terminal: {
      new: [],
      resume: ["--resume", "{session}"],
      model: ["--model", "{model}"],
      effort: ["--effort", "{effort}"],
      mode: ["--approval", "{mode}"],
      prompt: ["--prompt", "{prompt}"],
    },
    conversation: { protocol: "acp", args: ["acp"], busy: "steers", compact: "/compact" },
  };

  const manifestCalls = (page: Page, name: "__manifestWrites" | "__manifestUndos") =>
    page.evaluate((name) => (window as unknown as Record<string, unknown[] | undefined>)[name] ?? [], name);

  test("is shown with the commands above the whole file, written off when allowed, and taken back", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 800, height: 900 });
    await push(page, {
      id: "h-1",
      tool: "harness_save",
      arguments: { manifest: LONG, reason: "You asked for Kestrel as a harness." },
    });
    const ask = page.getByTestId("settings-ask");
    await expect(ask).toBeVisible();
    await expect(ask).toContainText("wants to add a harness");
    await expect(page.getByTestId("settings-ask-harness-file")).toHaveText("~/.chord/harnesses/kestrel.toml");
    const runs = page.getByTestId("settings-ask-harness-runs");
    await expect(runs).toContainText("kestrel acp");
    await expect(runs).toContainText("kestrel --resume {session}");
    const text = page.getByTestId("settings-ask-harness-text");
    await expect(text).toContainText('id = "kestrel"');
    await expect(page.getByTestId("settings-ask-harness-off")).toContainText("written switched off");

    // The commands sit above the file, and the card stays inside the window.
    const runsBox = (await runs.boundingBox())!;
    const textBox = (await text.boundingBox())!;
    expect(runsBox.y + runsBox.height).toBeLessThanOrEqual(textBox.y);
    const box = (await ask.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(800);
    expect(box.y).toBeGreaterThanOrEqual(0);
    expect(box.y + box.height).toBeLessThanOrEqual(900);
    // The whole file is there, scrolling inside its box when it runs long.
    const fits = await text.evaluate((node) => ({
      scrolls: node.scrollHeight > node.clientHeight,
      height: node.getBoundingClientRect().height,
      most: parseFloat(getComputedStyle(node).maxHeight),
    }));
    expect(fits.scrolls).toBe(true);
    expect(fits.height).toBeLessThanOrEqual(fits.most);

    expect(await manifestCalls(page, "__manifestWrites")).toEqual([]);
    await page.getByTestId("settings-allow").click();
    await expect(ask).toHaveCount(0);
    await expect.poll(() => answerTo(page, "h-1")).not.toBeNull();
    expect((await answerTo(page, "h-1"))!.content).toContain("kestrel.toml is written, and off.");
    expect(await manifestCalls(page, "__manifestWrites")).toHaveLength(1);

    const undo = page.getByTestId("settings-undo");
    await expect(undo).toContainText("An agent added the harness Kestrel Code");
    await page.getByTestId("settings-undo-button").click();
    await expect(undo).toHaveCount(0);
    await expect.poll(() => manifestCalls(page, "__manifestUndos")).toHaveLength(1);
    const [written] = (await manifestCalls(page, "__manifestWrites")) as { hash: string }[];
    expect(await manifestCalls(page, "__manifestUndos")).toEqual([
      { file: "kestrel.toml", hash: written.hash, previous: null },
    ]);
  });

  test("changed shows the command it moves as it was and as it will be", async ({ page }) => {
    const before = { ...KESTREL, terminal: { ...KESTREL.terminal, mode: ["--approval", "{mode}"], model: ["--model", "{model}"] } };
    await page.evaluate((before) => {
      const w = window as unknown as {
        __manifests: unknown[];
        __manifestTexts: Record<string, string>;
        __manifestFields: Record<string, unknown>;
      };
      w.__manifests = [{ file: "kestrel.toml", id: "kestrel", on: true, changed: false, hash: "h-old" }];
      w.__manifestTexts = { "kestrel.toml": 'id = "kestrel"\n' };
      w.__manifestFields = { "kestrel.toml": before };
    }, before);
    await push(page, {
      id: "h-2",
      tool: "harness_save",
      arguments: {
        manifest: {
          ...KESTREL,
          terminal: { new: [], resume: ["--continue", "{session}"], mode: ["--mode", "{mode}"], model: ["--model", "{model}"] },
        },
        replaces: "kestrel.toml",
      },
    });
    const ask = page.getByTestId("settings-ask");
    await expect(ask).toContainText("wants to change a harness");
    const was = page.getByTestId("settings-ask-harness-was");
    await expect(was.first()).toHaveText(/kestrel --resume \{session\}/);
    expect(await was.first().evaluate((node) => getComputedStyle(node).textDecorationLine)).toBe("line-through");
    const runs = page.getByTestId("settings-ask-harness-runs");
    await expect(runs).toContainText("kestrel --continue {session}");
    // Past the three start commands, the band lists only what the change moves.
    await expect(runs.locator("dt")).toHaveText(["In Chord", "In a terminal", "Resume", "Mode"]);
    await expect(was.nth(1)).toHaveText(/--approval \{mode\}/);
    await expect(runs).toContainText("--mode {mode}");
    await expect(page.getByTestId("settings-ask-harness-off")).toContainText("A changed file goes off");
    await page.getByTestId("settings-allow").click();
    await expect.poll(() => answerTo(page, "h-2")).not.toBeNull();
    expect((await manifestCalls(page, "__manifestWrites"))[0]).toMatchObject({ previous: "h-old" });
    await page.getByTestId("settings-undo-button").click();
    await expect.poll(() => manifestCalls(page, "__manifestUndos")).toHaveLength(1);
    const [written] = (await manifestCalls(page, "__manifestWrites")) as { hash: string }[];
    expect(await manifestCalls(page, "__manifestUndos")).toEqual([
      { file: "kestrel.toml", hash: written.hash, previous: 'id = "kestrel"\n' },
    ]);
  });

  test("asked to be turned on, or over a file the call does not name, is refused without a dialog", async ({
    page,
  }) => {
    await push(page, { id: "h-3", tool: "harness_save", arguments: { manifest: KESTREL, on: true } });
    await expect.poll(() => answerTo(page, "h-3")).not.toBeNull();
    expect((await answerTo(page, "h-3"))!.error).toMatch(/Turning a harness on is the user's own step/);
    await page.evaluate(() => {
      (window as unknown as { __manifests: unknown[] }).__manifests = [{ file: "kestrel.toml", on: false }];
    });
    await push(page, { id: "h-4", tool: "harness_save", arguments: { manifest: KESTREL } });
    await expect.poll(() => answerTo(page, "h-4")).not.toBeNull();
    expect((await answerTo(page, "h-4"))!.error).toMatch(/already in .* Name it in replaces/);
    await expect(page.getByTestId("settings-ask")).toHaveCount(0);
    expect(await manifestCalls(page, "__manifestWrites")).toEqual([]);
  });
});
