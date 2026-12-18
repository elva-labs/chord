import { expect, test, type Page } from "@playwright/test";
import { PROJECT, fromPlus, installFakeCore, startNew } from "./fake";

// Reads only, the switch at the foot of the composer's mode menu: turned on
// and off beside whichever mode the session is in, said by the chip at any
// width, told to the agent with the next message, and held on while a
// team's run keeps its lead to reading only.

const H = "int-1";
type Harness = "claude-code" | "codex" | "antigravity";
type Call = { method: string; text?: string; settings?: Record<string, unknown>; options?: Record<string, unknown> };

const agent = (page: Page, script: string) => page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
const calls = (page: Page): Promise<Call[]> =>
  page.evaluate(() => (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls);
const configured = async (page: Page) =>
  (await calls(page)).flatMap((call) => (call.method === "configure" ? [call.settings] : []));

const chip = (page: Page, which: string) => page.locator(`[data-testid='${which}-chip']:visible`);
const turn = (page: Page) => page.getByTestId("mode-menu-switch");
const about = (page: Page) => page.getByTestId("mode-menu-switch-about");
const mode = (page: Page, name: string) => page.getByTestId("mode-option").filter({ has: page.getByText(name, { exact: true }) });

async function open(page: Page, harness: Harness, settings: Record<string, unknown> = {}) {
  await installFakeCore(page, {
    open: [PROJECT],
    ...(harness === "claude-code" ? {} : { agents: [harness], integrable: [harness] }),
    settings: { integrated: [harness], ...settings },
  } as Parameters<typeof installFakeCore>[1]);
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
}

async function inMode(page: Page, harness: Harness, id: string, settings: Record<string, unknown> = {}) {
  await open(page, harness, settings);
  await agent(page, `f.configure("${H}", { mode: "${id}" });`);
  await expect(chip(page, "mode")).toBeVisible();
}

test("is turned on and off beside the mode, which a pick leaves as it is, and is told with the next message", async ({
  page,
}) => {
  await inMode(page, "claude-code", "auto");
  await chip(page, "mode").click();
  await expect(turn(page)).toHaveAttribute("aria-checked", "false");
  await turn(page).click();

  // The menu stays, its mode still ticked, with the chip behind it saying so.
  await expect(turn(page)).toHaveAttribute("aria-checked", "true");
  await expect(mode(page, "Auto")).toHaveAttribute("aria-checked", "true");
  await expect(about(page)).toHaveText(
    "File edits are refused and the agent is told to change nothing. Commands go by Auto.",
  );
  await expect(chip(page, "mode")).toHaveText("Reads only · Auto");
  expect(await configured(page)).toEqual([{ mode: "auto" }, { readsOnly: true }]);
  // The switch is the menu's last line, under every mode.
  const last = (await page.getByTestId("mode-option").last().boundingBox())!;
  const foot = (await turn(page).boundingBox())!;
  expect(foot.y).toBeGreaterThanOrEqual(last.y + last.height);

  await mode(page, "Accept edits").click();
  await expect(chip(page, "mode")).toHaveText("Reads only · Edits");
  expect((await configured(page)).at(-1)).toEqual({ mode: "acceptEdits" });

  await page.getByTestId("composer-input").fill("Check the open PRs");
  await page.keyboard.press("Enter");
  const line = page.getByTestId("workbench-reads-only");
  await expect(line).toHaveText("Reads only from here · Commands go by Accept edits");
  const bubble = (await page.getByTestId("user-message").locator(".bubble").boundingBox())!;
  expect((await line.boundingBox())!.y).toBeGreaterThanOrEqual(bubble.y + bubble.height - 2);
  await agent(page, `f.turn("${H}", "None.");`);

  await chip(page, "mode").click();
  await turn(page).click();
  await expect(chip(page, "mode")).toHaveText("Edits");
  await page.keyboard.press("Escape");
  await page.getByTestId("composer-input").fill("Then fix it");
  await page.keyboard.press("Enter");
  await expect(line).toHaveCount(2);
  await expect(line.last()).toHaveText("Changes files from here");
});

test("is reached by the arrows, and keeps the keyboard as its chip comes out of the plus", async ({ page }) => {
  await open(page, "claude-code");
  await fromPlus(page, "Mode");
  await expect(mode(page, "Default")).toBeFocused();
  await page.keyboard.press("End");
  await expect(turn(page)).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(turn(page)).toHaveAttribute("aria-checked", "true");
  await expect(turn(page)).toBeFocused();
  // Default is the mode that asks, which the row leaves out.
  await expect(chip(page, "mode")).toHaveText("Reads only");
  await page.keyboard.press("Space");
  await expect(turn(page)).toHaveAttribute("aria-checked", "false");
});

test("says which agent set it, until it is turned by hand", async ({ page }) => {
  await open(page, "claude-code");
  await fromPlus(page, "Agent");
  await page.getByTestId("agent-option").filter({ hasText: /^Reviewer/ }).click();
  await chip(page, "mode").click();
  const by = page.getByTestId("mode-menu-switch-by");
  await expect(by).toHaveText("Set by Reviewer");
  await turn(page).click();
  await expect(turn(page)).toHaveAttribute("aria-checked", "false");
  await expect(by).toHaveCount(0);
  await turn(page).click();
  await expect(turn(page)).toHaveAttribute("aria-checked", "true");
  await expect(by).toHaveCount(0);
  await expect(chip(page, "agent")).toHaveText("Reviewer");
});

const SHIP = {
  name: "Ship it",
  build: "Developer",
  members: [{ agent: "Developer" }, { agent: "Reviewer" }],
  gates: [{ who: "Reviewer", when: "change" }],
};

test("is locked on in a team's lead while its run holds it, and not once it no longer does", async ({ page }) => {
  await open(page, "claude-code", { teams: [SHIP] });
  await fromPlus(page, "Agent");
  await page.getByTestId("agent-option").filter({ hasText: "Ship it" }).click();
  await expect(chip(page, "mode")).toHaveText("Reads only");
  const runIs = async (leadReadsOnly: boolean) => {
    const lead = (await calls(page)).filter((call) => call.method === "start").at(-1)!.options!.token as string;
    await page.evaluate(
      ([lead, team, leadReadsOnly]) => {
        const w = window as unknown as { __runs?: Record<string, unknown>; __runChanged: (c: { lead: string }) => void };
        (w.__runs ??= {})[lead as string] = {
          run: { lead, team, folder: "/projects/demo", base: "abc", at: 1_790_000_000 },
          plan: null,
          places: [],
          gone: [],
          paths: [],
          gates: [],
          members: [],
          handedOver: null,
          line: "",
          buildingHeld: null,
          handingOverHeld: null,
          uncommittedHeld: null,
          waitsForTheUser: false,
          leadReadsOnly,
        };
        w.__runChanged({ lead: lead as string });
      },
      [lead, SHIP, leadReadsOnly] as const,
    );
  };
  await runIs(true);
  await chip(page, "mode").click();
  await expect(turn(page)).toHaveAttribute("aria-disabled", "true");
  await expect(page.getByTestId("mode-menu-switch-by")).toHaveText("Set by the team Ship it, while its run holds");
  const before = (await configured(page)).length;
  await turn(page).click({ force: true });
  await expect(turn(page)).toHaveAttribute("aria-checked", "true");
  expect(await configured(page)).toHaveLength(before);

  await runIs(false);
  await expect(turn(page)).not.toHaveAttribute("aria-disabled", "true");
  await turn(page).click();
  await expect(turn(page)).toHaveAttribute("aria-checked", "false");
});

test("names Plan on Antigravity, which works in it meanwhile, and keeps the mode chosen", async ({ page }) => {
  await inMode(page, "antigravity", "auto");
  await chip(page, "mode").click();
  await turn(page).click();
  await expect(chip(page, "mode")).toHaveText("Reads only · Plan");
  await expect(mode(page, "Auto")).toHaveAttribute("aria-checked", "true");
  await expect(page.getByTestId("mode-option-end")).toHaveText("runs now");
  await expect(mode(page, "Plan").getByTestId("mode-option-end")).toBeVisible();
  await expect(about(page)).toHaveText("Antigravity works in Plan while it reads only. Auto comes back when it ends.");
  await turn(page).click();
  await expect(chip(page, "mode")).toHaveText("Auto");
});

for (const [harness, id, word, says, warns] of [
  ["claude-code", "bypassPermissions", "Bypass", /Bypass runs every command unasked/, true],
  ["codex", "full-access", "Full access", /Approvals come to you, and a command that needs the network asks/, false],
] as const)
  test(`describes reading only beside ${word}, which is allowed`, async ({ page }) => {
    await inMode(page, harness, id);
    await chip(page, "mode").click();
    await expect(turn(page).locator(".ic.warns")).toHaveCount(0);
    await turn(page).click();
    await expect(chip(page, "mode")).toHaveText(`Reads only · ${word}`);
    await expect(about(page)).toHaveText(says);
    if (warns) await expect(turn(page).locator(".ic.warns")).toBeVisible();
    else await expect(turn(page).locator(".ic.warns")).toHaveCount(0);
  });

for (const id of ["auto-review", "full-access"])
  test(`says with the message that Codex's approvals come to the user in ${id}`, async ({ page }) => {
    await inMode(page, "codex", id);
    await chip(page, "mode").click();
    await turn(page).click();
    await expect(about(page)).toHaveText(/Approvals come to you/);
    if (id === "auto-review") await expect(about(page)).toHaveText(/not Codex's reviewer/);
    await page.keyboard.press("Escape");
    await page.getByTestId("composer-input").fill("Check the open PRs");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("workbench-reads-only")).toHaveText("Reads only from here · Approvals come to you");
  });

test("keeps its lock in the row as the room runs out, its first words going first", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await inMode(page, "claude-code", "auto");
  await chip(page, "mode").click();
  await turn(page).click();
  await page.keyboard.press("Escape");
  await page.getByTestId("composer-input").click();
  await expect(chip(page, "mode")).toHaveText("Reads only · Auto");
  const narrowed = async (width: number) => {
    await page.getByTestId("composer").evaluate((el, to) => (el.style.width = `${to}px`), width);
  };
  await narrowed(230);
  await expect(chip(page, "mode")).toHaveText("Auto");
  for (const width of [230, 215]) {
    await narrowed(width);
    await expect
      .poll(() =>
        page.getByTestId("composer").evaluate((el) => {
          const edge = el.getBoundingClientRect().right;
          const lock = el.querySelector("[data-testid='mode-chip'] .ic svg")!.getBoundingClientRect();
          return lock.width > 0 && [...el.querySelectorAll(".bar button")].every((each) => each.getBoundingClientRect().right <= edge + 0.5);
        }),
      )
      .toBe(true);
  }
});
