import { mockupList } from "../lists";
import { expect, test, type Page } from "@playwright/test";
import { heard, installFakePhone, moveInsets, tellGate } from "./fake";

const insets = { top: 50, right: 0, bottom: 24, left: 0 };
const row = (page: Page, token: string) => page.locator(`[data-testid=session-row][data-token="${token}"]`);

async function strip(page: Page, top = 50) {
  const bar = page.getByTestId("demo-strip");
  await expect(bar).toContainText("Nothing you do here is sent");
  await expect(bar).toHaveCSS("height", `${top + 40}px`);
  const leave = page.getByTestId("leave-demo");
  await expect(leave).toBeInViewport({ ratio: 1 });
  await leave.click({ trial: true });
}

/** Waits out the moment in which the approvals sheet takes no answer. */
async function settled(page: Page) {
  await expect(page.getByTestId("run-sheet")).toHaveAttribute("data-armed", "");
}

async function scan(page: Page) {
  await expect(page.getByTestId("welcome")).toBeVisible();
  await expect(page.getByTestId("demo-strip")).toHaveCount(0);
  await page.getByTestId("scan").click();
  await expect(page.getByTestId("viewfinder")).toBeVisible();
  await expect.poll(async () => (await heard(page)).scans).toBe(1);
}

/** Record calls on both bridges, including calls with no visible effect. */
async function record(page: Page) {
  // The iPhone's bridge measures the page once by itself as it is first laid
  // out. Observers hear in the order they were made, so it has by now.
  await page.evaluate(() => new Promise<void>(resolve => {
    new ResizeObserver((_, own) => { own.disconnect(); resolve(); }).observe(document.documentElement);
  }));
  return page.evaluateHandle(() => {
    const calls: string[] = [];
    function watch<T extends object>(bridge: T) {
      return new Proxy(bridge, {
        get(object, key) {
          const value = Reflect.get(object, key);
          if (typeof value !== "function") return value;
          return (...args: unknown[]) => {
            calls.push(String(key));
            return value.apply(object, args);
          };
        },
      });
    }
    window.__CHORD_PHONE__ = watch(window.__CHORD_PHONE__!);
    window.__CHORD_PHONE_CORE__ = watch(window.__CHORD_PHONE_CORE__!);
    if (window.ChordSystem) window.ChordSystem = watch(window.ChordSystem);
    const set = Storage.prototype.setItem;
    Storage.prototype.setItem = function(key, value) {
      calls.push(key);
      set.call(this, key, value);
    };
    return calls;
  });
}

