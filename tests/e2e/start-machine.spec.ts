import { expect, test, type Page } from "@playwright/test";
import { dropped, installFakeCore, startNew, tellRemote } from "./fake";
import type { CloneJob } from "../../src/lib/core";
import type { FakeIntegrated } from "../fakeIntegrated";

const path = "/work/harbor-map";
const identity = { remote: "github.com/example/harbor-map" };
const project = { path, name: "harbor-map", identity, inactive: false };
const machine = (name: string, state = "online") => ({
  name, state, machine: name, device: name, projects: name === "Juniper" ? [project] : [],
  platform: "linux", lastSeen: 0, rows: [], choosable: state === "online", chordVersion: "1.0",
});
const machines = [machine("Juniper"), machine("Attic"), machine("Willow", "asleep"), machine("Fern", "update")];
const draft = "Find a berth";
const field = (page: Page) => page.getByTestId("composer-input").filter({ visible: true });
const tag = (page: Page) => page.getByTestId("start-machine");
async function setup(page: Page, look: string, list = machines) {
  await installFakeCore(page, { open: [path], keepIntegrated: true, keepWorkspace: true, projectIdentities: { [path]: { identity } },
    settings: { integrated: ["claude-code"], look } });
  await page.addInitScript(list => {
    localStorage.setItem("fake.machineLists", JSON.stringify(list));
    localStorage.setItem("fake.relay", JSON.stringify({ relay: { state: "connected" }, machines: list }));
  }, list);
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await field(page).fill(draft);
}
async function shot(page: Page, name: string) {
  if (!process.env.CHORD_MACHINE_SHOTS) return;
  for (const appearance of ["light", "dark"]) {
    await page.evaluate(appearance => (window as unknown as {__settingsChanged(s: unknown): void}).__settingsChanged({ appearance }), appearance);
    await expect(page.locator("html")).toHaveAttribute("data-theme", appearance);
    await page.screenshot({path: process.env.CHORD_MACHINE_SHOTS + "/" + name + "-" + appearance + ".png", animations: "disabled"});
  }
}
async function finish(page: Page, state: "failed" | "complete") {
  await page.evaluate(state => {
    const job = JSON.parse(sessionStorage.getItem("fake.jobs")!).at(-1);
    (window as unknown as {__clone(job: CloneJob): void}).__clone({ ...job, state, message: "Disk full" });
  }, state);
}
const stops = (page: Page) => page.evaluate(() =>
  (window as unknown as {__integrated: FakeIntegrated}).__integrated.calls.filter(c => c.method === "stop").length);

test("one computer needs no machine tag", async ({page}) => {
  await setup(page, "modern", []);
  await expect(tag(page)).toHaveCount(0);
});

test("a missing active checkout falls through to an inactive checkout before cloning", async ({page}) => {
  await setup(page, "modern");
  await page.evaluate(project => {
    Object.assign(window, {
      __heldProjects: { "chord://Attic": [{ ...project, path: "/gone" }, { ...project, inactive: true }] },
      __projectInfoFails: { "chord://Attic/gone": "No such folder: /gone" },
    });
  }, project);
  await tag(page).click();
  await page.getByTestId("start-on-Attic").click();
  await expect(tag(page)).toHaveText("Attic");
  await expect(field(page)).toHaveValue(draft);
  expect(await page.evaluate(() => sessionStorage.getItem("fake.jobs"))).toBeNull();
});

test("a new connection receives the projects still open there", async ({page}) => {
  await setup(page, "modern");
  await tag(page).click();
  await page.getByTestId("start-on-Juniper").click();
  await expect(tag(page)).toHaveText("Juniper");
  const host = "chord://Juniper";
  const reports = () => page.evaluate(path =>
    (window as unknown as { __pluginProjects: string[][] }).__pluginProjects.filter(paths => paths.includes(path)).length,
    host + path);
  await expect.poll(reports).toBeGreaterThan(0);
  await tellRemote(page, dropped(host));
  const before = await reports();
  await tellRemote(page, { host, state: "connected", resumed: true, ended: [] });
  await expect.poll(reports).toBeGreaterThan(before);
});

