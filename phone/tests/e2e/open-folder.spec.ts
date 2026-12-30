import { expect, test, type Locator, type Page } from "@playwright/test";
import type { Job } from "../../src/projects.svelte";
import { drawTextSize, endStarts, heard, holdRest, installFakePhone, letGo, moveInsets, onIphone, setDisk, setSessions, sizeText, tellGate, type FakeDisk, type FakePhone } from "./fake";
import { relaySnapshot } from "../conversations";
import { LAB, machine, session, STUDIO } from "../lists";

const caps = { phoneStart: true, phoneMakeProjects: true, phoneOpenFolders: true };
const attic = machine(STUDIO, "attic-server", { ...caps, platform: "linux" });
const mac = machine(LAB, "harbor-mac", caps);
const listOf = (...machines: ReturnType<typeof machine>[]) => ({
  inAccount: true, relay: { state: "connected" as const }, machines, sessions: [
    session("w1", "Read the new rain gauge", { machine: machines[0].device, projectName: "weather-log", project: "/home/me/dev/weather-log" }),
  ],
});
const agents = [{ value: "claude-code", name: "Claude Code" }, { value: "codex", name: "Codex" }];
const git = (name: string) => ({ name, kind: "git" as const });
const plain = (name: string) => ({ name, kind: "folder" as const });
const many = Array.from({ length: 60 }, (_, i) => plain("sketch-" + String(i + 1).padStart(2, "0")));
const disk: FakeDisk = {
  places: [{ path: "/home/me/dev", label: "~/dev", count: 1, home: false }, { path: "/home/me/work", label: "~/work", count: 2, home: false },
    { path: "/home/me", label: "~", count: 0, home: true }],
  at: {
    "/home/me/dev": [git("tide-table"), git("field-notes"), ...many, { name: "weather-log", kind: "project" }],
    "/home/me/work": [git("price-list"), git("tide-board"), plain("contracts")],
    "/home/me": [git("scripts"), { name: "dev", kind: "place", count: 1 }, { name: "work", kind: "place", count: 2 }],
  },
  projects: [{ value: "/home/me/dev/weather-log", name: "weather-log", agents }], agents,
  has: { none: { "claude-code": [], codex: [] }, "field-notes": { "claude-code": [".claude", ".mcp.json", "CLAUDE.md"], codex: ["AGENTS.md"] } },
  scope: { "claude-code": "This includes folders inside it." },
};
const at = (path: string, what: FakeDisk["at"][string]): FakeDisk => ({ ...disk, at: { ...disk.at, [path]: what } });
const by = (page: Page, id: string) => page.getByTestId(id);
const row = (page: Page, name: string) => by(page, "folder").filter({ hasText: name }).first();
const calls = async (page: Page, op: string) => (await heard(page)).calls.map(call => call.params).filter(params => params.op === op);

async function shot(page: Page, name: string) {
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (!folder) return;
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ scale: "css", path: `${folder}/${test.info().project.name}-${name}.png` });
}
async function news(page: Page, options: FakePhone = {}) {
  await installFakePhone(page, {
    sessions: listOf(attic, mac), disk, conversations: { any: { snapshot: relaySnapshot(), history: { items: [], cut: false } } }, ...options,
  });
  await page.goto("/");
  await by(page, "new-session-button").click();
  await expect(by(page, "pick-Project")).toContainText("weather-log");
}
async function picker(page: Page, options: FakePhone = {}) {
  await news(page, options);
  await by(page, "pick-Project").click();
  await page.getByRole("option", { name: /Open a folder/ }).click();
  await expect(by(page, "folder-picker")).toBeVisible();
}
async function picked(page: Page, options: FakePhone = {}) {
  await picker(page, options);
  await row(page, "field-notes").click();
  await expect(by(page, "pick-Project")).toContainText("field-notes");
  await by(page, "new-message").fill("Sort the notes by month");
}
/** The app as the system starts it again: a new page over what the last one
    sealed and stored, once `path` and `query` are in it. */
