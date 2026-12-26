import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, startNew } from "./fake";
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
  await installFakeCore(page, { open: [path], keepIntegrated: true, projectIdentities: { [path]: { identity } },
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
  await shot(page, look + "-trust");
  await page.getByTestId("clone-trust").click();
  await page.getByTestId("clone-start").click();
  await expect(page.getByTestId("clone-progress")).toContainText("24%");
  await finish(page, "complete");
  await expect(tag(page)).toHaveText("Attic");
  await expect(field(page)).toHaveValue(draft);
});

test("the machine menu refuses a server before it can clone", async ({page}) => {
  await setup(page, "modern");
  await page.evaluate(() => Object.assign(window, {__takeIn: { "chord://Attic": {state: "server"} }}));
  await tag(page).click();
  await expect(page.getByTestId("start-on-Attic")).toBeDisabled();
  await expect(page.getByTestId("start-on-Attic")).toContainText("server");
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