for (const look of ["modern", "terminal"]) {
  test(`the new session follows its machine until the first message in ${look}`, async ({page}) => {
    await setup(page, look);
    await tag(page).click();
    await expect(page.getByTestId("start-on-Attic")).toContainText("Clones harbor-map there first");
    await expect(page.getByTestId("start-on-Willow")).toBeDisabled();
    await expect(page.getByTestId("start-on-Fern")).toContainText("Needs a newer Chord");
    await expect(page.getByTestId("machine-menu")).toBeInViewport({ratio: 1});
    await shot(page, look + "-menu");
    for (const id of ["Juniper", "here", "Juniper"]) {
      await page.getByTestId("start-on-" + id).click();
      await expect(page.getByTestId("prepare-cancel")).toHaveCount(0);
      await expect(tag(page)).toHaveText(id === "here" ? /^This / : "Juniper");
      await expect(field(page)).toHaveValue(draft);
      await expect(page.getByTestId("session-row")).toHaveCount(1);
      await expect(page.getByTestId("session-row")).toBeInViewport();
      await expect(page.getByTestId("machine-chip").filter({ hasText: id === "here" ? "This" : id })).toHaveAttribute("aria-pressed", "true");
      await tag(page).click();
    }
    await page.keyboard.press("Escape");
    expect(await stops(page)).toBe(3);
    await field(page).press("Enter");
    await expect(tag(page)).toHaveCount(0);
    await page.getByTestId("elsewhere-machine").click();
    await expect(page.getByTestId("machine-move-here")).toBeVisible();
    await shot(page, look + "-sent");
  });

  test(`clone progress, cancel, failure and retry keep the draft in ${look}`, async ({page}) => {
    await setup(page, look);
    for (const state of ["cancel", "failed", "complete"] as const) {
      await tag(page).click();
      await page.getByTestId("start-on-Attic").click();
      const line = page.getByTestId("move-line").filter({visible: true});
      await expect(line).toContainText("24%");
      expect((await line.boundingBox())!.y).toBeLessThan((await field(page).boundingBox())!.y);
      expect(await stops(page)).toBe(0);
      if (state === "cancel") {
        await shot(page, look + "-clone");
        await page.getByTestId("prepare-cancel").click();
      } else await finish(page, state);
      if (state === "failed") {
        await expect(line).toContainText("Disk full");
        await shot(page, look + "-failure");
        await page.getByTestId("prepare-cancel").click();
      }
      await expect(line).toHaveCount(0);
      await expect(tag(page)).toHaveText(state === "complete" ? "Attic" : /^This /);
      await expect(field(page)).toHaveValue(draft);
      if (state === "cancel") await shot(page, look + "-cancel");
    }
    await shot(page, look + "-ready");
  });
}

for (const look of ["modern", "terminal"]) test(`access trouble opens the existing clone dialog and continues after trust in ${look}`, async ({page}) => {
  await setup(page, look);
  await page.evaluate(() => localStorage.setItem("fake.check", JSON.stringify({
    state: "unknownKey", host: "github.com", port: 22, fingerprint: "SHA256:ExampleOnly", published: true,
  })));
  await tag(page).click();
  await page.getByTestId("start-on-Attic").click();
  await expect(page.getByTestId("clone-decline")).toBeFocused();
  expect(await stops(page)).toBe(0);
  await expect(page.getByTestId("move-text")).toContainText("Waiting for the clone dialog");
  await shot(page, look + "-trust");
  await page.getByTestId("clone-trust").click();
  await page.getByTestId("clone-start").click();
  await expect(page.getByTestId("clone-progress")).toContainText("24%");
  await finish(page, "complete");
  await expect(tag(page)).toHaveText("Attic");
  await expect(field(page)).toHaveValue(draft);
});