async function restart(page: Page, path: string, query = "") {
  const sealed = async () => (await heard(page)).outgoing ?? null;
  await expect.poll(async () => JSON.parse(await sealed() ?? "{}").start?.finding).toEqual({ path, query });
  const outgoing = await sealed();
  const next = await page.context().newPage();
  await next.setViewportSize(page.viewportSize()!);
  await page.close();
  await installFakePhone(next, { sessions: listOf(attic, mac), disk, outgoing: outgoing! });
  await next.goto("/");
  await expect(by(next, "folder-picker")).toBeVisible();
  return next;
}
async function doubleTap(page: Page, on: Locator) {
  // Wait out the moment the page takes no taps, then find where it stands.
  await on.click({ trial: true });
  const box = (await on.boundingBox())!;
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.touchscreen.tap(x, y);
  await page.touchscreen.tap(x, y);
}
/** What the computer says of a folder once a `hold` before it is let go. */
const found = (path: string, name: string) => ({
  state: "folder", value: path + "/" + name, name, agents, signedOut: false, stamp: "stamp-" + name, has: {}, trusted: [], scope: {},
});
/** Taps `on`, and the same spot again once `up` tells that something else has
    come up there, before taps are taken again. */
async function tapAgain(page: Page, on: Locator, up: () => Promise<void>) {
  await on.click({ trial: true });
  const box = (await on.boundingBox())!;
  const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
  await page.evaluate(() => {
    const taps = window as unknown as { taps: number };
    taps.taps = 0;
    window.addEventListener("touchstart", () => { taps.taps += 1; }, true);
  });
  await holdRest(page);
  await page.touchscreen.tap(x, y);
  await up();
  await page.touchscreen.tap(x, y);
  await expect.poll(() => page.evaluate(() => (window as unknown as { taps: number }).taps)).toBeGreaterThanOrEqual(2);
  await letGo(page);
}

for (const look of ["modern", "terminal"]) for (const appearance of ["light", "dark"]) {
  test(`${look} ${appearance} pick a folder, trust it and start`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 640 });
    await picked(page, { appearance: { look: { look, appearance }, themes: [] } });
    await expect(by(page, "becomes-project")).toHaveText("field-notes in ~/dev becomes a project on attic-server when you start.");
    expect(await calls(page, "open")).toEqual([]);
    await shot(page, `${look}-${appearance}-picked`);
    await by(page, "start-session").click();
    const sheet = by(page, "trust-project");
    await expect(sheet).toContainText("Trust field-notes in Claude Code?");
    await expect(by(page, "trust-project-place")).toHaveText("In ~/dev on attic-server.");
    await expect(by(page, "trust-project-items").getByRole("listitem")).toHaveText([".claude", ".mcp.json", "CLAUDE.md"]);
    await expect(by(page, "trust-project-scope")).toHaveText("This includes folders inside it.");
    await expect(by(page, "trust-project-accept")).toBeInViewport({ ratio: 1 });
    await shot(page, `${look}-${appearance}-trust`);
    await page.getByText("Not now").click();
    await expect(sheet).toBeHidden();
    expect(await calls(page, "open")).toEqual([]);
    await by(page, "start-session").click();
    await by(page, "trust-project-accept").click();
    await expect(by(page, "conversation-title")).toContainText("Sort the notes by month");
    expect(await calls(page, "open")).toEqual([{
      op: "open", id: expect.any(String), path: "/home/me/dev", name: "field-notes", agent: "claude-code", text: "Sort the notes by month",
      trust: true, stamp: "stamp-field-notes", seen: [".claude", ".mcp.json", "CLAUDE.md"],
    }]);
    await page.goBack();
    await expect(by(page, "project").filter({ hasText: "field-notes" })).toBeVisible();
  });
}

