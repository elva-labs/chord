import { projectPicker } from "./machineFixtures";
import { expect, test, type Page } from "@playwright/test";
import { dropped, installFakeCore, remoteCalls, tellRemote } from "./fake";
import type { CloneJob } from "../../src/lib/core";

const host = "chord://lab";
const project = "/work/tools";
const machine = { device: "d-lab", machine: "lab", name: "lab", platform: "linux", state: "online", choosable: true, chordVersion: "1.0" };
const key = { state: "unknownKey", host: "github.com", port: 22, fingerprint: "SHA256:ExampleOnly", url: "git@github.com:team/sample", published: true };

async function boot(page: Page, remoteProject = false) {
  await installFakeCore(page, { open: remoteProject ? [project, host + "/work/other"] : [project],
    projectIdentities: { [project]: { identity: { remote: "github.com/team/sample", subpath: "tools" } } } });
  await page.addInitScript(machine => localStorage.setItem("fake.relay", JSON.stringify({ relay: { state: "connected" }, machines: [machine] })), machine);
  await page.goto("/");
  await expect(page.getByTestId("project-head")).toHaveCount(remoteProject ? 2 : 1);
}

test("clone suggestions include live projects without sessions and skip sleeping machines", async ({ page }) => {
  await boot(page);
  await page.evaluate(one => {
    const list = (name: string, state: string) => ({
      ...one, name, machine: name, device: "d-" + name, state, lastSeen: 0, rows: [],
      projects: [{ path: "/work/" + name, name, identity: { remote: "github.com/team/" + name }, inactive: false }],
    });
    (window as unknown as { __setMachineLists(m: unknown): void }).__setMachineLists([
      list("atlas", "online"), list("juniper", "asleep"),
    ]);
  }, machine);
  await page.getByTestId("sessions-menu").click();
  await page.getByTestId("new-project").click();
  await page.getByTestId("project-choice-clone").click();
  const options = page.getByTestId("clone-option");
  await expect(options.filter({ hasText: "atlas" })).toBeVisible();
  await expect(options.filter({ hasText: "juniper" })).toHaveCount(0);
});

async function local(page: Page, text = "team/sample") {
  await page.getByTestId("sessions-menu").click();
  await page.getByTestId("new-project").click();
  await page.getByTestId("project-choice-clone").click();
  await page.getByTestId("clone-query").fill(text);
  await page.getByTestId("clone-option").click();
}

async function send(page: Page, state: CloneJob["state"]) {
  await page.evaluate(state => {
    const job = JSON.parse(sessionStorage.getItem("fake.jobs")!).at(-1);
    (window as unknown as { __clone: (job: CloneJob) => void }).__clone({ ...job, state, message: "Disk full" });
  }, state);
}

test("walks to a known project, changes place and trusts there by keyboard", async ({ page }) => {
  await boot(page);
  await page.waitForFunction(() => "__setMachineLists" in window);
  await page.evaluate(one => (window as unknown as { __setMachineLists(m: unknown): void }).__setMachineLists([
    { ...one, lastSeen: 0, projects: [], rows: [] },
  ]), machine);
  const lab = page.getByTestId("machine-chip").filter({ hasText: "lab" });
  await expect(lab).toBeVisible();
  await page.keyboard.press("ControlOrMeta+1");
  const press = async (...keys: string[]) => { for (const k of keys) await page.keyboard.press(k); };
  await press("Home", "ArrowDown", "ArrowDown", "ArrowDown", "ArrowDown", "ArrowRight", "Enter");
  await expect(lab).toHaveAttribute("aria-pressed", "true");
  await press("Home", "ArrowDown", "Enter");
  await expect(page.getByTestId("sessions-menu-items")).toBeVisible();
  await press("Home", "Enter");
  await expect(page.getByTestId("remote-dir").first()).toBeFocused();
  await press("Shift+Tab", "ArrowRight", "ArrowRight", "Enter");
  await expect(page.getByTestId("clone-query")).toBeFocused();
  await press("ArrowDown", "Enter");
  await expect(page.getByTestId("clone-name")).toBeFocused();
  await page.evaluate(key => localStorage.setItem("fake.check", JSON.stringify(key)), key);
  await press("Shift+Tab", "Enter");
  await expect(page.getByTestId("remote-dir").first()).toBeFocused();
  await press("Enter");
  await expect(page.getByTestId("remote-path")).toHaveText(/\/dev$/);
  await press("Tab", "Tab", "Enter");
  await expect(page.getByTestId("clone-decline")).toBeFocused();
  await press("Tab", "Enter");
  await expect(page.getByTestId("clone-start")).toBeEnabled();
  const calls = (await remoteCalls(page)).filter(call => /^(check|trust) /.test(call));
  expect(calls.map(call => call.split(" ")[0])).toEqual(["check", "check", "trust", "check"]);
  expect(new Set(calls.slice(1).map(call => call.split(" ")[1])).size).toBe(1);
  expect(calls[1]).toMatch(/^check chord:\/\/lab\/.*\/dev$/);
  await press("Enter");
  await expect(page.getByTestId("clone-progress")).toContainText("24%");
  await send(page, "complete");
  await expect(page.getByTestId("remote")).toHaveCount(0);
  await expect(page.locator('[data-testid="project-head"].on')).toHaveAttribute("data-row", /\/dev\/sample\/tools$/);
});

