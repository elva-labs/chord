import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, asLinux, installFakeCore, startNew, openEarlier } from "./fake";

// The rail into a starter's Done row, and from that row into the finished
// sessions under it. The first integrated session's token is
// integrated-session-1.

const SESSIONS = "section[data-pane='sessions']";
const LEAD = "integrated-session-1";

async function seed(page: Page, finished: Record<string, string[]>, past: string[] = [], look = "modern") {
  const titles = [...past, ...Object.values(finished).flat()];
  const now = Math.floor(Date.now() / 1000);
  await installFakeCore(page, {
    open: [PROJECT],
    settings: { integrated: ["claude-code"], look },
    transcripts: titles.map((title, index) => ({ id: title, title, size: 100, modified: now - index * 60 })),
  });
  await page.addInitScript(({ project, finished, past, titles }) => {
    localStorage.setItem("chord.mine", JSON.stringify({ [project]: titles }));
    localStorage.setItem("chord.tokens", JSON.stringify(Object.fromEntries(past.map((id) => [id, { project, token: id }]))));
    localStorage.setItem("chord.started", JSON.stringify(Object.fromEntries(Object.entries(finished).map(
      ([token, ids]) => [token, ids.map((id) => ({ id, project, left: "done", name: id, agent: "claude-code", account: null, worktree: null }))],
    ))));
  }, { project: PROJECT, finished, past, titles });
  await page.goto("/");
}

async function lead(page: Page) {
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const input = page.locator("[data-testid='conversation'].active").getByTestId("composer-input");
  await expect(input).toBeEnabled();
  await input.fill("Build it");
  await input.press("Enter");
  await page.evaluate(() => (window as unknown as { __integrated: { startTurn(h: string): void } }).__integrated.startTurn("int-1"));
}

async function start(page: Page, name: string, count: number) {
  await page.evaluate(({ project, session, name }) =>
    (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
      id: `c-${name}`, tool: "start", arguments: { project, prompt: name, name }, cwd: project, session,
    }), { project: PROJECT, session: LEAD, name });
  await expect(page.getByTestId("started-session")).toHaveCount(count);
}

async function subagent(page: Page, handle: string, about: string) {
  // The pane holds its rows still under the pointer.
  await page.mouse.move(900, 500);
  await page.evaluate(({ handle, about }) => {
    const f = (window as unknown as { __integrated: Record<string, (...args: unknown[]) => unknown> }).__integrated;
    f.startTurn(handle);
    const call = f.startTool(handle, "Agent", { description: about, subagent_type: "Explore", prompt: "go" }, { kind: "agent" });
    f.task(handle, call, { background: false });
  }, { handle, about });
  await expect(page.getByTestId("subagent-row").filter({ hasText: about })).toBeVisible();
}

/** Once no row is coming in, going or moving. */
async function still(page: Page) {
  await page.mouse.move(900, 500);
  await expect.poll(() => page.locator(SESSIONS).evaluate((pane) =>
    pane.getAnimations({ subtree: true }).filter((a) => a.effect?.getTiming().iterations !== Infinity).length)).toBe(0);
}

const box = async (it: Locator) => (await it.boundingBox())!;