test("search looks in every place and a place leads to its own list", async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 760 });
  await picker(page);
  const query = by(page, "folder-query");
  await expect(row(page, "tide-table")).toBeVisible();
  await expect(query).not.toBeFocused();
  expect((await row(page, "tide-table").boundingBox())!.height).toBeGreaterThanOrEqual(48);
  await query.fill("TI");
  await expect(by(page, "folder")).toHaveText([/tide-table\s*~\/dev/, /tide-board\s*~\/work/]);
  await expect(by(page, "folder-place")).toBeHidden();
  await query.focus();
  await moveInsets(page, { top: 24, left: 0, right: 0, bottom: 12, keyboard: 300 });
  await expect.poll(() => by(page, "folder-list").evaluate(node => node.getBoundingClientRect().bottom)).toBeLessThanOrEqual(460);
  await query.press("Enter");
  await expect(query).not.toBeFocused();
  await moveInsets(page, { top: 24, left: 0, right: 0, bottom: 12, keyboard: 0 });
  await query.fill("soup");
  await expect(by(page, "folder-list")).toContainText("No folder called “soup” in ~/dev, ~/work or ~.");
  await by(page, "folder-clear").click();
  await by(page, "folder-place").click();
  await page.getByRole("option", { name: /Home folder/ }).click();
  await expect(row(page, "work")).toContainText("Holds 2 projects. Look inside.");
  await expect(row(page, "dev")).toContainText("Holds 1 project. Look inside.");
  await row(page, "work").click();
  await expect(by(page, "folder-place")).toContainText("~/work");
  await expect(row(page, "contracts")).toBeVisible();
  await query.fill("weather");
  await by(page, "folder").click();
  await expect(by(page, "pick-Project")).toContainText("weather-log");
  await expect(by(page, "becomes-project")).toBeHidden();
  expect(await calls(page, "folder")).toEqual([]);
});

test("a slow computer is waited for and a long list says it is cut", async ({ page }) => {
  await picker(page, { disk: at("/home/me/dev", "hold") });
  await expect(by(page, "folder-list").getByRole("status")).toHaveText("Looking in ~/dev on attic-server");
  // Another place can be read meanwhile.
  await by(page, "folder-place").click();
  await page.getByRole("option", { name: /work/ }).click();
  await expect(row(page, "contracts")).toBeVisible();
  await by(page, "folder-query").fill("tide");
  await expect(row(page, "tide-board")).toBeVisible();
  await expect(by(page, "folder-list").getByRole("status")).toContainText("~/dev");
  await setDisk(page, { ...disk, cut: true });
  await endStarts(page);
  await expect(row(page, "tide-table")).toBeVisible();
  await by(page, "folder-clear").click();
  await by(page, "folder-place").click();
  await page.getByRole("option", { name: /~\/dev/ }).click();
  await expect(by(page, "folder-list")).toContainText("~/dev has more folders than the 63 listed here.");
});

test("macOS asks or refuses, a server refuses, and an empty place says so", async ({ page }) => {
  await picker(page, { sessions: listOf(mac, attic), disk: at("/home/me/dev", "noAnswer") });
  const alert = by(page, "folder-list").getByRole("alert");
  await expect(alert).toContainText("harbor-mac doesn’t answer for ~/dev. macOS may be asking there");
  await setDisk(page, at("/home/me/dev", "noAccess"));
  await page.getByText("Try again").click();
  await expect(alert).toContainText("macOS doesn’t let Chord look in ~/dev. It has to be allowed on harbor-mac.");
  await expect(by(page, "folder-list")).toContainText("Privacy & Security, Files & Folders");
  await setDisk(page, at("/home/me/dev", []));
  await page.getByText("Try again").click();
  await expect(by(page, "folder-list")).toContainText("There are no folders in ~/dev.");
  await by(page, "back").click();
  await by(page, "pick-On").click();
  await page.getByRole("option", { name: "attic-server" }).click();
  await setDisk(page, at("/home/me/dev", "noAccess"));
  await by(page, "pick-Project").click();
  await page.getByRole("option", { name: /Open a folder/ }).click();
  await expect(alert).toContainText("Chord may not look in ~/dev on attic-server. The user it runs as has no access.");
});