test("replaces a clone in place beside a folded project without taking focus", async ({ page }) => {
  await boot(page);
  await page.getByTestId("project-fold").click();
  await local(page, "team/a-very-long-project-name-that-cannot-fit-on-a-single-line");
  await page.getByTestId("clone-start").click();
  await page.keyboard.press("Escape");
  const row = page.getByTestId("clone-row");
  await expect(row).toContainText("24%");
  const top = (await row.boundingBox())!.y;
  expect(await row.evaluate(el => el.scrollWidth <= el.clientWidth)).toBeTruthy();
  await page.keyboard.press("ControlOrMeta+1");
  await expect(page.getByTestId("sessions-nav")).toBeFocused();
  await send(page, "complete");
  const next = page.getByTestId("project-section").filter({ hasText: "a-very-long" });
  await expect(next).toBeVisible();
  expect((await next.boundingBox())!.y).toBeCloseTo(top, 0);
  await expect(page.locator('[data-testid="project-head"].on')).toContainText("tools");
  await expect(page.locator('[data-testid="project-head"].on [data-testid="project-fold"]')).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByTestId("sessions-nav")).toBeFocused();
});

test("offers existing and second copies, then retry, cancellation and dismissal", async ({ page }) => {
  await boot(page);
  await local(page, "team/existing");
  await expect(page.getByTestId("clone-open")).toBeVisible();
  await page.getByTestId("clone-second").click();
  await expect(page.getByTestId("clone-start")).toBeEnabled();
  await page.getByTestId("clone-name").fill("second");
  await page.getByTestId("clone-start").click();
  await page.keyboard.press("Escape");
  await send(page, "failed");
  await expect(page.getByTestId("clone-row")).toContainText("Disk full");
  await page.getByTestId("clone-action").click();
  await expect(page.getByTestId("clone-name")).toHaveValue("second");
  await page.getByTestId("clone-start").click();
  await page.getByTestId("clone-cancel").click();
  await expect(page.getByTestId("clone-row")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await local(page);
  await page.getByTestId("clone-start").click();
  await page.keyboard.press("Escape");
  await send(page, "failed");
  await page.getByTestId("clone-dismiss").click();
  await page.reload();
  await expect(page.getByTestId("project-head")).toBeVisible();
  await expect(page.getByTestId("clone-row")).toHaveCount(0);
});

test("recovers a remote job without an open project there and reconciles after a dropped connection", async ({ page }) => {
  await boot(page);
  await projectPicker(page);
  await page.getByTestId("relay-machine").click();
  await page.getByTestId("project-choice-clone").click();
  await page.getByTestId("clone-option").click();
  await page.getByTestId("clone-start").click();
  await expect(page.getByTestId("clone-row")).toContainText("24%");
  await page.reload();
  await expect(page.getByTestId("clone-row")).toContainText("lab");
  await tellRemote(page, dropped(host, { tries: 1, trying: false, nextIn: 20_000 }));
  await expect(page.getByTestId("clone-action")).toHaveText("Try now");
  await page.evaluate(() => {
    const [job] = JSON.parse(sessionStorage.getItem("fake.jobs")!);
    sessionStorage.setItem("fake.jobs", JSON.stringify([{ ...job, state: "complete" }]));
  });
  await tellRemote(page, { host, state: "connected", resumed: true, ended: [] });
  await expect(page.getByTestId("project-host")).toHaveText("lab");
  await expect(page.getByTestId("clone-row")).toHaveCount(0);
});

test("blocks unsafe keys and protects pasted credentials and Git output", async ({ page }) => {
  await boot(page);
  await page.evaluate(key => localStorage.setItem("fake.check", JSON.stringify({ ...key, published: false })), key);
  await local(page);
  await expect(page.getByTestId("clone-status")).toContainText("in between");
  await expect(page.getByTestId("clone-trust")).toHaveCount(0);
  await page.getByTestId("clone-back").click();
  const input = page.getByTestId("clone-query");
  await input.fill("https://example@github.com/team/sample");
  await expect(input).toHaveValue("");
  await page.evaluate(() => {
    localStorage.setItem("fake.check", JSON.stringify({ state: "refused", message: "fatal: https://example@github.com/team/sample" }));
    localStorage.setItem("fake.public", JSON.stringify({ state: "locked", publicKey: null }));
  });
  await input.fill("team/sample");
  await input.press("Enter");
  await expect(page.getByTestId("clone-status")).toContainText("can't read");
  await page.getByTestId("clone-why").click();
  await expect(page.getByTestId("clone-diagnostics")).toHaveText("fatal: https://github.com/team/sample");
  await page.getByTestId("clone-setup").click();
  await expect(page.getByTestId("clone-key")).toContainText("locked");
  await expect(page.getByTestId("clone-make")).toHaveCount(0);
});

test("uses a terminal on the selected machine when Git is missing", async ({ page }) => {
  await boot(page, true);
  await page.evaluate(() => localStorage.setItem("fake.check", JSON.stringify({ state: "noGit" })));
  await projectPicker(page);
  await page.getByTestId("relay-machine").click();
  await page.getByTestId("project-choice-clone").click();
  await page.getByTestId("clone-option").click();
  await page.getByTestId("clone-terminal").click();
  await expect(page.getByTestId("project-host")).toHaveText("lab");
  await expect(page.locator('[data-testid="terminal-slot"].on')).toBeVisible();
});

test("can cancel with the sessions cursor in compact mode", async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem("chord.clones", JSON.stringify({ ids: ["sample"] })));
  await page.addInitScript(() => localStorage.setItem("chord.layout", JSON.stringify({ sessions: 180 })));
  await installFakeCore(page, { open: [], settings: { compact: true } });
  await page.addInitScript(() => sessionStorage.setItem("fake.jobs", JSON.stringify([{
    id: "sample", path: "/work/sample", project: "/work/sample", remote: "github.com/team/sample",
    state: "running", message: null, percent: 73,
  }])));
  await page.goto("/");
  await expect(page.getByTestId("empty-open")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+1");
  const row = page.getByTestId("clone-row");
  await expect(row).toBeVisible();
  expect(await row.evaluate(el => el.scrollWidth <= el.clientWidth)).toBeTruthy();
  await page.keyboard.press("End");
  await expect(page.getByTestId("clone-action")).toHaveClass(/cursor/);
  await page.keyboard.press("Enter");
  await expect(row).toHaveCount(0);
});