/** The dot, the Done row and the rails hold their places against each other. */
async function joined(page: Page, owner: Locator) {
  await still(page);
  const fold = page.getByTestId("finished-fold");
  const dot = await box(owner.locator(".dot").first());
  const rail = await box(fold.locator(".rail-in"));
  const row = await box(fold);
  const axis = dot.x + dot.width / 2;
  expect(rail.x + 0.5).toBeCloseTo(axis, 0);
  expect(rail.y + rail.height).toBeCloseTo(row.y + row.height / 2, 0);

  // Nothing is missing between the dot and the corner: the rail pieces on
  // the dot's column cover the whole way down.
  const gap = await page.locator(SESSIONS).evaluate((pane, { axis, from, to }) => {
    const pieces: [number, number][] = [];
    for (const el of pane.querySelectorAll<HTMLElement>(".rail-in, .rail-on, .rail-pass, .rail-through")) {
      const r = el.getBoundingClientRect();
      // A corner that shares its column with a line going on draws none of
      // it, and any other is straight only down to where it turns.
      if (getComputedStyle(el).clipPath !== "none") continue;
      const turns = parseFloat(getComputedStyle(el).borderBottomLeftRadius);
      if (r.height > 0 && getComputedStyle(el).visibility === "visible" && Math.abs(r.x + 0.5 - axis) < 1)
        pieces.push([r.top, r.bottom - turns]);
    }
    for (const el of pane.querySelectorAll<HTMLElement>(".session")) {
      const after = getComputedStyle(el, "::after");
      if (after.content === "none" || after.display === "none") continue;
      const r = el.getBoundingClientRect();
      pieces.push([r.top + parseFloat(after.top), r.bottom]);
    }
    let reached = from;
    for (const [top, bottom] of pieces.sort((a, b) => a[0] - b[0])) if (top <= reached + 0.75) reached = Math.max(reached, bottom);
    return to - reached;
  }, { axis, from: dot.y + dot.height, to: row.y + row.height / 2 - (await radius(fold.locator(".rail-in"))) });
  expect(gap).toBeLessThanOrEqual(0.5);
  await unbroken(page);
}

const radius = (rail: Locator) => rail.evaluate((el) => parseFloat(getComputedStyle(el).borderBottomLeftRadius));

/** Every line that goes on past a row is one straight line: it runs from
    where that row's corner starts, and another piece takes it up below. */
async function unbroken(page: Page) {
  const breaks = await page.locator(SESSIONS).evaluate((pane) => {
    const all = [...pane.querySelectorAll<HTMLElement>(".rail-in, .rail-on, .rail-pass")]
      .filter((el) => getComputedStyle(el).visibility === "visible")
      .map((el) => ({ el, box: el.getBoundingClientRect() }));
    return all.filter((on) => on.el.matches(".rail-on")).flatMap(({ el, box }) => {
      const corner = el.parentElement!.querySelector(":scope > .rail-in")!.getBoundingClientRect();
      const above = box.top <= corner.top + 0.5;
      const below = all.some((other) => other.el !== el && Math.abs(other.box.x - box.x) < 1 &&
        other.box.top <= box.bottom + 0.5 && other.box.bottom > box.bottom);
      return above && below ? [] : [{ line: el.parentElement!.textContent!.trim(), above, below }];
    });
  });
  expect(breaks).toEqual([]);

  // No two pieces paint the same stretch, which a see-through colour shows.
  const doubled = await page.locator(SESSIONS).evaluate((pane) => {
    const straight = [...pane.querySelectorAll<HTMLElement>(".rail-in, .rail-on, .rail-pass")]
      .filter((el) => getComputedStyle(el).visibility === "visible" && getComputedStyle(el).clipPath === "none")
      .map((el) => {
        const r = el.getBoundingClientRect();
        const turns = parseFloat(getComputedStyle(el).borderBottomLeftRadius);
        return { x: r.x, top: r.top, end: r.bottom - turns, line: el.parentElement!.textContent!.trim() };
      });
    return straight.flatMap((one, index) => straight.slice(index + 1)
      .filter((two) => Math.abs(one.x - two.x) < 1 && Math.min(one.end, two.end) - Math.max(one.top, two.top) > 0.5)
      .map((two) => [one.line, two.line]));
  });
  expect(doubled).toEqual([]);
}

/** The keyboard's bar on a Done row or a finished one stands where it does
    on the session's row, left of every rail. */
async function barred(page: Page, row: Locator) {
  await expect(row).toHaveClass(/cursor/);
  const left = await row.evaluate((el) => el.getBoundingClientRect().x + parseFloat(getComputedStyle(el, "::before").left));
  expect(left).toBeCloseTo((await box(session(page).locator(".."))).x + 3, 0);
}

/** The Done row's chevron and words stand in a started session's columns,
    and the finished ones hang one step further in. */
