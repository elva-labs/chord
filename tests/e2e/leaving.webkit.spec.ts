import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, installFakeCore, startNew } from "./fake";
import { listMachines } from "./machineFixtures";

/**
 * A row put away or stopped leaves a line in its place while the pointer or
 * the keyboard is in the list, with the way back on it.
 */

const killed = (page: Page) =>
  page.evaluate(() => (window as unknown as { __killed?: string[] }).__killed ?? []);

async function open(page: Page) {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.addInitScript(
    ({ project }) =>
      localStorage.setItem(
        "chord.open",
        JSON.stringify({
          open: ["on-screen", "second", "third"].map((id) => ({ project, id, agent: "claude-code", startIn: null, model: null })),
          active: "on-screen",
        }),
      ),
    { project: PROJECT },
  );
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await expect(page.getByTestId("session-row")).toHaveCount(3);
}

const running = (page: Page) => page.locator("[data-row^='session:']").filter({ has: page.locator(".dot:not(.dormant)") });
const line = (page: Page) => page.getByTestId("left-line");
const tops = (page: Page) =>
  page.locator("[data-row^='session:']").evaluateAll((rows) => rows.map((row) => Math.round(row.getBoundingClientRect().top)));

test("× leaves a line where the row stood, clear of the pointer, and Undo brings the row back", async ({ page }) => {
  await open(page);
  const before = await tops(page);
  const row = running(page);
  const id = await row.getAttribute("data-row");
  await row.hover();
  const x = (await row.getByTestId("close-session").boundingBox())!;
  // A double click on × puts one session away and nothing more.
  await page.mouse.dblclick(x.x + x.width / 2, x.y + x.height / 2);
  await expect(line(page)).toHaveCount(1);
  await expect(line(page)).toHaveText(/Moved to Earlier\s*Undo/);
  await expect.poll(() => tops(page)).toEqual(before);
  const undo = (await page.getByTestId("left-line-back").boundingBox())!;
  expect(undo.x + undo.width).toBeLessThan(x.x);
  await expect(page.getByTestId("earlier-fold")).toHaveCount(0);

  await page.getByTestId("left-line-back").dblclick();
  await expect(line(page)).toHaveCount(0);
  await expect(page.locator(`[data-row="${id}"]`).getByTestId("session-row")).toBeVisible();
  await expect.poll(() => tops(page)).toEqual(before);
  expect(await killed(page)).toEqual([]);
});

test("the line stays through a click on another row and goes when the pointer leaves", async ({ page }) => {
  await open(page);
  const row = running(page);
  const id = (await row.getAttribute("data-row"))!;
  await row.hover();
  await row.getByTestId("close-session").click();
  await expect(line(page)).toBeVisible();
  await page.locator(`[data-row^='session:']:not([data-row="${id}"])`).first().getByTestId("session-row").click();
  await expect(line(page)).toBeVisible();
  const pane = (await page.locator("[data-pane='sessions']").boundingBox())!;
  await page.mouse.move(pane.x + pane.width + 200, 400);
  await expect(line(page)).toHaveCount(0);
  await expect(page.getByTestId("earlier-fold")).toHaveText("Earlier · 1");
});

test("Stop session leaves a line whose Resume goes on with the same conversation", async ({ page }) => {
  await open(page);
  const spawned = () =>
    page.evaluate(() => (window as unknown as { __spawns: { session: string }[] }).__spawns.map((one) => one.session));
  await running(page).getByTestId("session-row").click({ button: "right" });
  const stop = page.getByTestId("session-menu-stop");
  await expect(stop).toHaveText("Stop session");
  await stop.click();
  await expect(line(page)).toHaveText(/Stopped\s*Resume/);
  await expect.poll(async () => (await killed(page)).length).toBe(1);
  await page.getByTestId("left-line-back").click();
  await expect(line(page)).toHaveCount(0);
  await expect.poll(spawned).toEqual(["on-screen", "on-screen"]);
  await expect(page.getByTestId("session-row")).toHaveCount(3);
});

