import { test, expect, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";
import type { HarnessDescriptor } from "../../src/lib/coreTypes";

const modes: HarnessDescriptor["conversationPolicies"] = [
  { id: "plan", standing: 0, label: "Plan", description: "Read only. Changes are blocked." },
  { id: "askFirst", standing: 1, label: "Ask first", description: "Default · Send every permission request to me." },
  { id: "acceptEdits", standing: 2, label: "Accept edits", description: "Read and change project files. Ask for commands." },
  { id: "auto", standing: 4, label: "Auto", description: "Also allow low-risk commands. Ask when unsure." },
  { id: "allowInProject", standing: 5, label: "Allow in project", description: "Allow project work including network and publishing. Ask about secrets and outside paths." },
];

async function open(page: Page, policies: typeof modes | null = modes, settings: object = {}) {
  await installFakeCore(page, { open: [PROJECT], agents: ["opencode"], integrable: ["opencode"], policies, settings: { integrated: ["opencode"], ...settings } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
}

async function shot(page: Page, name: string) {
  if (process.env.CHORD_SHOTS) await page.screenshot({path: `${process.env.CHORD_SHOTS}/${name}.png`});
}

test("shows the host's policies and the bound on a child", async ({ page }) => {
  await open(page);
  const chip = page.getByTestId("mode-chip");
  await expect(chip).toHaveText("Ask first");
  await chip.click();
  const menu = page.getByTestId("mode-menu");
  await expect(menu).toContainText("only what OpenCode asks about");
  await expect(menu).toContainText("permission.task");
  await expect(menu.getByTestId("mode-option")).toHaveCount(5);
  await menu.getByTestId("mode-option").nth(3).click();
  await expect(chip).toHaveText("Auto");
  await chip.click();
  await expect(menu).toBeInViewport({ ratio: 1 });
  await shot(page, "picker");
  await page.keyboard.press("Escape");
  await page.evaluate('window.__integrated.emit("int-1",{type:"conversationPolicy",policy:{selected:"auto",effective:"acceptEdits",parentStanding:3,readsOnly:false}})');
  await expect(chip).toContainText("Accept edits · Limited by the parent session");
  await chip.click();
  await expect(menu.getByTestId("mode-option").last()).toBeDisabled();
  await shot(page, "child");
  await page.keyboard.press("Escape");
  await page.evaluate('window.__integrated.emit("int-1",{type:"conversationPolicy",policy:{selected:"auto",effective:"plan",parentStanding:3,readsOnly:true}})');
  await expect(chip).toContainText("Plan · Read-only role");
  await chip.click();
  await expect(menu.getByTestId("mode-option").first()).toBeDisabled();
  await shot(page, "locked");
});

test("keeps the agent's modes without host policy support", async ({ page }) => {
  await open(page, []);
  const chip = page.getByTestId("mode-chip");
  await expect(chip).toContainText("Native mode");
  await expect(page.getByText(/Handled by the agent/)).toHaveCount(0);
  await chip.click();
  await expect(page.getByTestId("mode-menu")).not.toContainText("Allow in project");
  await shot(page, "native");
});

test("labels terminal permissions", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], agents: ["opencode"], policies: modes, settings: { integrated: [] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByText(/Handled by the agent/)).toBeVisible();
  await expect(page.getByTestId("mode-chip")).toHaveCount(0);
  await shot(page, "terminal");
});

test("keeps permission separate from the failed execution", async ({ page }) => {
  await open(page);
  await page.getByTestId("mode-chip").click();
  await page.getByTestId("mode-option").nth(3).click();
  await expect(page.getByTestId("mode-chip")).toHaveText("Auto");
  await page.evaluate(`(() => {
    const f = window.__integrated, id = "int-1";
    f.send(id, crypto.randomUUID(), "Fix the retry timer");
    f.startTurn(id);
    const tests = f.startTool(id, "Bash", { command: "npm run test:unit" }, { kind: "command" });
    f.emit(id, {type:"permissionDecision", call:tests, modeLabel:"Auto", decision:{mode:"auto", outcome:"allowed",rule:"tests",targets:[],elapsedMs:1}});
    f.finishTool(id, tests, "Tests passed");
    const call = f.startTool(id, "Edit", { file_path: "src/retry.ts" }, { kind: "edit" });
    f.emit(id, {type:"permissionDecision", call, modeLabel:"Auto", decision:{mode:"auto", outcome:"allowed",rule:"write",targets:["src/retry.ts"],elapsedMs:2}});
    f.finishTool(id, call, "File changed on disk", { error: true });
  })()`);
  const rows = page.getByTestId("step-row");
  const row = rows.last();
  const line = row.getByTestId("tool-permission-line");
  await page.getByTestId("work-line").last().click();
  await expect(rows.first()).toContainText("npm run test:unit");
  await expect(rows.first().getByTestId("tool-permission-line")).toHaveText("Auto allowed · runs project tests");
  await expect(line).toHaveText("Auto allowed · writes inside the project");
  await expect(page.getByTestId("step-status")).toBeVisible();
  await shot(page, "allowed");
  await expect(row.getByTestId("tool-permission-line")).toBeVisible();
  await expect(page.getByTestId("tool-permission-detail")).toHaveCount(0);
  const title = row.getByTestId("step-title");
  const [a, b] = await Promise.all([title.boundingBox(), line.boundingBox()]);
  expect(b!.x).toBeGreaterThanOrEqual(a!.x + a!.width - 1);
  expect(Math.abs(b!.y + b!.height / 2 - a!.y - a!.height / 2)).toBeLessThan(3);
  await row.click();
  const detail = page.getByTestId("tool-permission-detail");
  await expect(detail).toContainText("Writes src/retry.ts inside the project · Rule · 2 ms · No model call");
  await expect(detail).toBeInViewport();
  await shot(page, "expanded");
  await row.click();
  await expect(detail).toHaveCount(0);
});

test("shows the full proposal and only the one-shot answers", async ({ page }) => {
  await open(page);
  await page.getByTestId("mode-chip").click();
  await page.getByTestId("mode-option").nth(3).click();
  const command = "git push origin fix/retry-timer";
  await page.evaluate((command) => {
    const f = (window as unknown as { __integrated: import("../fakeIntegrated").FakeIntegrated }).__integrated;
    const id = "int-1";
    f.send(id, crypto.randomUUID(), "Push the fix to my branch.");
    f.startTurn(id);
    const call = f.startTool(id, "Bash", { command }, { kind: "command" });
    f.emit(id, { type: "permissionAsked", request: "push", call, tool: "Bash", parent: null, input: { command },
      truncated: false, description: null, path: null, readsOnly: false,
      review: { mode: "auto", modeLabel: "Auto", rule: "push", harness: "OpenCode", project: "atlas", branch: "fix/retry-timer",
        reason: "This publishes commits to origin. Chord always asks before a push in Auto." },
      choices: [{ choice: "allow", remembers: null, message: false }, { choice: "deny", remembers: null, message: false }] });
  }, command);
  const dock = page.getByTestId("permission-dock");
  await expect(dock).toContainText("Allow OpenCode to run this command?");
  await expect(page.getByTestId("policy-command")).toHaveText(command);
  await expect(page.getByTestId("policy-reason")).toContainText("publishes commits to origin");
  await expect(page.getByTestId("policy-context")).toHaveText("atlas · fix/retry-timer · No model call");
  await expect(dock.locator("[data-choice]")).toHaveCount(2);
  await expect(dock).toBeInViewport({ratio: 1});
  await shot(page, "ask");
  await page.getByTestId("choice-deny").click();
  await expect(dock).toHaveCount(0);
});

for (const look of ["modern", "terminal"] as const)
  for (const theme of ["light", "dark"] as const)
    test(`shows who reviewed a command in Auto, ${look} ${theme}`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: theme });
      await open(page, modes, { look });
      await page.getByTestId("mode-chip").click();
      await page.getByTestId("mode-option").nth(3).click();
      const review = { route: "opencode", account: null, model: "ollama/qwen3-coder", cached: false };
      await page.evaluate((review) => {
        const f = (window as unknown as { __integrated: import("../fakeIntegrated").FakeIntegrated }).__integrated;
        const id = "int-1";
        f.send(id, crypto.randomUUID(), "Fix the retry timer and run the unit tests.");
        f.startTurn(id);
        const call = f.startTool(id, "Bash", { command: "jq -r '.scripts.test' package.json" }, { kind: "command" });
        f.emit(id, { type: "permissionDecision", call, modeLabel: "Auto", decision: { mode: "auto", outcome: "allowed", rule: "unknown", targets: [], elapsedMs: 640,
          review: { ...review, reason: "Reads the project's test script without running it.", usage: { input: 412, output: 21, total: 433 } } } });
        f.finishTool(id, call, "vitest run");
        const next = f.startTool(id, "Bash", { command: "./scripts/seed.sh" }, { kind: "command" });
        f.emit(id, { type: "permissionChecking", call: next });
        (window as unknown as { __next: string }).__next = next;
      }, review);
      const rows = page.getByTestId("step");
      await page.getByTestId("work-line").last().click();
      await expect(rows.first().getByTestId("tool-permission-line")).toHaveText("Auto allowed · qwen3-coder");
      await expect(rows.last().getByTestId("step-status")).toHaveText("Checking command…");
      await rows.first().getByTestId("step-row").click();
      const detail = rows.first().getByTestId("tool-permission-detail");
      await expect(detail).toContainText("Reads the project's test script without running it.");
      await expect(detail).toContainText("OpenCode · ");
      await expect(detail).toContainText("ollama/qwen3-coder · 640 ms · 412 in, 21 out tokens");
      await shot(page, `reviewed-${look}-${theme}`);
      await page.evaluate((review) => {
        const f = (window as unknown as { __integrated: import("../fakeIntegrated").FakeIntegrated }).__integrated;
        const id = "int-1";
        const call = (window as unknown as { __next: string }).__next;
        const reviewed = { ...review, reason: "The script may change data outside the project." };
        f.emit(id, { type: "permissionDecision", call, modeLabel: "Auto", decision: { mode: "auto", outcome: "asked", rule: "unknown", targets: [], elapsedMs: 910, review: reviewed } });
        f.emit(id, { type: "permissionAsked", request: "seed", call, tool: "Bash", parent: null, input: { command: "./scripts/seed.sh" },
          truncated: false, description: null, path: null, readsOnly: false,
          review: { mode: "auto", modeLabel: "Auto", rule: "unknown", harness: "OpenCode", project: "atlas", branch: "main", reason: reviewed.reason, reviewed },
          choices: [{ choice: "allow", remembers: null, message: false }, { choice: "deny", remembers: null, message: false }] });
      }, review);
      await expect(page.getByTestId("policy-reason")).toHaveText("The script may change data outside the project.");
      await expect(page.getByTestId("policy-context")).toHaveText("atlas · main · Reviewer: qwen3-coder");
      await expect(rows.last().getByTestId("step-status")).not.toHaveText("Checking command…");
      const line = rows.last().getByTestId("tool-permission-line");
      await expect(line).toHaveText("Auto asked you · qwen3-coder");
      await expect(line).not.toHaveClass(/refused/);
      await shot(page, `review-asks-${look}-${theme}`);
    });

