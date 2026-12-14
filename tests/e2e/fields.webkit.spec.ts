import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// The app's text fields in WebKit, the app's webview on macOS, which draws
// the caret as tall as the line it is on: each line of a field is as tall as
// its text.

const H = "int-1";

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

async function session(page: Page, harness = "claude-code") {
  await installFakeCore(page, {
    open: [PROJECT],
    agents: [harness],
    integrable: [harness],
    settings: { integrated: [harness] },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
}

/** The height of each line of a field, and of a line of text in its face.
    A multi-line field is filled with three lines and measured by what they
    take; a single line is measured by the line it is laid out on. */
async function expectCaretHeight(field: Locator, name: string) {
  await expect(field).toBeVisible();
  const multi = await field.evaluate((node) => node.tagName === "TEXTAREA");
  if (multi) await field.fill("First line of it\nthe second, gjpqy\nand the third");
  const at = await field.evaluate((node) => {
    const style = getComputedStyle(node);
    const block = document.createElement("div");
    const text = document.createElement("span");
    text.textContent = "Hxgy";
    for (const n of ["fontFamily", "fontSize", "fontWeight", "fontStyle"] as const) text.style[n] = style[n];
    block.append(text);
    document.body.append(block);
    const line = text.getBoundingClientRect().height;
    block.remove();
    let each: number;
    if (node instanceof HTMLTextAreaElement) {
      const height = node.style.height;
      const min = node.style.minHeight;
      node.style.minHeight = "0";
      node.style.height = "0";
      each = (node.scrollHeight - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom)) / 3;
      node.style.height = height;
      node.style.minHeight = min;
    } else {
      each = style.lineHeight === "normal" ? line : parseFloat(style.lineHeight);
    }
    return { each, line, height: node.getBoundingClientRect().height, lineHeight: style.lineHeight };
  });
  expect.soft(at.each - at.line, name).toBeLessThanOrEqual(1);
}

test("an agent's title and instructions", async ({ page }) => {
  await installFakeCore(page);
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-agents").click();
  await page.getByTestId("agent-new").click();
  await expectCaretHeight(page.getByTestId("agent-title"), "agent-title");
  await expectCaretHeight(page.getByTestId("agent-description"), "agent-description");
});

test("the goal's form", async ({ page }) => {
  await session(page);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Goal" }).click();
  await expectCaretHeight(page.locator("[data-testid='goal-objective']:visible"), "goal-objective");
  const budget = page.locator("[data-testid='goal-budget']:visible");
  if (await budget.count()) await expectCaretHeight(budget, "goal-budget");
});

test("the review picker's words", async ({ page }) => {
  await session(page, "codex");
  await page.getByTestId("composer-input").click();
  await page.keyboard.type("/revi");
  await expect(page.getByTestId("slash-menu")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("review-picker")).toBeVisible();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expectCaretHeight(page.getByTestId("review-words"), "review-words");
});

test("the words with a denial", async ({ page }) => {
  await session(page);
  await agent(page, `f.startTurn("${H}"); f.ask("${H}", "Bash", { command: "cargo test" });`);
  await page.getByTestId("choice-deny").click();
  await expectCaretHeight(page.getByTestId("deny-words"), "deny-words");
});

test("the words of an answer", async ({ page }) => {
  await session(page);
  await agent(page, `f.startTurn("${H}"); f.question("${H}", [{ header: null, question: "Anything else?", options: [], multiple: false }]);`);
  await expectCaretHeight(page.getByTestId("question-words"), "question-words");
});

test("the remote project's address and token", async ({ page }) => {
  await installFakeCore(page, { open: [] });
  await page.goto("/");
  await page.getByTestId("sessions-menu").click();
  await page.getByTestId("open-remote").click();
  await expectCaretHeight(page.getByTestId("remote-host"), "remote-host");
  await expectCaretHeight(page.getByTestId("remote-token"), "remote-token");
});

test("the palette's field", async ({ page }) => {
  await session(page);
  await page.keyboard.press("ControlOrMeta+p");
  await expectCaretHeight(page.getByTestId("palette-field"), "palette-field");
});

test("the conversation's find field", async ({ page }) => {
  await session(page);
  await page.keyboard.press("ControlOrMeta+f");
  await expectCaretHeight(page.getByTestId("conversation-find-input"), "find");
});

type Call = { method: string; options?: Record<string, unknown> };

async function token(page: Page): Promise<string> {
  const calls = await page.evaluate(
    () => (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls,
  );
  const start = calls.filter((call) => call.method === "start").at(-1);
  return start?.options?.token as string;
}

const VERDICT = {
  id: "v1",
  gate: 1,
  token: "reviewer-token",
  agent: "Researcher",
  agentVersion: null,
  on: "a1b2c3d4e5f6",
  plan: 2,
  folder: null,
  brief: "Review the plan for the refresh tokens.",
  approved: true,
  findings: "The plan covers expiry and rotation.",
  followUps: "",
  tree: null,
  at: 1_790_000_000,
};

function run(lead: string, line: string) {
  return {
    run: { lead, team: { name: "Ship with checks", members: [], gates: [] }, folder: "/projects/demo", base: "abc", at: 1_790_000_000 },
    plan: { version: 2, text: "Rotate the refresh tokens.", paths: [], hash: "plan2", at: 1_790_000_000 },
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
        gate: { id: 1, who: "Researcher", when: "plan", touches: [], rounds: 3, added: false },
        standing: "approved",
        asks: 0,
        atLimit: false,
        reason: null,
        verdict: VERDICT,
        waiver: null,
        kept: null,
        folders: [],
      },
      {
        gate: { id: 2, who: "Reviewer", when: "change", touches: [], rounds: 3, added: false },
        standing: "waiting",
        asks: 0,
        atLimit: false,
        reason: "Reviewer has not reviewed the change",
        verdict: null,
        waiver: null,
        kept: null,
        folders: [],
      },
      {
        gate: { id: 3, who: "Security", when: "change", touches: ["src/auth/**"], rounds: 3, added: true },
        standing: "notNeeded",
        asks: 0,
        atLimit: false,
        reason: null,
        verdict: null,
        waiver: null,
        kept: null,
        folders: [],
      },
    ],
    line,
    buildingHeld: false,
    handingOverHeld: true,
    uncommittedHeld: false,
    waitsForTheUser: false,
  };
}

async function gated(page: Page, lead?: string, settings: Record<string, unknown> = {}) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], ...settings } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("gate-line")).toHaveCount(0);
  const own = await token(page);
  await page.evaluate(
    ([own, state]) => {
      const w = window as unknown as {
        __runs?: Record<string, unknown>;
        __runChanged: (changed: { lead: string }) => void;
      };
      (w.__runs ??= {})[own] = state;
      w.__runChanged({ lead: own });
    },
    [own, run(lead ?? own, "Gates 1 of 2 · Reviewer has not reviewed the change")] as const,
  );
  await expect(page.getByTestId("gate-line")).toBeVisible();
  return own;
}

test("why a gate is waived", async ({ page }) => {
  await gated(page);
  await page.getByTestId("gate-line-toggle").click();
  const waiting = page.getByTestId("gate-row").nth(1);
  await waiting.hover();
  await waiting.getByTestId("gate-waive").click();
  await expectCaretHeight(page.getByTestId("gate-waive-why"), "gate-waive-why");
});
