import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// Waiving a gate while the core is slow: the button says it is at work and
// is pressed once, the popover closes when the core has recorded the
// waiver, the run is shown waived at once and read again behind it, and a
// refusal is shown without waiting on that read.

const team = {
  name: "Ship with checks",
  build: "Developer",
  members: [{ agent: "Developer", models: [{ harness: "claude-code", model: "sonnet-5-5" }] }, { agent: "Reviewer" }],
  gates: [{ who: "Reviewer", when: "change" }],
};

type Call = { method: string; options?: Record<string, unknown> };

async function open(page: Page, settings: Record<string, unknown> = {}) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [team], ...settings } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  await page.getByTestId("agent-option").filter({ hasText: "Ship with checks" }).click();
  await page.getByTestId("composer-input").fill("Add refresh tokens to API sessions");
  await page.keyboard.press("Enter");
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls.filter((call) => call.method === "start").length,
      ),
    )
    .toBeGreaterThan(0);
  const lead = await page.evaluate(
    () =>
      (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls
        .filter((call) => call.method === "start")
        .at(-1)!.options!.token as string,
  );
  await page.evaluate(
    ([lead, team]) => {
      const w = window as unknown as {
        __runs?: Record<string, unknown>;
        __runChanged: (changed: { lead: string }) => void;
      };
      (w.__runs ??= {})[lead] = {
        run: { lead, team, folder: "/projects/demo", base: "abc", at: 1_790_000_000 },
        plan: null,
        places: [
          {
            folder: "/projects/demo",
            base: "abc",
            start: "abc",
            head: "def",
            tree: { ok: "tree" },
            change: { ok: "change" },
            changed: { ok: ["src/tokens.ts"] },
            merged: false,
          },
        ],
        gone: [],
        paths: [],
        gates: [
          {
            gate: { id: 1, who: "Reviewer", when: "change", touches: null, rounds: 3, added: false },
            standing: "waiting",
            asks: 0,
            atLimit: false,
            reason: "Reviewer has not approved the change in demo",
            verdict: null,
            waiver: null,
            kept: null,
            folders: [],
          },
        ],
        members: [],
        handedOver: null,
        line: "",
        buildingHeld: null,
        handingOverHeld: null,
        uncommittedHeld: null,
        waitsForTheUser: false,
      };
      w.__runChanged({ lead });
    },
    [lead, team] as const,
  );
  await expect(page.getByTestId("gate-line-why")).toContainText("Reviewer has not approved the change in demo");
  return lead;
}

const set = (page: Page, name: string, value: number) =>
  page.evaluate(([name, value]) => ((window as unknown as Record<string, unknown>)[name as string] = value), [name, value] as const);

const waivers = (page: Page) =>
  page.evaluate(() => (window as unknown as { __waivers?: unknown[] }).__waivers ?? []);

async function ask(page: Page, reason = "Docs only, nothing to review") {
  await page.getByTestId("gate-line-toggle").click();
  const row = page.getByTestId("gate-row");
  await row.hover();
  await row.getByTestId("gate-waive").click();
  await page.getByTestId("gate-waive-why").fill(reason);
  return row;
}

test("the waive button says it is at work and is pressed once, and the popover closes when the core has recorded it", async ({ page }) => {
  const lead = await open(page);
  await set(page, "__waiveTakes", 3000);
  await set(page, "__runStateTakes", 4000);
  const row = await ask(page);
  const confirm = page.getByTestId("gate-waive-confirm");

  await page.keyboard.press("Enter");
  await expect(confirm).toHaveText("Waiving…");
  await expect(confirm).toBeDisabled();
  await expect(confirm).toHaveAttribute("aria-busy", "true");
  await expect(page.getByTestId("gate-waive-why")).toHaveJSProperty("readOnly", true);
  // A second press, with the key or the mouse, sends nothing.
  await page.keyboard.press("Enter");
  await confirm.click({ force: true });

  // The core's answer closes the popover, though the read behind is long.
  await expect(page.getByTestId("gate-waive-ask")).toHaveCount(0, { timeout: 10_000 });
  expect(await waivers(page)).toEqual([{ token: lead, gate: 1, reason: "Docs only, nothing to review" }]);

  // Meanwhile the run is shown as the core answered, and says it is read again.
  await expect(row.getByTestId("gate-standing")).toHaveText("Waived");
  await expect(page.getByTestId("run-approvals-change")).toHaveText("1");
  await expect(page.getByTestId("run-approvals-change")).toHaveAttribute("data-state", "done");
  await expect(page.getByTestId("gate-line-why")).not.toContainText("has not approved");
  await expect(page.getByTestId("run-rereading")).toHaveCSS("opacity", "1");
  await expect(page.getByTestId("run-rereading")).toHaveCount(0, { timeout: 8000 });
  await expect(row.getByTestId("gate-standing")).toHaveText("Waived");
});

test("Escape closes the popover while the waiver is out, and nothing false is said when it lands", async ({ page }) => {
  await open(page);
  await set(page, "__waiveTakes", 2500);
  const row = await ask(page);
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("gate-waive-confirm")).toHaveText("Waiving…");
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("gate-waive-ask")).toHaveCount(0);
  // The gate's own button is at work too, and cannot ask again.
  await expect(row.getByTestId("gate-waive")).toHaveText("Waiving…");
  await expect(row.getByTestId("gate-waive")).toBeDisabled();
  await expect(row.getByTestId("gate-standing")).toHaveText("Waived");
  await expect(page.getByTestId("gate-waive-ask")).toHaveCount(0);
  await expect(page.getByTestId("gate-waive-problem")).toHaveCount(0);
});

test("a refusal shows its reason at once, and the next try names what the user is shown then", async ({ page }) => {
  const lead = await open(page);
  const row = await ask(page);
  // The work moves where the window has not been told.
  await page.evaluate((lead) => {
    const w = window as unknown as { __runs: Record<string, { places: { change: unknown }[] }>; __runStateTakes?: number };
    w.__runs[lead].places[0].change = { ok: "moved" };
    w.__runStateTakes = 4000;
  }, lead);
  await page.getByTestId("gate-waive-confirm").click();
  await expect(page.getByTestId("gate-waive-problem")).toContainText("The work changed since the approvals were read", { timeout: 3500 });
  await expect(page.getByTestId("gate-waive-confirm")).toHaveText("Waive");
  await expect(page.getByTestId("gate-waive-why")).toHaveJSProperty("readOnly", false);

  // Once the read lands, the gates show the work as it is, and the try names that.
  await expect(page.getByTestId("run-rereading")).toHaveCount(0, { timeout: 8000 });
  await page.getByTestId("gate-waive-confirm").click();
  await expect(page.getByTestId("gate-waive-ask")).toHaveCount(0);
  expect(await waivers(page)).toHaveLength(1);
  await expect(row.getByTestId("gate-standing")).toHaveText("Waived");
});