test("a folder that cannot be picked says why and the list stays", async ({ page }) => {
  await picker(page, { projectReplies: { folder: [{ state: "error", kind: "noAccess" }, { state: "error", kind: "noAnswer" }, "drop"] } });
  const alert = page.getByRole("alert");
  await row(page, "tide-table").click();
  await expect(alert).toHaveText("Chord may not look in tide-table on attic-server. The user it runs as has no access.");
  await row(page, "tide-table").click();
  await expect(alert).toContainText("attic-server doesn’t answer for tide-table.");
  await row(page, "tide-table").click();
  await expect(alert).toContainText("The connection closed.");
  await setDisk(page, at("/home/me/dev", [git("field-notes")]));
  await row(page, "tide-table").click();
  await expect(alert).toHaveText("tide-table is no longer in ~/dev.");
  await expect(by(page, "folder")).toHaveCount(1);
});

test("a folder gone at the start keeps the message and asks for another", async ({ page }) => {
  await picked(page, { projectReplies: { open: [{ state: "error", kind: "trustRequired", has: ["AGENTS.md"] }, { state: "error", kind: "gone" }] } });
  await by(page, "start-session").click();
  await by(page, "trust-project-accept").click();
  await expect(by(page, "trust-project")).toContainText("have changed. It now has:");
  await expect(by(page, "trust-project-items")).toHaveText("AGENTS.md");
  await by(page, "trust-project-accept").click();
  await expect(page.getByRole("alert")).toHaveText("field-notes is no longer in ~/dev. Nothing was started. Choose another project.");
  await expect(by(page, "pick-Project")).toContainText("Choose");
  await expect(by(page, "new-message")).toHaveValue("Sort the notes by month");
  await expect(by(page, "start-session")).toBeDisabled();
});

test("Back leaves one step at a time and drops a late answer", async ({ page }) => {
  await picker(page, { projectReplies: { folder: ["hold"] } });
  await by(page, "folder-place").click();
  await expect(by(page, "folder-places")).toBeVisible();
  await page.goBack();
  await expect(by(page, "folder-places")).toBeHidden();
  await row(page, "field-notes").click();
  await expect(row(page, "field-notes")).toHaveAttribute("aria-busy", "true");
  await page.goBack();
  await expect(by(page, "new-session")).toBeVisible();
  await endStarts(page);
  await expect(by(page, "pick-Project")).toContainText("weather-log");
  await by(page, "pick-Project").click();
  await page.getByRole("option", { name: /Open a folder/ }).click();
  await row(page, "field-notes").click();
  await by(page, "new-message").fill("Sort");
  await by(page, "start-session").click();
  await expect(by(page, "trust-project")).toBeVisible();
  await page.goBack();
  await expect(by(page, "trust-project")).toBeHidden();
  await expect(by(page, "pick-Project")).toContainText("field-notes");
  await page.goBack();
  await expect(by(page, "sessions")).toBeVisible();
});

test("a second tap that comes too soon does nothing", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await news(page);
  await by(page, "new-message").fill("Sort the notes by month");
  await by(page, "pick-Project").click();
  await doubleTap(page, page.getByRole("option", { name: /Open a folder/ }));
  await expect(row(page, "sketch-01")).toBeVisible();
  // The last row lies where Start is once the picker has gone.
  const rows = await by(page, "folder").all();
  let last = rows[0];
  for (const one of rows) {
    const box = await one.boundingBox();
    if (box && box.y + box.height < 632) last = one;
  }
  expect(await calls(page, "folder")).toEqual([]);
  await doubleTap(page, last);
  await expect(by(page, "becomes-project")).toBeVisible();
  await expect(by(page, "trust-project")).toBeHidden();
  expect(await calls(page, "folder")).toHaveLength(1);
  await doubleTap(page, by(page, "start-session"));
  await expect(by(page, "trust-project")).toBeVisible();
  await by(page, "trust-project-accept").click({ trial: true });
  expect(await calls(page, "open")).toEqual([]);
});

