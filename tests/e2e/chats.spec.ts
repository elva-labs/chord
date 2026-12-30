import { expect, test, type Page } from "@playwright/test";
import { CHATS_FOLDER, NO_WORKFLOW, PROJECT, backgroundAtRest, installFakeCore, startNew } from "./fake";

/** Chats live outside projects and open in a floating conversation or the middle. */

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
  /** A new chat opened in the middle from its floating window. */
  async function newChat(page: Page) {
    await begin(page, []);
    await line(page).click();
    await page.getByRole("button", { name: "Open in the middle" }).click();
    await chatOnScreen(page);
  }
  const menu = (page: Page) =>
    page.evaluate(() => (window as unknown as { __menuEnabled?: Record<string, boolean> }).__menuEnabled ?? {});
  const MOD = process.platform === "darwin" ? "Meta" : "Control";

  test("says it is a chat outside any project, with its harness", async ({ page }) => {
    await newChat(page);
    await expect(page.getByTestId("shell").getByTestId("thread-intro")).toContainText(
      "A chat with Claude Code, outside any project.",
    );
  });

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

test("keeps the chats folder out of the projects", async ({ page }) => {
  await begin(page);
  await expect(page.getByTestId("project-section")).toHaveCount(1);
  await expect(page.locator(`${SESSIONS} [data-row='project:${CHATS_FOLDER}']`)).toHaveCount(0);
});

test("offers New chat beside New session in an empty project", async ({ page }) => {
  await begin(page);
  await expect(page.getByTestId("start-agent")).toBeVisible();
  await page.getByTestId("start-chat").click();
  await expect(page.getByTestId("quick-chats-window").getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("quick-chats-title")).toHaveText("New chat");
});

test("starts a chat from the palette command", async ({ page }) => {
  await begin(page);
  await page.keyboard.press("ControlOrMeta+Shift+p");
  await page.getByTestId("palette-field").fill("New chat");
  await page.getByTestId("palette-row").filter({ hasText: "New chat" }).first().click();
  await expect(page.getByTestId("palette")).toBeHidden();
  await expect(page.getByTestId("quick-chats-window").getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("quick-chats-title")).toHaveText("New chat");
});

test("finds past chats in their own go-to group", async ({ page }) => {
  await begin(page);
  await page.keyboard.press("ControlOrMeta+p");
  await page.getByTestId("palette-field").fill("invoice");
  const row = page.getByTestId("palette-row").filter({ hasText: "Invoice export formats" });
  await expect(row).toHaveAttribute("data-kind", "past");
  await expect(row.getByTestId("palette-detail")).toHaveText("chat");
  await row.click();
  await chatOnScreen(page);
  await expect(agentTitle(page)).toContainText("Invoice export formats");
});

test("searches every older chat by name and resumes it", async ({ page }) => {
  await begin(page, [...PAST, { id: "old-chat", title: "A much older conversation", modified: NOW - 86400 * 90, size: 2048 }, { id: "oldest-chat", title: "Oldest conversation", modified: NOW - 86400 * 100, size: 2048 }], { ...NO_WORKFLOW, integrated: ["claude-code"] });
  await line(page).click();
  await page.getByTestId("quick-chats-title").click();
  await expect(page.getByTestId("quick-chats-older")).toHaveText("1 older. Type to search them all.");
  await page.getByRole("textbox", { name: "Search chats" }).fill("much older");
  const row = page.getByTestId("quick-chat-past");
  await expect(row).toHaveCount(1);
  await row.click();
  await expect(page.getByTestId("quick-chats-title")).toContainText("A much older conversation");
  await expect(page.getByTestId("quick-chats-window").getByTestId("composer-input")).toBeFocused();
});

test("closing the floating chat returns to the project and keeps its terminal", async ({ page }) => {
  await begin(page, []);
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.locator(`${AGENT} [data-terminal]:visible`)).toBeVisible();
  await line(page).click();
  await page.getByTestId("quick-chats-header").getByRole("button", { name: "Close" }).click();
  await expect(page.locator(`${AGENT} [data-terminal]:visible`)).toBeVisible();
  await expect(page.getByTestId("chat-readout")).toBeHidden();
});

test.describe("sessions a chat starts", () => {
  test("are drawn in their own project and reachable from the chat", async ({ page }) => {
    await begin(page, [], { ...NO_WORKFLOW, integrated: ["claude-code"] });
    await line(page).click();

    await expect(page.getByTestId("composer-input")).toBeEnabled();

    // The chat's agent calls start, and the window, asked once for a
    // project of the user's, lets it.
    await page.evaluate(
      `(() => { const f = window.__integrated; f.startTurn("int-1");
         window.__startCall = f.startTool("int-1", "mcp__chord__start", { project: "${PROJECT}", prompt: "Look at the export" }, { kind: "mcp" }); })()`,
    );
    await page.evaluate(
      ({ cwd, project }) =>
        (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
          id: "c-1",
          tool: "start",
          arguments: { project, prompt: "Look at the export" },
          cwd,
          session: "integrated-session-1",
        }),
      { cwd: CHATS_FOLDER, project: PROJECT },
    );
    const allow = page.getByTestId("conduct-allow");
    await expect
      .poll(async () => {
        if (await allow.isVisible()) await allow.click();
        return (await answerTo(page, "c-1")) !== null;
      })
      .toBe(true);
    const content = (await answerTo(page, "c-1"))!.content!;
    expect(content).toMatch(/Started session \S+/);
    await page.evaluate((content) => {
      const f = (
        window as unknown as { __integrated: { finishTool(id: string, call: string, output: string): void; endTurn(id: string): void } }
      ).__integrated;
      f.finishTool("int-1", (window as unknown as { __startCall: string }).__startCall, content);
      f.endTurn("int-1");
    }, content);

    const project = page.getByTestId("project-section");
    await expect(project.getByTestId("chat-tag")).toBeVisible();
    await expect(page.getByTestId("started-session")).toHaveCount(1);
    await expect(page.getByTestId("open-started")).toBeVisible();

    await page.getByTestId("open-started").click();
    await expect(page.getByTestId("chat-readout")).toHaveCount(0);
    await project.getByTestId("chat-tag").click();
    await chatOnScreen(page);

    // The row's menu goes back to the chat as well, which the keyboard reaches.
    await page.getByTestId("open-started").click();
    await expect(page.getByTestId("chat-readout")).toHaveCount(0);
    await project.getByTestId("session-row").click({ button: "right" });
    await expect(page.getByTestId("session-menu-chat")).toHaveText("Go to chat");
    await page.getByTestId("session-menu-chat").click();
    await chatOnScreen(page);
  });
});