test("opens an existing local copy even when the server does not answer", async ({ page }) => {
  await boot(page);
  await page.evaluate(() => localStorage.setItem("fake.check", JSON.stringify({ state: "unreachable" })));
  await local(page, "team/existing");
  await page.getByTestId("clone-open").click();
  await expect(page.locator('[data-testid="project-head"].on')).toContainText("existing");
});

test("sets up access and retries a failed copy without leaving the keyboard", async ({ page }) => {
  await boot(page);
  await page.evaluate(() => localStorage.setItem("fake.check", JSON.stringify({ state: "refused", message: "Denied" })));
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await page.getByTestId("palette-field").fill("new project");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("project-name")).toBeFocused();
  const press = async (...keys: string[]) => { for (const k of keys) await page.keyboard.press(k); };
  await press("Shift+Tab", "ArrowRight", "Enter");
  await expect(page.getByTestId("clone-query")).toBeFocused();
  await page.keyboard.type("team/sample");
  await press("Enter");
  await expect(page.getByTestId("clone-setup")).toBeFocused();
  await press("Shift+Tab", "Shift+Tab", "Enter");
  await expect(page.getByTestId("clone-diagnostics")).toHaveText("Denied");
  await press("Tab", "Tab", "Enter");
  await expect(page.getByTestId("clone-back")).toBeFocused();
  await press("Shift+Tab", "Shift+Tab", "Enter");
  await expect(page.getByTestId("clone-key")).toContainText("ssh-ed25519");
  await page.evaluate(() => localStorage.removeItem("fake.check"));
  await page.keyboard.press("Tab");
  await expect(page.getByTestId("remote-close")).toBeFocused();
  await press("Shift+Tab", "Enter");
  await expect(page.getByTestId("clone-start")).toBeEnabled();
  await press("Enter");
  await expect(page.getByTestId("clone-progress")).toBeVisible();
  await send(page, "failed");
  await expect(page.getByTestId("clone-error")).toHaveText("Disk full");
  await expect(page.getByTestId("clone-retry")).toBeFocused();
  await press("Enter");
  await expect(page.getByTestId("clone-start")).toBeEnabled();
  await press("Enter");
  await expect(page.getByTestId("clone-progress")).toBeVisible();
  await press("Escape");
  await expect(page.getByTestId("clone-row")).toHaveCount(1);
});

