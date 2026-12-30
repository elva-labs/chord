import { expect, test, type Locator, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, asLinux, installFakeCore } from "./fake";

/**
 * Looking moves nothing in the sessions list: opening a session, a past one
 * or a project leaves every row and every fold where it is. Work moves a
 * session up inside its project, once the pointer has left the list.
 */

const TIDE = "/home/ada/dev/tide-api";
const FIELD = "/home/ada/dev/field-notes";
const HOUR = 3600;
const DAY = 24 * HOUR;

const pane = (page: Page) => page.locator("section[data-pane='sessions']");
const head = (page: Page, path: string) => page.locator(`[data-row="project:${path}"]`);
const section = (page: Page, path: string) => page.getByTestId("project-section").filter({ has: head(page, path) });
const row = (page: Page, name: string) => pane(page).locator("[data-row^='session:'], [data-row^='past:']").filter({ hasText: name });
const leaveList = (page: Page) => page.mouse.move(1000, 400);

const event = (page: Page, sessionId: string, kind: string) =>
  page.evaluate(event => (window as unknown as { __sessionEvent: (event: unknown) => void }).__sessionEvent(event), { sessionId, kind });

/** Two rows left open in each of the first two projects, two past sessions
    under each, and a third project with only past ones. The second project
    may have more rows left open, with `folded` of its sessions in Earlier. */
async function open(page: Page, tideRows = 2, folded = 2) {
  const now = Math.floor(Date.now() / 1000);
  const one = (id: string, title: string, age: number) => ({ id, title, modified: now - age, size: 100 });
  const here = [
    one("map-1", "Split the settings page", 60), one("map-2", "Trim the test run", 2 * HOUR),
    one("map-3", "Draw the harbor chart", 3 * DAY), one("map-4", "Read the tide tables", 5 * DAY),
  ];
  const past = {
    [TIDE]: [
      one("tide-1", "Change the port of the API", HOUR), one("tide-2", "Cache the forecast", 5 * HOUR),
      one("tide-3", "Name the stations", 2 * DAY), one("tide-4", "Drop the old endpoint", 6 * DAY),
      ...(tideRows > 4 ? [one("tide-5", "Log the wind", 7 * DAY), one("tide-6", "Plot the swell", 8 * DAY)] : []),
    ],
    [FIELD]: [one("field-1", "Sort the notes by day", DAY), one("field-2", "Import the photographs", 4 * DAY)],
  };
  await installFakeCore(page, {
    open: [PROJECT, TIDE, FIELD],
    settings: NO_WORKFLOW,
    transcripts: here,
    used: { [PROJECT]: 60_000, [TIDE]: HOUR * 1000, [FIELD]: DAY * 1000 },
  });
  await page.addInitScript(
    ({ PROJECT, TIDE, FIELD, past, tideRows }) => {
      localStorage.setItem("fake.past", JSON.stringify(past));
      if (localStorage.getItem("chord.open") !== null) return;
      const ids = (prefix: string, n: number) => Array.from({ length: n }, (_, i) => `${prefix}-${i + 1}`);
      localStorage.setItem("chord.mine", JSON.stringify({ [PROJECT]: ids("map", 4), [TIDE]: ids("tide", 6), [FIELD]: ids("field", 2) }));
      localStorage.setItem("chord.open", JSON.stringify({
        open: [[PROJECT, "map-1"], [PROJECT, "map-2"], ...ids("tide", tideRows).map(id => [TIDE, id])]
          .map(([project, id]) => ({ project, id, agent: "claude-code", startIn: null, model: null })),
        active: "map-1",
      }));
    },
    { PROJECT, TIDE, FIELD, past, tideRows },
  );
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await expect(section(page, PROJECT).getByTestId("earlier-fold")).toHaveText("Earlier · 2");
  await expect(section(page, TIDE).getByTestId("earlier-fold")).toHaveText(`Earlier · ${folded}`);
  await expect(section(page, FIELD).getByTestId("earlier-fold")).toHaveText("Earlier · 2");
}

