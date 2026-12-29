import { expect, test, type Page } from "@playwright/test";
import type { MachineList, MachineRow } from "../../src/lib/core";
import { installFakeCore, startNew } from "./fake";

const identity = { remote: "example.org/team/harbor-map" };
const path = "/work/harbor-map";
const now = Date.now();
function row(title: string, extra: Partial<MachineRow> = {}): MachineRow {
  return {
    token: title, project: path, title, harness: "claude-code", conversation: title,
    harnessAccount: null, started: now - 60_000, lastTurn: now - 60_000,
    running: false, cwd: null, run: null, model: null, unread: false, terminal: false,
    waits: null, profile: null, ...extra,
  };
}
function computer(name: string, rows: MachineRow[] = []): MachineList {
  return {
    device: "device-" + name, machine: name, name, platform: "linux", state: "online",
    lastSeen: Math.floor(now / 1000), rows,
    projects: [{ path, identity, name: "harbor-map", inactive: false }],
  };
}
const juniper = computer("Juniper", [
  row("Tide times on the map", { waits: "permission", unread: true, waitsFor: "Which harbour goes first?" }),
  row("Offline map tiles", { running: true, lastLine: "Running the tests" }),
  row("Glaze calculator", { project: "/kiln-log", lastLine: "Ready to look at" }),
  ...Array.from({ length: 6 }, (_, i) => row("Past " + i, { earlier: true })),
]);
juniper.projects.push({ path: "/kiln-log", identity: null, name: "kiln-log", inactive: false },
  ...["one","two","three"].map(name => ({ path: "/" + name, name, identity: null, inactive: true })));
const attic = computer("Attic", [row("Nightly import", { lastLine: "All 412 came in" })]);

const pane = (page: Page) => page.locator("section[data-pane=sessions]");
const chip = (page: Page, name: string) => page.getByTestId("machine-chip").filter({ hasText: name });
const rows = (page: Page) => page.getByTestId("elsewhere-row");
async function boot(page: Page, machines: MachineList[], open = [path]) {
  await installFakeCore(page, { open, projectIdentities: { [path]: { identity } }, settings: { integrated: ["claude-code"], look: "modern", appearance: "light" } });
  await page.addInitScript(machines => {
    localStorage.setItem("fake.machineLists", JSON.stringify(machines));
    localStorage.setItem("fake.relay", JSON.stringify({ relay: { state: "connected" },
      machines: machines.map(m => ({ ...m, choosable: true, chordVersion: "1.0" })) }));
    Object.assign(window, { __heldRows: machines.flatMap(m => m.rows.map(row => ({ ...row, project: "chord://" + m.machine + row.project }))) });
  }, machines);
  await page.goto("/");
  await expect(page.getByTestId("sessions-nav")).toBeVisible();
}
async function update(page: Page, machines: MachineList[]) {
  await page.evaluate(m => (window as unknown as {__setMachineLists: (m: MachineList[]) => void}).__setMachineLists(m), machines);
}
async function shot(page: Page, name: string) {
  if (process.env.CHORD_MACHINE_SHOTS)
    await pane(page).screenshot({ path: process.env.CHORD_MACHINE_SHOTS + "/" + name + ".png", animations: "disabled" });
}

