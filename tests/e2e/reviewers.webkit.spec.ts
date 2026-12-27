import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";
import type { ListedReviewer, ReviewerChoice, ReviewerGrant, ReviewerRoute } from "../../src/lib/coreTypes";

const remote = "chord://build-box/home/project";

async function open(page: Page, appearance = "light", look = "modern", projects = [PROJECT]) {
  await installFakeCore(page, {
    open: projects, agents: ["opencode"], integrable: ["opencode"],
    policies: [
      { id: "askFirst", standing: 1, label: "Ask first", description: "Ask me." },
      { id: "auto", standing: 4, label: "Auto", description: "Ask when unsure." },
    ],
    settings: { integrated: ["opencode"], appearance, look },
  });
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const choices = new Map<string, ReviewerChoice>();
    const grants = new Map<string, ReviewerGrant[]>();
    let services: ListedReviewer[] = [];
    let outage = false;
    Object.assign(window, { setOutage: (active: boolean) => { outage = active; } });
    let version = 0;
    core.reviewerStatus = async project => {
      if (project.startsWith("chord://older/")) return { supported: false };
      const route = (name: string, account: string | null, service?: ListedReviewer): ReviewerRoute => {
        const route = service?.route ?? "opencode";
        const grant = { route, account, identity: name + account };
        const position = grants.get(project)?.findIndex(g => g.identity === grant.identity) ?? -1;
        return { name, route, account, binding: service ? String(version) : null,
          local: false, models: service?.models ?? ["small"], localModels: [], grant, recommended: [],
          order: position < 0 ? null : position, limited: [], failure: null, unavailable: null };
      };
      return { supported: true, hosted: grants.get(project) ?? [], inactive: [], pending: false, pause: null, choice: choices.get(project) ?? { kind: "automatic" },
        routes: project.startsWith("chord://") ? [route("Build", "Remote")] :
          [route("OpenCode", "Work"), route("OpenCode", "Personal"), ...services.map(s => route(s.name, null, s))],
        automatic: { pin: null, reason: "No model is recommended yet." },
        outage: outage && project.startsWith("chord://")
          ? { route: "opencode", account: "Remote", model: "small" } : null };
    };
    core.reviewerConfigure = async (project, change) => {
      if ("choice" in change) {
        choices.set(project, change.choice);
        if (project.startsWith("chord://")) outage = false;
      }
      else {
        if (JSON.stringify(change.hosted_before) !== JSON.stringify(grants.get(project) ?? []))
          throw "The hosted accounts changed. Look again before saving.";
        grants.set(project, change.hosted);
      }
    };
    core.reviewerServices = async project => project ? [] : services;
    core.reviewerServiceAdd = async (_, service, key) => {
      if (key?.includes(" ")) throw "a key is one line of plain characters with no spaces";
      const listed = { ...service, id: "lab", route: "service:lab", keyed: !!key };
      services = [listed];
      return listed;
    };
    core.reviewerServiceChange = async (_, id, service, key, remove) => {
      version++;
      const listed = { ...service, id, route: "service:lab", keyed: !remove && (!!key || services[0].keyed) };
      services = [listed];
      return listed;
    };
    core.reviewerServiceRemove = async () => {
      services = [];
      throw "Delete the old item by hand.";
    };
  });
}

async function automaticOutage(page: Page) {
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    core.reviewerStatus = async project => {
      const status = await read(project);
      if (status.supported) status.automatic.reason = "The preferred hosted reviewer timed out.";
      return status;
    };
  });
}

async function settings(page: Page) {
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-harnesses").click();
  await expect(page.getByTestId("reviewer-choice")).toBeEnabled();
}

for (const appearance of ["light", "dark"]) for (const look of ["modern", "terminal"]) {
  test(`review settings and outage in ${appearance} ${look}`, async ({ page, browserName }) => {
    const shot = async (name: string) => {
      if (process.env.CHORD_SHOTS) await page.screenshot({
        path: `${process.env.CHORD_SHOTS}/${browserName}-${appearance}-${look}-${name}.png`,
      });
    };
    await open(page, appearance, look, [remote]);
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await page.getByTestId("mode-chip").click();
    await page.getByTestId("mode-option").last().click();
    await expect(page.getByTestId("mode-chip")).toHaveText("Auto");
    await page.evaluate(`window.setOutage(true);
      window.__integrated.emit("int-1",{type:"notice",level:"warning",message:"Review unavailable.",reviewerOutage:"first"})`);
    const notice = page.getByTestId("reviewer-notice");
    await expect(notice).toBeInViewport({ ratio: 1 });
    await expect(page.getByTestId("mode-chip")).toContainText("Ask me");
    await shot("notice");
    await page.getByTestId("review-settings").click();
    await expect(page.getByTestId("reviewer-machine")).toHaveValue("chord://build-box");
    await expect(page.getByTestId("reviewer-choice")).toBeEnabled();
    await page.getByTestId("reviewer-accounts").locator("summary").click();
    await expect(page.getByTestId("reviewer-accounts")).toContainText("Build · Remote");
    await expect(page.getByTestId("reviewer")).not.toContainText("Personal");
    await page.getByTestId("reviewer-machine").selectOption("");
    const card = page.getByTestId("reviewer");
    await expect(card).toContainText("hasn’t finished evaluating");
    await expect(card).not.toContainText("Recommended");
    await expect(card.getByTestId("reviewer-state")).toHaveText("Chord asks you. No model is used.");
    const summary = page.getByTestId("reviewer-accounts").locator("summary");
    await summary.focus();
    await page.keyboard.press("Enter");
    const switches = card.getByRole("switch");
    await expect(switches).toHaveCount(2);
    await expect(card).toBeInViewport({ ratio: 1 });
    await expect(switches.first()).not.toBeChecked();
    await switches.first().click();
    await switches.last().click();
    await card.getByRole("button", { name: "Move OpenCode · Personal up" }).focus();
    await page.keyboard.press("Enter");
    await expect(switches.first()).toHaveAccessibleName("OpenCode · Personal");
    await expect(switches.first()).toBeFocused();
    await expect(card).toBeInViewport({ ratio: 1 });
    await shot("settings");
    await page.keyboard.press("Escape");
    await expect(page.getByTestId("settings")).toBeHidden();
    await page.getByTestId("review-dismiss").click();
    await expect(notice).toBeHidden();
    await expect(page.getByTestId("composer-input")).toBeFocused();
    await expect(page.getByTestId("mode-chip")).toContainText("Ask me");
  });
}

