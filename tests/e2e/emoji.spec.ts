import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// Emojis typed by name in an integrated session's composer, and the system's
// palette on macOS, against the fake core. The handle of the first session
// the fake starts is int-1.

const H = "int-1";
const MOD = process.platform === "darwin" ? "Meta" : "Control";

async function openIntegrated(page: Page, options: { mac?: boolean } = {}) {
  await page.addInitScript(
    (platform) => Object.defineProperty(navigator, "platform", { get: () => platform }),
    options.mac ? "MacIntel" : "Linux x86_64",
  );
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeVisible();
  await page.getByTestId("composer-input").click();
}

const menu = (page: Page) => page.getByTestId("emoji-menu");
const rows = (page: Page) => page.getByTestId("emoji-menu-row");
const input = (page: Page) => page.getByTestId("composer-input");
const sent = async (page: Page) =>
  (
    await page.evaluate(
      () => (window as unknown as { __integrated: { calls: { method: string; text?: string }[] } }).__integrated.calls,
    )
  )
    .filter((call) => call.method === "send")
    .map((call) => call.text);
const palettes = (page: Page) =>
  page.evaluate(() => (window as unknown as { __emojiPalette?: number }).__emojiPalette ?? 0);

test.describe("emojis by name", () => {
  test("opens over the thread as wide as the composer, each row an emoji and its name, the best first", async ({
    page,
  }) => {
    await openIntegrated(page);
    await page.keyboard.type(":thin");
    await expect(menu(page)).toBeVisible();
    await expect(rows(page).first()).toContainText("🤔");
    await expect(rows(page).first()).toContainText("thinking");
    await expect(rows(page).first().locator("b")).toHaveText("thin");
    await expect(rows(page).first()).toHaveAttribute("aria-selected", "true");
    const box = (await menu(page).boundingBox())!;
    const composer = (await page.getByTestId("composer").boundingBox())!;
    expect(box.y + box.height).toBeLessThanOrEqual(composer.y);
    expect(box.x).toBeGreaterThanOrEqual(composer.x - 1);
    expect(box.x + box.width).toBeLessThanOrEqual(composer.x + composer.width + 1);
    await expect(input(page)).toHaveAttribute("aria-activedescendant", (await rows(page).first().getAttribute("id"))!);
  });

  test("lists an exact name before longer ones", async ({ page }) => {
    await openIntegrated(page);
    await page.keyboard.type(":smile");
    await expect(rows(page).first().getByTestId("emoji-name")).toHaveText(/smile$/);
    expect(await rows(page).count()).toBeGreaterThan(1);
  });

  test("takes the marked one with Enter or Tab, and the arrows move the mark", async ({ page }) => {
    await openIntegrated(page);
    await page.keyboard.type("go :rocke");
    await expect(menu(page)).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(input(page)).toHaveValue("go 🚀");
    expect(await sent(page)).toEqual([]);
    await page.keyboard.type(" :smil");
    await expect(menu(page)).toBeVisible();
    await page.keyboard.press("ArrowDown");
    await expect(rows(page).nth(1)).toHaveAttribute("aria-selected", "true");
    await page.keyboard.press("ArrowUp");
    await page.keyboard.press("Tab");
    await expect(input(page)).toHaveValue("go 🚀 😄");
    await page.keyboard.press("Enter");
    await expect.poll(() => sent(page)).toEqual(["go 🚀 😄"]);
  });

  test("a click takes a row, and Escape puts the menu away", async ({ page }) => {
    await openIntegrated(page);
    await page.keyboard.type(":tada");
    await rows(page).first().click();
    await expect(input(page)).toHaveValue("🎉");
    await expect(input(page)).toBeFocused();
    await page.keyboard.type(" :tad");
    await expect(menu(page)).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(menu(page)).toHaveCount(0);
    await expect(input(page)).toHaveValue("🎉 :tad");
  });

  test("a name typed in full turns into its emoji at the closing colon, and one undo brings the text back", async ({
    page,
  }) => {
    await openIntegrated(page);
    await page.keyboard.type("so :thinking_face:");
    await expect(input(page)).toHaveValue("so 🤔");
    await page.keyboard.press(`${MOD}+z`);
    await expect(input(page)).toHaveValue("so :thinking_face:");
    await page.keyboard.press("End");
    await page.keyboard.type(" and :+1:");
    await expect(input(page)).toHaveValue("so :thinking_face: and 👍");
  });

  test("Enter sends as before when the menu is closed or nothing matches", async ({ page }) => {
    await openIntegrated(page);
    await page.keyboard.type("a :zzzzqq");
    await expect(page.getByTestId("composer-input")).toHaveValue("a :zzzzqq");
    await expect(menu(page)).toHaveCount(0);
    await page.keyboard.press("Enter");
    await expect.poll(() => sent(page)).toEqual(["a :zzzzqq"]);
  });

  for (const text of [
    "std::thread",
    "12:30",
    "key: value",
    "see http://example.com",
    ":)",
    "::smile",
    "x{{secret:NAME}}",
    "`code :smile",
    ":s",
    "/foo:smile",
    "@src/a:smile",
  ])
    test(`leaves ${JSON.stringify(text)} alone`, async ({ page }) => {
      await openIntegrated(page);
      await page.keyboard.type(text);
      await expect(menu(page)).toHaveCount(0);
      await expect(input(page)).toHaveValue(text);
    });

  test("stays shut inside a fenced block and opens after it", async ({ page }) => {
    await openIntegrated(page);
    await input(page).fill("```\ncode :smile");
    await page.keyboard.type(" and :smi");
    await expect(menu(page)).toHaveCount(0);
    await input(page).fill("```\ncode\n``` :smi");
    await page.keyboard.type("l");
    await expect(menu(page)).toBeVisible();
  });

  test("has no palette entries off macOS", async ({ page }) => {
    await openIntegrated(page);
    await page.keyboard.type(":tada");
    await expect(menu(page)).toBeVisible();
    await expect(page.getByTestId("emoji-palette")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await page.getByTestId("more-chip").click();
    await expect(page.getByTestId("more-menu")).toBeVisible();
    await expect(page.getByTestId("more-option").filter({ hasText: "Emoji…" })).toHaveCount(0);
  });
});

test.describe("the system's emoji palette", () => {
  test("opens from the last row of the menu, taking the typed name out and leaving the keyboard in the box", async ({
    page,
  }) => {
    await openIntegrated(page, { mac: true });
    await page.keyboard.type("hi :tad");
    const last = rows(page).last();
    await expect(last).toHaveText("More emojis…");
    await last.click();
    await expect(input(page)).toHaveValue("hi ");
    await expect(input(page)).toBeFocused();
    await expect.poll(() => palettes(page)).toBe(1);
  });

  test("opens with the keyboard from the last row", async ({ page }) => {
    await openIntegrated(page, { mac: true });
    await page.keyboard.type(":tad");
    await page.keyboard.press("ArrowUp");
    await expect(rows(page).last()).toHaveAttribute("aria-selected", "true");
    await page.keyboard.press("Enter");
    await expect(input(page)).toHaveValue("");
    await expect.poll(() => palettes(page)).toBe(1);
    expect(await sent(page)).toEqual([]);
  });

  test("opens from Emoji… under Add in the plus menu, with the keyboard in the box", async ({ page }) => {
    await openIntegrated(page, { mac: true });
    await page.keyboard.type("hello");
    await page.getByTestId("more-chip").click();
    const entry = page.getByTestId("more-option").filter({ hasText: "Emoji…" });
    await expect(entry).toBeVisible();
    await entry.click();
    await expect(page.getByTestId("more-menu")).toHaveCount(0);
    await expect(input(page)).toBeFocused();
    await expect(input(page)).toHaveValue("hello");
    await expect.poll(() => palettes(page)).toBe(1);
  });

  test("what the palette types lands at the caret", async ({ page }) => {
    await openIntegrated(page, { mac: true });
    await page.keyboard.type("ab");
    await page.keyboard.press("ArrowLeft");
    await page.getByTestId("more-chip").click();
    await page.getByTestId("more-option").filter({ hasText: "Emoji…" }).click();
    await page.keyboard.insertText("😀");
    await expect(input(page)).toHaveValue("a😀b");
  });
});