async function columns(page: Page, kid: Locator | null) {
  const fold = page.getByTestId("finished-fold");
  const chev = await box(fold.locator(".chev"));
  const words = await box(fold.locator(".fold-text"));
  if (kid !== null) {
    const dot = await box(kid.locator(".dot"));
    expect(chev.x + chev.width / 2).toBeCloseTo(dot.x + dot.width / 2, 0);
    expect(words.x).toBeCloseTo((await box(kid.locator(".label"))).x, 0);
  }
  const children = page.getByTestId("finished-session");
  const count = await children.count();
  for (let index = 0; index < count; index++) {
    const child = children.nth(index);
    const rail = await box(child.locator(".rail-in"));
    const dot = await box(child.locator(".dot"));
    const row = await box(child);
    expect(rail.x + 0.5).toBeCloseTo(chev.x + chev.width / 2, 0);
    expect(rail.y + rail.height).toBeCloseTo(row.y + row.height / 2, 0);
    expect(dot.y + dot.height / 2).toBeCloseTo(row.y + row.height / 2, 0);
    expect(rail.x + rail.width).toBeLessThan(dot.x);
    await expect(child.locator(".rail-on")).toHaveCount(index < count - 1 ? 1 : 0);
  }
}

const session = (page: Page) => page.getByTestId("session-row").first();
const kids = (page: Page) => page.getByTestId("started-session");