/** Where every name in the list stands, once nothing in it is moving. */
async function places(page: Page) {
  await expect.poll(() => pane(page).evaluate(el => el.getAnimations({ subtree: true })
    .filter(motion => motion.playState === "running" && motion.effect?.getTiming().iterations !== Infinity).length)).toBe(0);
  return pane(page).locator(".tree [data-row]").evaluateAll(rows => rows.map(row => [
    row.querySelector(".label, .name, .fold-text")?.textContent?.trim(),
    Math.round(row.getBoundingClientRect().y * 2) / 2,
  ]));
}

test("opening sessions, past sessions and projects moves nothing", async ({ page }) => {
  await open(page);
  for (const path of [PROJECT, TIDE, FIELD]) await section(page, path).getByTestId("earlier-fold").click();
  await leaveList(page);
  const before = await places(page);
  const picks = [
    ["Change the port", TIDE], ["Cache the forecast", TIDE], ["Drop the old endpoint", TIDE],
    ["Import the photographs", FIELD], ["Read the tide", PROJECT], ["Split the settings", PROJECT],
  ];
  for (const [name, project] of picks) {
    await row(page, name).locator(".label").click();
    await expect(row(page, name)).toHaveClass(/\bon\b/);
    await expect(pane(page).locator(".session.on")).toHaveCount(1);
    await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
    expect(await places(page), `after ${name}`).toEqual(before);
    // Its project is in front, with no mark while the row is in sight.
    await expect(section(page, project).locator(".project")).toHaveClass(/\bon\b/);
    await expect(pane(page).locator(".marked")).toHaveCount(0);
    await leaveList(page);
    expect(await places(page), `away from ${name}`).toEqual(before);
  }
  await head(page, TIDE).locator(".name").click();
  await expect(head(page, TIDE)).toHaveClass(/\bmarked\b/);
  await leaveList(page);
  expect(await places(page)).toEqual(before);
});

test("the keyboard opens rows without moving them", async ({ page }) => {
  await open(page);
  const before = await places(page);
  await pane(page).getByTestId("sessions-nav").focus();
  const cursor = pane(page).locator(".cursor");
  for (let step = 0; step < 20 && !(await cursor.textContent())?.includes("Cache the forecast"); step += 1)
    await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(row(page, "Cache the forecast")).toHaveClass(/\bon\b/);
  expect(await places(page)).toEqual(before);
});

test("work moves a session up inside its project once the pointer has left", async ({ page }) => {
  await open(page);
  await section(page, TIDE).getByTestId("earlier-fold").click();
  await row(page, "Name the stations").locator(".label").click();
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  const before = await places(page);
  const heads = () => pane(page).locator("[data-row^='project:'] .name").allTextContents();
  const order = await heads();
  await page.evaluate(() => (window as unknown as { __sessionEvent: (event: unknown) => void })
    .__sessionEvent({ sessionId: "tide-3", kind: "prompt" }));
  await expect(row(page, "Name the stations").locator(".dot.working")).toHaveCount(1);
  expect((await places(page)).map(([name]) => name)).toEqual(before.map(([name]) => name));
  await leaveList(page);
  await expect(section(page, TIDE).locator("[data-row^='session:'] .label").first()).toHaveText("Name the stations");
  await expect(section(page, TIDE).getByTestId("earlier-fold")).toHaveText("Earlier · 1");
  expect(await heads()).toEqual(order);
});

test("a session picked behind a fold marks its project, and Earlier stays as it was left", async ({ page }) => {
  await open(page);
  const before = await places(page);
  await page.keyboard.press("ControlOrMeta+p");
  await page.getByTestId("palette-field").fill("Drop the old");
  await expect(page.getByTestId("palette-row")).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(head(page, TIDE)).toHaveClass(/\bmarked\b/);
  await expect(head(page, TIDE).locator(".project-row")).toHaveAttribute("aria-current", "true");
  await expect(pane(page).locator(".marked")).toHaveCount(1);
  await expect(pane(page).locator(".session.on")).toHaveCount(0);
  expect(await places(page)).toEqual(before);

  await section(page, TIDE).getByTestId("earlier-fold").click();
  await expect(row(page, "Drop the old")).toHaveClass(/\bon\b/);
  await expect(pane(page).locator(".marked")).toHaveCount(0);
  await page.reload();
  await expect(section(page, TIDE).getByTestId("earlier-fold")).toHaveAttribute("aria-expanded", "true");
  await expect(section(page, PROJECT).getByTestId("earlier-fold")).toHaveAttribute("aria-expanded", "false");
  // The project used last is on top from the next start.
  await expect(pane(page).locator("[data-row^='project:']").first()).toContainText("tide-api");
});

