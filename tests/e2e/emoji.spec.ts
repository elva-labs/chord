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
    await expect(menu(page)).toHaveCount(0);
    await page.keyboard.press(`${MOD}+Shift+z`);
    await expect(input(page)).toHaveValue("so 🤔");
    await page.keyboard.press(`${MOD}+z`);
    // The caret is after the name, so typing goes on from there.
    await page.keyboard.type(" and :+1:");
    await expect(input(page)).toHaveValue("so :thinking_face: and 👍");
  });

  test("one undo after a pick brings the typed name back with the caret after it", async ({ page }) => {
    await openIntegrated(page);
    await page.keyboard.type("go :rocke");
    await expect(menu(page)).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(input(page)).toHaveValue("go 🚀");
    await page.keyboard.press(`${MOD}+z`);
    await expect(input(page)).toHaveValue("go :rocke");
    await page.keyboard.type("ts");
    await expect(input(page)).toHaveValue("go :rockets");
  });

  // WebKit undoes what one key did as one, and groups it with the typing
  // before it, so the emoji goes in after the colon's own event is over.
  test("puts the emoji of a closed name in after the colon's own event", async ({ page }) => {
    await openIntegrated(page);
    await page.evaluate(() => {
      const seen: string[] = ((window as unknown as { __inputs: string[] }).__inputs = []);
      window.addEventListener("input", (e) => seen.push((e.target as HTMLTextAreaElement).value));
    });
    await page.keyboard.type(":tada:");
    await expect(input(page)).toHaveValue("🎉");
    expect(await page.evaluate(() => (window as unknown as { __inputs: string[] }).__inputs)).toContain(":tada:");
  });

  test("keeps what is typed right after a closed name, the caret after it", async ({ page }) => {
    await openIntegrated(page);
    await page.keyboard.type("a :tada: b :rocke");
    await expect(input(page)).toHaveValue("a 🎉 b :rocke");
    await expect(menu(page)).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(input(page)).toHaveValue("a 🎉 b 🚀");
  });

  test("leaves a pasted name alone, and Enter sends it", async ({ page }) => {
    await openIntegrated(page);
    // The list is in, so nothing but the rule keeps the menu shut.
    await page.keyboard.type(":tada: ");
    await expect(input(page)).toHaveValue("🎉 ");
    await page.evaluate(() => {
      const field = document.querySelector<HTMLTextAreaElement>("[data-testid='composer-input']")!;
      field.setRangeText("use :rocket: and :key", field.value.length, field.value.length, "end");
      field.dispatchEvent(new InputEvent("input", { inputType: "insertFromPaste", bubbles: true }));
    });
    await expect(input(page)).toHaveValue("🎉 use :rocket: and :key");
    await expect(menu(page)).toHaveCount(0);
    await page.keyboard.press("Enter");
    await expect.poll(() => sent(page)).toEqual(["🎉 use :rocket: and :key"]);
  });

  test("stays shut while the caret only passes a name", async ({ page }) => {
    await openIntegrated(page);
    await page.keyboard.type("rename :key to");
    for (let step = 0; step < 3; step += 1) await page.keyboard.press("ArrowLeft");
    await expect(input(page)).toHaveJSProperty("selectionStart", 11);
    await expect(menu(page)).toHaveCount(0);
    await page.keyboard.press("Backspace");
    await expect(menu(page)).toBeVisible();
  });

  test("stays shut while an input method composes, and opens once it is done", async ({ page, browserName }) => {
    test.skip(browserName !== "chromium", "composes through the DevTools protocol");
    await openIntegrated(page);
    const ime = await page.context().newCDPSession(page);
    await ime.send("Input.imeSetComposition", { text: ":tad", selectionStart: 4, selectionEnd: 4 });
    await expect(input(page)).toHaveValue(":tad");
    await expect(menu(page)).toHaveCount(0);
    await ime.send("Input.insertText", { text: ":tad" });
    await page.keyboard.type("a");
    await expect(menu(page)).toBeVisible();
  });

  test("leaves a name in a command for the shell as typed", async ({ page }) => {
    await openIntegrated(page);
    await page.keyboard.type("!echo :tada: :tad");
    await expect(page.getByTestId("composer-bang")).toBeVisible();
    await expect(input(page)).toHaveValue("!echo :tada: :tad");
    await expect(menu(page)).toHaveCount(0);
  });

  test("reads the list only once a colon starts a name", async ({ page }) => {
    const asked: string[] = [];
    page.on("request", (request) => {
      if (request.url().includes("emojis.json")) asked.push(request.url());
    });
    await openIntegrated(page);
    await page.keyboard.type("std::thread at 12:30, key: value");
    await expect(input(page)).toHaveValue("std::thread at 12:30, key: value");
    expect(asked).toEqual([]);
    await page.keyboard.type(" :tad");
    await expect(menu(page)).toBeVisible();
    expect(asked).toHaveLength(1);
  });

  test("sends the emoji, names the session with it, and a placeholder keeps its place after it", async ({ page }) => {
    await openIntegrated(page);
    await page.keyboard.type(":tada: use {{secret:DB_PASSWORD}} :rocke");
    await expect(menu(page)).toBeVisible();
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("composer-secret")).toHaveText(/DB_PASSWORD/);
    await page.keyboard.press("Enter");
    const text = "🎉 use {{secret:DB_PASSWORD}} 🚀";
    await expect.poll(() => sent(page)).toEqual([text]);
    const message = page.getByTestId("user-message");
    await expect(message).toContainText("🎉 use");
    await expect(message.getByTestId("message-secret")).toHaveText("DB_PASSWORD");
    await expect(page.getByTestId("session-row").first()).toContainText("🎉 use");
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
    "at :30",
    "port :8080",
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
    await expect(menu(page)).toBeVisible();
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

  test("is asked for only once a frame has passed with the keyboard in the box, when macOS knows of it", async ({
    page,
  }) => {
    await openIntegrated(page, { mac: true });
    await page.getByTestId("more-chip").click();
    const entry = page.getByTestId("more-option").filter({ hasText: "Emoji…" });
    await expect(entry).toBeVisible();
    await page.evaluate(() => {
      const w = window as unknown as { __frames?: number; __framesAtAsk?: number };
      document.querySelector("[data-testid='composer-input']")?.addEventListener("focus", () => {
        w.__frames = 0;
        requestAnimationFrame(() => (w.__frames = 1));
      });
      let asked = 0;
      Object.defineProperty(window, "__emojiPalette", {
        get: () => asked,
        set: (times: number) => {
          asked = times;
          w.__framesAtAsk = w.__frames;
        },
      });
    });
    await entry.click();
    await expect.poll(() => palettes(page)).toBe(1);
    expect(await page.evaluate(() => (window as unknown as { __framesAtAsk?: number }).__framesAtAsk)).toBe(1);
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