test("the keyboard picks a list without switching conversations, All groups by identity and folds stay separate", async ({ page }) => {
  await boot(page, [juniper, attic]);
  await expect(page.getByRole("group", { name: "Machines" })).toBeVisible();
  await expect(chip(page,"This")).toHaveAttribute("aria-pressed","true");
  await expect(chip(page,"Juniper")).toHaveText("Juniper1");
  await page.getByTestId("new-session").click();
  await startNew(page);
  await page.getByTestId("composer-input").fill("Keep this draft");
  await shot(page, "here");
  await page.getByTestId("sessions-nav").focus();
  await page.keyboard.press("Home");
  for (let i=0; i<4; i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  await expect(chip(page, "Juniper")).toHaveAttribute("aria-pressed", "true");
  await expect(page.getByTestId("composer-input")).toHaveValue("Keep this draft");
  await expect(rows(page)).toHaveCount(3);
  await expect(page.getByTestId("earlier-fold")).toContainText("6");
  await expect(page.getByTestId("inactive-fold")).toContainText("3");
  await shot(page, "juniper");
  await page.getByTestId("earlier-fold").click();
  await expect(rows(page)).toHaveCount(9);
  await page.getByTestId("project-fold").first().click();
  await chip(page,"All").click();
  await expect(page.getByTestId("project-head")).toHaveCount(2);
  await expect(page.getByTestId("elsewhere-row-machine")).toHaveCount(4);
  await shot(page, "all");
  await chip(page,"Juniper").click();
  await expect(page.getByTestId("project-fold").first()).toHaveAttribute("aria-expanded", "false");
  await page.getByTestId("project-fold").first().click();
  await expect(rows(page)).toHaveCount(9);
  await page.reload();
  await expect(chip(page,"Juniper")).toHaveAttribute("aria-pressed", "true");
  await update(page, [attic]);
  await expect(chip(page,"This")).toHaveAttribute("aria-pressed","true");
  await update(page, []);
  await expect(page.getByTestId("machine-chips")).toHaveCount(0);
});

test("overflow fits while dragging, counts hidden requests and promotes a long name", async ({ page }) => {
  const name = "Build server in the cellar with a very long name";
  // "This computer" takes more of the row than "This Mac".
  const sessions = process.platform === "darwin" ? 200 : 270;
  await page.addInitScript(sessions => localStorage.setItem("chord.layout", JSON.stringify({ sessions })), sessions);
  await boot(page, [computer("Juniper"), computer("Attic", [row("Review", { unread: true })]), computer(name), { ...computer("Willow"), state: "asleep" }]);
  const more = page.getByTestId("machine-more");
  await expect(more).toContainText("+");
  await more.click();
  const menu = page.getByTestId("machine-overflow-menu");
  await expect(menu).toContainText(name);
  await shot(page, "more");
  await menu.getByText(name).click();
  await expect(chip(page,name)).toHaveAttribute("aria-pressed","true");
  await shot(page, "morepicked");
  const handle = (await page.getByRole("separator", { name: "Resize projects and sessions" }).boundingBox())!;
  await page.mouse.move(handle.x + handle.width / 2, handle.y + 100);
  await page.mouse.down();
  for (const delta of [80, -40, 0]) {
    await page.mouse.move(handle.x + handle.width / 2 + delta, handle.y + 100);
    await expect.poll(() => page.getByTestId("machine-chips").evaluate(el => el.scrollWidth <= el.clientWidth && el.clientHeight === 35)).toBe(true);
  }
  await page.mouse.up();
  await page.setViewportSize({ width: 800, height: 640 });
  await page.keyboard.press("ControlOrMeta+b");
  if (process.platform === "darwin") {
    await expect(more).toContainText(name);
    await shot(page, "narrow");
    await more.click();
    await expect(menu.getByText("All")).toBeVisible();
  }
});

for (const [state, words] of [
  ["asleep","Asleep since"], ["offline","Offline since"], ["closed","not open to your other machines"],
  ["connecting","Connecting"], ["update","Update Chord on Juniper"], ["app_update","Update Chord on this computer"],
] as const) test("the list explains " + state, async ({ page }) => {
  await boot(page, [{ ...juniper, state, ...(state === "closed" ? { rows: [], projects: [] } : {}) }, attic]);
  await chip(page,"Juniper").click();
  await expect(page.getByTestId("machine-status")).toContainText(words);
  await shot(page, state);
  if (state === "asleep" || state === "offline") {
    await expect(page.getByTestId("project-section").first()).toHaveCSS("opacity","0.55");
    await rows(page).first().click();
    await expect(page.getByTestId("project-error")).toContainText(state);
  }
});

test("search opens a session without a local project, shares marks and highlights both views", async ({ page }) => {
  const remote = computer("Juniper", [row("Only there", { unread: true })]);
  await boot(page, [remote], []);
  await page.getByTestId("go-to").click();
  await page.keyboard.type("Only there");
  await expect(page.getByTestId("palette-machine")).toHaveText("Juniper");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(chip(page,"Juniper")).toHaveText("Juniper");
  await expect(page.locator(".session.on")).toContainText("Only there");
  await chip(page,"All").click();
  await expect(page.locator(".session.on")).toContainText("Only there");
  await rows(page).click({ button: "right" });
  await page.getByTestId("session-menu-unread").click();
  await expect(chip(page,"Juniper")).toHaveText("Juniper1");
  await update(page, [computer("Juniper", [row("Only there")])]);
  await expect(chip(page,"Juniper")).toHaveText("Juniper");
});

test("the picked machine owns project actions and the new session", async ({ page }) => {
  await boot(page, [attic]);
  await chip(page,"Attic").click();
  for (const action of ["open","new","clone"]) {
    await page.getByTestId("sessions-menu").click();
    await page.getByTestId(action + "-project").click();
    await expect(page.getByTestId("remote").locator("h2")).toContainText("Attic");
    await expect(page.getByTestId("project-choice-" + action)).toHaveAttribute("aria-checked","true");
    await page.getByTestId("remote-close").click();
  }
  await page.getByTestId("new-session").click();
  await startNew(page);
  await expect(page.getByTestId("session-row")).toBeVisible();
  await chip(page, "This").click();
  await expect(page.getByTestId("session-row")).toHaveCount(0);
});

test("a thousand quiet rows fold while a request stays visible", async ({ page }) => {
  await boot(page, [computer("Juniper", Array.from({length: 1000}, (_,i) => row("Session " + i, { unread: i === 999 })))]);
  await chip(page,"Juniper").click();
  await expect(rows(page)).toHaveCount(2);
  await expect(page.getByTestId("earlier-fold")).toContainText("998");
  await expect(rows(page).last()).toContainText("Session 999");
});

for (const look of ["modern", "terminal"]) for (const appearance of ["light", "dark"]) {
  test(`${look} ${appearance} keeps the row inside a 244 pixel pane`, async ({ page }) => {
    await page.setViewportSize({ width: 800, height: 640 });
    await page.addInitScript(() => localStorage.setItem("chord.layout", JSON.stringify({ sessions: 244 })));
    await boot(page, [juniper, attic]);
    await page.evaluate(settings => (window as unknown as {__settingsChanged: (s: unknown) => void}).__settingsChanged(settings), { look, appearance });
    await expect(page.locator("html")).toHaveAttribute("data-theme", appearance);
    if (look === "terminal") await expect(page.locator("html")).not.toHaveAttribute("data-look");
    const bar = page.getByTestId("machine-chips");
    const prefix = look + "-" + appearance + "-";
    await expect(chip(page,"This")).toBeVisible();
    await shot(page, prefix + "here");
    await chip(page,"Juniper").click();
    await shot(page, prefix + "juniper");
    await chip(page,"All").click();
    await expect(page.getByTestId("project-head")).toHaveCount(2);
    await shot(page, prefix + "all");
    const long = "Build server in the cellar";
    await update(page, [computer("Juniper"), computer("Attic", [row("Review", { unread: true })]), computer(long, attic.rows), { ...computer("Willow"), state: "asleep" }]);
    const more = page.getByTestId("machine-more");
    await expect(more).toContainText("+");
    await more.click();
    await expect(page.getByTestId("machine-overflow-menu")).toContainText(long);
    await shot(page, prefix + "more");
    await page.getByTestId("machine-overflow-menu").getByText(long).click();
    await expect(chip(page,long)).toHaveAttribute("aria-pressed","true");
    await expect.poll(() => bar.evaluate(el => el.clientWidth >= el.scrollWidth)).toBe(true);
    await shot(page, prefix + "morepicked");
    await update(page, [{ ...juniper, state: "asleep" }, attic]);
    await chip(page,"Juniper").click();
    await expect(page.getByTestId("machine-status")).toContainText("Asleep");
    await shot(page, prefix + "asleep");
    await update(page, [{ ...computer("Juniper"), state: "closed", projects: [] }, attic]);
    await expect(page.getByTestId("machine-status")).toContainText("Settings");
    await shot(page, prefix + "closed");
  });
}

test("the command palette finds a tagged session and opening it again clears a new mark", async ({ page }) => {
  await boot(page, [computer("Juniper", [row("Window latch")])]);
  await page.getByTestId("go-to").waitFor();
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await page.keyboard.type("Window latch");
  await expect(page.getByTestId("palette-machine")).toHaveText("Juniper");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await rows(page).click({ button: "right" });
  await page.getByTestId("session-menu-unread").click();
  await expect(chip(page, "Juniper")).toHaveText("Juniper1");
  await rows(page).click();
  await expect(chip(page, "Juniper")).toHaveText("Juniper");
});

test("a remote project can be filed and woken before starting a session here", async ({ page }) => {
  await boot(page, [attic]);
  await chip(page, "Attic").click();
  await page.getByTestId("project-head").click({ button: "right" });
  await page.getByTestId("project-menu-inactive").click();
  await page.getByTestId("inactive-fold").click();
  await expect(page.getByTestId("inactive-project")).toContainText("harbor-map");
  await page.getByTestId("inactive-project").click();
  await expect(rows(page)).toContainText("Nightly import");
  await page.getByTestId("project-head").click({ button: "right" });
  await expect(page.getByTestId("project-menu-disconnect")).toBeVisible();
});

test("arrow keys reach the overflow menu and promote its picked computer", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("chord.layout", JSON.stringify({ sessions: 244 })));
  await boot(page, [computer("Juniper"), attic, computer("Build server"), computer("Willow")]);
  await page.getByTestId("sessions-nav").focus();
  await page.keyboard.press("Home");
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("machine-overflow-menu")).toBeVisible();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(chip(page, "Build server")).toHaveAttribute("aria-pressed", "true");
});