test("the list scrolls to a session picked elsewhere", async ({ page }) => {
  await page.setViewportSize({ width: 1200, height: 320 });
  await open(page);
  await section(page, TIDE).getByTestId("earlier-fold").click();
  await pane(page).locator(".tree").evaluate(el => (el.scrollTop = 0));
  await leaveList(page);
  await page.keyboard.press("ControlOrMeta+p");
  await page.getByTestId("palette-field").fill("Cache the forecast");
  await page.keyboard.press("Enter");
  await expect(row(page, "Cache the forecast")).toHaveClass(/\bon\b/);
  await expect(row(page, "Cache the forecast")).toBeInViewport({ ratio: 1 });
});

test("the arrows open at once under reduced motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page);
  const arrow = section(page, TIDE).getByTestId("earlier-fold").locator(".chev");
  await expect(arrow).toHaveCSS("transition-property", "none");
});

const names = (list: Awaited<ReturnType<typeof places>>) => list.map(([name]) => name);
const standing = (page: Page) => section(page, TIDE).locator("[data-row^='session:'] .label");

/** Opens a past session, goes to another one, and rests the pointer on a
    past row above it. */
async function openedBehind(page: Page) {
  await section(page, TIDE).getByTestId("earlier-fold").click();
  await row(page, "Drop the old").locator(".label").click();
  await expect(row(page, "Drop the old")).toHaveClass(/\bon\b/);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await row(page, "Split the settings").locator(".label").click();
  await expect(row(page, "Split the settings")).toHaveClass(/\bon\b/);
}

test("a session that asks in an open Earlier stays there until the pointer has left", async ({ page }) => {
  await open(page);
  await openedBehind(page);
  await row(page, "Name the stations").locator(".label").hover();
  const before = await places(page);
  await event(page, "tide-4", "permission");
  await expect(row(page, "Drop the old").locator(".dot.permission")).toHaveCount(1);
  await expect(page.getByTestId("earlier-calls")).toHaveCount(0);
  expect(await places(page)).toEqual(before);
  await page.mouse.down();
  await page.mouse.up();
  await expect(row(page, "Name the stations")).toHaveClass(/\bon\b/);
  expect(names(await places(page))).toEqual(names(before));
  await leaveList(page);
  await expect(section(page, TIDE).getByTestId("earlier-fold")).toHaveText("Earlier · 1");
  await expect(standing(page)).toContainText(["Change the port", "Cache the forecast", "Drop the old"]);
});

test("a closed Earlier says a session behind it asks, which comes out once pointer and cursor have left", async ({ page }) => {
  await open(page);
  await openedBehind(page);
  const fold = section(page, TIDE).getByTestId("earlier-fold");
  await fold.click();
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await section(page, FIELD).getByTestId("earlier-fold").hover();
  const before = await places(page);
  await event(page, "tide-4", "permission");
  await expect(fold.getByRole("img", { name: "1 asks" })).toBeVisible();
  await expect(fold.locator(".dot.permission")).toHaveCount(1);
  expect(await places(page)).toEqual(before);

  // The cursor walks the rows, so the pointer leaving is not enough.
  await pane(page).getByTestId("sessions-nav").focus();
  await page.keyboard.press("ArrowDown");
  await leaveList(page);
  await expect(fold.getByTestId("earlier-calls")).toBeVisible();
  expect(await places(page)).toEqual(before);
  await page.mouse.click(700, 400);
  await expect(row(page, "Drop the old").locator(".dot.permission")).toHaveCount(1);
  await expect(fold).toHaveText("Earlier · 1");
  await expect(page.getByTestId("earlier-calls")).toHaveCount(0);
});

