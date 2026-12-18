import { expect, test, type Page } from "@playwright/test";
import { CHATS_FOLDER, NO_WORKFLOW, PROJECT, backgroundAtRest, installFakeCore, startNew } from "./fake";

/**
 * Chats: conversations with an agent that belong to no project.
 *
 * The fake core runs every chat in its chats folder and reports the past
 * chats a test gives it there. The sessions pane keeps them on one line at
 * its foot, the line opens a tray of the recent ones, and a chat on screen
 * is the conversation alone.
 */

const AGENT = "section[data-pane='agent']";
const SESSIONS = "section[data-pane='sessions']";
/** A new chat's chord: Shift+C on macOS, Shift+M elsewhere, where
    Ctrl+Shift+C is a terminal's copy. */
const NEW_CHAT = process.platform === "darwin" ? "Meta+Shift+C" : "Control+Shift+M";

const NOW = Math.floor(Date.now() / 1000);

/** Seven past chats, the newest first, an hour apart. */
const PAST = [
  "Invoice export formats",
  "Plan the export rework",
  "Weekend reading list",
  "Regex for dates",
  "Name for the new tool",
  "Draft the release note",
  "Ask about the lease",
].map((title, index) => ({ id: `chat-${index + 1}`, modified: NOW - 3600 * (index + 1), size: 2048, title }));

const foot = (page: Page) => page.getByTestId("chats-foot");
const line = (page: Page) => page.getByTestId("quick-chats-bubble");
const agentTitle = (page: Page) => page.locator(`${AGENT} > header`);

interface Answer {
  id: string;
  content: string | null;
  error: string | null;
}

const answerTo = async (page: Page, id: string) =>
  (
    await page.evaluate(() => (window as unknown as { __conductAnswers?: Answer[] }).__conductAnswers ?? [])
  ).find((answer) => answer.id === id) ?? null;

async function begin(page: Page, past = PAST, settings: Record<string, unknown> = NO_WORKFLOW) {
  await installFakeCore(page, { open: [PROJECT], settings, chatTranscripts: past });
  await page.goto("/");
  await expect(line(page)).toBeVisible();
}

/** A chat on screen: its mark in the header, "Chat" in the status bar, and
    neither the changes pane nor the project's terminal. */
async function chatOnScreen(page: Page) {
  await expect(page.getByTestId("chat-mark")).toBeVisible();
  await expect(page.getByTestId("chat-readout")).toHaveText("Chat");
  await expect(page.locator("section[data-pane='changes']")).toBeHidden();
  await expect(page.locator("section[data-pane='terminal']")).toBeHidden();
}

/** The palette asking for a new chat, its one Enter away. */
async function askingChat(page: Page) {
  await expect(page.getByTestId("palette-chip")).toHaveText("New chat");
  await expect(page.locator("[data-testid='palette-row'][data-kind='ready']")).toBeVisible();
}

test.describe("the chats folder", () => {
  test("names the files in it Chord did not write, and shows it on request", async ({ page }) => {
    await installFakeCore(page, {
      open: [PROJECT],
      settings: NO_WORKFLOW,
      chatsForeign: [".claude/settings.json", "CLAUDE.md"],
    });
    await page.goto("/");
    const notice = page.getByTestId("chats-notice");
    await expect(notice).toContainText(".claude/settings.json, CLAUDE.md");
    await expect(line(page)).toBeVisible();
    await page.getByTestId("chats-notice-reveal").click();
    await expect
      .poll(() => page.evaluate(() => (window as unknown as { __revealed?: string[] }).__revealed ?? []))
      .toEqual([CHATS_FOLDER]);
    await page.getByTestId("chats-notice-dismiss").click();
    await expect(notice).toHaveCount(0);
  });

  test("says nothing when it holds only what Chord wrote", async ({ page }) => {
    await begin(page);
    await expect(page.getByTestId("chats-notice")).toHaveCount(0);
  });

  test("says why chats are off when the core cannot use it", async ({ page }) => {
    await installFakeCore(page, {
      open: [PROJECT],
      settings: NO_WORKFLOW,
      chatsError: `${CHATS_FOLDER} is a link, not a folder`,
    });
    await page.goto("/");
    await expect(page.getByTestId("chats-notice").locator("p")).toHaveText(
      `Chats are off: ${CHATS_FOLDER} is a link, not a folder.`,
    );
    await expect(page.getByTestId("chats-notice-reveal")).toHaveCount(0);
    await expect(line(page)).toHaveCount(0);
  });
});