test("shows a held push without answers", async ({ page }) => {
  await open(page);
  await expect(page.getByTestId("mode-chip")).toBeVisible();
  await page.evaluate(`(() => {
    const f = window.__integrated, id = "int-1";
    f.send(id, crypto.randomUUID(), "Push my changes");
    f.startTurn(id);
    const input = { command: "git push origin main" };
    const call = f.startTool(id, "Bash", input, { kind: "command" });
    f.ask(id, "Bash", input, { call, held: "the tests must pass." });
    f.finishTool(id, call, "Permission denied", { error: true });
  })()`);
  await page.getByTestId("work-line").last().click();
  await expect(page.getByTestId("tool-permission-line")).toContainText("refused");
  await expect(page.getByText(/the tests must pass/)).toBeVisible();
  await expect(page.getByTestId("permission-dock")).toHaveCount(0);
  await expect(page.getByTestId("choice-allow")).toHaveCount(0);
  await expect(page.getByTestId("choice-deny")).toHaveCount(0);
  await shot(page, "held");
});

test("remembers Allow in project for OpenCode and leaves Plan in its session", async ({ page }) => {
  await open(page);
  const chip = page.getByTestId("mode-chip").filter({ visible: true });
  const choices = page.getByTestId("mode-option");
  await chip.click();
  await choices.last().click();
  await expect(chip).toHaveText("Allow in project");
  await chip.click();
  await choices.first().click();
  await expect(chip).toHaveText("Plan");
  await shot(page, "plan");
  await page.getByTestId("new-session").click();
  await startNew(page);
  await expect(chip).toHaveText("Allow in project");
  await shot(page, "remembered");
});