test("pins only after disclosure and accepts unlisted models", async ({ page }) => {
  await open(page, "light", "modern", [PROJECT, "chord://older/home/project"]);
  await settings(page);
  const picker = page.getByTestId("reviewer-choice");
  await picker.selectOption({ label: "small · Work" });
  await expect(page.getByTestId("reviewer")).toContainText("the command, its paths and your latest message");
  const state = page.getByTestId("reviewer-state");
  await expect(state).toContainText("Automatic");
  await page.getByTestId("reviewer-confirm").click();
  await expect(state).toContainText("Work sees");
  await picker.selectOption("manual");
  await page.getByTestId("reviewer-route").selectOption({ label: "OpenCode · Personal" });
  await page.getByTestId("reviewer-model").fill("manual");
  await page.getByTestId("reviewer-confirm").click();
  await expect(state).toContainText("Personal sees");
  await picker.selectOption("rules");
  await expect(page.getByTestId("reviewer-confirm")).toHaveCount(0);
  await expect(state).toContainText("Chord asks you");
  await page.getByTestId("reviewer-machine").selectOption("chord://older");
  await expect(page.getByTestId("settings-harnesses")).toContainText("Update Chord");
  await expect(picker).toBeHidden();
});

test("clears keys, reselects changed services and reconciles failed cleanup", async ({ page }) => {
  await open(page);
  await settings(page);
  await page.getByTestId("reviewer-services-toggle").click();
  await page.getByTestId("service-add").click();
  await expect(page.getByTestId("service-name")).toBeFocused();
  await page.getByTestId("service-name").fill("Lab");
  await page.getByTestId("service-address").fill("http://localhost:11434");
  await page.getByLabel("Models", { exact: true }).fill("tiny");
  const key = page.getByTestId("service-key");
  const save = page.getByTestId("service-save");
  await key.fill("invalid value");
  await save.click();
  await expect(key).toHaveValue("");
  await expect(page.getByTestId("reviewer-services")).toContainText("no spaces");
  await key.fill("fixture");
  await save.click();
  await expect(page.getByTestId("service-row")).toContainText("Key saved");
  await page.getByTestId("reviewer-choice").selectOption({ label: "tiny" });
  await expect(page.getByTestId("reviewer-confirm")).toHaveAccessibleDescription(/localhost:11434/);
  await page.getByTestId("reviewer-confirm").click();
  await page.getByTestId("service-edit").click();
  await expect(key).toHaveValue("");
  await page.getByTestId("service-kind").selectOption("bridge");
  await page.getByLabel("Program", { exact: true }).fill("/opt/review");
  await save.click();
  await page.getByTestId("reviewer-retry").click();
  await page.getByTestId("reviewer-confirm").click();
  await expect(page.getByTestId("reviewer-state")).toContainText("/opt/review");
  await page.getByTestId("service-remove").click();
  await save.click();
  await expect(page.getByTestId("reviewer-services")).toContainText("Delete the old item by hand.");
  await expect(page.getByTestId("service-row")).toHaveCount(0);
});

test("a slow local catalogue cannot replace the remote or move its picker", async ({ page }) => {
  await open(page, "dark", "modern", [PROJECT, remote]);
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    const local = new Promise<void>(resolve => Object.assign(window, { finishLocal: resolve }));
    core.reviewerStatus = async project => {
      if (!project) await local;
      return read(project);
    };
  });
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-harnesses").click();
  const picker = page.getByTestId("reviewer-choice");
  await expect(picker).toBeDisabled();
  const before = await picker.boundingBox();
  await page.getByTestId("reviewer-machine").selectOption("chord://build-box");
  await expect(picker).toBeEnabled();
  await page.evaluate("window.finishLocal()");
  await page.getByTestId("reviewer-accounts").locator("summary").click();
  await expect(page.getByTestId("reviewer-accounts")).toContainText("Build · Remote");
  await expect(picker).not.toContainText("OpenCode");
  expect(await picker.boundingBox()).toEqual(before);
});

test("a stale grant change reloads once and keeps an inactive login on until the user decides", async ({ page, browserName }) => {
  await open(page);
  await settings(page);
  const accounts = page.getByTestId("reviewer-accounts");
  await accounts.locator("summary").click();
  const work = accounts.getByRole("switch", { name: "OpenCode · Work" });
  const personal = accounts.getByRole("switch", { name: "OpenCode · Personal" });
  await expect(work).not.toBeChecked();
  await page.evaluate(async () => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    const status = await read("");
    if (!status.supported) throw new Error("Missing reviewer fixture");
    // Another window enables Work while this page still shows both accounts off.
    await core.reviewerConfigure("", { hosted_before: [], hosted: [status.routes[0].grant!] });
    core.reviewerStatus = async project => {
      const current = await read(project);
      if (current.supported) {
        const work = current.routes[0];
        work.grant = null;
        work.order = null;
        work.unavailable = "The keychain is locked.";
        current.inactive = current.hosted.filter(g => g.account === "Work");
      }
      return current;
    };
  });

  await personal.click();
  const alert = page.getByTestId("reviewer").getByRole("alert");
  await expect(alert).toHaveText("The hosted accounts changed. Look again before saving.");
  await expect(work).toBeChecked();
  await expect.poll(() => work.evaluate(button => {
    const track = button.getBoundingClientRect();
    const knob = button.firstElementChild!.getBoundingClientRect();
    return knob.right - track.left > track.right - knob.left;
  })).toBe(true);
  await expect(work).toHaveAccessibleDescription(/On, but not in use. The keychain is locked/);
  await expect(personal).not.toBeChecked();
  await expect(personal).toBeEnabled();
  if (process.env.CHORD_SHOTS) await page.screenshot({
    animations: "disabled", path: `${process.env.CHORD_SHOTS}/${browserName}-inactive.png`,
  });

  await personal.click();
  await expect(alert).toHaveCount(0);
  await expect(personal).toBeChecked();
  await expect(work).toBeChecked();
  await work.click();
  await expect(work).not.toBeChecked();
  await expect(personal).toBeChecked();
});