test("a server can clone for a new conversation", async ({page}) => {
  await setup(page, "modern");
  await page.evaluate(() => Object.assign(window, {__takeIn: { "chord://Attic": {state: "server"} }}));
  await tag(page).click();
  await page.getByTestId("start-on-Attic").click();
  await expect(page.getByTestId("move-text")).toContainText("24%");
  await shot(page, "server");
  expect(await stops(page)).toBe(0);
});

test("uses a matching checkout without checking network access", async ({page}) => {
  await setup(page, "modern");
  await page.evaluate(() => {
    localStorage.setItem("fake.existing", "harbor-map");
    localStorage.setItem("fake.check", JSON.stringify({state: "unreachable"}));
  });
  await tag(page).click();
  await page.getByTestId("start-on-Attic").click();
  await expect(tag(page)).toHaveText("Attic");
  await expect(field(page)).toHaveValue(draft);
  expect(await page.evaluate(() => sessionStorage.getItem("fake.jobs"))).toBeNull();
});

for (const look of ["modern", "terminal"]) {
  test(`access and destination problems leave the draft editable in ${look}`, async ({page}) => {
    await setup(page, look);
    await page.evaluate(() => {
      localStorage.setItem("fake.occupied", "harbor-map");
      localStorage.setItem("fake.check", JSON.stringify({state: "refused", message: "No access"}));
    });
    await tag(page).click();
    await page.getByTestId("start-on-Attic").click();
    await expect(page.getByTestId("clone-setup")).toBeVisible();
    await shot(page, look + "-access");
    await page.evaluate(() => localStorage.removeItem("fake.check"));
    await page.getByTestId("clone-retry").click();
    await expect(page.getByTestId("clone-start")).toBeDisabled();
    await shot(page, look + "-occupied");
    await page.getByTestId("clone-name").fill("harbor-map-copy");
    await page.getByTestId("clone-start").click();
    await expect(page.getByTestId("clone-progress")).toContainText("24%");
    expect(await stops(page)).toBe(0);
    await finish(page, "complete");
    await expect(tag(page)).toHaveText("Attic");
    await expect(field(page)).toHaveValue(draft);
  });
}

const calls = (page: Page) => page.evaluate(() => (window as unknown as {__integrated: FakeIntegrated}).__integrated.calls);
const sends = async (page: Page) => (await calls(page)).filter(c => c.method === "send");
const choose = async (page: Page, name: string) => {
  await tag(page).click();
  await page.getByTestId("start-on-" + name).click();
};

for (const look of ["modern", "terminal"]) {
  test(`keyboard focus and held Enter follow the pick in ${look}`, async ({page}) => {
    await setup(page, look);
    await page.evaluate(() => {
      Object.assign(window, {__relayOpenHold: new Promise(resolve => Object.assign(window, {release: resolve}))});
    });
    await tag(page).click();
    await expect(page.getByTestId("start-on-here")).toHaveAttribute("aria-current", "true");
    await page.keyboard.press("ArrowDown");
    await expect(page.getByTestId("start-on-Juniper")).toBeFocused();
    await shot(page, look + "-keyboard");
    await page.keyboard.press("Enter");
    await expect(field(page)).toBeFocused();
    await expect(tag(page)).toHaveText("Juniper");
    await expect(tag(page)).toBeDisabled();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("move-text")).toContainText("Sends on Juniper when it is ready");
    await shot(page, look + "-held");
    expect(await sends(page)).toHaveLength(0);
    await page.evaluate(() => (window as unknown as {release(): void}).release());
    await expect.poll(() => sends(page)).toHaveLength(1);
    expect((await sends(page))[0].id).toBe((await calls(page)).findLast(c => c.method === "start")?.id);
  });
}

