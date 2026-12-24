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
      return { supported: true, choice: choices.get(project) ?? { kind: "automatic" },
        routes: project ? [route("Build", "Remote")] :
          [route("OpenCode", "Work"), route("OpenCode", "Personal"), ...services.map(s => route(s.name, null, s))],
        automatic: { pin: null, reason: "No model is recommended yet." }, outage: null };
    };
    core.reviewerConfigure = async (project, change) => {
      if ("choice" in change) choices.set(project, change.choice);
      else {
        if (JSON.stringify(change.hosted_before) !== JSON.stringify(grants.get(project) ?? []))
          throw "Reviewer accounts changed. Choose again.";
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
    await page.evaluate('window.__integrated.notice("int-1","Auto is using rules only. No reviewer is available on this machine. Chord will ask about unfamiliar commands.","warning")');
    const notice = page.getByTestId("reviewer-notice");
    await expect(notice).toBeInViewport({ ratio: 1 });
    await expect(page.getByTestId("mode-chip")).toContainText("Rules only");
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
    const summary = page.getByTestId("reviewer-accounts").locator("summary");
    await summary.focus();
    await page.keyboard.press("Enter");
    const switches = card.getByRole("switch");
    await expect(switches).toHaveCount(2);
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
    await expect(page.getByTestId("mode-chip")).toContainText("Rules only");
  });
}

test("pins only after disclosure and accepts unlisted models", async ({ page }) => {
  await open(page, "light", "modern", [PROJECT, "chord://older/home/project"]);
  await settings(page);
  const picker = page.getByTestId("reviewer-choice");
  await picker.selectOption({ label: "OpenCode · small" });
  await expect(page.getByTestId("reviewer")).toContainText("commands, paths and your latest request");
  const state = page.getByTestId("reviewer-state");
  await expect(state).toContainText("Rules only");
  await page.getByTestId("reviewer-confirm").click();
  await expect(state).toContainText("Work · small");
  await picker.selectOption("manual");
  await page.getByTestId("reviewer-route").selectOption({ label: "OpenCode · Personal" });
  await page.getByTestId("reviewer-model").fill("manual");
  await page.getByTestId("reviewer-confirm").click();
  await expect(state).toContainText("Personal · manual");
  await picker.selectOption("rules");
  await expect(state).toContainText("Rules only");
  await page.getByTestId("reviewer-machine").selectOption("chord://older");
  await expect(page.getByTestId("settings-harnesses")).toContainText("Update Chord");
  await expect(picker).toBeHidden();
});

test("clears keys, reselects changed services and reconciles failed cleanup", async ({ page }) => {
  await open(page);
  await settings(page);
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
  await page.getByTestId("reviewer-choice").selectOption({ label: "Lab · tiny" });
  await page.getByTestId("reviewer-confirm").click();
  await page.getByTestId("service-edit").click();
  await expect(key).toHaveValue("");
  await page.getByTestId("service-kind").selectOption("bridge");
  await page.getByLabel("Program", { exact: true }).fill("/opt/review");
  await save.click();
  await page.getByTestId("reviewer-retry").click();
  await page.getByTestId("reviewer-confirm").click();
  await expect(page.getByTestId("reviewer-state")).toContainText("Uses quota");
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
      if (current.supported) current.routes[0].inactive = "The keychain is locked.";
      return current;
    };
  });

  await personal.click();
  const alert = page.getByTestId("reviewer").getByRole("alert");
  await expect(alert).toHaveText("Reviewer accounts changed. Choose again.");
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
