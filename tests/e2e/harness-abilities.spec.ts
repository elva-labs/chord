import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startWith } from "./fake";

// The window offers a conversation only what its agent can do, as the
// harness's description says. Antigravity CLI cannot go back, compacts
// when Chord asks, lists its commands and its models; Claude Code
// beside it, given the same thread, still offers all of it. The fake starts
// Antigravity CLI's conversation as int-1 and Claude Code's as int-2.

const AGY = "int-1";
const CLAUDE = "int-2";

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

function calls(page: Page): Promise<{ method: string; [field: string]: unknown }[]> {
  return page.evaluate(
    () => (window as unknown as { __integrated: { calls: { method: string }[] } }).__integrated.calls,
  );
}

/** What the window sent the session, as words. */
async function sent(page: Page, id: string): Promise<string[]> {
  return (await calls(page))
    .filter((call) => call.method === "send" && call.id === id)
    .map((call) => call.text as string);
}

/** The element of that test id in the session on screen. */
const shown = (page: Page, testid: string) => page.locator(`[data-testid="${testid}"]:visible`);

async function open(page: Page) {
  await installFakeCore(page, {
    open: [PROJECT],
    agents: ["claude-code", "antigravity"],
    integrable: ["claude-code", "antigravity"],
    settings: { integrated: ["claude-code", "antigravity"] },
  });
  await page.goto("/");
}

/** Two messages of the user's, each answered. */
async function talk(page: Page, handle: string) {
  const field = shown(page, "composer-input");
  for (const [said, answer] of [
    ["Find where the upload client retries.", "It never retries."],
    ["Add a retry with backoff for 503.", "Done."],
  ]) {
    await field.fill(said);
    await field.press("Enter");
    await expect(shown(page, "user-message").filter({ hasText: said })).toBeVisible();
    await agent(page, `f.turn("${handle}", ${JSON.stringify(answer)});`);
  }
  await expect(shown(page, "agent-run")).toHaveCount(2);
}

/** Whether the palette offers going back for the session on screen. */
async function paletteGoesBack(page: Page): Promise<boolean> {
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await page.keyboard.type("go back");
  await expect(page.getByTestId("palette")).toBeVisible();
  const offered = (await page.getByRole("option", { name: /Go back to an earlier message/ }).count()) > 0;
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("palette")).toHaveCount(0);
  return offered;
}