test("Go to orders both machines by activity and losing the last peer restores the original space", async ({ page }) => {
  await boot(page, []);
  const header = page.getByTestId("project-head");
  await expect(header).toBeVisible();
  const top = await header.evaluate(el => el.getBoundingClientRect().top);
  await update(page, [computer("Juniper", [row("Earlier visit")]), computer("Attic", [row("Later visit", { lastTurn: now })])]);
  await page.getByTestId("go-to").click();
  await page.keyboard.type("visit");
  await expect(page.getByTestId("palette-machine")).toHaveText(["Attic", "Juniper"]);
  await page.keyboard.press("Escape");
  await chip(page, "Juniper").click();
  await update(page, []);
  await expect(page.getByTestId("machine-chips")).toHaveCount(0);
  await expect.poll(() => header.evaluate(el => el.getBoundingClientRect().top)).toBe(top);
});

test("an unknown roster preserves the window pick until membership is confirmed", async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem("chord.machine.main", "device-Juniper");
    localStorage.setItem("fake.machinesUnknown", "true");
  });
  await boot(page, []);
  await expect(page.getByTestId("project-head")).toBeVisible();
  await update(page, [juniper]);
  await expect(chip(page, "Juniper")).toHaveAttribute("aria-pressed", "true");
  await update(page, []);
  await expect.poll(() => page.evaluate(() => localStorage.getItem("chord.machine.main"))).toBe("here");
});