for (const width of [360, 412]) for (const scheme of ["light", "dark"] as const) {
  test.describe(`demo ${width} ${scheme}Theme`, () => {
    test.use({ viewport: { width, height: width === 360 ? 740 : 915 }, colorScheme: scheme });

    async function shot(page: Page, name: string) {
      const folder = process.env.CHORD_PHONE_SHOTS;
      if (!folder) return;
      await page.evaluate(() => document.fonts.ready);
      await page.screenshot({ scale: "css", path: `${folder}/${test.info().project.name}-${width}-${scheme}/${name}.png` });
    }

    test("answers and sends locally, stops, leaves and scans", async ({ page, baseURL }) => {
      const outside: string[] = [];
      page.on("request", r => {
        if (/^https?:/.test(r.url()) && new URL(r.url()).origin !== baseURL) outside.push(r.url());
      });
      await installFakePhone(page, { insets });
      await page.goto("/");
      const id = (name: string) => page.getByTestId(name);
      const tap = (name: string) => id(name).click();
      await expect(id("try-demo")).toHaveText("Try the demo, no computer needed");
      await shot(page, "welcome");
      expect(await page.evaluate(() => document.documentElement.scrollHeight - innerHeight)).toBeLessThanOrEqual(12);
      const calls = await record(page);
      await tap("try-demo");
      await expect(id("session-row")).toHaveCount(6);
      await expect(id("machine-chip")).toHaveText("Sample computer");
      await strip(page);
      await shot(page, "list");
      await row(page, "theme").click();
      await expect(id("question-send")).toBeVisible();
      await strip(page);
      await shot(page, "question");
      await id("question-option").first().click();
      await tap("question-send");
      await expect(page.getByText(/Warm grey it is/)).toBeVisible();
      await shot(page, "answered");
      await tap("back");
      await row(page, "packages").click();
      await expect(id("choice-allow")).toBeEnabled();
      await strip(page);
      await shot(page, "permission");
      await tap("choice-allow");
      await expect(page.getByText(/All 42 tests pass/)).toBeVisible();
      await shot(page, "allowed");
      await tap("back");
      await row(page, "share").click();
      await expect(id("run-line")).toContainText("Waits for you");
      await strip(page);
      await shot(page, "team");
      await tap("approval-waits");
      await expect(id("run-sheet")).toContainText("Check it on every visit.");
      await strip(page);
      await shot(page, "approval");
      await settled(page);
      await tap("approval-allow");
      await expect(id("run-sheet")).toHaveCount(0);
      await expect(page.getByText(/The Reviewer approved the change in round 4/)).toBeVisible();
      await expect(id("run-line")).toContainText("Handed over");
      await shot(page, "handed-over");
      await tap("back");
      await expect(id("needs-you")).toHaveCount(0);
      await shot(page, "both-answered");
      await row(page, "search").click();
      await expect(page.getByText("The tests pass.")).toBeVisible();
      await strip(page);
      await shot(page, "conversation");
      await id("composer-field").fill("Can it also leave out an ingredient?");
      await tap("send");
      await expect(page.getByText("Can it also leave out an ingredient?")).toBeVisible();
      await shot(page, "sent");
      await expect(page.getByText(/no agent read it/)).toBeVisible();
      await shot(page, "reply");
      await tap("composer-controls");
      await expect(id("context")).toContainText("21%");
      await expect(page.getByRole("button", { name: "Compact", exact: true })).toBeDisabled();
      await strip(page);
      await shot(page, "controls");
      await page.goBack();
      await expect(id("controls-sheet")).toHaveCount(0);
      await tap("back");
      await row(page, "start").click();
      await expect(id("stop")).toBeVisible();
      await strip(page);
      await shot(page, "working");
      await tap("stop");
      await expect(page.getByText("Interrupted")).toBeVisible();
      await shot(page, "stopped");
      await tap("back");
      await row(page, "links").click();
      await expect(page.getByText(/Two links were broken/)).toBeVisible();
      await strip(page);
      await shot(page, "links");
      await tap("back");
      await tap("view-button");
      await tap("view-group-project");
      await tap("settings-button");
      await expect(id("settings")).toContainText("With your own computer");
      await expect(id("settings")).toContainText("Notifications");
      await strip(page);
      await shot(page, "settings");
      expect(await calls.jsonValue()).toEqual([]);
      expect(outside).toEqual([]);
      await tap("pair-own");
      await scan(page);
      await shot(page, "scan");
    });

    test("without a screen lock only the sample opens", async ({ page }) => {
      await installFakePhone(page, { gate: "no-screen-lock", insets });
      await page.goto("/");
      const button = page.getByTestId("try-demo");
      await expect(button).toBeInViewport({ ratio: 1 });
      await shot(page, "no-lock");
      const calls = await record(page);
      await button.click();
      await row(page, "packages").click();
      await page.getByTestId("choice-deny").click();
      await strip(page);
      await shot(page, "denying");
      await page.getByTestId("deny-send").click();
      await expect(page.getByText(/leave the tests to you/)).toBeVisible();
      await shot(page, "denied");
      await page.getByTestId("leave-demo").click();
      await expect(page.getByTestId("no-screen-lock")).toBeVisible();
      await expect(page.getByTestId("scan")).toHaveCount(0);
      expect(await calls.jsonValue()).toEqual([]);
    });

    test("Leave works above menus, sheets and the keyboard, including sideways", async ({ page }) => {
      await installFakePhone(page, { insets });
      await page.goto("/");
      const tap = (name: string) => page.getByTestId(name).click();
      for (const cover of ["view", "row", "session", "controls", "model", "effort", "context", "commands", "mode", "confirm", "keyboard"]) {
        await tap("try-demo");
        const search = row(page, "search");
        if (cover === "view") await tap("view-button");
        else if (cover === "row") await search.press("Shift+F10");
        else {
          await search.click();
          if (cover === "session") await tap("top-menu");
          else if (cover === "keyboard") {
            await page.getByTestId("composer-field").fill("Draft");
            await moveInsets(page, { ...insets, keyboard: 300 });
            await strip(page);
            await shot(page, "keyboard");
            await page.setViewportSize({ width: 740, height: 360 });
            await moveInsets(page, { top: 0, left: 42, right: 42, bottom: 16, keyboard: 150 });
            await strip(page, 0);
          } else {
            await tap("composer-controls");
            if (cover === "model" || cover === "effort") await tap(cover + "-pill");
            if (cover === "context") await tap("context");
            if (cover === "commands") await page.getByRole("button", { name: "Commands and skills" }).click();
            if (cover === "mode" || cover === "confirm") await page.getByText("Permission mode", { exact: true }).click();
            if (cover === "confirm") await page.getByText("Accept edits", { exact: true }).click();
          }
        }
        if (cover !== "keyboard") {
          const menu = ["view", "row", "session"].includes(cover);
          await expect(page.getByTestId(cover === "row" ? "session-menu" : cover + (menu ? "-menu" : "-sheet"))).toBeVisible();
          await strip(page);
        }
        await shot(page, "over-" + cover);
        await tap("leave-demo");
        await expect(page.getByTestId("welcome")).toBeVisible();
      }
      await scan(page);
    });

    test("the device lock resumes the sample, back leaves it and scanning works", async ({ page }) => {
      await installFakePhone(page, { insets });
      await page.goto("/");
      await page.getByTestId("try-demo").click();
      await row(page, "theme").click();
      await expect(page.getByTestId("question-dock")).toBeVisible();
      await tellGate(page, { state: "locked", ask: false });
      await expect(page.getByTestId("locked")).toBeVisible();
      await strip(page);
      await page.getByTestId("unlock").click();
      await expect(page.getByTestId("question-dock")).toBeVisible();
      await page.getByTestId("back").click();
      await expect(page.getByTestId("sessions")).toBeVisible();
      await page.goBack();
      await scan(page);
    });
  });
}