test("cancel and failure forget Send but keep the draft", async ({page}) => {
  await setup(page, "modern");
  for (const fail of [false, true]) {
    await choose(page, "Attic");
    await expect(page.getByTestId("move-text")).toContainText("24%");
    await page.getByTestId("send").click();
    await expect(page.getByTestId("move-text")).toContainText("Sends on Attic");
    if (fail) {
      await finish(page, "failed");
      await expect(page.getByTestId("move-text")).toContainText("Disk full");
    }
    await page.getByTestId("prepare-cancel").click();
    await expect(field(page)).toHaveValue(draft);
    expect(await sends(page)).toHaveLength(0);
  }
});

test("outside files stay behind and Reads only goes along", async ({page}) => {
  await setup(page, "modern");
  await page.evaluate(() => Object.assign(window, {__picked:["/Downloads/schema.sql"], __sizes:{"/Downloads/schema.sql":2048}}));
  await page.getByTestId("attach").click();
  await expect(page.getByTestId("attached-file")).toBeVisible();
  await page.evaluate(() => (window as unknown as {__integrated:FakeIntegrated}).__integrated.configure("int-1", {mode:"auto"}));
  await page.getByTestId("mode-chip").click();
  await page.getByTestId("mode-menu-switch").click();
  await page.keyboard.press("Escape");
  await choose(page, "Juniper");
  await expect(page.getByText(/Not brought along: schema.sql/)).toBeVisible();
  await expect(page.getByTestId("attached-file")).toHaveCount(0);
  await expect(page.getByTestId("mode-chip")).toContainText("Reads only");
  expect((await calls(page)).findLast(c => c.method === "start")).toMatchObject({options:{readsOnly:true}});
});

test("the active checkout wins and the menu names it", async ({page}) => {
  const other = machine("Juniper");
  other.projects.unshift({...project, path:"/old/harbor-map", inactive:true});
  await setup(page,"modern",[other]);
  await tag(page).click();
  await expect(page.getByTestId("start-on-Juniper")).toContainText(path);
  await page.getByTestId("start-on-Juniper").click();
  await expect.poll(() => stops(page)).toBe(1);
  expect((await calls(page)).findLast(c => c.method === "start")).toMatchObject({options:{project:"chord://Juniper" + path}});
});

test("stopping an empty row cancels the clone", async ({page}) => {
  await setup(page,"modern");
  await choose(page,"Attic");
  await expect(page.getByTestId("move-text")).toContainText("24%");
  await page.getByTestId("session-row").click({button:"right"});
  await page.getByTestId("session-menu-stop").click();
  await expect.poll(() => page.evaluate(() => JSON.parse(sessionStorage.getItem("fake.jobs")!).at(-1).state)).toBe("cancelled");
});

test("an empty row still offers the menu after reload", async ({page}) => {
  await setup(page,"modern");
  await expect(tag(page)).toBeVisible();
  await page.reload();
  await page.getByTestId("session-row").first().click();
  await expect(tag(page)).toBeVisible();
  await tag(page).click();
  await expect(page.getByTestId("start-on-Juniper")).toBeVisible();
});

test("the named login and chosen settings go to the new run", async ({page}) => {
  await setup(page,"modern");
  await page.evaluate(async () => {
    const {accounts} = await import("/src/lib/accounts.svelte.ts" as string);
    const {activeSession} = await import("/src/lib/sessions.svelte.ts" as string);
    accounts.list.Work = {"claude-code":"/work/login"};
    Object.assign(activeSession(), {account:"Work", accountNamed:true});
    const fake = (window as unknown as {__integrated:FakeIntegrated}).__integrated;
    await fake.configure("int-1", {mode:"auto",effort:"high"});
  });
  await choose(page,"Juniper");
  await expect.poll(() => stops(page)).toBe(1);
  expect((await calls(page)).findLast(c => c.method === "start")).toMatchObject({
    options: {configDir:"/work/login", mode:"auto",effort:"high"},
  });
  await expect(page.getByTestId("account-readout").filter({visible:true})).toContainText("Work");
});