test("a second tap on what has gone never chooses the row that came up there", async ({ page }) => {
  const crowd = (name: string) => Array.from({ length: 60 }, (_, i) => plain(`${name}-${i + 1}`));
  await picker(page, { disk: { ...disk, at: {
    ...disk.at, "/home/me/work": crowd("order"), "/home/me": [{ name: "work", kind: "place", count: 2 }, ...crowd("paper")],
  } } });
  await expect(row(page, "sketch-01")).toBeVisible();
  const choose = async (name: RegExp, first: string) => {
    await by(page, "folder-place").click();
    await tapAgain(page, page.getByRole("option", { name }), async () => {
      await expect(by(page, "folder-places")).toBeHidden();
      await expect(row(page, first)).toBeVisible();
    });
  };
  // The place in use goes away with its sheet as well.
  await choose(/~\/dev/, "sketch-01");
  await choose(/work/, "order-1");
  await choose(/Home/, "paper-1");
  await tapAgain(page, row(page, "work"), () => expect(row(page, "order-1")).toBeVisible());
  await expect(by(page, "folder-place")).toContainText("~/work");
  // The row under the finger goes, and a line above the others moves them.
  await setDisk(page, at("/home/me/work", crowd("order").slice(3)));
  await tapAgain(page, row(page, "order-1"), () => expect(page.getByRole("alert")).toHaveText("order-1 is no longer in ~/work."));
  await expect(by(page, "folder-picker")).toBeVisible();
  expect((await calls(page, "folder")).map(params => params.name)).toEqual(["order-1"]);
});

test("a second tap on Try again does not choose a folder", async ({ page }) => {
  await picker(page, { disk: at("/home/me/dev", "noAccess") });
  await by(page, "folder-list").getByText("Try again").waitFor();
  await setDisk(page, disk);
  await tapAgain(page, page.getByText("Try again"), () => expect(row(page, "sketch-01")).toBeVisible());
  await expect(by(page, "folder-picker")).toBeVisible();
  expect(await calls(page, "folder")).toEqual([]);
});

test("a second tap on Not now does not start again", async ({ page }) => {
  await picked(page);
  await by(page, "start-session").click();
  await tapAgain(page, page.getByText("Not now"), () => expect(by(page, "trust-project")).toBeHidden());
  await by(page, "start-session").click({ trial: true });
  await expect(by(page, "trust-project")).toBeHidden();
});

test("the last tap wins over a slow answer", async ({ page }) => {
  await picker(page, { projectReplies: { folder: ["hold", "hold", found("/home/me/dev", "field-notes"), found("/home/me/work", "price-list")] } });
  await row(page, "field-notes").click();
  await expect(by(page, "folder-reading")).toHaveText("Looking in field-notes on attic-server");
  await by(page, "folder-place").click();
  await page.getByRole("option", { name: /work/ }).click();
  await expect(page.locator("[aria-busy=true]")).toHaveCount(0);
  await row(page, "price-list").click();
  await expect(row(page, "price-list")).toHaveAttribute("aria-busy", "true");
  await endStarts(page);
  await expect(by(page, "pick-Project")).toContainText("price-list");
  expect((await calls(page, "folder")).map(params => params.name)).toEqual(["field-notes", "price-list"]);
});

test("a search drops the folder tapped before it", async ({ page }) => {
  await picker(page, { projectReplies: { folder: ["hold", found("/home/me/dev", "field-notes")] } });
  await row(page, "field-notes").click();
  await expect(row(page, "field-notes")).toHaveAttribute("aria-busy", "true");
  await by(page, "folder-query").fill("price");
  await expect(row(page, "price-list")).toHaveAttribute("aria-busy", "false");
  await endStarts(page);
  await row(page, "price-list").click();
  await expect(by(page, "pick-Project")).toContainText("price-list");
});

test("a project is not taken for its neighbour with a longer place", async ({ page }) => {
  await picker(page, { disk: {
    ...at("/home/me/dev", [{ name: "2", kind: "project" }]),
    projects: [...disk.projects, { value: "/home/me/dev2", name: "dev2", agents }, { value: "/home/me/dev/2", name: "2", agents }],
  } });
  await by(page, "folder").click();
  await expect(by(page, "pick-Project").locator("b")).toHaveText("2");
});

