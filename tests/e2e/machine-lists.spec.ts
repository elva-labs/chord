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