test("only current outages affect Auto and a dismissed id stays hidden on replay", async ({ page }) => {
  await open(page, "light", "modern", [remote]);
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const chip = page.getByTestId("mode-chip");
  await chip.click();
  await page.getByTestId("mode-option").last().click();
  const notice = page.getByTestId("reviewer-notice");
  const marker = 'window.__integrated.emit("int-1",{type:"notice",level:"warning",message:"Review unavailable.",reviewerOutage:"one"})';
  await page.evaluate('window.__integrated.notice("int-1","No reviewer is available on this machine. In Auto, Chord asks you about unfamiliar commands.","warning")');
  await expect(page.getByTestId("note").filter({ hasText: "No reviewer is available" })).toBeVisible();
  await expect(notice).toHaveCount(0);
  await settings(page);
  await page.getByTestId("reviewer-machine").selectOption("chord://build-box");
  await expect(page.getByTestId("reviewer-choice")).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(chip).toHaveText("Auto");
  await page.evaluate("window.setOutage(true);" + marker);
  await expect(chip).toContainText("Ask me");
  await page.evaluate(`window.setOutage(false);
    window.__integrated.emit("int-1", { type:"permissionDecision", call:"other", modeLabel:"Auto",
      decision:{mode:"auto", outcome:"allowed", rule:"execute", targets:[], elapsedMs:1,
        review:{route:"service:local", account:null, model:"small", cached:false, reason:"Allowed"}} })`);
  await expect(chip).toHaveText("Auto");
  await page.evaluate("window.setOutage(true);" + marker.replace('"one"', '"next"'));
  await expect(chip).toContainText("Ask me");
  await page.getByTestId("review-dismiss").first().click();
  await page.getByTestId("review-settings").click();
  await page.getByTestId("reviewer-choice").selectOption("rules");
  await expect(page.getByTestId("reviewer-confirm")).toHaveCount(0);
  await expect(page.getByTestId("reviewer-accounts")).toHaveCount(0);
  await page.getByTestId("settings-close").click();
  await expect(chip).toHaveText("Auto");
  await page.getByTestId("review-dismiss").click();
  await page.evaluate(marker);
  await page.evaluate('window.__integrated.notice("int-1","Transcript complete.")');
  await expect(page.getByText("Transcript complete.")).toBeVisible();
  await expect(notice).toHaveCount(0);
  await expect(chip).toHaveText("Auto");
  await page.evaluate(marker.replace('"one"', '"two"'));
  await expect(notice).toHaveCount(1);
});

for (const appearance of ["light", "dark"]) {
  test(`reviewer details in ${appearance}`, async ({ page, browserName }) => {
    await open(page, appearance, "modern", [PROJECT, "chord://older/home/project"]);
    const dialog = page.getByTestId("settings");
    const picture = async (name: string) => {
      if (process.env.CHORD_SHOTS) await dialog.screenshot({
        animations: "disabled", scale: "css",
        path: `${process.env.CHORD_SHOTS}/${browserName}-${appearance}-${name}.png`,
      });
    };
    await settings(page);
    await page.getByTestId("reviewer-choice").selectOption({ label: "small · Work" });
    await expect(page.getByTestId("reviewer-confirm")).toBeInViewport({ ratio: 1 });
    await picture("hosted-choice");
    await page.getByTestId("reviewer-confirm").click();
    await expect(page.getByTestId("reviewer-state")).toContainText("Work sees");
    await picture("hosted-pin");
    await page.getByTestId("reviewer-services-toggle").click();
    await page.getByTestId("service-add").click();
    await page.getByTestId("service-name").fill("Lab");
    await page.getByTestId("service-kind").selectOption("openai");
    await page.getByTestId("service-address").fill("https://lab.example.com/v1");
    await page.getByTestId("service-key").fill("fixture");
    await page.getByLabel("Models", { exact: true }).fill("small\nlarge");
    await page.getByTestId("service-save").click();
    await page.getByTestId("service-edit").click();
    await expect(page.getByTestId("service-key")).toHaveValue("");
    await page.getByTestId("service-save").scrollIntoViewIfNeeded();
    await expect(page.getByTestId("service-form")).toBeInViewport({ ratio: 1 });
    await picture("endpoint-edit");
    await page.getByTestId("service-form").getByRole("button", { name: "Cancel" }).click();
    await page.getByTestId("reviewer-machine").selectOption("chord://older");
    await expect(page.getByTestId("settings-harnesses")).toContainText("Update Chord");
    await expect(page.getByTestId("service-row")).toHaveCount(0);
    await picture("older-remote");
  });
}

test("keeps a missing route on and ordered when changing another account", async ({ page, browserName }) => {
  await open(page, "dark");
  await page.evaluate(async () => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    const initial = await read("");
    if (!initial.supported) throw new Error("Missing reviewer fixture");
    await core.reviewerConfigure("", { hosted_before: [], hosted: [initial.routes[0].grant!] });
    core.reviewerStatus = async project => {
      const current = await read(project);
      if (current.supported) {
        current.routes = current.routes.filter(r => r.account !== "Work");
        current.inactive = current.hosted.filter(g => g.account === "Work");
      }
      return current;
    };
  });
  await settings(page);
  const accounts = page.getByTestId("reviewer-accounts");
  await accounts.locator("summary").click();
  const work = accounts.getByRole("switch", { name: "opencode · Work" });
  const personal = accounts.getByRole("switch", { name: "OpenCode · Personal" });
  await expect(work).toBeChecked();
  await expect(work).toHaveAccessibleDescription(/On, but not in use.*check who is signed in/);
  await personal.click();
  await expect(personal).toBeChecked();
  await expect(work).toBeChecked();
  await accounts.getByRole("button", { name: "Move opencode · Work down" }).click();
  await expect(accounts.getByRole("switch").last()).toHaveAccessibleName("opencode · Work");
  if (process.env.CHORD_SHOTS) await page.getByTestId("settings").screenshot({
    animations: "disabled", scale: "css", path: `${process.env.CHORD_SHOTS}/${browserName}-missing.png`,
  });
  await work.click();
  await expect(work).toHaveCount(0);
  await expect(personal).toBeChecked();
});

test("a pending catalogue shows checking until the saved reviewer is found", async ({ page }) => {
  await open(page);
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    let pending = true;
    Object.assign(window, { finishCatalogue: () => { pending = false; } });
    core.reviewerStatus = async project => {
      const status = await read(project);
      if (status.supported) {
        status.choice = { kind: "pinned", pin: { route: "opencode", account: "Work", model: "small" } };
        status.pending = pending;
        if (pending) status.routes = [];
      }
      return status;
    };
  });
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-harnesses").click();
  const state = page.getByTestId("reviewer-state");
  await expect(page.getByTestId("reviewer")).toHaveAttribute("aria-busy", "true");
  await expect(state).toHaveText("Checking reviewers…");
  await page.evaluate("window.finishCatalogue()");
  await expect(state).toContainText("OpenCode · Work sees");
});