/** Out of the sessions pane, over the pane beside it. */
async function pointerOut(page: Page) {
  const pane = (await page.locator("[data-pane='sessions']").boundingBox())!;
  await page.mouse.move(pane.x + pane.width + 200, 400);
}

test("Enter takes back at once what × or Stop session was clicked on, and the line still goes with the pointer", async ({ page }) => {
  await open(page);
  const row = running(page);
  const id = (await row.getAttribute("data-row"))!;
  const same = page.locator(`[data-row="${id}"]`).getByTestId("session-row");
  await row.hover();
  await row.getByTestId("close-session").click();
  await expect(line(page)).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(line(page)).toHaveCount(0);
  await expect(same).toBeVisible();

  await same.hover();
  await row.getByTestId("close-session").click();
  await expect(line(page)).toBeVisible();
  await pointerOut(page);
  await expect(line(page)).toHaveCount(0);
  await page.getByTestId("earlier-fold").click();
  await same.click();

  await same.click({ button: "right" });
  await page.getByTestId("session-menu-stop").click();
  await expect(line(page)).toHaveText(/Stopped\s*Resume/);
  await page.keyboard.press("Enter");
  await expect(line(page)).toHaveCount(0);
  await expect(page.getByTestId("session-row")).toHaveCount(3);
  await expect(running(page)).toHaveCount(1);

  await running(page).getByTestId("session-row").click({ button: "right" });
  await page.getByTestId("session-menu-stop").click();
  await expect(line(page)).toBeVisible();
  await pointerOut(page);
  await expect(line(page)).toHaveCount(0);
});

/** A session that started `names`, each at work, under one more session. */
async function starter(page: Page, names: string[]) {
  await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, agentsOn: false } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  for (const [at, name] of names.entries()) {
    const id = `d-${at}`;
    await page.evaluate(
      ({ project, id, name }) =>
        (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
          id, tool: "start", arguments: { project, prompt: name, name }, cwd: project, session: "session-1",
        }),
      { project: PROJECT, id, name },
    );
    const allow = page.getByTestId("conduct-allow");
    await expect
      .poll(async () => {
        if (await allow.isVisible()) await allow.click();
        return page.getByTestId("started-session").count();
      })
      .toBe(at + 1);
    await event(page, `session-${at + 2}`, "prompt");
  }
}

const event = (page: Page, sessionId: string, kind: string) =>
  page.evaluate(
    (event) => (window as unknown as { __sessionEvent: (event: unknown) => void }).__sessionEvent(event),
    { sessionId, kind },
  );

test("the line of a stopped starter keeps its place, its sessions under it until it goes", async ({ page }) => {
  await starter(page, ["Child one", "Child two"]);
  // Something was said to it, so there is a conversation to resume.
  await event(page, "session-1", "prompt");
  await event(page, "session-1", "stop");
  const lead = page.getByTestId("session-row").first();
  const top = (await lead.boundingBox())!.y;
  const kids = page.getByTestId("started-session");
  const childTops = () => kids.evaluateAll((rows) => rows.map((row) => Math.round(row.getBoundingClientRect().top)));
  const before = await childTops();
  await lead.click({ button: "right" });
  await page.getByTestId("session-menu-stop").click();
  await expect(line(page)).toHaveText(/Stopped\s*Resume/);
  expect(Math.abs((await line(page).boundingBox())!.y - top)).toBeLessThanOrEqual(1);
  await expect(page.getByTestId("session-row")).toHaveCount(0);
  await expect.poll(childTops).toEqual(before);
  expect(await killed(page)).toHaveLength(1);

  await pointerOut(page);
  await expect(line(page)).toHaveCount(0);
  await expect(page.getByTestId("session-row")).toHaveCount(2);
  await expect(kids).toHaveCount(0);
});

const stopFromMenu = async (page: Page, row: ReturnType<Page["locator"]>) => {
  await row.click({ button: "right" });
  await page.getByTestId("session-menu-stop").click();
};

