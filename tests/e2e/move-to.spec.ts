import { listMachines } from "./machineFixtures";
import { expect, test, type Page } from "@playwright/test";
import type { FakeIntegrated } from "../fakeIntegrated";
import { dropped, installFakeCore, startNew, tellRemote } from "./fake";

// Sending a session of this machine to another: from Move to in its row's
// menu, which names each machine and why one cannot take it, through the one
// line above the composer, to its row, which stays where it was and opens
// the session live there, with Undo until the first message.

const HARBOR = "/home/ada/harbor-map";
const IDENTITY = { remote: "github.com/elva-labs/harbor-map" };
const THERE = "chord://m-juniper/Users/ada/harbor-map";
const HOST = "chord://m-juniper";
const NOW = Date.now();
/** Set to a folder, the tests leave a screenshot of each state there. */
const SHOTS = process.env.CHORD_MOVE_SHOTS;

const ASKED = "Let me search for a berth by its number";
const SAID = "Berths are searched by name and number, and the nearest come first.";

const today = new Date();
today.setHours(0, 5, 0, 0);
const machine = (id: string, name: string, fields: Record<string, unknown> = {}) => ({
  device: `d-${id}`, machine: `m-${id}`, name, platform: "macos", state: "online", choosable: true, chordVersion: "1.0.0",
  lastSeen: Math.floor(today.getTime() / 1000), ...fields,
});
const RELAY = {
  relay: { state: "connected" },
  machines: [
    machine("willow", "Willow", { state: "asleep", choosable: false }),
    machine("juniper", "Juniper"),
    machine("attic", "Attic"),
    machine("fern", "Fern", { state: "update", choosable: false }),
  ],
};

const listed = (token: string, title: string, machineId: string, name: string, fields: Record<string, unknown> = {}) => ({
  token, project: "p-harbor", title, harness: "claude-code", harnessAccount: null, started: NOW - 3 * 3_600_000,
  lastTurn: NOW, machineId, machine: name, turn: "idle",  ...fields,
});

const set = (page: Page, fields: Record<string, unknown>) => page.evaluate((fields) => Object.assign(window, fields), fields);
const agent = <T>(page: Page, act: (agent: FakeIntegrated, given: T) => void, given: T) =>
  page.evaluate(
    ([act, given]) => new Function("agent", "given", `(${act})(agent, given)`)((window as unknown as { __integrated: FakeIntegrated }).__integrated, given),
    [act.toString(), given] as const,
  );

const row = (page: Page) => page.getByTestId("session-row").filter({ hasText: ASKED });
const chip = (page: Page, name: string | RegExp) => page.getByTestId("machine-chip").filter({ hasText: name });
const destination = (page: Page) => page.locator(".session.on").getByTestId("elsewhere-row").filter({ hasText: ASKED });
const line = (page: Page) => page.getByTestId("move-line").filter({ visible: true });
const dialog = (page: Page) => page.getByTestId("move-dialog");
const says = (page: Page) => page.getByTestId("move-text").filter({ visible: true });
const composer = (page: Page) => page.getByTestId("composer-input").filter({ visible: true });
const went = (page: Page) => page.getByTestId("moved-here").filter({ visible: true });
const calls = (page: Page, name: string) =>
  page.evaluate(
    (name) => (window as unknown as { __accountCalls: [string, ...unknown[]][] }).__accountCalls.filter(([one]) => one === name),
    name,
  );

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

/** One session said and answered here, with
    three other machines. Answers its token. */