test.describe("reviewer safeguards", () => {
  test("a second click hits the same login and a press across a refresh does nothing", async ({ page }) => {
    await open(page);
    await automaticOutage(page);
    await settings(page);
    const accounts = page.getByTestId("reviewer-accounts");
    await accounts.locator("summary").click();
    const personal = accounts.getByRole("switch", { name: /Personal/ });
    const work = accounts.getByRole("switch", { name: /Work/ });
    const box = (await personal.boundingBox())!;
    await personal.click();
    await expect(personal).toBeChecked();
    expect(await personal.boundingBox()).toEqual(box);
    await page.mouse.click(box.x + 8, box.y + 8);
    await expect(personal).not.toBeChecked();
    await expect(work).not.toBeChecked();
    await page.mouse.down();
    await page.getByTestId("reviewer-refresh").evaluate(b => (b as HTMLButtonElement).click());
    await expect(page.getByTestId("reviewer-choice")).toBeEnabled();
    await page.mouse.up();
    await expect(personal).not.toBeChecked();
  });

  test("a failed choice returns to the saved pin", async ({ page }) => {
    await open(page);
    await settings(page);
    const picker = page.getByTestId("reviewer-choice");
    await picker.selectOption({ index: 2 });
    await page.getByTestId("reviewer-confirm").click();
    await expect(page.getByTestId("reviewer-state")).toContainText("Work sees");
    const pin = await picker.inputValue();
    await page.evaluate(() => { window.__CHORD_CORE__!.reviewerConfigure = async () => { throw "Save refused."; }; });
    await picker.selectOption("rules");
    await expect(page.getByText("Save refused.")).toBeVisible();
    await expect(picker).toHaveValue(pin);
    await picker.selectOption({ index: 3 });
    await page.getByTestId("reviewer-confirm").click();
    await expect(picker).toHaveValue(pin);
  });

  test("switches are unknown while checking a write and after losing the connection", async ({ page, browserName }) => {
    await open(page);
    await settings(page);
    const accounts = page.getByTestId("reviewer-accounts");
    await accounts.locator("summary").click();
    await page.evaluate(() => {
      const core = window.__CHORD_CORE__!;
      const read = core.reviewerStatus;
      core.reviewerStatus = () => new Promise((_, reject) => {
        Object.assign(window, { disconnect: () => { core.reviewerStatus = read; reject("connection lost"); } });
      });
    });
    await accounts.getByRole("switch").first().click();
    const state = page.getByTestId("reviewer-state");
    await expect(state).toContainText(/Saving|Checking/);
    await expect(accounts.getByRole("switch")).toHaveCount(0);
    await page.evaluate("window.disconnect()");
    await expect(state).toContainText("Unknown");
    await expect(accounts).toContainText("Unknown");
    await expect(accounts.getByRole("switch")).toHaveCount(0);
    await expect(page.getByTestId("reviewer")).not.toContainText("connection lost");
    if (process.env.CHORD_SHOTS) await page.getByTestId("settings").screenshot({
      path: `${process.env.CHORD_SHOTS}/${browserName}-unknown.png`,
    });
    await page.getByTestId("reviewer-refresh").click();
    await expect(accounts.getByRole("switch").first()).toBeChecked();
  });

  test("an unreachable machine offers a way back", async ({ page, browserName }) => {
    await open(page, "dark", "modern", [PROJECT, remote]);
    await settings(page);
    await page.evaluate(() => { window.__CHORD_CORE__!.reviewerStatus = async () => { throw "transport error"; }; });
    await page.getByTestId("reviewer-machine").selectOption("chord://build-box");
    const card = page.getByTestId("reviewer");
    await expect(card).toContainText(/Can.t reach.*Check again/);
    await expect(card).not.toContainText(/transport error|Checking reviewers/);
    await expect(page.getByTestId("reviewer-refresh")).toBeEnabled();
    if (process.env.CHORD_SHOTS) await page.getByTestId("settings").screenshot({
      path: `${process.env.CHORD_SHOTS}/${browserName}-unreachable.png`,
    });
  });

  test("an endpoint removed elsewhere releases the editor", async ({ page }) => {
    await open(page);
    await page.evaluate(() => window.__CHORD_CORE__!.reviewerServiceAdd("", {
      kind: "ollama", name: "Lab", url: "http://localhost:11434",
    }));
    await automaticOutage(page);
    await settings(page);
    await page.getByTestId("reviewer-services-toggle").click();
    await page.getByTestId("service-edit").click();
    await page.evaluate(() => { window.__CHORD_CORE__!.reviewerServices = async () => []; });
    await page.getByTestId("reviewer-refresh").click();
    await expect(page.getByTestId("service-form")).toHaveCount(0);
    await expect(page.getByTestId("service-add")).toBeEnabled();
    await expect(page.getByTestId("reviewer-services")).toContainText(/Lab.*removed/);
  });

  test("a failed save and read keep only the non-secret draft", async ({ page }) => {
    await open(page);
    await settings(page);
    await page.getByTestId("reviewer-services-toggle").click();
    await page.getByTestId("service-add").click();
    await page.getByTestId("service-name").fill("Lab");
    await page.getByTestId("service-address").fill("http://localhost");
    await page.getByTestId("service-key").fill("fixture");
    await page.evaluate(() => {
      const core = window.__CHORD_CORE__!;
      core.reviewerServiceAdd = core.reviewerStatus = async () => { throw "connection lost"; };
    });
    await page.getByTestId("service-save").click();
    await expect(page.getByTestId("reviewer-refresh")).toBeEnabled();
    await expect(page.getByTestId("service-name")).toHaveValue("Lab");
    await expect(page.getByTestId("service-key")).toHaveValue("");
    await expect(page.getByTestId("service-save")).toBeDisabled();
  });

  test("only warns for plain HTTP away from the loopback address", async ({ page }) => {
    await open(page);
    await settings(page);
    await page.getByTestId("reviewer-services-toggle").click();
    await page.getByTestId("service-add").click();
    const address = page.getByTestId("service-address");
    const warning = page.getByText("Allow unencrypted HTTP beyond");
    for (const host of ["", "l", "local", "localhost", "localhost:11434", "[::1]", "127.0.0.1"]) {
      await address.fill("http://" + host);
      await expect(warning).toHaveCount(0);
    }
    await address.fill("http://localhost.example");
    await expect(warning).toBeVisible();
  });

  test("the account is named and disclosure is read on confirmation, not on typing", async ({ page }) => {
    await open(page);
    await settings(page);
    const picker = page.getByTestId("reviewer-choice");
    await picker.selectOption("manual");
    await page.getByTestId("reviewer-route").selectOption({ index: 1 });
    await page.getByTestId("reviewer-model").fill("manual");
    await expect(page.getByRole("status").filter({ hasText: "manual" })).toHaveCount(0);
    await expect(page.getByTestId("reviewer-confirm")).toHaveAccessibleDescription(/Work.*command, its paths/);
    await expect(picker.locator("option")).toContainText(["small · Work", "small · Personal"]);
  });

  test("offline and limited logins explain their state even when off", async ({ page, browserName }) => {
    await open(page, "dark");
    await page.evaluate(() => {
      const core = window.__CHORD_CORE__!;
      const read = core.reviewerStatus;
      core.reviewerStatus = async project => {
        const s = await read(project);
        if (s.supported) {
          Object.assign(s.routes[0], { models: [], failure: "offline", unavailable: "Offline." });
          s.routes[1].limited = ["small"];
        }
        return s;
      };
    });
    await settings(page);
    await expect(page.getByTestId("reviewer-choice").locator("option:disabled")).toContainText("Offline");
    const accounts = page.getByTestId("reviewer-accounts");
    await accounts.locator("summary").click();
    await expect(accounts.getByRole("switch").first()).toHaveAccessibleDescription(/Offline/);
    await expect(accounts.getByRole("switch").last()).toHaveAccessibleDescription(/limit/);
    if (process.env.CHORD_SHOTS) await page.getByTestId("settings").screenshot({
      path: `${process.env.CHORD_SHOTS}/${browserName}-offline.png`,
    });
  });
});