test("keeps a remote subfolder on retry and allows a second background job", async ({ page }) => {
  await boot(page);
  await projectPicker(page);
  await page.getByTestId("relay-machine").click();
  await page.getByTestId("project-choice-clone").click();
  await page.getByTestId("clone-option").click();
  await page.getByTestId("clone-start").click();
  await expect(page.getByTestId("clone-progress")).toBeVisible();
  await page.keyboard.press("Escape");
  await send(page, "failed");
  await page.getByTestId("clone-action").click();
  await expect(page.getByTestId("clone-name")).toHaveValue("sample");
  await page.getByTestId("clone-start").click();
  await expect(page.getByTestId("clone-progress")).toContainText("24%");
  await page.keyboard.press("Escape");
  await local(page, "team/another");
  await page.getByTestId("clone-start").click();
  await expect(page.getByTestId("clone-progress")).toContainText("24%");
  await page.evaluate(() => {
    const job = JSON.parse(sessionStorage.getItem("fake.jobs")!).find((j: CloneJob) => j.state === "running" && j.path.startsWith("chord://"));
    (window as unknown as { __clone: (job: CloneJob) => void }).__clone({ ...job, state: "complete" });
  });
  await expect(page.locator('[data-testid="project-head"][data-row$="/sample/tools"]')).toContainText("lab");
  await expect(page.getByTestId("clone-progress")).toContainText("another");
  await expect(page.getByTestId("clone-row")).toHaveCount(1);
});

