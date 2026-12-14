import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, PROJECT, startNew } from "./fake";

/**
 * A fenced block in a message the user sent wraps prose and keeps the lines
 * of code, and stays inside the bubble with a scroll bar that takes up room.
 */

const EMAIL = "Thanks for the notes on the release, I have gone through them. ".repeat(4);
const CODE = `const long = "${"x".repeat(200)}";`;
const SAID = [
  "```",
  "Hi Sam,",
  "",
  EMAIL,
  "w".repeat(200),
  "```",
  "```ts",
  CODE,
  "```",
  "> ```ts",
  `> ${CODE}`,
  "> ```",
  "",
  "- item",
  "",
  "  ```ts",
  `  ${CODE}`,
  "  ```",
].join("\n");

async function send(page: Page, width: number, said: string) {
  await page.setViewportSize({ width, height: 900 });
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  // A bar that takes up room, as macOS draws with a mouse connected.
  await page.addStyleTag({ content: "::-webkit-scrollbar { width: 17px; height: 17px; background: silver }" });
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.getByTestId("composer-input").fill(said);
  await page.keyboard.press("Enter");
  const sent = page.getByTestId("user-message").getByTestId("sent-markdown");
  await expect(sent).toBeVisible();
  return sent;
}

/** How far the blocks reach below and beside the bubble. */
function outside(page: Page) {
  return page.getByTestId("user-message").evaluate((message) => {
    const bubble = message.querySelector(".bubble")!.getBoundingClientRect();
    return Math.max(
      ...[...message.querySelectorAll("pre")].map((pre) => {
        const box = pre.getBoundingClientRect();
        return Math.max(box.bottom - bubble.bottom, box.right - bubble.right, bubble.left - box.left);
      }),
    );
  });
}

for (const width of [1440, 760]) {
  test(`wraps prose and keeps the lines of code inside the bubble at ${width}px`, async ({ page }) => {
    const sent = await send(page, width, SAID);
    const prose = sent.locator("pre[data-wrap]");
    expect(await prose.evaluate((pre) => pre.scrollWidth - pre.clientWidth)).toBeLessThanOrEqual(0);
    expect((await prose.locator(".line").nth(2).boundingBox())!.height).toBeGreaterThan(
      2 * (await prose.locator(".line").first().boundingBox())!.height,
    );
    for (const code of await sent.locator("pre:not([data-wrap])").all())
      expect(await code.evaluate((pre) => pre.scrollWidth > pre.clientWidth)).toBe(true);
    await expect.poll(() => outside(page)).toBeLessThanOrEqual(0.5);
  });
}

test("grows the bubble around a block that ends the message", async ({ page }) => {
  await send(page, 1440, "```ts\n" + CODE + "\n```");
  await expect.poll(() => outside(page)).toBeLessThanOrEqual(0.5);
});