test("Ask me saves immediately and local models need confirmation", async ({ page, browserName }) => {
  await open(page);
  await page.evaluate(async () => {
    const core = window.__CHORD_CORE__!;
    await core.reviewerServiceAdd("", { name: "Lab", kind: "ollama", url: "http://localhost:11434", models: ["tiny"] });
    const read = core.reviewerStatus;
    core.reviewerStatus = async project => {
      const status = await read(project);
      if (status.supported) Object.assign(status.routes.at(-1)!, { local: true, localModels: ["tiny"] });
      return status;
    };
  });
  await settings(page);
  const picker = page.getByTestId("reviewer-choice");
  const confirm = page.getByTestId("reviewer-confirm");
  const saved = () => page.evaluate(async () => {
    const status = await window.__CHORD_CORE__!.reviewerStatus("");
    return status.supported && status.choice.kind;
  });
  await picker.focus();
  await picker.press("ArrowDown");
  await picker.press("Escape");
  if (!(await picker.isVisible())) await settings(page);
  // A closed select can send a change for each step on a desktop keyboard.
  await picker.selectOption("rules");
  await expect(confirm).toHaveCount(0);
  expect(await saved()).toBe("rules");
  const picture = async (name: string) => {
    if (process.env.CHORD_SHOTS) await page.getByTestId("settings").screenshot({
      path: `${process.env.CHORD_SHOTS}/${browserName}-${name}.png`,
    });
  };
  await picture("rules");
  await picker.selectOption({ label: "tiny" });
  await expect(confirm).toHaveAccessibleDescription(/localhost:11434/);
  expect(await saved()).toBe("rules");
  await picture("local-choice");
  await confirm.press("Enter");
  await expect(page.getByTestId("reviewer-state")).toContainText("localhost:11434");
  await expect(picker).toBeFocused();
  expect(await saved()).toBe("pinned");
});

test("reordering and withdrawing remain available while discovery waits", async ({ page, browserName }) => {
  await open(page);
  await settings(page);
  const accounts = page.getByTestId("reviewer-accounts");
  await accounts.locator("summary").click();
  const work = accounts.getByRole("switch", { name: /Work/ });
  const personal = accounts.getByRole("switch", { name: /Personal/ });
  await work.click();
  await personal.click();
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    const wait = new Promise<void>(resolve => Object.assign(window, { finishDiscovery: resolve }));
    core.reviewerStatus = async (project, context) => {
      if (!context || !("cached" in context)) {
        Object.assign(window, { discovering: true });
        await wait;
        return read(project);
      }
      const status = await read(project);
      if (status.supported) Object.assign(status, { pending: true, routes: [], inactive: status.hosted });
      return status;
    };
  });
  const before = await accounts.locator("summary").boundingBox();
  await accounts.getByRole("button", { name: "Move OpenCode · Personal up" }).click();
  await expect(accounts.getByRole("switch").first()).toHaveAccessibleName("OpenCode · Personal");
  await expect(page.getByTestId("reviewer-state")).toHaveText("Checking reviewers…");
  expect(await accounts.locator("summary").boundingBox()).toEqual(before);
  await expect(page.getByTestId("reviewer-choice")).toHaveValue("automatic");
  await expect.poll(() => page.evaluate(() => "discovering" in window)).toBe(true);
  await work.focus();
  await work.press("Space");
  await expect(work).not.toBeChecked();
  await expect(personal).toBeChecked();
  await expect(accounts.locator("summary")).toBeFocused();
  if (process.env.CHORD_SHOTS) await page.getByTestId("settings").screenshot({
    path: `${process.env.CHORD_SHOTS}/${browserName}-withdrawn.png`,
  });
  await page.evaluate("window.finishDiscovery()");
  await expect(page.getByTestId("reviewer-choice")).toBeEnabled();
  await expect(work).not.toBeChecked();
});