test("pressing an attached session returns to it offline", async ({ page }) => {
  await boot(page, [attic]);
  await chip(page, "Attic").click();
  await rows(page).click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await chip(page, "This").click();
  await page.locator(".project-row").click();
  await update(page, [{ ...attic, state: "offline" }]);
  await chip(page, "Attic").click();
  await rows(page).click();
  await expect(page.locator(".session.on")).toContainText("Nightly import");
  await expect(page.getByTestId("project-error")).toHaveCount(0);
});

test("marks leave every button in place and an asleep button names its state", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("chord.layout", JSON.stringify({ sessions: 244 })));
  const peer = computer("Juniper", [row("Review")]);
  await boot(page, [peer, attic]);
  const positions = () => page.locator(".bar > button").evaluateAll(buttons => buttons.map(b => b.getBoundingClientRect().x));
  await expect(chip(page, "Juniper")).toBeVisible();
  const before = await positions();
  await update(page, [computer("Juniper", [row("Review", { unread: true })]), attic]);
  await expect(chip(page, "Juniper")).toHaveText("Juniper1");
  expect(await positions()).toEqual(before);
  await update(page, [{ ...peer, state: "asleep" }, attic]);
  await expect(chip(page, "Juniper")).toHaveAccessibleName(/Asleep/);
  await expect(chip(page, "Juniper")).toHaveAttribute("title", /Asleep/);
});

test("a brief reconnect keeps the list steady and a waiting press opens when ready", async ({ page }) => {
  await boot(page, [attic]);
  await chip(page, "Attic").click();
  const header = page.getByTestId("project-head");
  await expect(header).toBeVisible();
  const top = await header.evaluate(el => el.getBoundingClientRect().top);
  await update(page, [{ ...attic, state: "connecting" }]);
  await rows(page).click();
  await expect(rows(page)).toContainText("Opening");
  await expect(page.getByTestId("project-section")).toHaveCSS("opacity", "1");
  expect(await header.evaluate(el => el.getBoundingClientRect().top)).toBe(top);
  await update(page, [attic]);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("project-error")).toHaveCount(0);
});