test("folders of one name are told apart by their place", async ({ page }) => {
  await picker(page, { disk: at("/home/me/work", [git("field-notes")]) });
  await by(page, "folder-query").fill("field");
  await by(page, "folder").filter({ hasText: "~/work" }).click();
  await expect(by(page, "pick-Project").locator("b")).toHaveText("field-notes in ~/work");
  await expect(by(page, "becomes-project")).toHaveText("field-notes in ~/work becomes a project on attic-server when you start.");
  await by(page, "pick-Project").click();
  await expect(page.getByRole("option", { name: /field-notes/ })).toContainText("In ~/work");
  await page.goBack();
  await by(page, "new-message").fill("Sort");
  await by(page, "start-session").click();
  await expect(by(page, "trust-project-place")).toHaveText("In ~/work on attic-server.");
});

test("the focus follows the pages over New session and the lists have headings", async ({ page }) => {
  await news(page);
  await by(page, "pick-Project").click();
  await page.getByRole("option", { name: /Open a folder/ }).click();
  await expect(by(page, "folder-picker")).toBeFocused();
  await expect(page.getByRole("heading")).toHaveText(["Git repositories", "Other folders", "Already projects"]);
  await row(page, "field-notes").click();
  await expect(by(page, "pick-Project")).toBeFocused();
  await by(page, "pick-Project").click();
  await page.getByRole("option", { name: /New project/ }).click();
  await expect(by(page, "project-editor")).toBeFocused();
  await page.goBack();
  await expect(by(page, "pick-Project")).toBeFocused();
});

test("a computer that goes away dims the names until it is back", async ({ page }) => {
  await picker(page);
  await expect(row(page, "field-notes")).toBeEnabled();
  await setSessions(page, listOf({ ...attic, state: "asleep", follows: "away" }, mac));
  await expect(page.getByRole("alert")).toHaveText("This computer is away. Nothing was opened.");
  await expect(row(page, "field-notes")).toBeDisabled();
  await setSessions(page, listOf({ ...attic, state: "closed", follows: "away" }, mac));
  await expect(page.getByRole("alert")).toHaveText("This computer is closed to other devices. Nothing was opened.");
  await setSessions(page, listOf(attic, mac));
  await row(page, "field-notes").click();
  await by(page, "new-message").fill("Sort");
  await setSessions(page, listOf({ ...attic, state: "asleep", follows: "away" }, mac));
  await expect(by(page, "start-session")).toBeDisabled();
  await expect(by(page, "pick-Project")).toContainText("field-notes");
  await setSessions(page, listOf(attic, mac));
  await expect(by(page, "start-session")).toBeEnabled();
});

test("an older Chord still makes projects", async ({ page }) => {
  await news(page, { sessions: listOf({ ...attic, phoneOpenFolders: false }, mac) });
  await by(page, "pick-Project").click();
  await expect(page.getByRole("option", { name: /Open a folder.*Update Chord on this computer/ })).toBeDisabled();
  await expect(page.getByRole("option", { name: /New project/ })).toBeEnabled();
});

test("a lock keeps the place, the search and how far down the list is", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await picker(page);
  const list = by(page, "folder-list");
  const lock = async () => {
    await tellGate(page, { state: "locked", ask: false });
    await expect(by(page, "folder-picker")).toBeHidden();
    await tellGate(page, { state: "open", ask: false });
    await expect(by(page, "folder-picker")).toBeVisible();
  };
  await expect(row(page, "tide-table")).toBeVisible();
  await list.evaluate(node => { node.scrollTop = 1200; });
  await expect.poll(() => list.evaluate(node => node.scrollTop)).toBeGreaterThan(1000);
  await expect(row(page, "sketch-24")).toBeInViewport();
  await lock();
  await expect(row(page, "sketch-24")).toBeInViewport();
  await by(page, "folder-place").click();
  await page.getByRole("option", { name: /work/ }).click();
  await by(page, "folder-query").fill("ti");
  await lock();
  await expect(by(page, "folder-query")).toHaveValue("ti");
  await by(page, "folder-clear").click();
  await expect(by(page, "folder-place")).toContainText("~/work");
  await page.goBack();
  await expect(by(page, "new-session")).toBeVisible();
});