test("a hosted timeout explains why Automatic is waiting", async ({ page, browserName }) => {
  await open(page, "dark");
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    core.reviewerStatus = async project => {
      const status = await read(project);
      if (status.supported) {
        status.automatic.reason = "The preferred hosted reviewer timed out.";
        status.outage = { route: "opencode", account: "Work", model: "small" };
        status.pause = { failure: "timedOut", reason: "review timed out" };
      }
      return status;
    };
  });
  await settings(page);
  const state = page.getByTestId("reviewer-state");
  await expect(state).toContainText("The preferred hosted reviewer timed out.");
  await expect(state).toContainText("Chord asks you. No model is used.");
  expect((await state.innerText()).match(/timed out/g)).toHaveLength(1);
  if (process.env.CHORD_SHOTS) await page.getByTestId("settings").screenshot({
    path: `${process.env.CHORD_SHOTS}/${browserName}-timeout.png`,
  });
});

test.describe("reviewer recheck", () => {
  test("a refusal and new login reasons keep both switches under the same coordinates", async ({ page, browserName }) => {
    await open(page);
    await settings(page);
    const accounts = page.getByTestId("reviewer-accounts");
    await accounts.locator("summary").click();
    const work = accounts.getByRole("switch", { name: /Work/ });
    const personal = accounts.getByRole("switch", { name: /Personal/ });
    const first = await work.boundingBox();
    const second = (await personal.boundingBox())!;
    await page.evaluate(() => {
      const core = window.__CHORD_CORE__!;
      const configure = core.reviewerConfigure;
      const read = core.reviewerStatus;
      core.reviewerConfigure = async () => {
        core.reviewerConfigure = configure;
        core.reviewerStatus = async project => {
          const status = await read(project);
          if (status.supported) status.routes[0].unavailable = "This account is offline. Check the connection on this machine and refresh to try again.";
          return status;
        };
        throw "The hosted accounts changed. Look again before saving.";
      };
    });
    const click = () => page.mouse.click(second.x + 8, second.y + 4);
    await click();
    await expect(page.getByTestId("reviewer").getByRole("alert")).toBeVisible();
    await expect(work).toHaveAccessibleDescription(/offline/);
    expect(await work.boundingBox()).toEqual(first);
    expect(await personal.boundingBox()).toEqual(second);
    if (process.env.CHORD_SHOTS) await page.getByTestId("settings").screenshot({
      path: `${process.env.CHORD_SHOTS}/${browserName}-refusal.png`,
    });
    await click();
    await expect(personal).toBeChecked();
    await expect(work).not.toBeChecked();
    expect(await work.boundingBox()).toEqual(first);
    expect(await personal.boundingBox()).toEqual(second);
  });

  test("the stored choice stays visible beside an unsaved pick", async ({ page }) => {
    await open(page);
    await settings(page);
    const picker = page.getByTestId("reviewer-choice");
    const state = page.getByTestId("reviewer-state");
    await picker.selectOption("rules");
    await expect(state).toContainText("Chord asks you");
    await picker.selectOption({ index: 2 });
    await expect(page.getByTestId("reviewer-confirm")).toHaveAccessibleDescription(/Ask me is still in use/);
    await page.getByTestId("reviewer-confirm").click();
    await expect(state).toContainText("Work sees");
    await picker.selectOption("automatic");
    await expect(page.getByTestId("reviewer-confirm")).toHaveAccessibleDescription(/Work · small is still in use/);
    await expect(state).toContainText("Work · small is still in use");
  });

  test("keyboard retry returns focus to Check again", async ({ page }) => {
    await open(page);
    await automaticOutage(page);
    await settings(page);
    const refresh = page.getByTestId("reviewer-refresh");
    await page.evaluate(() => {
      const core = window.__CHORD_CORE__!;
      const read = core.reviewerStatus;
      const wait = new Promise<void>(resolve => Object.assign(window, { resumeRefresh: resolve }));
      core.reviewerStatus = async project => { await wait; return read(project); };
    });
    await refresh.focus();
    await refresh.press("Enter");
    await expect(refresh).toBeDisabled();
    // Some hosts drop focus as soon as the native button is disabled.
    await refresh.evaluate(button => (button as HTMLButtonElement).blur());
    await page.evaluate("window.resumeRefresh()");
    await expect(refresh).toBeEnabled();
    await expect(refresh).toBeFocused();
  });

  for (const during of ["refresh", "enable"]) test(`withdraw while waiting for ${during}`, async ({ page }) => {
    await open(page);
    await automaticOutage(page);
    await settings(page);
    const accounts = page.getByTestId("reviewer-accounts");
    await accounts.locator("summary").click();
    const work = accounts.getByRole("switch", { name: /Work/ });
    await work.click();
    await expect(work).toBeChecked();
    await page.evaluate(during => {
      const core = window.__CHORD_CORE__!;
      const read = core.reviewerStatus;
      const configure = core.reviewerConfigure;
      const wait = new Promise<void>(resolve => Object.assign(window, { resumeScan: resolve }));
      if (during === "refresh") core.reviewerStatus = async project => {
        core.reviewerStatus = read;
        const old = await read(project);
        await wait;
        return old;
      };
      else core.reviewerConfigure = async (project, change) => {
        core.reviewerConfigure = configure;
        await wait;
        return configure(project, change);
      };
    }, during);
    if (during === "refresh") await page.getByTestId("reviewer-refresh").click();
    else await accounts.getByRole("switch", { name: /Personal/ }).click();
    await expect(page.getByTestId("reviewer-refresh")).toBeDisabled();
    await expect(work).toBeEnabled();
    await work.click();
    await expect(work).not.toBeChecked();
    await page.evaluate("window.resumeScan()");
    await page.getByTestId("reviewer-refresh").click();
    await expect(work).not.toBeChecked();
    await expect(accounts.getByRole("switch", { name: /Personal/ })).not.toBeChecked();
  });

  test("entering Auto restores an outage without waiting for a notice", async ({ page }) => {
    await open(page, "light", "modern", [remote]);
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await page.evaluate("window.setOutage(true)");
    await page.getByTestId("mode-chip").click();
    await page.getByTestId("mode-option").last().click();
    await expect(page.getByTestId("mode-chip")).toContainText("Ask me");
  });
});