test("a finished session under its stopped starter's line has no ×, and has it again once the starter is back", async ({ page }) => {
  await starter(page, ["Child one", "Child two"]);
  await event(page, "session-1", "prompt");
  await event(page, "session-1", "stop");
  await event(page, "session-2", "stop");
  const kid = page.locator("[data-row^='session:']").filter({ has: page.getByTestId("started-session") }).filter({ hasText: "Child one" });
  await kid.hover();
  await expect(kid.getByTestId("close-session")).toBeVisible();
  await stopFromMenu(page, page.getByTestId("session-row").first());
  await expect(line(page)).toHaveText(/Stopped\s*Resume/);
  await kid.hover();
  await expect(kid.getByTestId("close-session")).toHaveCount(0);
  await page.getByTestId("left-line-back").click();
  await expect(line(page)).toHaveCount(0);
  await kid.hover();
  await expect(kid.getByTestId("close-session")).toBeVisible();
});

test("the line of a session stopped under a stopped starter stays when the starter is resumed", async ({ page }) => {
  await starter(page, ["Child one", "Child two"]);
  for (const id of ["session-1", "session-2"]) {
    await event(page, id, "prompt");
    await event(page, id, "stop");
  }
  const rows = () => page.locator("[data-row^='session:']").evaluateAll((all) => all.map((row) => Math.round(row.getBoundingClientRect().top)));
  await stopFromMenu(page, page.getByTestId("session-row").first());
  await expect(line(page)).toHaveCount(1);
  await stopFromMenu(page, page.getByTestId("started-session").filter({ hasText: "Child one" }));
  await expect(line(page)).toHaveCount(2);
  const kidLine = await page.locator("[data-row^='session:']").filter({ has: line(page) }).last().getAttribute("data-row");
  const before = await rows();
  await line(page).first().getByTestId("left-line-back").click();
  await expect(line(page)).toHaveCount(1);
  await expect(page.locator(`[data-row="${kidLine}"]`).getByTestId("left-line")).toBeVisible();
  await expect.poll(rows).toEqual(before);
  await line(page).getByTestId("left-line-back").click();
  await expect(line(page)).toHaveCount(0);
  await expect(page.getByTestId("started-session")).toHaveCount(2);
});

test("a started session's line takes its row's place at once, off its starter's count", async ({ page }) => {
  await starter(page, ["Child one", "Child two"]);
  await event(page, "session-2", "stop");
  const kid = page.locator("[data-row^='session:']").filter({ has: page.getByTestId("started-session") }).filter({ hasText: "Child one" });
  await expect(page.getByTestId("orchestrator-summary")).toHaveText("1 running, 1 done");
  await kid.hover();
  await kid.getByTestId("close-session").evaluate((button: HTMLElement) => button.click());
  // No frame draws the old row and the line together.
  const drawn = await page.evaluate(
    () => new Promise<number>((done) => requestAnimationFrame(() => done(document.querySelectorAll("[data-testid='started-rail'] [data-row]").length))),
  );
  expect(drawn).toBe(2);
  await expect(line(page)).toHaveText(/Moved to Done\s*Undo/);
  await expect(page.getByTestId("orchestrator-summary")).toHaveText("1 running");
});

/** The conversation on screen. */
const composer = (page: Page) => page.locator("[data-testid='conversation'].active").getByTestId("composer-input");

test("words sent or typed while the stop is on its way come back on Resume", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await composer(page).fill("Hello");
  await composer(page).press("Enter");
  await page.evaluate(() => {
    const win = window as unknown as { __integrated: { stop: (id: string) => unknown }; __letStop: () => void };
    const stop = win.__integrated.stop.bind(win.__integrated);
    const held = new Promise<void>((done) => (win.__letStop = done));
    win.__integrated.stop = async (id: string) => {
      await held;
      return stop(id);
    };
  });
  const row = page.getByTestId("session-row");
  await row.click({ button: "right" });
  await page.getByTestId("session-menu-stop").click();
  await expect(page.getByTestId("session-stopping")).toHaveText("Stopping");
  await row.hover();
  await expect(page.getByTestId("close-session")).toHaveCount(0);
  await row.click({ button: "right" });
  await expect(page.getByTestId("session-menu-stop")).toBeDisabled();
  await page.keyboard.press("Escape");
  await composer(page).fill("Sent while stopping");
  await expect(page.getByTestId("send")).toBeDisabled();
  await composer(page).press("Enter");
  await expect(composer(page)).toHaveValue("Sent while stopping");
  await row.hover();
  await page.evaluate(() => (window as unknown as { __letStop: () => void }).__letStop());
  await expect(line(page)).toHaveText(/Stopped\s*Resume/);
  await page.getByTestId("left-line-back").click();
  await expect(composer(page)).toHaveValue(/Sent while stopping$/);
});

