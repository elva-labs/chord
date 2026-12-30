import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, installFakeCore, startNew } from "./fake";

// What a conversation with nothing in it says to somebody new.

const MORE = "Ask it to show you a file, open the app it builds beside you, or start another session.";
const CHAT_MORE = "Ask it anything, or to start a session in one of your projects.";
const shown = (page: Page, id: string) => page.locator(`[data-testid='${id}']:visible`);
const counted = (page: Page) => page.evaluate(() => localStorage.getItem("chord.firstConversations"));

const failures: string[] = [];
test.beforeEach(({ page }) => {
  failures.length = 0;
  page.on("pageerror", (error) => failures.push(String(error)));
});
test.afterEach(() => expect(failures).toEqual([]));

test.describe("a new conversation", () => {
  async function open(page: Page, began: number | null = null) {
    await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] } });
    if (began !== null)
      await page.addInitScript((began) => localStorage.setItem("chord.firstConversations", String(began)), began);
    await page.goto("/");
    await expect.poll(() => counted(page)).toBe(String(began ?? 0));
  }

  async function another(page: Page) {
    await page.locator(`[data-row="project:${PROJECT}"]`).getByTestId("project-new-session").click();
    await startNew(page);
  }

  test("says what to ask for, quieter, under its first line, until something is said", async ({ page }) => {
    await open(page);
    await another(page);
    const intro = shown(page, "thread-intro");
    const more = shown(page, "thread-intro-more");
    await expect(more).toHaveText(MORE);
    await expect(intro).toHaveText(`A new Claude Code session in demo, with your own login and settings.${MORE}`);
    // On a line of its own, in a quieter ink, and nothing to press.
    const first = (await intro.boundingBox())!;
    const second = (await more.boundingBox())!;
    expect(second.y).toBeGreaterThan(first.y + 12);
    const inks = await intro.evaluate((el) => [getComputedStyle(el).color, getComputedStyle(el.lastElementChild!).color]);
    expect(inks[0]).not.toBe(inks[1]);
    await expect(intro.locator("button, a")).toHaveCount(0);

    await shown(page, "composer-input").fill("Show me where orders are sorted");
    await page.keyboard.press("Enter");
    await expect(shown(page, "user-message")).toHaveCount(1);
    await expect(intro).toHaveCount(0);
    expect(await counted(page)).toBe("1");
  });

  test("shows it in the fifth and not in the sixth", async ({ page }) => {
    await open(page, 4);
    await another(page);
    await expect(shown(page, "thread-intro-more")).toHaveText(MORE);
    await shown(page, "composer-input").fill("Hello");
    await page.keyboard.press("Enter");
    await expect(shown(page, "user-message")).toHaveCount(1);

    await another(page);
    await expect(shown(page, "thread-intro")).toHaveText("A new Claude Code session in demo, with your own login and settings.");
  });

  test("counts a conversation at its first message only", async ({ page }) => {
    await open(page);
    await another(page);
    await expect(shown(page, "thread-intro-more")).toHaveText(MORE);
    expect(await counted(page)).toBe("0");
    for (const [at, words] of ["Hello", "And again", "Once more"].entries()) {
      await shown(page, "composer-input").fill(words);
      await page.keyboard.press("Enter");
      await expect(shown(page, "user-message")).toHaveCount(at + 1);
      expect(await counted(page)).toBe("1");
    }
    await another(page);
    await expect(shown(page, "thread-intro-more")).toHaveText(MORE);
    expect(await counted(page)).toBe("1");
  });

  test("never shows it on a machine that already has sessions", async ({ page }) => {
    await installFakeCore(page, {
      open: [PROJECT],
      keepWorkspace: true,
      settings: { ...NO_WORKFLOW, integrated: ["claude-code"] },
    });
    await page.goto("/");
    await expect.poll(() => counted(page)).toBe("0");
    await another(page);
    await shown(page, "composer-input").fill("Hello");
    await page.keyboard.press("Enter");
    await expect(shown(page, "user-message")).toHaveCount(1);
    // As a machine whose sessions are older than the count.
    await page.evaluate(() => localStorage.removeItem("chord.firstConversations"));
    await page.reload();
    await expect.poll(() => counted(page)).toBe("5");
    await another(page);
    await expect(shown(page, "thread-intro")).toHaveText("A new Claude Code session in demo, with your own login and settings.");
  });

  test("goes from an open one when another uses up the fifth", async ({ page }) => {
    await open(page, 4);
    await another(page);
    const session = page.locator("section[data-pane='agent']");
    await expect(session.getByTestId("thread-intro-more")).toHaveText(MORE);
    await page.getByTestId("quick-chats-bubble").click();
    const window = page.getByTestId("quick-chats-window");
    await expect(window.getByTestId("thread-intro-more")).toHaveText(CHAT_MORE);
    await window.getByTestId("composer-input").fill("Hello");
    await page.keyboard.press("Enter");
    await expect(window.getByTestId("user-message")).toHaveCount(1);
    expect(await counted(page)).toBe("5");
    await expect(session.getByTestId("thread-intro")).toHaveText("A new Claude Code session in demo, with your own login and settings.");
  });

  test("is not said by an added harness, which has none of Chord's tools", async ({ page }) => {
    await page.addInitScript(() => {
      (window as unknown as { __manifests: unknown[] }).__manifests = [
        { file: "grok.toml", id: "grok", product: "Grok Build", binary: "grok", on: true, running: true, pending: false, integrated: true },
      ];
    });
    await installFakeCore(page, {
      open: [PROJECT],
      agents: ["grok"],
      integrable: ["grok"],
      settings: { ...NO_WORKFLOW, integrated: ["grok"] },
    });
    await page.goto("/");
    await expect.poll(() => counted(page)).toBe("0");
    await another(page);
    await expect(shown(page, "thread-intro")).toHaveText("A new Grok Build session in demo, with your own login and settings.");
  });

  test("tells what a chat is, and what to ask one for", async ({ page }) => {
    await open(page);
    const bubble = page.getByTestId("quick-chats-bubble");
    await bubble.hover();
    await expect(page.locator("#quick-chats-tip")).toBeVisible();
    await expect(page.locator("#quick-chats-tip")).toContainText("New chat, outside any project");
    await bubble.click();
    const window = page.getByTestId("quick-chats-window");
    await expect(window.getByTestId("thread-intro-more")).toHaveText(CHAT_MORE);
    await expect(window.getByTestId("thread-intro")).toHaveText(`A chat with Claude Code, outside any project.${CHAT_MORE}`);
  });
});