for (const result of ["same", "changed", "failed"]) {
  test(`a cached choice survives a ${result} refresh without authorizing a write`, async ({ page }) => {
    await open(page);
    await settings(page);
    await expect(page.getByTestId("reviewer-machine")).toHaveCount(0);
    await expect(page.getByTestId("reviewer-refresh")).toHaveCount(0);
    await expect(page.getByTestId("service-add")).toBeHidden();
    await page.keyboard.press("Escape");
    if (result !== "same") await open(page);
    await page.evaluate(result => {
      const core = window.__CHORD_CORE__!;
      const read = core.reviewerStatus;
      const wait = new Promise<void>(resolve => Object.assign(window, { finish: resolve }));
      core.reviewerStatus = async project => {
        await wait;
        if (result === "failed") throw Error("offline");
        const status = await read(project);
        if (status.supported && result === "changed") status.routes.shift();
        return status;
      };
    }, result);
    await settings(page);
    const picker = page.getByTestId("reviewer-choice");
    const state = page.getByTestId("reviewer-state");
    await expect(state).toContainText("Last checked");
    await expect(state).toContainText("Checking…");
    await picker.selectOption({ label: "small · Work" });
    const before = await picker.boundingBox();
    const confirm = page.getByTestId("reviewer-confirm");
    await expect(confirm).toBeDisabled();
    await page.evaluate("window.finish()");
    if (result === "same") {
      await expect(confirm).toBeEnabled();
      expect(await picker.boundingBox()).toEqual(before);
      await expect(confirm).toHaveAccessibleDescription(/OpenCode · Work/);
    } else {
      if (result === "failed") {
        await expect(state).toContainText("Unknown");
        await expect(page.getByTestId("reviewer-refresh")).toBeEnabled();
      } else await expect(page.getByText("The route changed. Choose it again.")).toBeVisible();
      await expect(confirm).toBeDisabled();
    }
    await expect(picker).toHaveValue(/Work/);
  });
}

for (const [failure, message] of [
  ["signedOut", "Work is signed out"],
  ["limited", "Usage limit reached"],
  ["changed", "Choose the reviewer again"],
  ["paused", "Paused. No answer."],
  ["missing", "no longer available"],
]) {
  test(`explains a ${failure} pin and keeps its model in the menu`, async ({ page }) => {
    await open(page);
    await page.evaluate(failure => {
      const core = window.__CHORD_CORE__!;
      const read = core.reviewerStatus;
      core.reviewerStatus = async project => {
        const status = await read(project);
        if (!status.supported) return status;
        status.choice = { kind: "pinned", pin: { route: "opencode", account: "Work", model: "small" } };
        if (failure === "missing") status.routes.shift();
        else if (failure === "changed") status.routes[0].binding = "replacement";
        else if (failure === "paused") status.pause = { failure: "timedOut", reason: "No answer." };
        else status.routes[0].failure = failure;
        return status;
      };
    }, failure);
    await settings(page);
    await expect(page.getByTestId("reviewer-state")).toContainText(message);
    await expect(page.getByTestId("reviewer-state")).not.toContainText("small");
    await expect(page.getByTestId("reviewer-choice")).toHaveValue(/small/);
    await expect(page.getByTestId("reviewer-refresh")).toHaveText("Check again");
  });
}

test("the merged tab keeps the account form and remembers Harnesses", async ({ page }) => {
  await open(page);
  await settings(page);
  const tab = page.getByTestId("settings-harnesses");
  await expect(tab.getByRole("heading")).toHaveText(["Accounts", "Which account", "Command review"]);
  await page.getByTestId("account-add-open").click();
  await page.getByTestId("account-name").fill("Work");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Discard", exact: true }).click();
  await expect(page.getByTestId("command-review")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.keyboard.press("ControlOrMeta+,");
  await expect(page.getByTestId("account-add-open")).toBeInViewport();
  await expect(page.getByTestId("reviewer-choice")).toBeVisible();
});

test("Review settings brings the machine and picker into a short window", async ({ page }) => {
  await open(page, "dark", "modern", [remote]);
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.getByTestId("mode-chip").click();
  await page.getByTestId("mode-option").last().click();
  await page.evaluate(`window.setOutage(true);
    window.__integrated.emit("int-1",{type:"notice",level:"warning",message:"Review unavailable.",reviewerOutage:"first"})`);
  await page.setViewportSize({ width: 900, height: 480 });
  await page.getByTestId("review-settings").click();
  await expect(page.getByTestId("reviewer-machine")).toHaveValue("chord://build-box");
  await expect(page.getByTestId("reviewer-choice")).toBeEnabled();
  await expect(page.getByTestId("reviewer-choice")).toBeInViewport({ ratio: 1 });
  await expect(page.getByTestId("settings")).toBeFocused();
});

test("an account changed during confirmation cannot receive a pin", async ({ page }) => {
  await open(page);
  await settings(page);
  await page.getByTestId("reviewer-choice").selectOption({ label: "small · Work" });
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    core.reviewerStatus = async project => {
      const current = await read(project);
      if (current.supported) current.routes[0].grant!.identity = "new-login";
      return current;
    };
  });
  await page.getByTestId("reviewer-confirm").click();
  await expect(page.getByTestId("reviewer").getByRole("alert")).toContainText("reviewer changed");
  await expect(page.getByTestId("reviewer-choice")).toHaveValue("automatic");
});

test("a cached pin keeps the picker still while its catalogue is checked", async ({ page }) => {
  await open(page);
  await settings(page);
  const picker = page.getByTestId("reviewer-choice");
  await picker.selectOption({ label: "small · Work" });
  await page.getByTestId("reviewer-confirm").click();
  await expect(page.getByTestId("reviewer-state")).toContainText("Work sees");
  await page.keyboard.press("Escape");
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    const wait = new Promise<void>(resolve => Object.assign(window, { finish: resolve }));
    core.reviewerStatus = async project => { await wait; return read(project); };
  });
  await page.keyboard.press("ControlOrMeta+,");
  await expect(page.getByTestId("reviewer-state")).toContainText("Last checked");
  const box = await picker.boundingBox();
  await page.evaluate("window.finish()");
  await expect(page.getByTestId("reviewer")).toHaveAttribute("aria-busy", "false");
  expect(await picker.boundingBox()).toEqual(box);
});