test("words left in a session on another machine come back when its row resumes it", async ({ page }) => {
  const project = "/home/ada/chord";
  const there = "chord://m-studio/Users/ada/chord";
  const identity = { remote: "github.com/elva-labs/chord" };
  const now = Date.now();
  await installFakeCore(page, {
    open: [project], keepIntegrated: true, keepWorkspace: true,
    projectIdentities: { [project]: { identity } }, settings: { integrated: ["claude-code"] },
  });
  await page.addInitScript(
    ({ there, now }) => {
      localStorage.setItem("fake.relay", JSON.stringify({
        relay: { state: "connected" },
        machines: [{ device: "d-studio", machine: "m-studio", name: "Studio", platform: "macos", state: "online", choosable: true, chordVersion: "1.0.0", lastSeen: Math.floor(now / 1000) }],
      }));
      (window as unknown as { __heldRows: unknown[] }).__heldRows = [{
        token: "t-relay", project: there, title: "Relay limits", harness: "claude-code", conversation: "conv-relay", harnessAccount: null,
        started: now - 3_600_000, lastTurn: now - 720_000, running: false, cwd: null, starter: null, run: null, model: null, mode: null,
        unread: false, terminal: false, waits: null, effort: null, profile: null, readsOnly: false,
      }];
    },
    { there, now },
  );
  await page.goto("/");
  await listMachines(page, [{ token: "t-relay", title: "Relay limits", harness: "claude-code", started: now - 3_600_000, lastTurn: now - 720_000, machineId: "m-studio", machine: "Studio", turn: "idle" }], identity);
  const row = page.getByTestId("elsewhere-row").filter({ hasText: "Relay limits" });
  await row.click();
  await expect(composer(page)).toBeEnabled();
  await composer(page).fill("half a thought");
  await row.click({ button: "right" });
  await page.getByTestId("session-menu-stop").click();
  await expect(page.locator("[data-testid='conversation'].active")).toHaveCount(0);
  // Its machine lists it without a run again.
  await page.evaluate(() => ((window as unknown as { __heldRows: { run: string | null }[] }).__heldRows[0].run = null));
  // The cursor stays on its row, so Enter resumes it.
  await page.keyboard.press("Enter");
  await expect(composer(page)).toHaveValue("half a thought");
});

test("the keyboard stays in the agent pane when the session written to goes", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await composer(page).fill("Hello");
  await composer(page).press("Enter");
  await page.evaluate(() => {
    const win = window as unknown as { __integrated: { stop: (id: string) => unknown }; __letStop: () => void };
    const stop = win.__integrated.stop.bind(win.__integrated);
    const held = new Promise<void>((done) => (win.__letStop = done));
    win.__integrated.stop = async (id: string) => {
      await held;
      return stop(id);
    };
  });
  await stopFromMenu(page, page.getByTestId("session-row"));
  await expect(page.getByTestId("session-stopping")).toBeVisible();
  await composer(page).click();
  await page.keyboard.type("half a");
  await page.evaluate(() => (window as unknown as { __letStop: () => void }).__letStop());
  await expect(page.getByTestId("agent-status")).toBeVisible();
  await expect(page.locator("[data-agent-rest]")).toBeFocused();
  // What is still being typed presses nothing.
  await page.keyboard.type(" thought");
  await expect(page.getByRole("dialog")).toHaveCount(0);
});