test.describe("a chat in front", () => {
  /** A new chat on screen, started from the tray. */
  async function newChat(page: Page) {
    await begin(page, []);
    await line(page).click();
    await page.getByRole("button", { name: "Open in the middle" }).click();
    await chatOnScreen(page);
  }
  const menu = (page: Page) =>
    page.evaluate(() => (window as unknown as { __menuEnabled?: Record<string, boolean> }).__menuEnabled ?? {});
  const MOD = process.platform === "darwin" ? "Meta" : "Control";

  test("greys out New File, whose key starts no file", async ({ page }) => {
    await newChat(page);
    await expect.poll(async () => (await menu(page))["file.new"]).toBe(false);
    await page.getByTestId("mode-editor").click();
    await page.keyboard.press(`${MOD}+Alt+n`);
    await expect(page.getByTestId("name-field")).toHaveCount(0);
  });

  test("greys out New Untitled, whose key opens no tab", async ({ page }) => {
    await newChat(page);
    await expect.poll(async () => (await menu(page))["file.untitled"]).toBe(false);
    await page.getByTestId("mode-editor").click();
    await page.keyboard.press(`${MOD}+n`);
    await expect(page.getByTestId("editor-tab")).toHaveCount(0);
  });

  test("greys out New Shell, whose key opens no terminal", async ({ page }) => {
    await newChat(page);
    await expect.poll(async () => (await menu(page))["terminal.new"]).toBe(false);
    await page.keyboard.press(process.platform === "darwin" ? "Meta+t" : "Control+Shift+t");
    await expect(page.locator("section[data-pane='terminal']")).toBeHidden();
    // Back in the project, the three can act again.
    await page.getByTestId("project-head").first().click();
    await expect.poll(async () => (await menu(page))["terminal.new"]).toBe(true);
    expect((await menu(page))["file.new"]).toBe(true);
    expect((await menu(page))["file.untitled"]).toBe(true);
  });

  test("leaves the editor as it is with no project, never the chats folder's tree", async ({ page }) => {
    await newChat(page);
    await page.getByTestId("mode-editor").click();
    await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "editing");
    await expect(page.locator("section[data-pane='changes'] > header .title")).toHaveText("Files");
    await expect(page.getByTestId("file-tree")).not.toContainText("chats");
    await expect(page.getByTestId("file-tree").getByRole("treeitem")).toHaveCount(0);
  });
});


test.describe("chat trust", () => {
  test("asks at every start while its folder holds files Chord did not write, and names them", async ({ page }) => {
    // The core gives a chat its folder's trust while the folder holds only
    // Chord's hooks, and asks at every start while it holds more, whatever
    // was trusted before.
    await installFakeCore(page, {
      open: [PROJECT],
      settings: { ...NO_WORKFLOW, integrated: ["claude-code"] },
      chatsForeign: ["AGENTS.md", "CLAUDE.md"],
    });
    await page.addInitScript(
      (folder) =>
        (window as unknown as { __integrated: { everyStart: Set<string> } }).__integrated.everyStart.add(folder),
      CHATS_FOLDER,
    );
    await page.goto("/");
    await page.getByTestId("chats-notice-dismiss").click();
    await line(page).click();
    const gate = page.getByTestId("trust-gate");
    await expect(gate).toContainText("Trust this folder?");
    await expect(gate).toContainText(CHATS_FOLDER);
    const foreign = page.getByTestId("trust-foreign");
    await expect(foreign).toBeVisible();
    await expect(foreign).toContainText("which every chat reads and which can run hooks and MCP servers on this machine: AGENTS.md, CLAUDE.md.");
    await expect(gate).not.toContainText("has not been told");
    const once = page.getByTestId("trust-once");
    await expect(once).toBeVisible();
    await expect(once).toContainText("Trust and start lets this chat start with them once. Nothing is recorded, so each chat asks again");
    // Inside the card, not spilling past it.
    const card = (await gate.locator(".card").boundingBox())!;
    for (const said of [foreign, once]) {
      const box = (await said.boundingBox())!;
      expect(box.x + box.width).toBeLessThanOrEqual(card.x + card.width);
      expect(box.y + box.height).toBeLessThanOrEqual(card.y + card.height);
    }
    await page.getByTestId("trust-folder").click();
    await expect(gate).toHaveCount(0);
    await expect(page.getByTestId("composer-input")).toBeEnabled();

    // The next chat asks again.
    await page.getByTestId("quick-chat-new").click();
    await expect(page.getByTestId("trust-gate")).toBeVisible();
    await expect(page.getByTestId("trust-foreign")).toContainText("AGENTS.md, CLAUDE.md");
  });

  test("names nothing on the card of a project's folder", async ({ page }) => {
    await installFakeCore(page, {
      open: [PROJECT],
      settings: { ...NO_WORKFLOW, integrated: ["claude-code"] },
      chatsForeign: ["CLAUDE.md"],
    });
    await page.addInitScript(
      (folder) =>
        (window as unknown as { __integrated: { untrusted: Set<string> } }).__integrated.untrusted.add(folder),
      PROJECT,
    );
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await expect(page.getByTestId("trust-gate")).toBeVisible();
    await expect(page.getByTestId("trust-foreign")).toHaveCount(0);
  });

});