async function setup(page: Page, turn: "over" | "running" = "over", withList = true, look = "modern"): Promise<string> {
  await installFakeCore(page, {
    open: [HARBOR],
    keepIntegrated: true,
    keepWorkspace: true,
    projectIdentities: { [HARBOR]: { identity: IDENTITY }, [THERE]: { identity: IDENTITY } },
    settings: { integrated: ["claude-code"], look },
  });
  await page.addInitScript((relay) => {
    localStorage.setItem("fake.relay", JSON.stringify(relay));
    Object.assign(window, {
      __heldRows: [],
      __takeIn: { "chord://m-attic": { lines: [{ kind: "noHarness", harness: "claude-code", level: "refuse", text: "", id: "h" }] } },
    });
  }, RELAY);
  await page.goto("/");
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate(
    (overview) => (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview(overview),
    {
      signedIn: true, login: "ada", keys: "held", sync: { state: "running" }, lastSynced: NOW, machineName: "Birch",
    },
  );
  if (withList) await listMachines(page, [listed("t-tide", "Tide times on the map", "m-willow", "Willow")], IDENTITY, "harbor-map");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await composer(page).fill(ASKED);
  await composer(page).press("Enter");
  await expect(row(page)).toHaveCount(1);
  const start = await page.evaluate(() => {
    const call = (window as unknown as { __integrated: FakeIntegrated }).__integrated.calls.find((one) => one.method === "start");
    return call?.method === "start" ? { id: call.id, token: call.options.token! } : null;
  });
  await agent(page, (agent, { id, text, over }) => {
    const message = agent.calls.findLast((call) => call.method === "send");
    if (message?.method === "send") agent.emit(id, { type: "turnStarted", messages: [message.message] });
    agent.emit(id, { type: "text", block: "b1", parent: null, text, done: true });
    if (over) agent.emit(id, { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 1000, usage: null });
  }, { id: start!.id, text: SAID, over: turn === "over" });
  await agent(page, (agent, { at, asked, said }) =>
    agent.transcript("conv-there", [
      { at, event: { type: "message", message: "m1", state: "sent", error: null, text: asked, images: [] } },
      { at, event: { type: "turnStarted", messages: ["m1"] } },
      { at, event: { type: "text", block: "b1", parent: null, text: said, done: true } },
      { at, event: { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 1000, usage: null } },
    ]), { at: NOW - 600_000, asked: ASKED, said: SAID });
  await expect(page.getByText(SAID).filter({ visible: true })).toBeVisible();
  const { token } = start!;
  await set(page, {
    __goesTo: {
      row: listed(token, ASKED, "m-juniper", "Juniper"),
      held: {
        token, project: THERE, title: ASKED, harness: "claude-code", conversation: "conv-there", harnessAccount: null,
        started: NOW - 3_600_000, lastTurn: NOW, running: false, cwd: null, starter: null, run: null, model: null, mode: null,
        unread: false, terminal: false, waits: null, effort: null, profile: null, readsOnly: false,
      },
    },
  });
  return token;
}

async function openMenu(page: Page) {
  await row(page).click({ button: "right" });
  await page.getByTestId("session-menu-move-to").click();
  const machines = page.getByTestId("session-submenu").getByRole("menuitem");
  await expect(machines).toHaveCount(4);
  return machines;
}
async function moveToJuniper(page: Page) {
  await openMenu(page);
  await page.getByTestId("session-menu-move-to-d-juniper").click();
}

test("shows direction controls and spaces in the folder being trusted", async ({ page }) => {
  await setup(page);
  await set(page, { __takeIn: { [HOST]: { project: "/Users/ada/harbor-map" } } });
  await agent(page, (agent, path) => {
    agent.untrusted.add(path);
    agent.trustTargets.set(path, path + "/a  b\u202efile");
  }, THERE);
  await moveToJuniper(page);
  const target = dialog(page).getByTestId("move-trust-target");
  await expect(target.getByTestId("unseen-character")).toBeVisible();
  expect(await target.textContent()).toContain("/a  b");
});

test("an untrusted move waits for explicit trust on the sending desktop", async ({ page }) => {
  await setup(page);
  await set(page, { __takeIn: { [HOST]: { project: "/Users/ada/harbor-map" } } });
  await agent(page, (agent, path) => agent.untrusted.add(path), THERE);
  await moveToJuniper(page);
  await expect(dialog(page)).toBeInViewport();
  await expect(dialog(page).getByTestId("move-trust-target").locator(".plain")).toHaveText("/Users/ada/harbor-map");
  await expect(dialog(page).getByTestId("move-trust-target")).toHaveCSS("white-space", "pre-wrap");
  expect(await calls(page, "sessionHold")).toEqual([]);
  await dialog(page).getByRole("button", { name: "Trust and move" }).click();
  await expect(dialog(page)).toBeHidden();
  await expect.poll(() => calls(page, "sessionHold")).not.toEqual([]);
});

test("Move to names each machine, greys the ones that cannot take it, and says why", async ({ page }) => {
  await setup(page);
  const machines = await openMenu(page);
  await expect(page.getByTestId("session-menu-move-to-d-attic-detail")).toHaveText("Claude Code is not installed there");
  await expect(machines).toHaveText([
    "Juniper",
    /^Attic\s*Claude Code is not installed there$/,
    /^Willow\s*Asleep since /,
    /^Fern\s*Needs a newer Chord$/,
  ]);
  await expect(machines.first()).toBeEnabled();
  for (const at of [1, 2, 3]) await expect(machines.nth(at)).toBeDisabled();
  await machines.first().hover();
  await expect(page.getByTestId("session-submenu")).toBeInViewport({ ratio: 1 });
  await shoot(page, "14-menu");
  // Nothing of it was held for looking.
  expect(await calls(page, "sessionHold")).toEqual([]);
});

test("the keyboard walks the machines and sends it, past those that cannot take it", async ({ page }) => {
  const token = await setup(page);
  await row(page).click({ button: "right" });
  const items = page.getByTestId("session-menu").locator("> [role=menuitem]");
  const at = (await items.allInnerTexts()).findIndex((text) => text.startsWith("Move to"));
  for (let i = 0; i < at; i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowRight");
  await expect(page.getByTestId("session-menu-move-to-d-juniper")).toHaveClass(/\bat\b/);
  await expect(page.getByTestId("session-menu-move-to-d-attic")).toBeDisabled();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  expect(await calls(page, "sessionHold")).toEqual([]);
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(went(page)).toBeVisible();
  expect((await calls(page, "sessionHold"))[0]).toMatchObject(["sessionHold", HARBOR, { token, target: `id-${HOST}`, takesCommandResults: true }]);
});

test("a machine that turns out unable keeps its place, and Enter does not send to the next one", async ({ page }) => {
  await setup(page);
  await set(page, { __checksWait: true, __takeIn: { [HOST]: { state: "older" } } });
  await row(page).click({ button: "right" });
  const items = page.getByTestId("session-menu").locator("> [role=menuitem]");
  const at = (await items.allInnerTexts()).findIndex((text) => text.startsWith("Move to"));
  for (let i = 0; i < at; i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowRight");
  const juniper = page.getByTestId("session-menu-move-to-d-juniper");
  await expect(juniper).toHaveClass(/\bat\b/);
  await expect(juniper).toBeEnabled();
  await expect(juniper).toContainText("Clones harbor-map there first");
  const before = await juniper.boundingBox();
  await set(page, { __checksWait: false });
  await expect(juniper).toBeDisabled();
  await expect(juniper).toHaveClass(/\bat\b/);
  expect((await juniper.boundingBox())!.y).toBe(before!.y);
  await page.keyboard.press("Enter");
  await expect(juniper).toBeVisible();
  expect(await calls(page, "sessionHold")).toEqual([]);
});

test("what is written while the turn ends goes along unsent, and comes back with Undo", async ({ page }) => {
  await setup(page, "running");
  await set(page, { __waitForMove: true });
  await moveToJuniper(page);
  await expect(says(page)).toHaveText("Moves to Juniper when this turn ends.");
  await composer(page).fill("And by its dock");
  await set(page, { __waitForMove: false });
  await expect(went(page)).toBeVisible();
  await expect(composer(page)).toHaveValue("And by its dock");
  await composer(page).fill("And by its dock, please");
  await page.getByTestId("moved-here-undo").click();
  await expect(row(page).getByTestId("session-moved")).toHaveCount(0);
  await expect(composer(page)).toHaveValue("And by its dock, please");
  const sent = await page.evaluate(() =>
    (window as unknown as { __integrated: FakeIntegrated }).__integrated.calls.filter((one) => one.method === "send").length);
  expect(sent).toBe(1);
});

test("All selects the destination once and keeps it selected until Undo", async ({ page }) => {
  const token = await setup(page);
  await set(page, {
    __taking: { state: "working", late: false, progress: { token, step: "conversation", state: "loading", count: 3 * 1024 * 1024, total: 11 * 1024 * 1024, remote: null } },
  });
  await moveToJuniper(page);
  await expect(says(page)).toHaveText(/^Moving to Juniper…\s+3 of 11 MB$/);
  await expect(page.getByTestId("move-held")).toHaveCount(0);
  await expect(page.getByText(SAID).filter({ visible: true })).toBeVisible();
  await expect(composer(page)).not.toBeEditable();
  await expect(row(page).getByTestId("session-move")).toHaveText("Moving to Juniper");
  await shoot(page, "15-moving");

  await set(page, { __taking: null });
  await expect(went(page)).toContainText("Moved to Juniper · ");
  await expect(line(page)).toHaveCount(0);
  await expect(chip(page, "All")).toHaveAttribute("aria-pressed", "true");
  await expect(destination(page)).toBeVisible();
  await expect(row(page)).toHaveCount(0);
  await expect(destination(page).getByTestId("elsewhere-row-machine")).toHaveText("Juniper");
  await expect(page.getByTestId("elsewhere-machine").filter({ visible: true })).toHaveText("Juniper");
  await expect(composer(page)).toBeEditable();
  await shoot(page, "16-sent");
  await page.evaluate(({ identity, host }) => {
    const w = window as unknown as { __heldRows: object[]; __setMachineLists(list: object[]): void };
    const project = "/Users/ada/harbor-map";
    w.__setMachineLists([{
      ...host, projects: [{ path: project, name: "harbor-map", identity, inactive: false }],
      rows: [{ ...w.__heldRows[0], project, lastLine: "Results are sorted by distance" }],
    }]);
  }, { identity: IDENTITY, host: RELAY.machines[1] });
  await expect(destination(page)).toContainText("Results are sorted by distance");
  await expect(page.getByTestId("elsewhere-row")).toHaveCount(1);
  await expect(row(page)).toHaveCount(0);
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await expect(row(page).getByTestId("session-moved-note")).toHaveText("Results are sorted by distance");
  await shoot(page, "row");
  await chip(page, "All").click();

  await page.getByTestId("moved-here-undo").click();
  await expect(row(page).getByTestId("session-moved")).toHaveCount(0);
  await expect(page.getByTestId("elsewhere-machine")).toHaveCount(0);
  await expect(line(page)).toHaveCount(0);
  await expect(composer(page)).toBeEditable();
  await expect(row(page)).toHaveCount(1);
  expect(await calls(page, "sentBack")).toEqual([["sentBack", HOST, token, (await calls(page, "sessionHold")).map(([, , request]) => (request as { claim: string }).claim)[0]]]);
});

test("Undo on Juniper brings the live draft and the next send back here", async ({ page }) => {
  const token = await setup(page);
  const here = chip(page, /^This (Mac|PC|computer)$/);
  await here.click();
  await moveToJuniper(page);
  await expect(chip(page, "Juniper")).toHaveAttribute("aria-pressed", "true");
  await expect(destination(page)).toBeVisible();
  await expect(page.getByTestId("elsewhere-machine")).toHaveText("Juniper");
  // The account can report the return before Juniper updates its list.
  await listMachines(page, [listed(token, ASKED, "m-juniper", "Juniper")], IDENTITY, "harbor-map");
  await chip(page, "Juniper").click();
  const draft = "Search by dock too";
  await composer(page).fill(draft);

  // Juniper gives it back. This window hears only the account's new home.
  await page.evaluate(() => {
    const w = window as unknown as { __setAccountOverview(input: object): void };
    w.__setAccountOverview({ signedIn: true, login: "ada", keys: "held", sync: { state: "running" }, movedAway: [] });
  });
  await expect(page.getByTestId("elsewhere-machine")).toHaveCount(0);
  await expect(here).toHaveAttribute("aria-pressed", "true");
  await chip(page, "All").click();
  await expect(page.locator(".session.on").getByTestId("session-row")).toContainText(ASKED);
  await expect(row(page).or(page.getByTestId("elsewhere-row").filter({ hasText: ASKED }))).toHaveCount(1);
  await expect(composer(page)).toHaveValue(draft);
  expect(await calls(page, "sentBack")).toEqual([]);
  await composer(page).press("Enter");
  await expect.poll(() => page.evaluate(() => {
    const { calls } = (window as unknown as { __integrated: FakeIntegrated }).__integrated;
    return calls.filter(call => call.method === "send").map(send => {
      const start = calls.find(call => call.method === "start" && call.id === send.id);
      return start?.method === "start" && [send.text, start.options.project, start.options.token];
    });
  })).toEqual([[ASKED, HARBOR, token], [draft, HARBOR, token]]);
});

async function givenBack(page: Page) {
  await page.evaluate(() => {
    const w = window as unknown as { __setAccountOverview(input: object): void };
    w.__setAccountOverview({ signedIn: true, login: "ada", keys: "held", sync: { state: "running" }, movedAway: [] });
  });
  await expect(page.getByTestId("elsewhere-machine")).toHaveCount(0);
}

for (const when of ["before", "after"]) {
  test(`a message refused ${when} Juniper gives the session back returns ahead of the draft`, async ({ page }) => {
    await setup(page);
    await moveToJuniper(page);
    await expect(page.getByTestId("elsewhere-machine")).toHaveText("Juniper");
    await agent(page, fake => {
      fake.send = () => new Promise((_, reject) => {
        Object.assign(window, { refuse: () => reject(new Error("no such session")) });
      });
    }, null);
    await composer(page).fill("Find the dock");
    await composer(page).press("Enter");
    await page.waitForFunction(() => "refuse" in window);
    const refuse = () => page.evaluate(() => (window as unknown as { refuse(): void }).refuse());
    if (when === "before") {
      await refuse();
      await expect(page.getByTestId("put-back")).toBeVisible();
    }
    await composer(page).fill("And the berth");
    await givenBack(page);
    if (when === "after") {
      await expect(composer(page)).toHaveValue("And the berth");
      await refuse();
    }
    await expect(composer(page)).toHaveValue("Find the dock\n\nAnd the berth");
  });
}

test("a refused command comes back after the draft so the draft stays out of the command", async ({ page }) => {
  await setup(page);
  await moveToJuniper(page);
  await expect(page.getByTestId("elsewhere-machine")).toHaveText("Juniper");
  await agent(page, fake => {
    fake.run = () => { throw new Error("no such session"); };
  }, null);
  await composer(page).fill("!pwd");
  await composer(page).press("Enter");
  await expect(page.getByTestId("put-back-command")).toBeVisible();
  await composer(page).fill("And the berth");
  await givenBack(page);
  await expect(composer(page)).toHaveValue("And the berth\n\n!pwd");
});

test("its first message there ends Undo, and it opens there again from its row", async ({ page }) => {
  await setup(page);
  await moveToJuniper(page);
  await expect(page.getByTestId("moved-here-undo")).toBeVisible();
  await composer(page).fill("Go on.");
  await composer(page).press("Enter");
  await expect(page.getByTestId("moved-here-undo")).toHaveCount(0);
  await expect(went(page)).toBeVisible();

  await chip(page, /^This (Mac|PC|computer)$/).click();
  await page.getByTestId("project-new-session").click();
  await startNew(page);
  await expect(page.getByTestId("session-row")).toHaveCount(2);
  await expect(page.locator(".session.on [data-testid=session-row]")).not.toHaveText(new RegExp(ASKED));
  await shoot(page, "17-row");
  await row(page).click();
  await expect(chip(page, "Juniper")).toHaveAttribute("aria-pressed", "true");
  await expect(destination(page)).toBeVisible();
  await expect(went(page)).toBeVisible();
  await expect(page.getByTestId("moved-away")).toHaveCount(0);
});

test("a turn ends first, and Move now interrupts it", async ({ page }) => {
  await setup(page, "running");
  await set(page, { __waitForMove: true });
  await moveToJuniper(page);
  await expect(says(page)).toHaveText("Moves to Juniper when this turn ends.");
  await expect(composer(page)).toBeEditable();
  await shoot(page, "15-turn");
  await page.getByTestId("move-now").click();
  await expect(went(page)).toBeVisible();
  expect((await calls(page, "sessionHold")).some(([, , request]) => (request as { now?: boolean }).now)).toBe(true);
});

test("a row that gets a second line never lies over the next", async ({ page }) => {
  await setup(page, "running");
  await set(page, { __waitForMove: true });
  const slots = page.locator("section[data-pane='sessions'] .row-slot");
  await expect(slots).toHaveCount(2);
  // Every way a row is set moving, by the frames it is given: one that
  // starts above its place lies over the row there.
  await page.evaluate(() => {
    const seen = window as unknown as { __above: number[] };
    seen.__above = [];
    const animate = Element.prototype.animate;
    Element.prototype.animate = function (frames, options) {
      if (this.matches("section[data-pane='sessions'] .row-slot"))
        for (const [, up] of JSON.stringify(frames).matchAll(/translateY\((-[\d.]+)px\)/g)) seen.__above.push(Number(up));
      return animate.call(this, frames, options);
    };
  });
  const top = async () => (await slots.nth(1).boundingBox())!.y;
  const before = await top();
  await moveToJuniper(page);
  await expect(page.getByTestId("session-move")).toHaveText("Moves to Juniper when it is done");
  await expect.poll(top).toBeGreaterThan(before + 10);
  const [above, below] = [(await slots.nth(0).boundingBox())!, (await slots.nth(1).boundingBox())!];
  expect(above.y + above.height).toBeLessThanOrEqual(below.y + 1);
  expect((await page.evaluate(() => (window as unknown as { __above: number[] }).__above)).filter((far) => far < -1)).toEqual([]);
});

test("one that could not move is here still, and can be sent again", async ({ page }) => {
  await setup(page);
  await set(page, { __takenIn: { state: "ended", outcome: { outcome: "failed", step: "files", reason: "No space left", left: null } } });
  await moveToJuniper(page);
  await expect(says(page)).toHaveText("It could not move to Juniper, so it is still here.");
  await expect(composer(page)).toBeEditable();
  await line(page).getByTestId("move-info").hover();
  await expect(page.getByTestId("move-info-tip")).toHaveText("Juniper stopped while placing the files: No space left.");
  await page.mouse.move(0, 0);
  await expect(page.getByTestId("move-info-tip")).toHaveCount(0);
  await shoot(page, "15-failed");
  await set(page, { __takenIn: undefined });
  await page.getByTestId("move-again").click();
  await expect(went(page)).toBeVisible();
});

test("a file that would stay here is asked about before anything stops", async ({ page }) => {
  await setup(page);
  await set(page, {
    __takeIn: { [HOST]: { lines: [{ kind: "leftOut", files: [{ path: "media/harbour-flyover.mov", reason: "tooLarge", size: 5e7 }], more: 0, level: "warn", text: "It stays.", id: "left" }] } },
  });
  await moveToJuniper(page);
  await expect(dialog(page)).toContainText("media/harbour-flyover.mov");
  await expect(dialog(page)).toContainText("too large");
  await expect(line(page)).toHaveCount(0);
  await expect(composer(page)).toBeEditable();
  expect(await calls(page, "sessionHold")).toEqual([]);
  await shoot(page, "09-left");
  await dialog(page).getByTestId("move-go").click();
  await expect(went(page)).toBeVisible();
});

test("an account missing there is asked about before anything stops, and another can be used", async ({ page }) => {
  await setup(page);
  await set(page, {
    __takeIn: { [HOST]: { lines: [{ kind: "noAccount", account: "Harbour", level: "refuse", text: "Not here.", id: "account" }] } },
  });
  await moveToJuniper(page);
  await expect(dialog(page)).toContainText("The Harbour account is not on Juniper.");
  await expect(dialog(page)).toContainText("You can still read the earlier messages there.");
  await expect(dialog(page).getByTestId("move-go")).toHaveCount(0);
  await expect(composer(page)).toBeEditable();
  expect(await calls(page, "sessionHold")).toEqual([]);
  await shoot(page, "10-account");
  await set(page, { __takeIn: {} });
  await dialog(page).getByTestId("move-other").click();
  await expect(went(page)).toBeVisible();
  const asked = (await calls(page, "takeIn")).map(([, , request]) => request as { claim?: string; account?: string | null });
  expect(asked.find((request) => request.claim !== undefined)?.account).toBe("Default");
});

test("an older Chord is refused by name, and the session goes on here", async ({ page }) => {
  await setup(page);
  await set(page, { __takeIn: { [HOST]: { state: "older" } } });
  await openMenu(page);
  await expect(page.getByTestId("session-menu-move-to-d-juniper")).toBeDisabled();
  await expect(page.getByTestId("session-menu-move-to-d-juniper-detail")).toHaveText("Needs a newer Chord");
});

for (const look of ["modern", "terminal"]) {
  test(`Move to is available without a machine list in the ${look} look`, async ({ page }) => {
    await setup(page, "over", false, look);
    const machines = await openMenu(page);
    await expect(machines.first()).toBeEnabled();
    await expect(page.getByTestId("session-submenu")).toBeInViewport({ ratio: 1 });
    await shoot(page, `no-list-${look}`);
    await machines.first().click();
    await expect(destination(page)).toBeVisible();
    await expect(chip(page, "Juniper")).toHaveAttribute("aria-pressed", "true");
  });
}

for (const look of ["modern", "terminal"]) {
  test(`Move to clones before the hold and passes its folder in ${look}`, async ({ page }) => {
    await setup(page, "over", false, look);
    await set(page, { __takeIn: { [HOST]: { lines: [{ kind: "noProject", level: "refuse", id: "p", text: "" }] } } });
    await openMenu(page);
    const item = page.getByTestId("session-menu-move-to-d-juniper");
    await expect(item).toContainText("Clones harbor-map there first");
    await expect(item).toBeEnabled();
    await shoot(page, "copy-menu-" + look);
    await item.click();
    await expect(says(page)).toContainText("Cloning harbor-map on Juniper");
    expect(await calls(page, "sessionHold")).toEqual([]);
    await shoot(page, "copy-progress-" + look);
    const folder = await page.evaluate(() => {
      const job = JSON.parse(sessionStorage.getItem("fake.jobs")!).at(-1);
      (window as unknown as { __clone(job: unknown): void }).__clone({ ...job, state: "complete" });
      return job.project.replace(/^chord:\/\/[^/]+/, "");
    });
    await expect(went(page)).toBeVisible();
    expect((await calls(page, "takeIn")).find(([, , request]) => (request as {claim?: string}).claim)?.[2]).toMatchObject({ folder });
  });
}

test("before an offer exists the destination checkout can ask for trust without holding the source", async ({ page }) => {
  await setup(page, "over", false);
  const folder = THERE.slice(HOST.length);
  await set(page, {
    __takeIn: { [HOST]: { unlisted: true, prerequisites: [] } },
    __heldProjects: { [HOST]: [{ path: folder, name: "checkout", identity: IDENTITY, inactive: true }] },
  });
  await agent(page, (agent, path) => agent.untrusted.add(path), THERE);
  await moveToJuniper(page);
  await expect(dialog(page).getByTestId("move-trust-target").locator(".plain")).toHaveText(folder);
  expect(await calls(page, "sessionHold")).toEqual([]);
});

test("a move checks the destination for an open checkout before cloning", async ({page}) => {
  await setup(page, "over", false);
  const folder = THERE.slice(HOST.length);
  await set(page, {
    __takeIn: { [HOST]: { lines: [{ kind: "noProject", level: "refuse", id: "p", text: "" }] } },
    __heldProjects: { [HOST]: [{ path: folder, name: "checkout", identity: IDENTITY, inactive: true }] },
  });
  await openMenu(page);
  await page.getByTestId("session-menu-move-to-d-juniper").click();
  await expect(went(page)).toBeVisible();
  expect((await calls(page, "takeIn")).find(([, , request]) => (request as {claim?: string}).claim)?.[2]).toMatchObject({ folder });
  expect(await page.evaluate(() => sessionStorage.getItem("fake.jobs"))).toBeNull();
});

test("a move without a machine list can be cancelled before the hold", async ({page}) => {
  await setup(page, "over", false);
  await set(page, {__takeIn: { [HOST]: { unlisted: true } }});
  await openMenu(page);
  const target = page.getByTestId("session-menu-move-to-d-juniper");
  await expect(target).toContainText("Clones harbor-map there first");
  await shoot(page, "unlisted");
  await target.click();
  await expect(says(page)).toContainText("24%");
  await expect(composer(page)).toBeEditable();
  await page.getByTestId("prepare-cancel").click();
  await expect(line(page)).toHaveCount(0);
  expect(await calls(page, "sessionHold")).toHaveLength(0);
});

for (const look of ["modern", "terminal"]) {
  test(`a sign-in warning survives restart and allows moving anyway in ${look}`, async ({ page }) => {
    await setup(page, "over", false, look);
    const warning = { __takeIn: { [HOST]: { signedOut: true, lines: [] } } };
    await set(page, warning);
    await moveToJuniper(page);
    await expect(dialog(page)).toContainText("signed out");
    await page.reload();
    await expect(says(page)).toContainText("signed out");
    await set(page, { ...warning, __takenIn: { state: "ended", outcome: {
      outcome: "failed", step: "files", reason: "Disk full", left: null,
    } } });
    await expect(page.getByTestId("move-dismiss")).toBeVisible();
    await page.getByTestId("move-again").click();
    await expect(dialog(page).getByTestId("move-go")).toHaveText("Move anyway");
    await shoot(page, `signed-out-${look}`);
    await dialog(page).getByTestId("move-go").click();
    await expect(says(page)).toContainText("could not move to Juniper");
    await page.reload();
    await expect(page.getByTestId("move-dismiss")).toBeVisible();
  });

  test(`an unlisted session asks before cloning and reports a later failure in ${look}`, async ({ page }) => {
    await setup(page, "over", false, look);
    await page.getByTestId("project-new-session").click();
    await startNew(page);
    const rows = page.getByTestId("session-row");
    await expect(rows).toHaveCount(2);
    await expect(rows.nth(1)).toContainText(ASKED);
    const other = rows.first();
    const part = row(page).getByTestId("session-move");
    const missing = { kind: "noAccount", account: "Work", level: "refuse", text: "", id: "account" };
    await set(page, {
      __goingOn: { context: look === "modern" ? 100_000 : 99_999, idle: 0, goesOn: false, briefing: null },
      __takeIn: { [HOST]: { unlisted: true, notesOn: true, prerequisites: [missing] } },
    });
    await openMenu(page);
    const item = page.getByTestId("session-menu-move-to-d-juniper");
    await expect(item).toContainText("Missing account: Work");
    await expect(item).toBeEnabled();
    await shoot(page, `missing-menu-${look}`);
    await item.click();
    await expect(dialog(page)).toContainText("The Work account is not on Juniper.");
    await expect(dialog(page)).toContainText(look === "modern"
      ? "Your first message there starts a new conversation from its notes"
      : "The whole conversation comes along");
    await expect(part).toBeVisible();
    await expect(dialog(page).getByTestId("move-other")).toBeVisible();
    expect(await calls(page, "sessionHold")).toEqual([]);
    expect(await page.evaluate(() => JSON.parse(sessionStorage.getItem("fake.jobs") ?? "[]"))).toHaveLength(0);
    await shoot(page, `missing-question-${look}`);
    await expect(line(page)).toHaveCount(0);
    await expect(part).toHaveText("Its move needs an answer");
    await set(page, {
      __takeIn: { [HOST]: { lines: [{ kind: "noProject", level: "refuse", id: "p", text: "" }] } },
      __takenIn: { state: "ended", outcome: { outcome: "failed", step: "files", reason: "No space left", left: null } },
    });
    await dialog(page).getByTestId("move-other").click();
    await expect(part).toHaveText("Moving to Juniper");
    await expect(line(page)).toHaveCount(0);
    await row(page).click();
    await expect(says(page)).toContainText("24%");
    await other.click();
    const folder = await page.evaluate(() => {
      const job = JSON.parse(sessionStorage.getItem("fake.jobs")!).at(-1);
      (window as unknown as { __clone(job: unknown): void }).__clone({ ...job, state: "complete" });
      return job.path.replace(/^chord:\/\/[^/]+/, "");
    });
    await expect(part).toHaveText("Could not move to Juniper");
    await expect(part).toBeInViewport();
    await expect(rows.nth(1)).toContainText(ASKED);
    await expect(line(page)).toHaveCount(0);
    await row(page).click();
    await expect(says(page)).toContainText("No space left");
    await expect(says(page)).toContainText(`cloned to ${folder} on Juniper`);
    await shoot(page, `missing-failed-${look}`);
    await page.getByTestId("move-dismiss").click();
    await expect(part).toHaveCount(0);
  });
}

async function twoSessions(page: Page) {
  await installFakeCore(page, {
    open: [HARBOR], projectIdentities: { [HARBOR]: { identity: IDENTITY } },
    settings: { integrated: ["claude-code"] },
  });
  await page.addInitScript(({ project, relay }) => {
    localStorage.setItem("fake.relay", JSON.stringify(relay));
    localStorage.setItem("chord.open", JSON.stringify({
      active: "front", open: ["front", "sleeping"].map(id => ({
        project, id, agent: "claude-code", startIn: null, model: null, kind: "integrated", spoken: true,
      })),
    }));
  }, { project: HARBOR, relay: RELAY });
  await page.goto("/");
  await page.evaluate(() => (window as unknown as { __setAccountOverview: (o: unknown) => void }).__setAccountOverview({
    signedIn: true, login: "fixture", keys: "held", sync: { state: "running" }, lastSynced: Date.now(), machineName: "Birch",
  }));
  await expect(composer(page)).toBeEditable();
}

test("a sleeping row opens its composer while the move needs an answer", async ({ page }) => {
  await twoSessions(page);
  await set(page, { __takeIn: { [HOST]: { lines: [{ kind: "noAccount", account: "Work", level: "refuse", id: "account", text: "" }] } } });
  const asleep = page.getByTestId("session-row").filter({ has: page.locator(".dot.dormant") });
  await asleep.click({ button: "right" });
  await page.getByTestId("session-menu-move-to").click();
  await page.getByTestId("session-menu-move-to-d-juniper").click();
  await expect(dialog(page)).toContainText("Work");
  await expect(composer(page)).toBeEditable();
});

test("the fake reports context without a briefing when notes are off", async ({ page }) => {
  await installFakeCore(page, { open: [HARBOR], settings: { notesOn: false } });
  await page.goto("/");
  await set(page, { __goingOn: { context: 120_000, idle: 7200, goesOn: true, briefing: "private" } });
  const result = await page.evaluate(() =>
    (window as unknown as { __CHORD_CORE__: { goingOn(options: object): Promise<unknown> } }).__CHORD_CORE__.goingOn({ always: true }));
  expect(result).toMatchObject({ context: 120_000, goesOn: false, briefing: null });
});

test("a failed upload says why on the line and leaves the session here", async ({ page }) => {
  await setup(page);
  await set(page, { __uploadFailure: "The account is full." });
  await moveToJuniper(page);
  await expect(says(page)).toHaveText("It could not move to Juniper, so it is still here. The account is full.");
  await expect(composer(page)).toBeEditable();
  expect((await calls(page, "sessionHold")).filter(([, , request]) => !(request as { cancel?: boolean }).cancel)).toHaveLength(2);
});

test("Move to refuses a missing conversation before cloning or holding", async ({ page }) => {
  await setup(page, "over", false);
  const reason = "No stored conversation was found for this session.";
  await set(page, {
    __missingConversation: reason,
    __takeIn: { [HOST]: { lines: [{ kind: "noProject", level: "refuse", id: "p", text: "" }] } },
  });
  await moveToJuniper(page);
  await expect(says(page)).toHaveText(`It could not move to Juniper, so it is still here. ${reason}`);
  await expect(composer(page)).toBeEditable();
  expect(await calls(page, "sessionHold")).toHaveLength(0);
  expect(await page.evaluate(() => JSON.parse(sessionStorage.getItem("fake.jobs") ?? "[]"))).toHaveLength(0);
});

for (const look of ["modern", "terminal"]) {
  test(`the palette sends the session on screen to an available machine in ${look}`, async ({ page }) => {
    await setup(page, "over", false, look);
    const missing = { kind: "noAccount", account: "Work", level: "refuse", id: "account", text: "" };
    await set(page, { __takeIn: {
      [HOST]: { lines: [missing], notesOn: false },
      "chord://m-attic": { unlisted: true },
    } });
    await page.keyboard.press("ControlOrMeta+Shift+P");
    const field = page.getByTestId("palette-field");
    const rows = page.getByTestId("palette-row");
    const palette = page.getByTestId("palette");
    const hints = page.getByTestId("palette-hints");
    await expect(field).toBeFocused();
    const width = await palette.evaluate(node => node.clientWidth);
    await field.fill("move");
    await expect(hints).toBeVisible();
    await expect(hints).toContainText("run");
    expect(await palette.evaluate(node => node.clientWidth)).toBe(width);
    await expect(rows.first()).toHaveText("Move this session to…");
    await shoot(page, `command-${look}`);
    await field.press("Enter");
    await expect(field).toHaveAttribute("placeholder", "Which machine");
    await expect(hints).toBeVisible();
    await expect(hints).toHaveText(/↵ move.*⌫ back.*esc close/);
    expect(await palette.evaluate(node => node.clientWidth)).toBe(width);
    await expect(rows.first()).toContainText("Missing account: Work");
    await expect(rows.nth(1)).toContainText("Clones harbor-map there first");
    await expect(rows.nth(2)).toContainText("Asleep since");
    await expect(rows.nth(2)).toHaveAttribute("aria-disabled", "true");
    await shoot(page, `palette-${look}`);
    await field.fill("Willow");
    await expect(hints).toHaveText("esc close");
    await field.press("Enter");
    await expect(field).toBeFocused();
    await field.fill("");
    await field.press("Backspace");
    await expect(field).toHaveValue("move");
    await field.press("Enter");
    await rows.first().click();
    await expect(dialog(page)).toContainText("Move to Juniper with the Default account?");
    await expect(dialog(page)).toContainText(ASKED);
    await shoot(page, `account-${look}`);
    await expect(dialog(page).getByTestId("move-cancel")).toBeEnabled();
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toHaveCount(0);
    expect(await calls(page, "sessionHold")).toEqual([]);
  });
}

test("late questions wait for the palette and each other over a different session", async ({ page }) => {
  await twoSessions(page);
  const rows = page.getByTestId("session-row");
  const asleep = rows.filter({ has: page.locator(".dot.dormant") });
  await expect(asleep).toHaveCount(1);
  // Hold each move's answer from the destination, leaving menu checks alone.
  await page.evaluate(() => {
    const w = window as unknown as {
      __CHORD_CORE__: { sessionTakeIn(host: string, request: object): Promise<unknown> };
      release: (() => void)[];
    };
    w.release = [];
    const read = w.__CHORD_CORE__.sessionTakeIn;
    w.__CHORD_CORE__.sessionTakeIn = async (host, request) => {
      if ("account" in request) await new Promise<void>(resolve => w.release.push(resolve));
      return read(host, request);
    };
  });
  const pending = () => page.evaluate(() => (window as unknown as { release: unknown[] }).release.length);
  const release = (account: string) => page.evaluate(account => {
    const w = window as unknown as { release: (() => void)[]; __takeIn: object };
    w.__takeIn = { "chord://m-juniper": { lines: [{ kind: "noAccount", account, level: "refuse", id: "account", text: "" }] } };
    w.release.shift()!();
  }, account);
  await asleep.click({ button: "right" });
  await page.getByTestId("session-menu-move-to").click();
  await page.getByTestId("session-menu-move-to-d-juniper").click();
  await expect.poll(pending).toBe(1);
  await rows.filter({ hasNot: page.getByTestId("session-move") }).click({ button: "right" });
  await page.getByTestId("session-menu-move-to").click();
  await page.getByTestId("session-menu-move-to-d-juniper").click();
  await expect.poll(pending).toBe(2);
  await page.getByTestId("project-new-session").click();
  await startNew(page);
  await expect(rows).toHaveCount(3);
  await composer(page).fill("An unsent draft");
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await expect(page.getByTestId("palette-field")).toBeFocused();
  await release("Work");
  await expect(rows.filter({ hasText: "Its move needs an answer" })).toHaveCount(1);
  await expect(dialog(page)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeFocused();
  await expect(dialog(page)).toContainText("The Work account");
  await expect(composer(page)).toHaveValue("An unsent draft");
  await release("Personal");
  await expect(rows.filter({ hasText: "Its move needs an answer" })).toHaveCount(2);
  await page.mouse.click(15, 15);
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toContainText("The Work account");
  await page.keyboard.press("Tab");
  await expect(dialog(page).getByTestId("move-cancel")).toBeFocused();
  await expect(dialog(page).getByTestId("move-cancel")).toBeEnabled();
  // Deliver the second click as soon as the replacement takes focus.
  await page.evaluate(() => {
    document.addEventListener("focusin", function clickAgain(event) {
      const node = event.target as HTMLElement;
      if (node.dataset.testid !== "move-dialog") return;
      document.removeEventListener("focusin", clickAgain);
      node.querySelector<HTMLButtonElement>('[data-testid="move-other"]')!.click();
    });
  });
  await page.keyboard.down("Escape");
  await expect(dialog(page)).toContainText("The Personal account");
  await expect(dialog(page)).toBeFocused();
  await expect(dialog(page).getByTestId("move-other")).toBeEnabled();
  await page.keyboard.down("Escape");
  await page.keyboard.up("Escape");
  await expect(dialog(page)).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toHaveCount(0);
  await expect(composer(page)).toBeFocused();
  await expect(composer(page)).toHaveValue("An unsent draft");
});

for (const look of ["modern", "terminal"]) {
  test(`a late machine refusal keeps the palette selection in place in ${look}`, async ({ page }) => {
    await setup(page, "over", false, look);
    await set(page, { __checksWait: true, __takeIn: {
      [HOST]: { state: "older" },
      "chord://m-attic": { lines: [{ kind: "noAccount", account: "Work", level: "refuse", id: "account", text: "" }], notesOn: false },
    } });
    await page.keyboard.press("ControlOrMeta+Shift+P");
    const field = page.getByTestId("palette-field");
    const rows = page.getByTestId("palette-row");
    await field.fill("move");
    await expect(rows).toHaveCount(1);
    await shoot(page, `late-command-${look}`);
    await field.press("Enter");
    await expect(rows.first()).toHaveAttribute("aria-selected", "true");
    await set(page, { __checksWait: false });
    await expect(rows.first()).toHaveAttribute("aria-disabled", "true");
    await field.press("Enter");
    await expect(field).toBeFocused();
    await field.press("ArrowDown");
    await expect(rows.nth(1)).toHaveAttribute("aria-selected", "true");
    await expect(rows.nth(1)).toContainText("Missing account: Work");
    await shoot(page, `late-palette-${look}`);
    await field.press("Enter");
    await expect(dialog(page)).toBeFocused();
    await expect(dialog(page)).toContainText("Move to Attic with the Default account?");
    await shoot(page, `dialog-${look}`);
    await expect(dialog(page).getByTestId("move-cancel")).toBeEnabled();
    await page.keyboard.press("Escape");
    await expect(dialog(page)).toHaveCount(0);
  });
}

test("a long reason wraps inside a disabled machine row", async ({ page }) => {
  await setup(page);
  const release = "preview-" + "a".repeat(120);
  await set(page, { __takeIn: { [HOST]: { lines: [
    { kind: "version", level: "refuse", id: "version", here: release, from: "2.0", text: "" },
  ] } } });
  await page.keyboard.press("ControlOrMeta+Shift+P");
  const field = page.getByTestId("palette-field");
  await field.fill("move");
  await field.press("Enter");
  const row = page.getByTestId("palette-row").filter({ hasText: "Juniper" });
  await expect(row).toHaveAttribute("aria-disabled", "true");
  const reason = row.getByTestId("palette-end");
  await expect(reason).toContainText(release);
  await expect(reason).toBeInViewport({ ratio: 1 });
  expect(await reason.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true);
  expect(await row.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true);
});

async function juniper(page: Page, state: "online" | "asleep" | "closed") {
  await page.evaluate(({ state, relay }) => {
    const host = relay.machines.find(m => m.machine === "m-juniper")!;
    host.state = state;
    host.choosable = state === "online";
    (window as unknown as { __setRelay(read: unknown): void }).__setRelay(relay);
  }, { state, relay: RELAY });
}

test("a stale first list after a move is read again without another click", async ({ page }) => {
  await setup(page);
  await listMachines(page, [listed("other", "Other session", "m-juniper", "Juniper")], IDENTITY, "harbor-map");
  await set(page, { __staleHeld: true });
  await moveToJuniper(page);
  await expect(went(page)).toBeVisible();
  await expect(composer(page)).toBeEditable();
  await page.getByTestId("elsewhere-machine").click();
  await expect(page.getByTestId("machine-move-here")).toBeEnabled();
});

test("typing survives the machine sleeping and waking after a move", async ({ page }) => {
  await setup(page);
  await moveToJuniper(page);
  await expect(went(page)).toBeVisible();
  await composer(page).fill("Finish this later");
  await shoot(page, "live");
  await tellRemote(page, dropped(HOST));
  await expect(page.getByTestId("moved-composer")).toBeVisible();
  await expect(composer(page)).toHaveCount(0);
  await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [] });
  await expect(composer(page)).toHaveValue("Finish this later");
  await juniper(page, "asleep");
  await expect(says(page)).toContainText("Juniper is asleep");
  await expect(says(page)).toContainText("live");
  await expect(says(page)).toContainText(/copy from \d+:\d+/);
  await expect(page.getByTestId("moved-composer")).toHaveText("Finish this later");
  await expect(page.getByText(/^Changes on this (Mac|PC|computer)$/)).toBeVisible();
  await expect(composer(page)).toHaveCount(0);
  await expect(page.getByTestId("moved-bring-back")).toBeDisabled();
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await expect(row(page).getByTestId("session-moved-note")).toHaveText("Asleep");
  const rect = await line(page).boundingBox();
  const field = await page.getByTestId("moved-composer").boundingBox();
  expect(rect!.y + rect!.height).toBeLessThanOrEqual(field!.y);
  expect(field!.y - rect!.y - rect!.height).toBeLessThan(20);
  await shoot(page, "unreachable");
  await juniper(page, "online");
  await expect(composer(page)).toHaveValue("Finish this later");
  await composer(page).press("Enter");
  await expect(page.getByTestId("moved-here-undo")).toHaveCount(0);
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __integrated: FakeIntegrated }).__integrated.calls.filter(c => c.method === "send"),
  )).toMatchObject([{ text: ASKED }, { text: "Finish this later", id: expect.stringMatching(/^chord:\/\/m-juniper#/) }]);
});

test("a reload finds a session Juniper has already given back", async ({ page }) => {
  const token = await setup(page);
  await moveToJuniper(page);
  await expect(destination(page)).toBeVisible();
  await page.waitForFunction(token => {
    const rows = JSON.parse(localStorage.getItem("chord.open")!).open;
    return rows.filter((s: { token: string }) => s.token === token).length === 2 &&
      JSON.parse(localStorage.getItem("chord.sent")!)[token]?.at != null;
  }, token);
  await page.addInitScript(() => {
    const w = window as unknown as { __setAccountOverview(input: object): void };
    w.__setAccountOverview({ signedIn: true, login: "ada", keys: "held", sync: { state: "running" }, movedAway: [] });
  });
  await page.reload();
  await expect(page.locator(".session.on").getByTestId("session-row")).toContainText(ASKED);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
  await composer(page).fill("After reloading");
  await composer(page).press("Enter");
  await expect.poll(() => page.evaluate(() =>
    (window as unknown as { __integrated: FakeIntegrated }).__integrated.calls.filter(c => c.method === "send"),
  )).toMatchObject([{ text: "After reloading", id: expect.stringMatching(/^int-/) }]);
});

test("after a restart the sleeping home opens live when it wakes", async ({ page }) => {
  const token = await setup(page);
  const held = await page.evaluate(() => (window as unknown as { __goesTo: { held: object } }).__goesTo.held);
  await moveToJuniper(page);
  await expect(went(page)).toBeVisible();
  await page.addInitScript(({ token, held }) => {
    const at = JSON.parse(localStorage.getItem("chord.sent")!)[token].at;
    Object.assign(window, { __heldRows: [held] });
    (window as unknown as { __setAccountOverview(o: unknown): void }).__setAccountOverview({
      signedIn: true, login: "ada", keys: "held", sync: { state: "running" },
      movedAway: [{ token, machineId: "d-juniper", machine: "Juniper", stage: "done", at, kept: null }],
    });
    const read = JSON.parse(localStorage.getItem("fake.relay")!);
    Object.assign(read.machines[1], { state: "asleep", choosable: false });
    localStorage.setItem("fake.relay", JSON.stringify(read));
  }, { token, held });
  await page.reload();
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await row(page).click();
  await expect(says(page)).toContainText("Juniper is asleep");
  await juniper(page, "online");
  await expect(composer(page)).toBeEditable();
  await expect(page.getByTestId("elsewhere-machine")).toHaveText("Juniper");
  await expect(page.getByTestId("moved-here-undo")).toBeVisible();
});

test("the row under a starter follows the terminal on its new machine", async ({ page }) => {
  await setup(page);
  await page.evaluate(project => {
    (window as unknown as { __conductRequest(call: unknown): void }).__conductRequest({
      id: "start-child", tool: "start", arguments: { project, prompt: "Check tides", name: "Check tides" },
      cwd: project, session: "integrated-session-1",
    });
  }, HARBOR);
  const child = page.getByTestId("started-session").filter({ hasText: "Check tides" });
  await expect(child).toBeVisible();
  const run = HOST + "#pty-8";
  await page.waitForFunction(() => {
    const w = window as unknown as { __sessionsHere: { title: string }[][] };
    return w.__sessionsHere.at(-1)?.some(row => row.title === "Check tides");
  });
  await page.evaluate(run => {
    const w = window as unknown as {
      __sessionsHere: { title: string; token: string }[][];
      __goesTo: { held: object };
      __heldRows: object[];
      __setAccountOverview(input: object): void;
    };
    const { token } = w.__sessionsHere.at(-1)!.find(row => row.title === "Check tides")!;
    localStorage.setItem("fake.remotePtys", JSON.stringify([run]));
    w.__heldRows = [{ ...w.__goesTo.held, token, title: "Check tides", terminal: true, run }];
    w.__setAccountOverview({
      signedIn: true, login: "ada", keys: "held", sync: { state: "running" },
      movedAway: [{ token, machineId: "d-juniper", machine: "Juniper", stage: "done", at: Date.now(), kept: null }],
    });
  }, run);
  await expect(child.getByTestId("session-moved")).toHaveText("Juniper");
  await child.click();
  await expect(page.getByTestId("terminal").locator(".xterm-rows")).toContainText(`kept on the machine: ${run}`);
  await expect(page.locator(".session.on").getByTestId("elsewhere-row")).toContainText("Check tides");
  await expect(child).toHaveCount(0);
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await expect(child.getByTestId("session-moved")).toHaveText("Juniper");
  expect(await page.evaluate(() => (window as unknown as { __spawns?: unknown[] }).__spawns ?? [])).toEqual([]);
});

test("the destination is selected from This Mac even before the watched row arrives", async ({ page }) => {
  await setup(page);
  await listMachines(page, [listed("other", "Other session", "m-juniper", "Juniper")], IDENTITY, "harbor-map");
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await moveToJuniper(page);
  await expect(went(page)).toBeVisible();
  await expect(chip(page, "Juniper")).toHaveAttribute("aria-pressed", "true");
  await expect(destination(page)).toBeVisible();
  await expect(page.getByTestId("moved-here-undo")).toBeVisible();
  await shoot(page, "destination");
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await expect(row(page).getByTestId("session-moved")).toHaveText("Juniper");
  await row(page).click();
  await expect(chip(page, "Juniper")).toHaveAttribute("aria-pressed", "true");
  await expect(destination(page)).toBeVisible();
});

test("finishing a move leaves a different session and its filter alone", async ({ page }) => {
  const token = await setup(page);
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await set(page, { __taking: { state: "working", late: false, progress: { token, step: "conversation", state: "loading" } } });
  await moveToJuniper(page);
  await expect(says(page)).toContainText("Moving to Juniper");
  await page.getByTestId("project-new-session").click();
  await startNew(page);
  await composer(page).fill("Stay here");
  await set(page, { __taking: null });
  await expect(row(page).getByTestId("session-moved")).toHaveText("Juniper");
  await expect(composer(page)).toHaveValue("Stay here");
  await expect(chip(page, /^This (Mac|PC|computer)$/)).toHaveAttribute("aria-pressed", "true");
});

test("removing the source row leaves the live session on its computer", async ({ page }) => {
  const token = await setup(page);
  await moveToJuniper(page);
  await expect(went(page)).toBeVisible();
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await row(page).click({ button: "right" });
  const menu = page.getByTestId("session-menu");
  await expect(menu).not.toContainText(/Reopen|Resume whole|Fork|Stop|Archive/);
  await expect(menu.getByText("Move here")).toBeEnabled();
  await shoot(page, "source-menu");
  await menu.getByText(/^Remove from this (Mac|PC|computer)’s list$/).click();
  await expect(row(page)).toHaveCount(0);
  await expect(composer(page)).toBeEditable();
  await chip(page, "Juniper").click();
  await expect(destination(page)).toBeVisible();
  await composer(page).fill("Keep working");
  await composer(page).press("Enter");
  await expect.poll(() => page.evaluate(() => {
    const w = window as unknown as { __integrated: FakeIntegrated };
    return w.__integrated.calls.filter(c => c.method === "send").at(-1)?.text;
  })).toBe("Keep working");
  const effects = await page.evaluate(() => {
    const w = window as unknown as { __integrated: FakeIntegrated; __sessionsGone?: string[] };
    return { gone: w.__sessionsGone ?? [], stops: w.__integrated.calls.filter(c => c.method === "stop" && c.id.startsWith("chord://")) };
  });
  expect(effects.gone).not.toContain(token);
  expect(effects.stops).toEqual([]);
});

test("removing the shortcut still lets Undo return the draft to this Mac", async ({ page }) => {
  await setup(page);
  await moveToJuniper(page);
  await expect(went(page)).toBeVisible();
  await composer(page).fill("Bring this back");
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await row(page).click({ button: "right" });
  await page.getByTestId("session-menu-remove-here").click();
  await expect(row(page)).toHaveCount(0);
  await page.getByTestId("moved-here-undo").click();
  await expect(row(page)).toBeVisible();
  await expect(composer(page)).toHaveValue("Bring this back");
});

test("sending a background row leaves the foreground draft in place", async ({ page }) => {
  await setup(page);
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await page.getByTestId("project-new-session").click();
  await startNew(page);
  await composer(page).fill("Still writing");
  await moveToJuniper(page);
  await expect(row(page).getByTestId("session-moved")).toHaveText("Juniper");
  await expect(composer(page)).toHaveValue("Still writing");
  await expect(chip(page, /^This (Mac|PC|computer)$/)).toHaveAttribute("aria-pressed", "true");
});

async function newHome(page: Page, token: string, name: string, stage = "done", deleted = false) {
  await page.evaluate(({ token, name, stage, deleted }) => {
    const w = window as unknown as { __setAccountOverview(input: object): void };
    w.__setAccountOverview({
      signedIn: true, login: "ada", keys: "held", sync: { state: "running" },
      movedAway: [{ token, machineId: "d-" + name.toLowerCase(), machine: name, stage, at: Date.now(), deleted, kept: null }],
    });
  }, { token, name, stage, deleted });
}

test("brief reconnects keep the composer focused and the machine selected", async ({ page }) => {
  await setup(page);
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await moveToJuniper(page);
  await expect(went(page)).toBeVisible();
  await composer(page).fill("Half");
  for (const kind of ["relay", "host"]) {
    if (kind === "host") await tellRemote(page, dropped(HOST));
    else await page.evaluate(r => (window as unknown as { __setRelay(input: object): void }).__setRelay({
      ...r, relay: { state: "connecting" },
    }), RELAY);
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    await page.keyboard.type(" more");
    await expect(composer(page)).toBeFocused();
    if (kind === "host") await shoot(page, "reconnecting");
    await expect(chip(page, "Juniper")).toHaveAttribute("aria-pressed", "true");
    if (kind === "host") await tellRemote(page, { host: HOST, state: "connected", resumed: true, ended: [] });
    else await juniper(page, "online");
  }
  await expect(composer(page)).toHaveValue("Half more more");
});

test("a connection reset retries without another pick", async ({ page }) => {
  const token = await setup(page);
  await page.evaluate(() => {
    const w = window as unknown as { __goesTo: { held: object }; __heldRows: object[] };
    w.__heldRows = [w.__goesTo.held];
    localStorage.setItem("fake.relayOpenFails", "connection reset");
  });
  await newHome(page, token, "Juniper");
  await expect(says(page)).toContainText("connection reset");
  await shoot(page, "retry");
  await page.evaluate(() => localStorage.removeItem("fake.relayOpenFails"));
  await expect(composer(page)).toBeEditable({ timeout: 15000 });
});

test("the draft follows a third machine and the previous attachment leaves Go to", async ({ page }) => {
  const token = await setup(page);
  await moveToJuniper(page);
  await expect(went(page)).toBeVisible();
  await composer(page).fill("Draft for Attic");
  await page.evaluate(() => {
    const w = window as unknown as { __heldRows: object[] };
    w.__heldRows = [{ ...w.__heldRows[0], project: "chord://m-attic/Users/ada/harbor-map", run: null }];
  });
  await newHome(page, token, "Attic");
  await expect(page.getByTestId("elsewhere-machine")).toHaveText("Attic");
  await expect(composer(page)).toHaveValue("Draft for Attic");
  await shoot(page, "third");
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await row(page).hover();
  const remove = page.locator(".session").filter({ has: row(page) }).getByTestId("close-session");
  await expect(remove).toHaveAttribute("title", /^Remove from this (Mac|PC|computer)’s list$/);
  await remove.click();
  await expect(row(page)).toHaveCount(0);
  await page.keyboard.press("ControlOrMeta+p");
  // It is the one on screen, so it is found by typing.
  const result = page.getByTestId("palette-row").filter({ hasText: ASKED });
  await expect(page.getByTestId("palette-field")).toBeFocused();
  await expect(result).toHaveCount(0);
  await page.keyboard.type("berth");
  await expect(result).toHaveCount(1);
  await expect(result.getByTestId("palette-machine")).toHaveText("Attic");
  await shoot(page, "removed-palette");
});

test("only a settled child has × to remove it from the list", async ({ page }) => {
  await setup(page);
  await page.evaluate(project => {
    (window as unknown as { __conductRequest(call: unknown): void }).__conductRequest({
      id: "start-child", tool: "start", arguments: { project, prompt: "Check tides", name: "Check tides" },
      cwd: project, session: "integrated-session-1",
    });
  }, HARBOR);
  const child = page.locator(".session.kid").filter({ hasText: "Check tides" });
  const token = await page.waitForFunction(() => {
    const w = window as unknown as { __sessionsHere: { title: string; token: string }[][] };
    return w.__sessionsHere.at(-1)?.find(row => row.title === "Check tides")?.token;
  });
  await newHome(page, (await token.jsonValue())!, "Juniper", "turn");
  await expect(child.getByTestId("session-moved")).toBeVisible();
  await expect(child.getByTestId("close-session")).toHaveCount(0);
  await child.hover();
  await shoot(page, "finishing-turn");
  await newHome(page, (await token.jsonValue())!, "Juniper");
  await expect(child.getByTestId("close-session")).toHaveAttribute("title", /^Remove from this (Mac|PC|computer)’s list$/);
});

test("a closed machine explains how to open it without promising a reconnect", async ({ page }) => {
  await setup(page);
  await moveToJuniper(page);
  await expect(went(page)).toBeVisible();
  await juniper(page, "closed");
  await expect(says(page)).toContainText("not open");
  await expect(says(page)).not.toContainText("turns live");
  await page.getByTestId("move-info").hover();
  await expect(page.getByTestId("move-info-tip")).toContainText("Settings");
  await shoot(page, "closed");
});

for (const state of ["keeping", "deleted"] as const) {
  test(`a ${state} copy offers only applicable actions`, async ({ page }) => {
    const token = await setup(page);
    await newHome(page, token, "Juniper", state === "keeping" ? state : "done", state === "deleted");
    await expect(page.getByTestId("moved-away")).toBeVisible();
    await row(page).click({ button: "right" });
    await expect(page.getByTestId("session-menu")).not.toContainText(/Reopen|Resume whole|Fork|Stop/);
    await expect(page.getByTestId("session-menu-copy")).toBeVisible();
    await shoot(page, state + "-menu");
  });
}

for (const problem of ["old", "terminal"] as const) {
  test(`a blocked ${problem} opening gives a next step`, async ({ page }) => {
    const token = await setup(page);
    await page.evaluate(problem => {
      const w = window as unknown as { __goesTo: { held: object }; __heldRows: object[] };
      w.__heldRows = [{ ...w.__goesTo.held, terminal: true, run: null }];
      if (problem === "old") localStorage.setItem("fake.relayOpenFails", "no such method");
    }, problem);
    await newHome(page, token, "Juniper");
    await expect(says(page)).toContainText(problem === "old" ? "updated" : "started on Juniper");
    await expect(says(page)).not.toContainText("turns live");
    await shoot(page, problem + "-blocked");
  });
}

test("a removed row stays hidden when the account arrives after restart", async ({ page }) => {
  const token = await setup(page);
  await moveToJuniper(page);
  await expect(went(page)).toBeVisible();
  await chip(page, /^This (Mac|PC|computer)$/).click();
  await row(page).click({ button: "right" });
  await page.getByTestId("session-menu-remove-here").click();
  await expect(row(page)).toHaveCount(0);
  const at = await page.waitForFunction(() => JSON.parse(localStorage.getItem("chord.open")!).open
    .find((s: { removedHere?: number }) => s.removedHere)?.removedHere);
  const removed = await at.jsonValue();
  await page.reload();
  await expect(page.getByTestId("status-bar")).toBeVisible();
  await page.evaluate(({ token, at }) => {
    const w = window as unknown as { __setAccountOverview(input: object): void };
    w.__setAccountOverview({ signedIn: true, keys: "held", sync: { state: "running" }, movedAway: [
      { token, machineId: "d-juniper", machine: "Juniper", stage: "done", at, kept: null },
    ] });
  }, { token, at: removed });
  await expect(page.getByTestId("project-head").first()).toBeVisible();
  await expect(row(page)).toHaveCount(0);
});