test("the sample's approval can be waived with a reason, and Leave works over the sheet", async ({ page }) => {
  await installFakePhone(page, { insets });
  await page.goto("/");
  const id = (name: string) => page.getByTestId(name);
  await expect(id("try-demo")).toBeVisible();
  const calls = await record(page);
  await id("try-demo").click();
  await row(page, "share").click();
  await id("approval-waits").click();
  await expect(id("run-sheet")).toContainText("Check it on every visit.");
  await settled(page);
  await id("approval-waive").click();
  await id("waive-reason").fill("Good enough for a first version");
  await strip(page);
  await settled(page);
  await id("waive-send").click();
  await expect(id("run-sheet")).toHaveCount(0);
  await expect(page.getByText(/handed over without the Reviewer's approval/)).toBeVisible();
  await id("run-line").click();
  await expect(id("run-sheet")).toContainText("Waived by you");
  expect(await calls.jsonValue()).toEqual([]);
  await id("leave-demo").click();
  await expect(id("welcome")).toBeVisible();
  await id("try-demo").click();
  await row(page, "share").click();
  await expect(id("approval-waits")).toBeVisible();
});

test("the sample's offered command runs from its sheet, prints and the agent goes on", async ({ page }) => {
  await installFakePhone(page, { insets });
  await page.goto("/");
  const id = (name: string) => page.getByTestId(name);
  await expect(id("try-demo")).toBeVisible();
  const calls = await record(page);
  await id("try-demo").click();
  await row(page, "links").click();
  await id("run-command").click();
  await expect(id("command-sheet")).toContainText("Run this on Sample computer?");
  await expect(id("command-whole")).toHaveText("npm run publish");
  await expect(id("command-folder")).toHaveText("~/dev/website");
  await strip(page);
  await expect(id("command-accept")).toBeEnabled();
  await id("command-accept").click();
  await expect(id("command-sheet")).toHaveCount(0);
  await expect(id("stop-command")).toBeVisible();
  // Opened again as it runs, it shows what was printed once.
  await id("back").click();
  await row(page, "links").click();
  await expect(page.getByText(/The site is online, and I opened both links/)).toBeVisible();
  await expect(id("command")).toHaveCount(1);
  await expect(id("command-output")).toHaveText(/^\s*Building 24 pages\s+Sending 3 changed files\s+The site is online\.\s*$/);
  await expect(id("run-command")).toBeVisible();
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (folder) await page.screenshot({ scale: "css", path: `${folder}/${test.info().project.name}-demo-command.png` });
  expect(await calls.jsonValue()).toEqual([]);
  await id("leave-demo").click();
  await expect(id("welcome")).toBeVisible();
  await id("try-demo").click();
  await row(page, "links").click();
  await expect(id("run-command")).toBeVisible();
  await expect(id("command")).toHaveCount(0);
});

test("a paired phone has no demo entry", async ({ page }) => {
  await installFakePhone(page, { sessions: { inAccount: true, relay: { state: "connected" }, machines: [], sessions: [] } });
  await page.goto("/");
  await expect(page.getByTestId("sessions")).toBeVisible();
  await expect(page.getByTestId("try-demo")).toHaveCount(0);
  await expect(page.getByTestId("demo-strip")).toHaveCount(0);
});

test("an attachment and a link stay on the phone and Leave works in the image viewer", async ({ page }) => {
  await installFakePhone(page, { insets });
  await page.goto("/");
  await expect(page.getByTestId("welcome")).toBeVisible();
  const calls = await record(page);
  await page.getByTestId("try-demo").click();
  await row(page, "links").click();
  const picking = page.waitForEvent("filechooser");
  await page.getByTestId("attach").click();
  await (await picking).setFiles({
    name: "dot.png", mimeType: "image/png",
    buffer: Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64"),
  });
  await expect(page.getByTestId("composer-images")).toBeVisible();
  await page.getByTestId("composer-field").fill("[Website](https://example.invalid/)");
  await page.getByTestId("send").click();
  await page.getByRole("link", { name: "Website" }).click();
  await page.getByTestId("sent-image").click();
  await expect(page.getByTestId("picture-viewer")).toBeVisible();
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (folder) await page.screenshot({ scale: "css", path: `${folder}/${test.info().project.name}-image.png` });
  await strip(page);
  expect(await calls.jsonValue()).toEqual([]);
  await page.getByTestId("leave-demo").click();
  await expect(page.getByTestId("welcome")).toBeVisible();
  await page.getByTestId("try-demo").click();
  await row(page, "links").click();
  await expect(page.getByText(/Two links were broken/)).toBeVisible();
  await expect(page.getByTestId("sent-image")).toHaveCount(0);
  await expect(page.getByTestId("composer-field")).toHaveValue("");
});

test("short screen starts the list and Welcome at the top", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await installFakePhone(page, { insets: { ...insets, top: 24 } });
  await page.goto("/");
  const id = (name: string) => page.getByTestId(name);
  await expect(id("try-demo")).toBeVisible();
  await page.evaluate(() => document.fonts.ready);
  await expect(id("scan")).toBeInViewport({ ratio: 1 });
  await expect(id("type-code")).toBeInViewport({ ratio: 1 });
  const bottom = async () => {
    await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
    await expect.poll(() => page.evaluate(() => scrollY)).toBeGreaterThan(0);
  };
  await bottom();
  await id("try-demo").click();
  await expect(id("session-row")).toHaveCount(6);
  await expect.poll(() => page.evaluate(() => scrollY)).toBe(0);
  for (const name of ["settings-button", "view-button"]) {
    expect((await id(name).boundingBox())!.y).toBeGreaterThanOrEqual(64);
  }
  await id("settings-button").click();
  await expect(id("pair-own")).toBeVisible();
  await bottom();
  await id("leave-demo").click();
  await expect(id("welcome")).toBeVisible();
  await expect.poll(() => page.evaluate(() => scrollY)).toBe(0);
});

test("one tap after losing the lock over a session menu opens the sample", async ({ page }) => {
  await installFakePhone(page, { sessions: mockupList() });
  await page.goto("/");
  await row(page, "relay").click();
  await page.getByTestId("top-menu").click();
  await expect(page.getByTestId("session-menu")).toBeVisible();
  await tellGate(page, { state: "no-screen-lock", ask: false });
  await page.getByTestId("try-demo").click();
  await expect(row(page, "theme")).toBeVisible();
  await row(page, "theme").click();
  await expect(page.getByTestId("question-dock")).toBeVisible();
  await tellGate(page, { state: "locked", ask: true });
  await expect(row(page, "relay")).toBeVisible();
  await expect(page.getByTestId("demo-strip")).toHaveCount(0);
});

test("setting a lock ends an unpaired phone's lockless demo", async ({ page }) => {
  await installFakePhone(page, { gate: "no-screen-lock" });
  await page.goto("/");
  await page.getByTestId("try-demo").click();
  await expect(row(page, "theme")).toBeVisible();
  await tellGate(page, { state: "open", ask: false });
  await expect(page.getByTestId("welcome")).toBeVisible();
});

test("copy uses the device and a pending notification stays untouched", async ({ page }) => {
  await installFakePhone(page, { tapped: "pending" });
  await page.goto("/");
  await expect(page.getByTestId("welcome")).toBeVisible();
  const copied = await page.evaluateHandle(() => {
    const texts: string[] = [];
    window.__CHORD_PHONE_CORE__!.copyText = async text => { texts.push(text); };
    return texts;
  });
  const calls = await record(page);
  await page.getByTestId("try-demo").click();
  await row(page, "links").click();
  await expect(page.getByText(/Two links were broken/)).toBeVisible();
  expect(await calls.jsonValue()).toEqual([]);
  await page.getByTestId("copy-reply").click();
  expect(await copied.jsonValue()).toEqual([expect.stringContaining("Two links were broken")]);
  expect(await calls.jsonValue()).toEqual(["copyText"]);
});

test("typed lookup disables the demo until the answer arrives", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await page.getByTestId("type-code").click();
  const finish = await page.evaluateHandle(() => {
    let finish!: () => void;
    window.__CHORD_PHONE__!.pairCode = () => new Promise((_, reject) => {
      finish = () => reject(new Error("Expired"));
    });
    return () => finish();
  });
  await page.getByTestId("code-field").fill("HX4F9KQ2");
  await page.getByTestId("continue").click();
  await page.getByTestId("back").click();
  await expect(page.getByTestId("try-demo")).toBeDisabled();
  await finish.evaluate(done => done());
  await expect(page.getByTestId("try-demo")).toBeEnabled();
});