test.describe("clone review", () => {
  async function there(page: Page) {
    await projectPicker(page);
    for (const id of ["relay-machine", "project-choice-clone"]) await page.getByTestId(id).click();
  }

  test("marks Return and puts a typed address ahead of partial matches", async ({ page }) => {
    await boot(page);
    await there(page);
    const first = page.getByTestId("clone-option").first();
    await expect.soft(first).toHaveClass(/lit/);
    const input = page.getByTestId("clone-query");
    await input.fill("team/sam");
    await expect.soft(first).toContainText("Clone this one");
    await input.press("Enter");
    await expect(page.getByTestId("clone-name")).toHaveValue("sam");
  });

  test("keeps the name editable across an existing copy", async ({ page }) => {
    await boot(page);
    await local(page);
    const name = page.getByTestId("clone-name");
    await name.fill("existing");
    await expect(page.getByTestId("clone-open")).toBeVisible();
    await expect(name).toBeFocused();
    await page.keyboard.type("2");
    await expect(name).toHaveValue("existing2");
  });

  test("suggests and selects a free second name", async ({ page }) => {
    await boot(page);
    await local(page, "team/existing");
    await expect.soft(page.getByTestId("clone-open")).toBeFocused();
    await page.getByTestId("clone-second").click();
    await expect(page.getByTestId("clone-start")).toBeEnabled();
    expect(await page.getByTestId("clone-name").evaluate((e: HTMLInputElement) => e.value.slice(e.selectionStart!, e.selectionEnd!))).toBe("existing-2");
  });

  for (const [state, id] of [["refused", "clone-setup"], ["unreachable", "clone-retry"], ["unknownKey", "clone-decline"]]) {
    test("safe Return on " + state, async ({ page }) => {
      await boot(page);
      await page.evaluate(answer => localStorage.setItem("fake.check", JSON.stringify(answer)), { ...key, state });
      await local(page);
      await expect(page.getByTestId(id)).toBeFocused();
    });
  }

  test("keeps the dialog without a project on the machine", async ({ page }) => {
    await boot(page);
    await page.evaluate(() => localStorage.setItem("fake.check", JSON.stringify({ state: "refused" })));
    await there(page);
    await page.getByTestId("clone-option").click();
    await page.getByTestId("clone-setup").click();
    await expect(page.getByTestId("remote")).toContainText("terminal on lab, then try again");
    await expect(page.getByTestId("clone-terminal")).toHaveCount(0);
  });

  test("returns from a shell to the saved pick and place", async ({ page }) => {
    await boot(page);
    await local(page);
    await page.getByTestId("clone-name").fill("custom");
    await page.evaluate(() => {
      localStorage.setItem("fake.pickedFolder", "/other");
      localStorage.setItem("fake.check", JSON.stringify({ state: "refused" }));
    });
    await page.getByTestId("clone-where").click();
    await expect.soft(page.getByTestId("clone-status")).toContainText(/This (Mac|PC|computer)/);
    await page.getByTestId("clone-setup").click();
    await expect.soft(page.getByTestId("clone-key")).toContainText("stays here");
    await page.getByTestId("clone-terminal").click();
    await expect(page.locator('[data-testid="terminal-slot"].on')).toBeVisible();
    await page.evaluate(() => localStorage.removeItem("fake.check"));
    await page.getByTestId("sessions-menu").click();
    await page.getByTestId("clone-project").click();
    await expect(page.getByTestId("clone-name")).toHaveValue("custom");
    await expect(page.getByTestId("clone-place")).toHaveText("/other");
  });

  test("shows a disconnected clone in both places", async ({ page }) => {
    await boot(page);
    await there(page);
    await page.getByTestId("clone-option").click();
    await page.getByTestId("clone-start").click();
    await expect(page.getByTestId("clone-progress")).toContainText("24%");
    await expect.soft(page.getByTestId("remote")).toBeFocused();
    await tellRemote(page, dropped(host, { tries: 1, trying: false, nextIn: 20_000 }));
    await expect.soft(page.getByTestId("clone-row")).toContainText("clone keeps running");
    await expect.soft(page.getByTestId("remote")).toContainText("Can't reach lab");
    await expect(page.getByTestId("clone-cancel")).toBeDisabled();
  });

  test("shows a running copy again and names it at quit", async ({ page }) => {
    await boot(page);
    await local(page);
    await page.getByTestId("clone-start").click();
    await expect(page.getByTestId("clone-progress")).toContainText("24%");
    await page.keyboard.press("Escape");
    await local(page);
    await expect.soft(page.getByTestId("clone-progress")).toContainText("24%");
    await page.keyboard.press("Escape");
    await page.evaluate(() => (window as unknown as { __quit(): void }).__quit());
    await expect(page.getByTestId("leave-ask")).toContainText("sample");
  });

  test("aligns the clone name and explains an interrupted job", async ({ page }) => {
    await boot(page);
    await local(page);
    await page.getByTestId("clone-start").click();
    await page.keyboard.press("Escape");
    const row = page.getByTestId("clone-row");
    await expect(row).toBeVisible();
    const x = (await row.locator("strong").boundingBox())!.x;
    expect.soft(x).toBeCloseTo((await page.getByTestId("project-head").locator(".name").boundingBox())!.x, 0);
    await page.evaluate(() => {
      const job = JSON.parse(sessionStorage.getItem("fake.jobs")!)[0];
      (window as unknown as { __clone(job: CloneJob): void }).__clone({ ...job, state: "failed", message: "Clone interrupted. Check the staging folder at /work/temp" });
    });
    await expect(row).toContainText("in /work/temp and can be deleted");
  });

  test("distinguishes a failed open from a failed clone", async ({ page }) => {
    await boot(page);
    await local(page);
    await page.getByTestId("clone-start").click();
    await expect(page.getByTestId("clone-progress")).toContainText("24%");
    await page.evaluate(() => Object.assign(window, { __projectInfoFails: { "/work/sample": "Missing" } }) && true);
    await send(page, "complete");
    await expect(page.getByTestId("remote")).toContainText("Cloned, but");
    await expect(page.getByTestId("remote")).not.toContainText("Could not clone");
    await page.evaluate(() => { Object.assign(window, { __projectInfoFails: {} }); });
    await page.getByTestId("remote").getByRole("button", { name: "Open it" }).click();
    await expect(page.getByTestId("clone-row")).toHaveCount(0);
    await expect.poll(() => page.evaluate(() => JSON.parse(localStorage.getItem("chord.clones")!).ids)).toEqual([]);
  });
});