for (const column of [{ on: "macOS", width: 86 }, { on: "Linux", width: 50 }]) {
  test(`the ${column.width} px column rings in the chevron's place while a session behind a closed Earlier asks`, async ({ page }) => {
    if (column.on === "Linux") await asLinux(page);
    else await page.addInitScript(() => Object.defineProperty(Navigator.prototype, "platform", { get: () => "MacIntel" }));
    await open(page);
    await openedBehind(page);
    const fold = section(page, TIDE).getByTestId("earlier-fold");
    await fold.click();
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await page.keyboard.press(column.on === "Linux" ? "Control+b" : "Meta+b");
    await expect.poll(async () => Math.round((await pane(page).boundingBox())!.width)).toBe(column.width);
    // Moved there by hand: hover() would scroll the column sideways.
    const name = (await head(page, TIDE).boundingBox())!;
    await page.mouse.move(20, name.y + name.height / 2);
    await event(page, "tide-4", "permission");

    const ring = fold.locator(".dot.permission");
    await expect(ring).toBeVisible();
    await expect(row(page, "Drop the old")).toHaveCount(0);
    await expect(fold.locator(".chev")).toBeHidden();
    const middle = async (dot: Locator) => {
      const box = (await dot.boundingBox())!;
      return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    };
    const at = await middle(ring);
    const above = await middle(section(page, TIDE).locator("[data-row^='session:'] .dot").last());
    expect(Math.abs(at.x - above.x)).toBeLessThan(0.6);
    // On its own line, clear of the column's edge.
    const line = (await fold.boundingBox())!;
    expect(Math.abs(at.y - (line.y + line.height / 2))).toBeLessThan(1);
    expect(at.x + 8 - (await pane(page).boundingBox())!.x).toBeLessThan(column.width - 10);
  });
}

test("among many quiet rows, opening one or working in one brings no other out", async ({ page }) => {
  await open(page, 6, 4);
  const fold = section(page, TIDE).getByTestId("earlier-fold");
  const before = await places(page);
  await row(page, "Cache the forecast").locator(".label").click();
  await expect(row(page, "Cache the forecast")).toHaveClass(/\bon\b/);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await leaveList(page);
  expect(await places(page)).toEqual(before);

  await fold.click();
  const opened = await places(page);
  await row(page, "Log the wind").locator(".label").click();
  await expect(row(page, "Log the wind")).toHaveClass(/\bon\b/);
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-state", "running");
  await leaveList(page);
  expect(await places(page)).toEqual(opened);
  await fold.click();
  await leaveList(page);

  await event(page, "tide-2", "prompt");
  await expect(standing(page).first()).toHaveText("Cache the forecast");
  await places(page);
  await expect(standing(page)).toHaveText(["Cache the forecast", "Change the port of the API"]);
  await expect(fold).toHaveText("Earlier · 4");
  await event(page, "tide-5", "prompt");
  await expect(standing(page)).toHaveText(["Log the wind", "Cache the forecast", "Change the port of the API"]);
  await expect(fold).toHaveText("Earlier · 3");
});

test("the folds of another window are followed", async ({ page }) => {
  await open(page);
  await page.evaluate(({ TIDE, FIELD }) => {
    const wrote = (key: string, paths: string[]) => {
      localStorage.setItem(key, JSON.stringify(paths));
      window.dispatchEvent(new StorageEvent("storage", { key }));
    };
    wrote("chord.openedEarlier", [TIDE]);
    wrote("chord.foldedProjects", [FIELD]);
  }, { TIDE, FIELD });
  await expect(section(page, TIDE).getByTestId("earlier-fold")).toHaveAttribute("aria-expanded", "true");
  await expect(head(page, FIELD).getByTestId("project-fold")).toHaveAttribute("aria-expanded", "false");
  await section(page, PROJECT).getByTestId("earlier-fold").click();
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem("chord.openedEarlier")!))).toEqual([TIDE, PROJECT]);
});