test("another press cancels waiting and a failed connection explains why", async ({ page }) => {
  await boot(page, [{ ...attic, state: "connecting" }]);
  await chip(page, "Attic").click();
  await rows(page).click();
  await expect(rows(page)).toContainText("Opening");
  await chip(page, "All").click();
  await expect(rows(page)).not.toContainText("Opening");
  await rows(page).click();
  await update(page, [{ ...attic, state: "offline" }]);
  await expect(page.getByTestId("project-error")).toContainText("offline");
});

test("pressing an unopened project toggles it without replacing the draft", async ({ page }) => {
  await boot(page, [attic]);
  await page.getByTestId("new-session").click();
  await startNew(page);
  await page.getByTestId("composer-input").fill("Keep this");
  await chip(page, "Attic").click();
  await page.locator(".project-row").click();
  await expect(rows(page)).toHaveCount(0);
  await page.locator(".project-row").click();
  await expect(rows(page)).toHaveCount(1);
  await expect(page.getByTestId("composer-input")).toHaveValue("Keep this");
});

test("the header starts in the project on screen and offers the others within each machine", async ({ page }) => {
  await boot(page, [juniper], [path, "/local-only"]);
  for (const name of ["This", "All", "Juniper"]) {
    await chip(page, name).click();
    await page.getByTestId("new-session").click();
    const choices = page.locator('[data-testid="palette-row"][data-kind="choice"]');
    // The project on screen is on this computer, so it is filled in there.
    if (name !== "Juniper") {
      await expect(page.locator('[data-testid="palette-row"][data-kind="ready"]')).toBeVisible();
      await page.keyboard.press("Backspace");
    }
    await expect(choices.filter({ hasText: "local-only" })).toHaveCount(name === "Juniper" ? 0 : 1);
    await expect(choices.filter({ hasText: "kiln-log" })).toHaveCount(name === "Juniper" ? 1 : 0);
    if (name === "Juniper") {
      await choices.filter({ hasText: "kiln-log" }).click();
      await startNew(page);
      await expect(page.getByTestId("session-row")).toBeVisible();
    } else await page.keyboard.press("Escape");
  }
});

test("local names ignore hidden peers and a removed computer leaves its project reachable", async ({ page }) => {
  await boot(page, [attic, juniper], [path, "chord://Attic" + path]);
  await expect(page.locator(".project-row .name")).toHaveText("harbor-map");
  await update(page, [juniper]);
  await expect(page.getByTestId("machine-left")).toContainText("no longer in the account");
  await expect(page.getByTestId("project-head")).toHaveCount(2);
});

test("the folded button counts other machines and its menu follows the keyboard", async ({ page }) => {
  test.skip(process.platform !== "darwin", "Only the Mac column has a machine button");
  await boot(page, [juniper, attic]);
  await page.keyboard.press("ControlOrMeta+b");
  const button = page.getByTestId("machine-more");
  await expect(button).toContainText("1");
  await button.focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(button).toContainText("Juniper");
  await expect(button).not.toContainText("1");
});

test("a locally started remote session keeps its controls when the host reports it", async ({ page }) => {
  await boot(page, [computer("Attic")]);
  await chip(page, "Attic").click();
  await page.getByTestId("new-session").click();
  await startNew(page);
  const local = page.getByTestId("session-row");
  await expect(local).toBeVisible();
  const token: string = await page.evaluate(async () => {
    const { sessions } = await import("/src/lib/sessions.svelte.ts" as string);
    return sessions.all[0].token;
  });
  await update(page, [computer("Attic", [row("Hosted", { token, running: true, run: "held" })])]);
  await expect(rows(page)).toHaveCount(0);
  await local.hover();
  await expect(page.getByTestId("close-session")).toBeVisible();
  await local.click({ button: "right" });
  await expect(page.getByTestId("session-menu-reopen")).toBeVisible();
  await expect(page.getByTestId("session-menu-stop")).toBeVisible();
});