test("the disabled catalogue leaves the default conversation chip hidden", async ({ page }) => {
  await open(page, null);
  await expect(page.getByTestId("composer-input")).toBeVisible();
  await expect(page.getByTestId("mode-chip")).not.toBeVisible();
  await expect(page.getByText(/Handled by the agent/)).toHaveCount(0);
  await shot(page, "off-integrated");
});

test("the disabled catalogue leaves terminal headers unchanged", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], agents: ["opencode"], policies: null, settings: { integrated: [] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("terminal").filter({ visible: true }).first()).toBeVisible();
  await expect(page.getByText(/Handled by the agent/)).toHaveCount(0);
  await shot(page, "off-terminal");
});

test("Ask first names the effect and quotes the command arguments", async ({ page }) => {
  await open(page);
  await expect(page.getByTestId("mode-chip")).toHaveText("Ask first");
  await page.evaluate(() => {
    const f = (window as unknown as { __integrated: import("../fakeIntegrated").FakeIntegrated }).__integrated;
    const id = "int-1";
    f.send(id, crypto.randomUUID(), "Read the notes");
    f.startTurn(id);
    const input = { command: ["cat", "../Ada's notes", "$HOME", ""] };
    const call = f.startTool(id, "Bash", input, { kind: "command" });
    f.emit(id, { type: "permissionAsked", request: "read", call, tool: "Bash", parent: null, input,
      truncated: false, description: null, path: null, readsOnly: false,
      review: { mode: "askFirst", modeLabel: "Ask first", rule: "outside", harness: "OpenCode", project: "atlas", branch: "main",
        reason: "Ask first sends every permission request to you." },
      choices: [{ choice: "allow", remembers: null, message: false }, { choice: "deny", remembers: null, message: false }] });
  });
  await expect(page.getByTestId("policy-label")).toHaveText("Ask first · accesses paths outside the project");
  await expect(page.getByTestId("policy-command")).toHaveText("cat '../Ada'\\''s notes' '$HOME' ''");
  await expect(page.getByTestId("policy-reason")).toHaveText("Ask first sends every permission request to you.");
  await shot(page, "ask-first");
});