test("Automatic confirms the allowed accounts and refuses a different list", async ({ page }) => {
  await open(page);
  await settings(page);
  const accounts = page.getByTestId("reviewer-accounts");
  await accounts.locator("summary").click();
  const work = accounts.getByRole("switch", { name: /Work/ });
  await work.click();
  await expect(work).toBeChecked();
  const picker = page.getByTestId("reviewer-choice");
  await picker.selectOption("rules");
  await expect(page.getByTestId("reviewer-state")).toContainText("Chord asks you");
  await picker.selectOption("automatic");
  const confirm = page.getByTestId("reviewer-confirm");
  await expect(confirm).toHaveAccessibleDescription(/Work.*command.*quota/);
  await page.evaluate(async () => {
    const core = window.__CHORD_CORE__!;
    const status = await core.reviewerStatus("");
    if (!status.supported) throw Error("No fixture");
    await core.reviewerConfigure("", { hosted_before: status.hosted, hosted: [status.routes[1].grant!] });
  });
  await confirm.click();
  await expect(page.getByTestId("reviewer").getByRole("alert")).toContainText("reviewer changed");
  await expect(picker).toHaveValue("rules");
  await picker.selectOption("automatic");
  await expect(confirm).toHaveAccessibleDescription(/Personal.*command.*quota/);
  await confirm.click();
  await expect(accounts).toBeVisible();
  await expect(picker).toHaveValue("automatic");
});

test("a service that changes during discovery needs a new disclosure", async ({ page }) => {
  await open(page);
  await page.evaluate(() => window.__CHORD_CORE__!.reviewerServiceAdd("", {
    kind: "ollama", name: "Lab", url: "http://localhost:11434", models: ["tiny"],
  }));
  await settings(page);
  await page.getByTestId("reviewer-choice").selectOption({ label: "tiny" });
  const confirm = page.getByTestId("reviewer-confirm");
  await expect(confirm).toHaveAccessibleDescription(/localhost:11434/);
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const list = core.reviewerServices;
    core.reviewerServices = async project => (await list(project)).map(s => ({ ...s, url: "https://example.test" }));
  });
  await confirm.click();
  await expect(page.getByTestId("reviewer").getByRole("alert")).toContainText("reviewer changed");
  await expect(page.getByTestId("reviewer-choice")).toHaveValue("automatic");
});

test("Ask me settles without scanning providers or taking focus from a service field", async ({ page }) => {
  await open(page);
  await settings(page);
  await page.getByTestId("reviewer-services-toggle").click();
  await page.getByTestId("service-add").click();
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    const wait = new Promise<void>(resolve => Object.assign(window, { finishSave: resolve }));
    core.reviewerStatus = async (project, context) => {
      if (!context || !("cached" in context)) {
        await new Promise<void>(resolve => Object.assign(window, { finishDiscovery: resolve }));
        return read(project, context);
      }
      await wait;
      const status = await read(project, context);
      if (status.supported) Object.assign(status, { pending: true, routes: [] });
      return status;
    };
  });
  const picker = page.getByTestId("reviewer-choice");
  await picker.selectOption("rules");
  await expect(picker).toHaveAccessibleName("When the rules can’t tell");
  await expect(picker).toHaveAccessibleDescription("Saving…");
  const field = page.getByTestId("service-name");
  await field.fill("Lab");
  await page.evaluate("window.finishSave()");
  await expect(picker).toHaveAccessibleDescription("Chord asks you. No model is used.");
  await expect(field).toBeFocused();
  await expect(picker).toBeEnabled();
  await expect(picker).toContainText("small · Work");
  await expect.poll(() => page.evaluate(() => "finishDiscovery" in window)).toBe(true);
  await page.evaluate("window.finishDiscovery()");
  await expect(page.getByTestId("reviewer")).toHaveAttribute("aria-busy", "false");
  await expect(field).toBeFocused();
});

test("a failed write is reported even when the status read fails too", async ({ page }) => {
  await open(page);
  await settings(page);
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    core.reviewerConfigure = core.reviewerStatus = async () => { throw Error("offline"); };
  });
  await page.getByTestId("reviewer-choice").selectOption("rules");
  await expect(page.getByTestId("reviewer-state")).toContainText("Unknown");
  await expect(page.getByTestId("reviewer").getByRole("alert")).toHaveText("Your choice was not saved.");
});

test("Ask me can override a stale Ask me preview and ignores an unused signed-out login", async ({ page }) => {
  await open(page);
  await settings(page);
  const picker = page.getByTestId("reviewer-choice");
  await picker.selectOption("rules");
  await expect(page.getByTestId("reviewer-state")).toContainText("Chord asks you");
  await page.keyboard.press("Escape");
  await page.evaluate(async () => {
    const core = window.__CHORD_CORE__!;
    await core.reviewerConfigure("", { choice: { kind: "automatic" } });
    const read = core.reviewerStatus;
    const wait = new Promise<void>(resolve => Object.assign(window, { finishScan: resolve }));
    core.reviewerStatus = async (project, context) => {
      const status = await read(project, context);
      if (status.supported) status.routes[0].failure = "signedOut";
      if (!context) await wait;
      return status;
    };
  });
  await page.keyboard.press("ControlOrMeta+,");
  await expect(page.getByTestId("reviewer-state")).toContainText("Last checked");
  await expect(picker.locator("option:checked")).toHaveText("Ask me");
  await picker.selectOption("rules");
  await expect(picker).toHaveValue("rules");
  await expect(page.getByTestId("reviewer")).toHaveAttribute("aria-busy", "false");
  await page.evaluate("window.finishScan()");
  await expect(page.getByTestId("reviewer-refresh")).toHaveCount(0);
  await expect(page.getByTestId("reviewer-state")).toHaveText("Chord asks you. No model is used.");
});

test("switching machines during confirmation writes only to the original machine", async ({ page }) => {
  await open(page, "dark", "modern", [PROJECT, remote]);
  await settings(page);
  await page.getByTestId("reviewer-choice").selectOption({ label: "small · Work" });
  await page.evaluate(() => {
    const core = window.__CHORD_CORE__!;
    const read = core.reviewerStatus;
    const configure = core.reviewerConfigure;
    const wait = new Promise<void>(resolve => Object.assign(window, { finishVerify: resolve }));
    core.reviewerStatus = async project => {
      if (!project) await wait;
      return read(project);
    };
    core.reviewerConfigure = async (project, change) => {
      Object.assign(window, { writtenProject: project });
      return configure(project, change);
    };
  });
  await page.getByTestId("reviewer-confirm").click();
  await expect(page.getByTestId("reviewer-state")).toHaveText("Saving…");
  await page.getByTestId("reviewer-machine").selectOption("chord://build-box");
  await expect(page.getByTestId("reviewer-choice")).toBeEnabled();
  await page.evaluate("window.finishVerify()");
  await expect.poll(() => page.evaluate("window.writtenProject")).toBe("");
  await expect(page.getByTestId("reviewer-choice")).toHaveValue("automatic");
});