test("a resumed machine row keeps its close control and Delete sends it to Earlier", async ({ page }) => {
  await boot(page, [attic]);
  await chip(page, "Attic").click();
  await rows(page).click();
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await rows(page).hover();
  await expect(page.getByTestId("close-session")).toBeVisible();
  await page.getByTestId("sessions-nav").focus();
  await page.keyboard.press("End");
  await page.keyboard.press("Delete");
  await expect(page.getByTestId("left-line")).toContainText("Moved to Earlier");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("left-line")).toHaveCount(0);
  await expect(rows(page)).toBeVisible();
  await page.keyboard.press("Delete");
  await expect(page.getByTestId("left-line")).toBeVisible();
  // The line goes once the pointer and the keyboard are off the list.
  await page.mouse.move(1000, 400);
  await page.getByTestId("composer-input").focus();
  await expect(page.getByTestId("earlier-fold")).toContainText("1");
});

test("the folded menu accepts arrows after a pointer press", async ({ page }) => {
  test.skip(process.platform !== "darwin", "Only the Mac column has a machine button");
  await boot(page, [juniper, { ...attic, state: "asleep" }]);
  await page.keyboard.press("ControlOrMeta+b");
  const more = page.getByTestId("machine-more");
  await more.click();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(more).toHaveAccessibleName(/Attic.*Asleep.*1 elsewhere/);
});

test("in terminal look a three-digit mark keeps the same overflow and button positions", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("chord.layout", JSON.stringify({ sessions: 244 })));
  await boot(page, [computer("Juniper"), attic]);
  await page.evaluate(() => (window as unknown as { __settingsChanged(s: unknown): void }).__settingsChanged({ look: "terminal" }));
  await expect(page.locator("html")).not.toHaveAttribute("data-look");
  await expect(chip(page, "Juniper")).toBeVisible();
  const positions = () => page.locator(".bar > button").evaluateAll(buttons => buttons.map(b => b.getBoundingClientRect().x));
  const before = await positions();
  await update(page, [computer("Juniper", Array.from({ length: 100 }, (_, i) => row("Ask " + i, { unread: true }))), attic]);
  await expect(chip(page, "Juniper")).toHaveText("Juniper100");
  expect(await positions()).toEqual(before);
});

test("an unknown request counts once and has the same marks as a question", async ({ page }) => {
  const pending = row("Verify", { waits: "unknown", earlier: true, lastLine: "Working" });
  await boot(page, [computer("Juniper", [pending, row("Confirm", { waits: "question" })])]);
  await expect(chip(page, "Juniper")).toHaveText("Juniper2");
  await chip(page, "Juniper").click();
  const request = rows(page).filter({ hasText: "Verify" });
  await expect(request.getByTestId("elsewhere-row-state")).toHaveText("Needs you");
  await expect(rows(page).locator(".dot.permission")).toHaveCount(2);
  await expect(rows(page).locator(".note.asking")).toHaveCount(2);
  await update(page, [computer("Juniper", [{ ...pending, unread: true }])]);
  await expect(chip(page, "Juniper")).toHaveText("Juniper1");
});

test("go to lists what another machine's list keeps out of Earlier, and not the rest", async ({ page }) => {
  await boot(page, [computer("Juniper", [
    row("Asks", { waits: "permission", earlier: true }),
    row("Unread", { unread: true, earlier: true }),
    row("Starter", { earlier: true }),
    row("Kid", { starter: "Starter", waits: "permission" }),
    row("Quiet", { earlier: true }),
  ])]);
  await page.getByTestId("sessions-nav").focus();
  await page.keyboard.press("ControlOrMeta+p");
  const found = page.locator("[data-testid='palette-row'][data-kind='session']");
  await expect(found).toHaveCount(4);
  for (const name of ["Asks", "Unread", "Starter", "Kid"]) await expect(found.filter({ hasText: name })).toHaveCount(1);
  await page.keyboard.type("Quiet");
  await expect(found).toHaveCount(1);
});

test("the folded Mac column shows its machine button above the folds", async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(Navigator.prototype, "platform", { get: () => "MacIntel" }));
  await boot(page, [juniper, attic]);
  await chip(page, "Juniper").click();
  await page.keyboard.press("Meta+b");
  const button = page.getByTestId("machine-more");
  await expect(button).toContainText("Juniper");
  const column = (await pane(page).boundingBox())!;
  const pick = (await button.boundingBox())!;
  for (const id of ["earlier-fold", "inactive-fold"]) {
    const fold = page.getByTestId(id);
    await expect(fold).toBeVisible();
    const box = (await fold.boundingBox())!;
    expect(box.y).toBeGreaterThan(pick.y + pick.height);
    expect(box.x).toBeLessThan(column.x + column.width - 15);
  }
  await shot(page, "machine-and-folds");
});