test("a draft leaves an unreachable host and records the exact stop", async ({page}) => {
  await setup(page,"modern");
  await choose(page,"Juniper");
  await expect.poll(() => stops(page)).toBe(1);
  await page.evaluate(() => {
    const w = window as unknown as {__CHORD_CORE__:{integratedStop(id:string): Promise<void>}};
    w.__CHORD_CORE__.integratedStop = async () => { throw new Error("not connected"); };
  });
  await choose(page,"here");
  await expect(page.getByTestId("machine-chip").filter({hasText:"This"})).toHaveAttribute("aria-pressed","true");
  await expect(field(page)).toHaveValue(draft);
  expect(await page.evaluate(() => Object.keys(localStorage).some(k => k.startsWith("chord.stopEmpty.")))).toBe(true);
});

test("the held Send waits for ready and cancellation stops only the pending start", async ({page}) => {
  await setup(page,"modern");
  await page.evaluate(() => { (window as unknown as {__integrated:FakeIntegrated}).__integrated.holdReady = true; });
  await choose(page,"Juniper");
  await expect.poll(async () => (await calls(page)).filter(c => c.method === "start").length).toBe(2);
  await page.getByTestId("send").filter({visible:true}).click();
  await expect(page.getByTestId("move-text").filter({visible:true})).toContainText("Sends on Juniper");
  expect(await sends(page)).toHaveLength(0);
  await page.getByTestId("prepare-cancel").click();
  await expect.poll(() => stops(page)).toBe(1);
  await expect(tag(page)).toHaveText(/^This /);
  await expect(field(page)).toHaveValue(draft);
});

test("a missing named account refuses the pick before the first run stops", async ({page}) => {
  await setup(page,"modern");
  await page.evaluate(async () => {
    const {accounts} = await import("/src/lib/accounts.svelte.ts" as string);
    const {activeSession} = await import("/src/lib/sessions.svelte.ts" as string);
    accounts.list.Work = {"claude-code":"/work/login"};
    Object.assign(activeSession(), {account:"Work", accountNamed:true});
    Object.assign((window as unknown as {__CHORD_CORE__:object}).__CHORD_CORE__,{accountsHere:async () => []});
  });
  await choose(page,"Juniper");
  await expect(page.getByTestId("move-text")).toContainText("Work has no folder");
  await expect(field(page)).toHaveValue(draft);
  expect(await stops(page)).toBe(0);
});

test("a server without cloning explains the missing checkout", async ({page}) => {
  await setup(page,"modern");
  await page.evaluate(() => localStorage.setItem("fake.oldClone","1"));
  await tag(page).click();
  await expect(page.getByTestId("start-on-Attic")).toBeDisabled();
  await expect(page.getByTestId("start-on-Attic")).toContainText("project is not on this machine");
});

test("a wider mode cannot take a held message", async ({page}) => {
  await setup(page, "modern");
  await page.evaluate(async () => {
    const fake = (window as unknown as {__integrated: FakeIntegrated}).__integrated;
    await fake.configure("int-1", {mode: "plan"});
    fake.holdReady = true;
    const emit = fake.emit.bind(fake);
    fake.emit = (id, body) => emit(id, body.type === "ready" ? {...body, mode: "auto"} : body);
  });
  await choose(page, "Juniper");
  await expect.poll(async () => (await calls(page)).filter(c => c.method === "start").length).toBe(2);
  await field(page).press("Enter");
  await expect(page.getByTestId("move-text").filter({visible:true})).toContainText("Sends on Juniper");
  await page.evaluate(() => (window as unknown as {__integrated: FakeIntegrated}).__integrated.ready("int-2"));
  await expect(page.getByTestId("move-text")).toContainText("cannot use plan mode");
  await expect(field(page)).toHaveValue(draft);
  expect(await sends(page)).toHaveLength(0);
});
