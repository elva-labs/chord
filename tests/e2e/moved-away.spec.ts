import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, sessionRowOf, startNew } from "./fake";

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
    ...fields,
  };
}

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
  await expect(view.getByTestId("move-text")).toContainText("Studio MacBook cannot be opened from here");
  await expect(view.getByTestId("moved-composer")).toHaveAttribute("aria-disabled", "true");
  await expect(view.getByTestId("moved-take")).toHaveCount(0);
  await view.getByTestId("move-info").hover();
  await expect(page.getByTestId("move-info-tip")).toContainText(`Local work is kept on ${KEPT}.`);
  // Nothing starts behind it here: the one run is the other session's.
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
    movedAway: [moved(token)],
  });
  await expect(page.getByTestId("moved-away")).toBeVisible();
  await expect(page.getByTestId("moved-machine")).toHaveText("Studio MacBook");
  // What the first key sent may still be on its way, so what is checked is
  // that none of the later keys arrive, not that nothing more is written.
  const before = await written();
  // The pane keeps the focus it had: keys typed into it reach nothing.
  await page.keyboard.type("hello");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("moved-composer")).toBeVisible();
  const after = (await writes()).slice(before).map(([, data]) => data).join("");
  expect(after).not.toMatch(/[helo\r]/);
});

test("Move here stays disabled with opening machines turned off", async ({ page }) => {
  await setup(page);
  await sessionRowOf(page, 1).click();
  await expect(page.getByTestId("moved-away")).toBeVisible();
  await expect(page.getByTestId("moved-bring-back")).toBeDisabled();
  await expect(page.getByTestId("move-text")).toContainText("Copy from");
  await expect(page.getByTestId("move-text")).not.toContainText("turns live");
  await page.getByTestId("move-info").hover();
  await expect(page.getByTestId("move-info-tip")).toContainText("Opening machines through your Chord account is off");
});

test("one deleted on its machine starts here only once the user confirms it", async ({ page }) => {
  const token = await setup(page, { kept: null, deleted: true });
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
      movedAway: [moved(token, { kept: null, ...fields })],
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
