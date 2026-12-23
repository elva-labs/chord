import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, sessionRowOf, startNew } from "./fake";

// A session of this machine that went on on another machine: its row stays
// with that machine as its tag, and opened while that machine is out of reach it reads as it was under a
// strip that names the kept branch, offers the newer work when it was not
// taken by itself and brings it back here through its card. It does not
// start here.

const CHORD = "/home/ada/chord";
const IDENTITY = { remote: "github.com/elva-labs/chord" };
const KEPT = "chord/kept/main-ada-laptop-20261207-1412";

function setOverview(page: Page, overview: Record<string, unknown>) {
  return page.evaluate(
    (overview) => (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview(overview),
    overview,
  );
}

/** Set to a folder, the tests leave a screenshot of the view there. */
const SHOTS = process.env.CHORD_MOVE_SHOTS;

async function shoot(page: Page, name: string) {
  if (SHOTS === undefined) return;
  for (const appearance of ["light", "dark"]) {
    await page.evaluate(
      (appearance) =>
        (window as unknown as { __settingsChanged: (settings: unknown) => void }).__settingsChanged({ appearance }),
      appearance,
    );
    await expect(page.locator("html")).toHaveAttribute("data-theme", appearance);
    await page.screenshot({ path: `${SHOTS}/${name}-${appearance}.png`, animations: "disabled" });
  }
}

/** The token of the first session the window told the core of. */
async function firstToken(page: Page): Promise<string> {
  let token = "";
  await expect
    .poll(async () => {
      token = await page.evaluate(() => {
        const told = (window as unknown as { __sessionsHere?: Array<Array<{ token: string }>> }).__sessionsHere ?? [];
        return told.at(-1)?.[0]?.token ?? "";
      });
      return token;
    })
    .not.toBe("");
  return token;
}

function moved(token: string, fields: Record<string, unknown> = {}) {
  return {
    token,
    machineId: "d2",
    machine: "Studio MacBook",
    at: Date.now() - 600_000,
    stage: "done",
    kept: KEPT,
    laid: true,
    laidThere: true,
    offer: false,
    why: null,
    ...fields,
  };
}

function there(token: string) {
  return {
    token,
    project: "p-chord",
    title: "Storage meter in Settings",
    harness: "claude",
    harnessAccount: null,
    started: Date.now() - 3_600_000,
    lastTurn: Date.now() - 600_000,
    machineId: "d2",
    machine: "Studio MacBook",
    turn: "idle",
    turnAt: null,
    work: null,
    workAt: null,
    worktree: null,
    notes: { brief: null, notes: [], items: [] },
    copy: { head: "h-1", at: Date.now() - 600_000 },
  };
}

/** A session started here, then left from a quit, so it waits at rest;
    the account then says it went on on Studio MacBook. */
async function setup(page: Page, fields: Record<string, unknown> = {}): Promise<string> {
  await installFakeCore(page, { open: [CHORD], projectIdentities: { [CHORD]: { identity: IDENTITY } } });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const token = await firstToken(page);
  // A second session is the one on screen after the reload, so the first
  // stays at rest.
  await page.getByTestId("project-new-session").click();
  await startNew(page);
  await expect(page.getByTestId("session-row")).toHaveCount(2);
  await page.reload();
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await setOverview(page, {
    signedIn: true,
    login: "ada",
    keys: "held",
    sync: { state: "running" },
    lastSynced: Date.now(),
    projects: [{ id: "p-chord", identity: IDENTITY, name: "chord", sync: true, never: [] }],
    elsewhere: [there(token)],
    movedAway: [moved(token, fields)],
  });
  return token;
}

test("its row stays with the machine it went on on, and it reads as it was without starting", async ({ page }) => {
  await setup(page);
  const row = sessionRowOf(page, 1);
  await expect(row.getByTestId("session-moved")).toHaveText("Studio MacBook");
  await expect(row.getByTestId("session-moved-note")).toHaveText("Later work kept on a branch");
  // It is this machine's row, not one of the other machine's.
  await expect(page.getByTestId("elsewhere-row")).toHaveCount(0);

  const spawns = () => page.evaluate(() => ((window as unknown as { __spawns?: unknown[] }).__spawns ?? []).length);
  await expect.poll(spawns).toBe(1);
  await row.click();
  const view = page.getByTestId("moved-away");
  await expect(view).toBeVisible();
  await expect(view.getByTestId("moved-title")).toContainText("Continued on Studio MacBook · ");
  await expect(view.getByTestId("moved-composer")).toHaveText("This session continues on Studio MacBook");
  await expect(view.getByTestId("moved-take")).toHaveCount(0);
  await view.getByTestId("moved-info").hover();
  await expect(page.getByTestId("moved-info-tip")).toContainText(`Local work is kept on ${KEPT}.`);
  // Nothing starts behind it here: the one run is the other session's.
  await page.waitForTimeout(500);
  expect(await spawns()).toBe(1);
});

test("a session still up here takes no keys once it went on elsewhere", async ({ page }) => {
  await installFakeCore(page, { open: [CHORD], projectIdentities: { [CHORD]: { identity: IDENTITY } } });
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const token = await firstToken(page);
  const writes = () =>
    page.evaluate(() => (window as unknown as { __written?: [string, string][] }).__written ?? []);
  const written = async () => (await writes()).length;
  // Typing reaches it while it is this machine's.
  await page.locator(".xterm").first().click();
  await page.keyboard.type("a");
  await expect.poll(written).toBeGreaterThan(0);
  await setOverview(page, {
    signedIn: true,
    login: "ada",
    keys: "held",
    sync: { state: "running" },
    lastSynced: Date.now(),
    projects: [{ id: "p-chord", identity: IDENTITY, name: "chord", sync: true, never: [] }],
    elsewhere: [there(token)],
    movedAway: [moved(token)],
  });
  await expect(page.getByTestId("moved-away")).toBeVisible();
  await expect(page.getByTestId("moved-machine")).toHaveText("on Studio MacBook");
  // What the first key sent may still be on its way, so what is checked is
  // that none of the later keys arrive, not that nothing more is written.
  const before = await written();
  // The pane keeps the focus it had: keys typed into it reach nothing.
  await page.keyboard.type("hello");
  await page.keyboard.press("Enter");
  await page.waitForTimeout(300);
  const after = (await writes()).slice(before).map(([, data]) => data).join("");
  expect(after).not.toMatch(/[helo\r]/);
});

test("offers the newer work when it was not taken by itself, and says once it is", async ({ page }) => {
  const why = "Another session here used this checkout since, so its files stay as they are.";
  const token = await setup(page, { kept: null, laid: false, offer: true, why });
  await page.evaluate(
    ({ token, kept }) => {
      (window as unknown as { __takeNewerWork: unknown }).__takeNewerWork = {
        [token]: {
          token,
          machineId: "d2",
          machine: "Studio MacBook",
          at: Date.now() - 600_000,
          stage: "done",
          kept,
          laid: true,
          offer: false,
          why: null,
        },
      };
    },
    { token, kept: KEPT },
  );
  const row = sessionRowOf(page, 1);
  await expect(row.getByTestId("session-moved-note")).toHaveText("Newer work to take");
  await row.click();
  const take = page.getByTestId("moved-take");
  await expect(take).toHaveText("Take the newer work");
  await take.click();
  await expect(take).toHaveCount(0);
  await expect(row.getByTestId("session-moved-note")).toHaveText("Later work kept on a branch");
  const calls = await page.evaluate(() => (window as unknown as { __accountCalls: unknown[][] }).__accountCalls);
  expect(calls.filter((call) => call[0] === "takeNewerWork")).toEqual([["takeNewerWork", token]]);
});

test("Move here brings it back from its own view, with its line there", async ({ page }) => {
  await setup(page);
  await sessionRowOf(page, 1).click();
  await page.evaluate(() => {
    const w = window as unknown as { __continueChecksHold: Record<string, Promise<void>> };
    w.__continueChecksHold = { auto: new Promise(() => {}) };
  });
  await page.getByTestId("moved-bring-back").click();
  await expect(page.getByTestId("move-text").filter({ visible: true })).toContainText("Moving here from");
  await expect(page.getByTestId("moved-bring-back")).toBeDisabled();
});

test("one deleted on its machine starts here only once the user confirms it", async ({ page }) => {
  const why =
    "That machine deleted the session from the account since, so nothing newer can be taken from there.";
  const token = await setup(page, { kept: null, laid: false, laidThere: false, deleted: true, why });
  const calls = () =>
    page.evaluate(() =>
      (window as unknown as { __accountCalls: unknown[][] }).__accountCalls.filter(([one]) => one === "startHereAnyway"),
    );
  const spawns = () => page.evaluate(() => ((window as unknown as { __spawns?: unknown[] }).__spawns ?? []).length);
  await expect.poll(spawns).toBe(1);
  const row = sessionRowOf(page, 1);
  await expect(row.getByTestId("session-moved-note")).toHaveText("No longer in the account");
  await row.click();
  await expect(page.getByTestId("moved-composer")).toHaveText("This session is no longer in the account");
  await expect(page.getByTestId("moved-bring-back")).toHaveCount(0);
  await shoot(page, "14-deleted");

  const button = page.getByTestId("moved-anyway");
  await expect(button).toHaveText("Start it here anyway");
  await button.click();
  const ask = page.getByTestId("moved-anyway-ask");
  await expect(ask).toBeInViewport();
  await expect(ask).toContainText("If it is, it can then run on both machines.");
  await expect(page.getByTestId("moved-anyway-ask-cancel")).toBeFocused();
  await shoot(page, "14-confirm");
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  expect(await calls()).toEqual([]);

  // Refused, it stays as it is and says why.
  const refusal = "The session is in the account again, on another machine. Move it here from there.";
  await page.evaluate((why) => Object.assign(window, { __startAnywayFails: why }), refusal);
  await button.click();
  await page.getByTestId("moved-anyway-ask-confirm").click();
  await expect(page.getByTestId("moved-failed")).toHaveText(refusal);
  expect(await spawns()).toBe(1);

  await page.evaluate(() => Object.assign(window, { __startAnywayFails: undefined }));

  // The question goes where the record comes back, and does not return with
  // a later deletion.
  await button.click();
  await expect(ask).toBeVisible();
  const list = (fields: Record<string, unknown>) =>
    setOverview(page, {
      signedIn: true, login: "ada", keys: "held", sync: { state: "running" }, lastSynced: Date.now(),
      projects: [{ id: "p-chord", identity: IDENTITY, name: "chord", sync: true, never: [] }],
      elsewhere: [there(token)],
      movedAway: [moved(token, { kept: null, laid: false, laidThere: false, why, ...fields })],
    });
  await list({ deleted: false });
  await expect(page.getByTestId("moved-bring-back")).toBeVisible();
  await expect(ask).toHaveCount(0);
  await list({ deleted: true });
  await expect(button).toBeVisible();
  await expect(ask).toHaveCount(0);

  await button.click();
  await page.getByTestId("moved-anyway-ask-confirm").click();
  await expect(page.getByTestId("moved-away")).toHaveCount(0);
  await expect.poll(spawns).toBe(2);
  expect(await calls()).toEqual([["startHereAnyway", token], ["startHereAnyway", token]]);
});

for (const look of ["modern", "terminal"] as const) {
  for (const appearance of ["light", "dark"] as const) {
    test(`a session that went on elsewhere in ${look} ${appearance}`, async ({ page }) => {
      await setup(page);
      await page.evaluate(
        ({ look, appearance }) => {
          (window as unknown as { __settingsChanged: (settings: unknown) => void }).__settingsChanged({
            look,
            appearance,
          });
        },
        { look, appearance },
      );
      await expect(page.locator("html")).toHaveAttribute("data-theme", appearance);
      await sessionRowOf(page, 1).click();
      await expect(page.getByTestId("moved-away")).toBeVisible();
      await expect(page.getByTestId("moved-composer")).toBeVisible();
      if (process.env.CHORD_MOVED_SHOTS)
        await page.screenshot({ path: `${process.env.CHORD_MOVED_SHOTS}/${look}-${appearance}.png` });
    });
  }
}

test("a held session offers Take back until the account releases it", async ({ page }) => {
  const token = await setup(page);
  await setOverview(page, { signedIn: true, keys: "held", moving: [token], movedAway: [] });
  await sessionRowOf(page, 1).click();
  const hold = page.getByTestId("move-held");
  await expect(hold).toBeVisible();
  await expect(hold.getByRole("status")).toHaveText("This session is moving to another machine.");
  const button = hold.getByRole("button", { name: "Take back" });
  await expect(button).toBeInViewport();
  await button.click();
  await expect(hold).toBeHidden();
});