test("a lock keeps the places and the question of trust, and Back still puts them away", async ({ page }) => {
  await picker(page);
  const lock = async () => {
    await tellGate(page, { state: "locked", ask: false });
    await expect(by(page, "locked")).toBeVisible();
    // The history leaves what the lock took away on its own time, and a
    // Back before it is done would count as part of that.
    await expect.poll(() => page.evaluate(() => history.state?.covers ?? 0)).toBe(0);
    await tellGate(page, { state: "open", ask: false });
  };
  await by(page, "folder-place").click();
  await expect(by(page, "folder-places")).toBeVisible();
  await lock();
  await expect(by(page, "folder-places")).toBeVisible();
  await page.goBack();
  await expect(by(page, "folder-places")).toBeHidden();
  await row(page, "field-notes").click();
  await by(page, "new-message").fill("Sort");
  await by(page, "start-session").click();
  await expect(by(page, "trust-project")).toBeVisible();
  await lock();
  await expect(by(page, "trust-project-items").getByRole("listitem")).toHaveCount(3);
  expect(await calls(page, "open")).toEqual([]);
  await page.goBack();
  await expect(by(page, "trust-project")).toBeHidden();
  await expect(by(page, "new-message")).toHaveValue("Sort");
});

test("a restart opens the folders again where they were", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await picker(page);
  const list = by(page, "folder-list");
  await expect(row(page, "tide-table")).toBeVisible();
  await list.evaluate(node => { node.scrollTop = 1200; });
  await expect(row(page, "sketch-24")).toBeInViewport();
  const place = (page: Page) => page.evaluate(() => JSON.parse(localStorage.getItem("chord-phone-place-v1") ?? "null"));
  await expect.poll(async () => (await place(page))?.top).toBeGreaterThan(1000);
  page = await restart(page, "/home/me/dev");
  await expect(row(page, "sketch-24")).toBeInViewport();
  await by(page, "folder-place").click();
  await page.getByRole("option", { name: /work/ }).click();
  await by(page, "folder-query").fill("ti");
  await expect(by(page, "folder")).toHaveCount(2);
  page = await restart(page, "/home/me/work", "ti");
  await expect(by(page, "folder-query")).toHaveValue("ti");
  await expect(by(page, "folder")).toHaveCount(2);
  await by(page, "folder-clear").click();
  await expect(by(page, "folder-place")).toContainText("~/work");
  await by(page, "folder-place").click();
  await expect.poll(async () => (await place(page))?.places).toBe(true);
  expect(JSON.stringify(await place(page))).not.toContain("/home/me");
  page = await restart(page, "/home/me/work");
  for (const [gone, left] of [["folder-places", "folder-picker"], ["folder-picker", "new-session"], ["new-session", "sessions"]]) {
    await expect(by(page, gone)).toBeVisible();
    await page.goBack();
    await expect(by(page, gone)).toBeHidden();
    await expect(by(page, left)).toBeVisible();
  }
});

test("a lost reply is sent again unchanged and starts one session", async ({ page }) => {
  await picked(page, { projectReplies: { open: ["lose"] } });
  await by(page, "start-session").click();
  await by(page, "trust-project-accept").click();
  await expect(page.getByText(/may already be running/)).toBeVisible();
  await by(page, "start-session").click();
  await expect(by(page, "conversation-title")).toContainText("Sort the notes by month");
  const [first, second, ...more] = await calls(page, "open");
  expect(second).toEqual(first);
  expect(more).toEqual([]);
});

