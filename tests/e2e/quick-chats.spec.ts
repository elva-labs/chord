import { test, expect } from "@playwright/test";
import { installFakeCore, NO_WORKFLOW, PROJECT, startNew } from "./fake";

for (const look of ["modern", "terminal"]) for (const palette of ["light", "dark", "rose"]) {
  test(`${look} ${palette}: window gap, focus and escape`, async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, look, appearance: palette === "light" ? "light" : "dark" } });
    await page.goto("/");
    if (palette === "rose") await page.evaluate(() => {
      document.documentElement.style.setProperty("--accent", "#e98fb5");
      
    });
    const bubble = page.getByTestId("quick-chats-bubble");
    await expect(bubble).toBeVisible();
    await bubble.click();
    const panel = page.getByTestId("quick-chats-window");
    await expect(panel).toBeVisible();
    const input = panel.getByTestId("composer-input");
    await expect(input).toBeFocused();
    await expect.poll(async () => {
      const a = await panel.boundingBox(), b = await bubble.boundingBox();
      return Math.round(b!.y - a!.y - a!.height);
    }).toBe(8);
    await panel.evaluate(async el => { await Promise.all(el.getAnimations().map(a => a.finished)); });
    await page.screenshot({ path: `/tmp/chord-quick-chats-build/quick-chats-${look}-${palette}.png` });
    await page.setViewportSize({ width: 800, height: 620 });
    await expect.poll(async () => (await panel.boundingBox())!.y).toBeGreaterThanOrEqual(7);
    await expect.poll(async () => {
      const a = (await panel.boundingBox())!, b = (await bubble.boundingBox())!;
      return Math.round(b.y - a.y - a.height);
    }).toBe(8);
    await input.press(process.platform === "darwin" ? "Meta+k" : "Control+k");
    await expect(panel.getByRole("textbox", { name: "Search chats" })).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(input).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(panel).toBeHidden();
    await expect(bubble).toBeFocused();
  });
}

for (const mode of ["folded", "compact", "reduced", "narrow"]) {
  test(`${mode}: anchor and visibility`, async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, compact: mode === "compact" } });
    if (mode === "reduced") await page.emulateMedia({ reducedMotion: "reduce" });
    await page.goto("/");
    const bubble = page.getByTestId("quick-chats-bubble");
    await expect(bubble).toBeVisible();
    if (mode === "narrow") {
      const splitter = page.getByRole("separator", { name: "Resize projects and sessions" });
      const rect = (await splitter.boundingBox())!;
      await page.mouse.move(rect.x + rect.width / 2, rect.y + rect.height / 2);
      await page.mouse.down();
      await page.mouse.move(220, rect.y + rect.height / 2);
      await page.mouse.up();
    }
    if (mode === "folded") await page.keyboard.press("ControlOrMeta+b");
    await bubble.click();
    const panel = page.getByTestId("quick-chats-window");
    await expect(panel.getByTestId("composer-input")).toBeFocused();
    if (mode === "reduced") await expect(panel).toHaveCSS("animation-name", "fade");
    await expect.poll(async () => {
      const a = (await panel.boundingBox())!;
      const b = (await (mode === "compact" ? page.getByTestId("status-bar") : bubble).boundingBox())!;
      return Math.round(b.y - a.y - a.height);
    }).toBe(8);
    await panel.evaluate(async el => { await Promise.all(el.getAnimations().map(a => a.finished)); });
    await page.screenshot({ path: `/tmp/chord-quick-chats-build/quick-chats-${mode}.png` });
    await page.locator("section[data-pane=agent] > header").click();
    await expect(panel).toBeVisible();
  });
}

test("an unread answer and a permission mark only their chat", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.goto("/");
  const bubble = page.getByTestId("quick-chats-bubble");
  await bubble.click();
  const panel = page.getByTestId("quick-chats-window");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await expect.poll(() => page.evaluate(() => (window as any).__integrated.calls.filter((c: any) => c.method === "start").length)).toBe(1);
  await panel.getByRole("button", { name: "Put away" }).click();
  await page.evaluate(() => {
    const fake = (window as any).__integrated;
    const id = fake.calls.find((c: any) => c.method === "start").id;
    fake.turn(id, "An answer for you");
  });
  await expect(page.getByTestId("quick-chats-unread")).toBeVisible();
  await bubble.click();
  await expect(panel).toContainText("An answer for you");
  await expect(page.getByTestId("quick-chats-unread")).toBeHidden();
  await panel.getByRole("button", { name: "Put away" }).click();
  await page.evaluate(() => {
    const fake = (window as any).__integrated;
    fake.ask(fake.calls.find((c: any) => c.method === "start").id, "Bash", { command: "pwd" });
  });
  await expect(page.getByTestId("quick-chats-asking")).toBeVisible();
  await bubble.click();
  await expect(panel).toBeVisible();
});

test("the global chord, local new, full size and Float preserve drafts", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: NO_WORKFLOW });
  await page.goto("/");
  await expect(page.getByTestId("quick-chats-bubble")).toBeVisible();
  const chord = process.platform === "darwin" ? "Meta+Shift+c" : "Control+Shift+m";
  await page.keyboard.press(chord);
  const panel = page.getByTestId("quick-chats-window");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await panel.getByTestId("composer-input").fill("Keep this draft");
  await page.keyboard.press(chord);
  await expect(panel).toBeHidden();
  await page.keyboard.press(chord);
  await expect(panel.getByTestId("composer-input")).toHaveValue("Keep this draft");
  await panel.getByRole("button", { name: "Open in the middle" }).click();
  await expect(panel).toBeHidden();
  await page.getByTestId("float-chat").click();
  await expect(panel.getByTestId("composer-input")).toHaveValue("Keep this draft");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
  await page.keyboard.press("ControlOrMeta+n");
  await expect(panel.getByTestId("composer-input")).toHaveValue("");
  await expect(panel.getByTestId("composer-input")).toBeFocused();
});

test("focus can work beside the chat and Escape stops a turn first", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  const middle = page.locator("section[data-pane=agent] [data-testid=composer-input]:visible");
  await expect(middle).toBeFocused();
  const chord = process.platform === "darwin" ? "Meta+Shift+c" : "Control+Shift+m";
  await page.keyboard.press(chord);
  const panel = page.getByTestId("quick-chats-window");
  const input = panel.getByTestId("composer-input");
  await expect(input).toBeFocused();
  await middle.click();
  await expect(middle).toBeFocused();
  await expect(panel).toBeVisible();
  await page.keyboard.press(chord);
  await expect(input).toBeFocused();
  await expect.poll(() => page.evaluate(() => (window as any).__integrated.calls.filter((c: any) => c.method === "start").length)).toBe(2);
  await page.evaluate(() => {
    const fake = (window as any).__integrated;
    fake.startTurn(fake.calls.filter((c: any) => c.method === "start").at(-1).id);
  });
  await expect(panel.getByTestId("stop")).toBeVisible();
  await input.press("Escape");
  await expect.poll(() => page.evaluate(() => (window as any).__integrated.calls.some((c: any) => c.method === "interrupt"))).toBe(true);
  await expect(panel).toBeVisible();
  await expect(panel.getByTestId("stop")).toBeHidden();
  await input.press("Escape");
  await expect(panel).toBeHidden();
  await expect(middle).toBeFocused();
});
