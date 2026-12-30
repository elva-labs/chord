import { expect, test, type Page } from "@playwright/test";
import { PROJECT, columnsAtRest, installFakeCore, sessionBox, sessionRowOf, startNew } from "./fake";

async function open(page: Page, width: number, look = "modern") {
  await page.setViewportSize({ width, height: 720 });
  await installFakeCore(page, { open: [PROJECT], keepIntegrated: true, settings: { integrated: ["claude-code"], look } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
}

const file = (page: Page) => page.getByTestId("file-tree").getByRole("treeitem", { name: /^lib\.rs,/ });
const toggle = (page: Page) => page.getByTestId("toggle-right");

async function conversation(page: Page) {
  await expect(page.getByTestId("viewer")).toBeHidden();
  await expect(page.getByTestId("thread").filter({ visible: true })).toBeInViewport();
  await expect(toggle(page)).toBeInViewport();
  await expect(toggle(page)).toHaveAttribute("aria-pressed", "false");
}

for (const width of [560, 760, 1000, 1200]) {
  test(`hiding changes returns to the conversation at ${width} px`, async ({ page }) => {
    // At the two smallest widths the tree alone would already be folded.
    const look = width === 1000 || width === 760 ? "terminal" : "modern";
    await open(page, Math.max(width, 1000), look);
    await file(page).click();
    const viewer = page.getByTestId("viewer");
    await expect(viewer).toContainText("src/lib.rs");
    await page.setViewportSize({ width, height: 720 });
    const composer = page.getByTestId("composer-input");
    if (width <= 1000) await expect(composer).toBeHidden();
    else await expect(composer).toBeVisible();
    await expect(viewer).toBeInViewport();
    await columnsAtRest(page);

    await toggle(page).click();
    await conversation(page);
    await expect(composer).toBeFocused();
    await toggle(page).click();
    await expect(viewer).toBeInViewport();
    await file(page).click();
    await expect(viewer).toContainText("src/lib.rs");
    await page.keyboard.press("ControlOrMeta+\\");
    await conversation(page);
    await expect(composer).toBeFocused();
  });
}

test("the empty agent pane takes focus unless the corner has the keyboard", async ({ page }) => {
  await page.setViewportSize({ width: 1000, height: 720 });
  await installFakeCore(page, { open: [PROJECT], settings: { look: "terminal" } });
  await page.goto("/");
  await file(page).click();
  await expect(page.getByTestId("viewer")).toBeInViewport();
  await toggle(page).click();
  await expect(page.getByTestId("start-agent")).toBeFocused();

  await toggle(page).click();
  await expect(page.getByTestId("file-tree")).toBeFocused();
  await toggle(page).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("viewer")).toBeHidden();
  await expect(toggle(page)).toBeFocused();
});

test("hiding the viewer returns the keyboard to the file name in the answer", async ({ page }) => {
  await open(page, 760);
  await page.evaluate(`(() => {
    const f = window.__integrated;
    f.send("int-1", crypto.randomUUID(), "Which file?");
    f.startTurn("int-1");
    f.emit("int-1", { type: "text", block: "reply", parent: null, text: "See \`src/lib.rs\`.", done: true });
    f.endTurn("int-1");
  })()`);
  const name = page.getByTestId("agent-text").locator("code[data-file-link]");
  await name.click();
  await expect(page.getByTestId("viewer")).toContainText("src/lib.rs");
  await toggle(page).click();
  await conversation(page);
  await expect(name).toBeFocused();
});

test("a hidden pane leaves room for the conversation across resize, editor and restart", async ({ page }) => {
  await open(page, 1200);
  await file(page).click();
  await expect(page.getByTestId("viewer")).toContainText("src/lib.rs");
  await toggle(page).click();
  await conversation(page);
  await page.setViewportSize({ width: 760, height: 720 });
  await columnsAtRest(page);
  await conversation(page);

  await page.getByTestId("mode-editor").click();
  await expect(page.getByTestId("editor-column")).toBeInViewport();
  await page.getByTestId("mode-agent").click();
  await conversation(page);
  await page.reload();
  await conversation(page);
});

test("switching back to a session with a hidden viewer keeps the conversation visible", async ({ page }) => {
  await open(page, 1200);
  await page.getByTestId("new-session").click();
  await startNew(page);
  await expect(sessionBox(page, 2)).toHaveClass(/\bon\b/);
  await file(page).click();
  await expect(page.getByTestId("viewer")).toContainText("src/lib.rs");
  await page.setViewportSize({ width: 760, height: 720 });
  await expect(page.getByTestId("conversation").filter({ visible: true })).toHaveCount(0);
  await toggle(page).click();
  await conversation(page);

  await page.keyboard.press("ControlOrMeta+1");
  await sessionRowOf(page, 1).click();
  await expect(sessionBox(page, 1)).toHaveClass(/\bon\b/);
  await conversation(page);
  await sessionRowOf(page, 2).click();
  await expect(sessionBox(page, 2)).toHaveClass(/\bon\b/);
  await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
  await conversation(page);
});