test("sizes the clone dialog to its content without moving the top edge", async ({ page }) => {
  await boot(page);
  for (const id of ["sessions-menu", "new-project", "project-choice-clone"]) await page.getByTestId(id).click();
  const dialog = page.getByTestId("remote");
  await expect(page.getByTestId("clone-query")).toBeVisible();
  const list = (await dialog.boundingBox())!;
  await page.getByTestId("clone-query").fill("team/other");
  await page.getByTestId("clone-option").click();
  await page.getByTestId("clone-name").fill("taken");
  await expect(dialog).toContainText("That name is taken");
  const conflict = (await dialog.boundingBox())!;
  expect.soft(conflict.y).toBe(list.y);
  expect.soft(conflict.height).toBeGreaterThan(list.height);
  await page.getByTestId("clone-name").fill("other");
  await page.getByTestId("clone-start").click();
  await expect(page.getByTestId("clone-progress")).toBeVisible();
  const progress = (await dialog.boundingBox())!;
  expect(progress.y).toBe(list.y);
  expect(progress.height).toBeLessThan(conflict.height);
});

test("clones a pasted GitHub SSH address with Return twice and retries it", async ({ page }) => {
  await boot(page);
  for (const id of ["sessions-menu", "new-project", "project-choice-clone"]) await page.getByTestId(id).click();
  const input = page.getByTestId("clone-query");
  const ssh = "git@github.com:team/sample.git";
  await expect(input).toBeFocused();
  await page.keyboard.insertText(ssh);
  await expect(input).toHaveValue(ssh);
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("clone-name")).toBeFocused();
  await expect(page.getByTestId("clone-start")).toBeEnabled();
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("clone-progress")).toContainText("sample");
  await page.keyboard.press("Escape");
  await send(page, "failed");
  await page.getByTestId("clone-action").click();
  await expect(page.getByTestId("clone-name")).toHaveValue("sample");
  await page.getByTestId("clone-start").click();
  await expect(page.getByTestId("clone-progress")).toContainText("24%");
  await send(page, "complete");
  await expect(page.locator('[data-testid="project-head"].on')).toContainText("sample");
});

test("shows the full interrupted message in a narrow modern pane", async ({ page }) => {
  await installFakeCore(page, { open: [], settings: { look: "modern" } });
  await page.addInitScript(() => {
    localStorage.setItem("chord.layout", JSON.stringify({ sessions: 180 }));
    localStorage.setItem("chord.clones", JSON.stringify({ ids: ["short", "long"] }));
    sessionStorage.setItem("fake.jobs", JSON.stringify(["short", "long"].map(id => ({
      id, path: "/work/" + id, project: "/work/" + id, remote: "github.com/team/" + id,
      state: "failed", percent: 20, message: "Clone interrupted. Check the staging folder at /work/" +
        (id === "short" ? "temp" : "long-folder-".repeat(10) + "/.chord-cloning-123456789"),
    }))));
  });
  await page.goto("/");
  const messages = page.getByTestId("clone-row").locator("p");
  await expect(messages).toHaveCount(2);
  for (const message of await messages.all()) {
    await expect(message).toContainText("can be deleted.");
    expect.soft(await message.evaluate(e => e.scrollHeight <= e.clientHeight && e.scrollWidth <= e.clientWidth)).toBe(true);
  }
});