test("an Antigravity CLI conversation offers what it can do, and Claude Code beside it everything", async ({
  page,
}) => {
  await open(page);
  await page.getByTestId("start-agent").click();
  await startWith(page, "Antigravity CLI", "No agent");
  await expect(shown(page, "composer-input")).toBeVisible();
  await talk(page, AGY);
  const field = shown(page, "composer-input");

  // No going back: nothing on a message, no Esc Esc, nothing in the palette.
  const message = shown(page, "user-message").filter({ hasText: "Add a retry" });
  await message.hover();
  await expect(message.getByTestId("go-back-here")).toHaveCount(0);
  await field.focus();
  await field.press("Escape");
  await expect(shown(page, "composer-esc")).toHaveCount(0);
  await field.press("Escape");
  await expect(page.getByTestId("back-menu")).toHaveCount(0);
  const noBack = shown(page, "composer-no-back");
  await expect(noBack).toHaveText("Going back to an earlier message is not available for Antigravity CLI.");
  // It says so for a moment, and gives way to the next key.
  await field.press("a");
  await expect(noBack).toHaveCount(0);
  await field.press("Backspace");
  await field.press("Escape");
  await field.press("Escape");
  await expect(noBack).toBeVisible();
  await expect(noBack).toHaveCount(0, { timeout: 6000 });
  expect(await paletteGoesBack(page)).toBe(false);

  // Its own commands are listed. `/goal` is Chord's, which checks an
  // Antigravity CLI goal itself: it opens the goal form and goes nowhere.
  await field.focus();
  await field.fill("/");
  const names = shown(page, "slash-menu").getByTestId("slash-name");
  await expect(names).toHaveText([/^\/compact/, /^\/goal/]);
  await field.fill("/goal Ship the retry");
  await field.press("Escape");
  await field.press("Enter");
  await expect(shown(page, "goal-objective")).toHaveValue("Ship the retry");
  await shown(page, "goal-objective").press("Escape");
  await expect(shown(page, "goal-form")).toHaveCount(0);
  expect(await sent(page, AGY)).not.toContain("/goal Ship the retry");

  // Compaction is asked of it through Chord, which sends its own command.
  await field.fill("/compact");
  await field.press("Escape");
  await field.press("Enter");
  await expect
    .poll(async () => (await calls(page)).filter((call) => call.method === "compact" && call.id === AGY))
    .toHaveLength(1);
  await expect(field).toHaveValue("");
  await expect(shown(page, "compact-error")).toHaveCount(0);
  expect(await sent(page, AGY)).not.toContain("/compact");

  // The model menu holds the models the conversation listed, and switches.
  const chip = shown(page, "model-chip");
  await expect(chip).toHaveText("Gemini 4 Neon");
  await chip.click();
  await expect(page.getByTestId("model-option").locator(".name")).toHaveText(["Gemini 4 Neon", "Gemini 4 Carbon"]);
  await page.getByTestId("model-option").filter({ hasText: "Gemini 4 Carbon" }).click();
  await expect(chip).toHaveText("Gemini 4 Carbon");
  expect((await calls(page)).find((call) => call.method === "configure" && call.id === AGY)).toMatchObject({
    settings: { model: "gemini-4-carbon" },
  });

  // Claude Code, given the same thread, offers every one of them.
  await page.locator(`[data-row="project:${PROJECT}"]`).getByTestId("project-new-session").click();
  await startWith(page, "Claude Code", "No agent");
  await expect(shown(page, "composer-input")).toBeVisible();
  await talk(page, CLAUDE);
  const claude = shown(page, "user-message").filter({ hasText: "Add a retry" });
  await claude.hover();
  await expect(claude.getByTestId("go-back-here")).toBeVisible();
  expect(await paletteGoesBack(page)).toBe(true);
  const other = shown(page, "composer-input");
  await other.focus();
  await other.press("Escape");
  await other.press("Escape");
  await expect(page.getByTestId("back-menu")).toBeVisible();
  await other.press("Escape");
  await other.press("Escape");
  await expect(page.getByTestId("back-menu")).toHaveCount(0);
  await other.fill("/");
  await expect(shown(page, "slash-menu").getByTestId("slash-name").first()).toContainText("compact");
  await other.fill("/compact");
  await other.press("Escape");
  await other.press("Enter");
  await expect
    .poll(async () => (await calls(page)).filter((call) => call.method === "compact" && call.id === CLAUDE))
    .toHaveLength(1);
  expect(await sent(page, CLAUDE)).not.toContain("/compact");
});

test("the agent editor offers Antigravity CLI's models and their efforts once a conversation of it has listed them", async ({
  page,
}) => {
  await open(page);
  const groups = async () => {
    await page.keyboard.press("ControlOrMeta+,");
    await page.getByTestId("settings-tab-agents").click();
    await page.getByTestId("agent-new").click();
    await page.getByTestId("agent-fold").click();
    const labels = await page
      .getByTestId("agent-model")
      .locator("optgroup")
      .evaluateAll((all) =>
        all.map((group) => ({
          label: group.getAttribute("label"),
          models: [...group.querySelectorAll("option")].map((option) => option.textContent),
        })),
      );
    await page.keyboard.press("Escape");
    return labels;
  };
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  // Before any conversation of it, Chord knows none of its models.
  expect(await groups()).toEqual([{ label: "Claude", models: ["Fable", "Opus", "Sonnet", "Haiku"] }]);

  await page.getByTestId("start-agent").click();
  await startWith(page, "Antigravity CLI", "No agent");
  await expect(shown(page, "model-chip")).toHaveText("Gemini 4 Neon");
  expect(await groups()).toEqual([
    { label: "Claude", models: ["Fable", "Opus", "Sonnet", "Haiku"] },
    { label: "Antigravity", models: ["Gemini 4 Neon", "Gemini 4 Carbon"] },
  ]);

  // Each of its models is offered the efforts the list says it takes.
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-agents").click();
  await page.getByTestId("agent-new").click();
  await page.getByTestId("agent-fold").click();
  const efforts = page.getByTestId("agent-effort").locator("option");
  await page.getByTestId("agent-model").selectOption({ label: "Gemini 4 Neon" });
  await expect(efforts).toHaveText(["Session's effort", "Low", "Medium", "High", "Extra high"]);
  await page.getByTestId("agent-model").selectOption({ label: "Gemini 4 Carbon" });
  await expect(efforts).toHaveText(["Session's effort", "Low", "Medium", "High"]);
});
