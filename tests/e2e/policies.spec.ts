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

async function open(page: Page, policies = modes) {
  await installFakeCore(page, { open: [PROJECT], agents: ["opencode"], integrable: ["opencode"], policies, settings: { integrated: ["opencode"] } });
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
});

test("keeps the agent's modes without host policy support", async ({ page }) => {
  await open(page, []);
  const chip = page.getByTestId("mode-chip");
  await expect(chip).toContainText("Handled by the agent");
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