test("a stopped start goes back to New session with its folder and message", async ({ page }) => {
  const job: Job = {
    id: "stopped", at: Date.now(), path: "/home/me/dev", name: "field-notes", project: "/home/me/dev/field-notes", url: null, state: "failed", percent: 100,
    agent: "codex", text: "Sort the notes", token: null, kind: "trustRequired", has: ["AGENTS.md"], agents, signedOut: false,
  };
  const gone: Job = { ...job, id: "gone", name: "tide-table", project: "/home/me/dev/tide-table", kind: "gone" };
  await installFakePhone(page, { sessions: listOf({ ...attic, projectJobs: [job, gone] }, mac), disk });
  await page.goto("/");
  const lost = by(page, "project-job").filter({ hasText: "tide-table is no longer in ~/dev." });
  await expect(lost).toContainText("Your message is kept.");
  await expect(lost.getByText("Try again")).toHaveCount(0);
  const stopped = by(page, "project-job").filter({ hasText: "field-notes has to be trusted again." });
  await stopped.getByText("Try again").click();
  await expect(by(page, "new-message")).toHaveValue("Sort the notes");
  await expect(by(page, "pick-Project")).toContainText("field-notes");
  await expect(by(page, "pick-Agent")).toContainText("Codex");
  await by(page, "start-session").click();
  await expect(by(page, "trust-project-items")).toHaveText("AGENTS.md");
  expect(await calls(page, "start")).toEqual([]);
});

test("a stopped start stays in the list until its folder has answered", async ({ page }) => {
  const job: Job = {
    id: "stopped", at: Date.now(), path: "/home/me/dev", name: "field-notes", project: "/home/me/dev/field-notes", url: null, state: "failed", percent: 100,
    agent: "codex", text: "Sort the notes", token: null, kind: "trustRequired", agents, signedOut: false,
  };
  await installFakePhone(page, {
    sessions: listOf({ ...attic, projectJobs: [job] }, mac), disk, projectReplies: { folder: [{ state: "error", kind: "noAnswer" }, "hold", found("/home/me/dev", "field-notes")] },
  });
  await page.goto("/");
  const stopped = by(page, "project-job");
  await stopped.getByRole("button", { name: "Try again" }).click();
  await expect(stopped.getByRole("alert")).toContainText("doesn’t answer for this folder");
  await expect(stopped).toContainText("Sort the notes");
  await stopped.getByRole("button", { name: "Try again" }).click();
  await expect(stopped.getByRole("status")).toHaveText("Looking for field-notes on attic-server");
  await expect(stopped).toContainText("Sort the notes");
  expect(await calls(page, "remove")).toEqual([]);
  await endStarts(page);
  await expect(by(page, "new-message")).toHaveValue("Sort the notes");
  await expect(by(page, "pick-Project")).toContainText("field-notes");
});

test("large text on the smallest phone keeps every answer in reach", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await picked(page, { insets: { top: 24, right: 0, bottom: 16, left: 0 } });
  await by(page, "back").click();
  // Android's WebView enlarges the text alone, as an iPhone's page does.
  const large = async () => {
    if (onIphone(page)) await sizeText(page, 23);
    else await page.evaluate(() => document.documentElement.style.setProperty("--text-size", "135%"));
    await drawTextSize(page);
  };
  await by(page, "new-session-button").click();
  await by(page, "pick-Project").click();
  await page.getByRole("option", { name: /Open a folder/ }).click();
  await expect(row(page, "field-notes")).toBeVisible();
  await large();
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
  await shot(page, "large-list");
  await row(page, "field-notes").click();
  await expect(by(page, "becomes-project")).toBeInViewport();
  await shot(page, "large-picked");
  await by(page, "start-session").click();
  await expect(by(page, "trust-project-accept")).toBeInViewport({ ratio: 1 });
  await expect(page.getByText("Trust field-notes in Claude Code?")).toBeInViewport({ ratio: 1 });
  await shot(page, "large-trust");
});

test("the demo opens a folder", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await by(page, "try-demo").click();
  await by(page, "new-session-button").click();
  await by(page, "pick-Project").click();
  await page.getByRole("option", { name: /Open a folder/ }).click();
  await row(page, "field-notes").click();
  await by(page, "new-message").fill("Which month has most notes?");
  await by(page, "start-session").click();
  await expect(by(page, "trust-project-items")).toHaveText("CLAUDE.md");
  await by(page, "trust-project-accept").click();
  await expect(by(page, "conversation-card")).toContainText("Which month has most notes?");
});