for (const scheme of ["light", "dark"] as const) {
  test.describe(`the rail into Done, ${scheme}`, () => {
    test.use({ colorScheme: scheme, deviceScaleFactor: 2 });

    const shoot = async (page: Page, name: string) => {
      const dir = process.env.CHORD_DONE_SHOTS;
      if (!dir) return;
      await still(page);
      const pane = await box(page.locator(SESSIONS));
      const bottom = await page.locator(SESSIONS).evaluate((el) =>
        Math.max(...[...el.querySelectorAll(".row, .fold.tail")].map((row) => row.getBoundingClientRect().bottom)));
      await page.screenshot({ path: `${dir}/${scheme}-${name}.png`, animations: "disabled",
        clip: { x: pane.x, y: pane.y, width: pane.width, height: bottom - pane.y + 8 } });
    };

    test("only finished ones", async ({ page }) => {
      await seed(page, { [LEAD]: ["Images in messages", "Review images in messages", "Contract tests"] });
      await lead(page);
      await joined(page, session(page));
      await shoot(page, "1-only-finished");
      await page.getByTestId("finished-fold").click();
      await joined(page, session(page));
      await columns(page, null);
      await shoot(page, "2-only-finished-open");
    });

    test("running and finished ones, with subagents, and collapsed", async ({ page }) => {
      await seed(page, { [LEAD]: ["Images in messages", "Contract tests"] });
      await lead(page);
      await start(page, "Typing stays quick", 1);
      await start(page, "Review the fix", 2);
      await joined(page, session(page));
      await columns(page, kids(page).first());
      await shoot(page, "3-running-and-finished");
      await page.getByTestId("finished-fold").click();
      await joined(page, session(page));
      await columns(page, kids(page).first());
      await shoot(page, "4-running-and-finished-open");
      await page.getByTestId("finished-fold").click();
      await page.getByTestId("finished-fold").click();
      await barred(page, page.getByTestId("finished-fold"));
      await shoot(page, "12-cursor-on-done");
      await page.keyboard.press("ArrowDown");
      await barred(page, page.getByTestId("finished-session").first());
      await shoot(page, "13-cursor-on-finished");
      // A line colour that is see-through, as over a tinted background.
      await page.addStyleTag({ content: "* { --rule-strong: rgb(255 0 0 / 0.4) !important; }" });
      await shoot(page, "14-see-through-line");
      await page.getByTestId("finished-fold").click();

      await subagent(page, "int-1", "Read the old plan");
      await joined(page, session(page));
      await shoot(page, "5-own-subagents-and-running");
      await subagent(page, "int-3", "Find the cache");
      await subagent(page, "int-1", "Read the new plan");
      await joined(page, session(page));
      await shoot(page, "6-last-kid-has-subagents");

      await page.getByTestId("collapse-started").click();
      await expect(kids(page)).toHaveCount(0);
      await joined(page, session(page));
      await shoot(page, "7-collapsed-with-subagents");
    });

    test("subagents and finished ones, then the narrow and folded pane", async ({ page }) => {
      await page.addInitScript(() => Object.defineProperty(Navigator.prototype, "platform", { get: () => "MacIntel" }));
      await seed(page, { [LEAD]: ["Images in messages", "Contract tests"] });
      await lead(page);
      await subagent(page, "int-1", "Read the old plan");
      await joined(page, session(page));
      await shoot(page, "8-subagents-only");
      await start(page, "Typing stays quick", 1);
      await page.keyboard.press("Meta+b");
      await still(page);
      // The start of the count and of the started session's name show, and
      // the rail leads on to the count.
      const column = await box(page.locator(SESSIONS));
      for (const text of [page.getByTestId("finished-fold").locator(".fold-text"), kids(page).first().locator(".label")]) {
        await expect(text).toBeVisible();
        expect((await box(text)).x).toBeLessThan(column.x + column.width - 15);
      }
      await expect(kids(page).first().locator("..").locator(".rail-on")).toBeVisible();
      await expect(page.getByTestId("subagent-about")).toBeHidden();
      await shoot(page, "9-folded-pane");
    });

    test("finished ones are out of sight in the narrowest folded pane", async ({ page }) => {
      await asLinux(page);
      await seed(page, { [LEAD]: ["Contract tests"] });
      await lead(page);
      await start(page, "Typing stays quick", 1);
      await page.keyboard.press("Control+b");
      await still(page);
      await expect(page.getByTestId("finished-fold")).toBeHidden();
      // Nothing leads on from the last started session to the hidden row.
      await expect(kids(page).first().locator("..").locator(".rail-on")).toBeHidden();
    });

    test("in a narrow window with the terminal look", async ({ page }) => {
      await page.setViewportSize({ width: 800, height: 800 });
      await seed(page, { [LEAD]: ["Images in messages, sent from a phone to a computer that sleeps", "Contract tests"] }, [], "terminal");
      await lead(page);
      await start(page, "Typing stays quick", 1);
      await page.getByTestId("finished-fold").click();
      await joined(page, session(page));
      await columns(page, kids(page).first());
      await shoot(page, "11-narrow-terminal");
    });

    test("a collapsed session and a past one", async ({ page }) => {
      await seed(page, { [LEAD]: ["Contract tests"], old: ["Review images"] }, ["old"]);
      await lead(page);
      await start(page, "Typing stays quick", 1);
      await page.getByTestId("collapse-started").click();
      await expect(kids(page)).toHaveCount(0);
      await still(page);
      await openEarlier(page);
      const owners = [session(page), page.getByTestId("past-session")];
      for (const [index, owner] of owners.entries()) {
        const dot = await box(owner.locator(".dot").first());
        const fold = page.getByTestId("finished-fold").nth(index);
        const rail = await box(fold.locator(".rail-in"));
        expect(rail.x + 0.5).toBeCloseTo(dot.x + dot.width / 2, 0);
        const from = await owner.locator("..").evaluate((el) => el.getBoundingClientRect().top + parseFloat(getComputedStyle(el, "::after").top));
        expect(from).toBeCloseTo(dot.y + dot.height, 0);
        expect(rail.y).toBeCloseTo((await box(owner.locator(".."))).y + (await box(owner.locator(".."))).height, 0);
      }
      await shoot(page, "10-collapsed-and-past");
    });
  });
}

test("a project keeps Earlier and Done open and the arrows walk their levels", async ({ page }) => {
  await seed(page, { [LEAD]: ["Finished check"] }, ["First", "Second", "Third", "Fourth"]);
  await lead(page);
  const done = page.getByTestId("finished-fold");
  const earlier = page.getByTestId("earlier-fold");
  await done.click();
  await earlier.click();
  const fold = page.getByTestId("project-fold");
  await fold.click();
  await expect(page.getByTestId("project-summary")).toHaveText("");
  await expect(done).toHaveCount(0);
  await expect(earlier).toHaveCount(0);
  await page.keyboard.press("ArrowRight");
  await expect(done).toHaveAttribute("aria-expanded", "true");
  await expect(earlier).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect(done).toHaveClass(/cursor/);
  await page.keyboard.press("ArrowRight");
  await expect(page.getByTestId("finished-session")).toHaveClass(/cursor/);
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await expect(done).toHaveAttribute("aria-expanded", "false");
});
