import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, PROJECT } from "./fake";

// A machine asking to join, in the status bar's popover and on the Chord
// account page: presses that were not meant send nothing, and the keyboard
// has a place once a question is answered. It runs in WebKit as well, the
// app's webview on macOS.

const SECONDS = () => Math.floor(Date.now() / 1000);
const SIGNED_IN = { signedIn: true, login: "maja-lind", keys: "held", sync: { state: "running" } };
const asking = (pairing: string) => ({ pairing, platform: "macos", version: "1.0.0", created: SECONDS(), expires: SECONDS() + 600 });

type Win = Record<string, (value?: unknown) => void> & { __accountCalls: unknown[][] };
const tell = (page: Page, name: string, value?: unknown) =>
  page.evaluate(([name, value]) => void (window as unknown as Win)[name as string](value), [name, value] as const);
const calls = (page: Page) => page.evaluate(() => (window as unknown as Win).__accountCalls);
const id = (page: Page, testid: string) => page.getByTestId(testid);
const overview = (page: Page, fields: object) => tell(page, "__setAccountOverview", { ...SIGNED_IN, ...fields });

async function open(page: Page, where: "popover" | "page") {
  await installFakeCore(page, { open: [PROJECT] });
  await page.goto("/");
  await page.waitForFunction(() => "__openSettings" in window);
  await overview(page, {});
  if (where === "popover") return;
  await tell(page, "__openSettings");
  await id(page, "settings-tab-chordAccount").click();
  await expect(id(page, "settings-chord-account")).toBeVisible();
}

/** Every approval fails, and is counted. */
const refuse = (page: Page) =>
  page.evaluate(() => {
    const w = window as unknown as { __CHORD_CORE__: Record<string, unknown>; __sent: number };
    w.__sent = 0;
    w.__CHORD_CORE__.accountRequestApprove = async () => {
      w.__sent++;
      throw new Error("the server said no");
    };
  });

const PLACES = [
  { where: "popover", code: "account-request-code", approve: "account-request-approve", notMe: "account-request-not-me", answer: "account-answer", button: "account-answer-button" },
  { where: "page", code: "request-row-code", approve: "request-row-approve", notMe: "request-row-not-me", answer: "answer-row", button: "answer-row-button" },
] as const;

for (const { where, code, approve, notMe, answer, button } of PLACES) {
  test.describe(`on the ${where}`, () => {
    test("a held Enter sends the code once, and a failure leaves the keyboard", async ({ page }) => {
      await open(page, where);
      await refuse(page);
      await overview(page, { requests: [asking("p1")] });
      await id(page, code).fill("482913");
      await id(page, code).focus();
      await page.keyboard.down("Enter");
      await expect(page.getByRole("alert")).toContainText("The answer did not go through.");
      for (let i = 0; i < 5; i++) await page.keyboard.down("Enter");
      await page.keyboard.up("Enter");
      expect(await page.evaluate(() => (window as unknown as { __sent: number }).__sent)).toBe(1);
      await id(page, approve).focus();
      await page.keyboard.press("Enter");
      await expect.poll(() => page.evaluate(() => (window as unknown as { __sent: number }).__sent)).toBe(2);
      await expect(id(page, approve)).toHaveAttribute("aria-disabled", "false");
      await expect(id(page, approve)).toBeFocused();
    });

    test("Escape works once a question is answered from the keyboard", async ({ page }) => {
      await open(page, where);
      await overview(page, { requests: [asking("p1")] });
      await id(page, code).fill("482913");
      await id(page, approve).focus();
      await page.keyboard.press("Enter");
      await expect(id(page, answer)).toHaveAttribute("data-state", "waiting");
      await expect(id(page, where === "popover" ? "account-popover" : "settings-chord-account")).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(id(page, answer)).toHaveCount(0);
    });

    test("the second click of two opens nothing more", async ({ page }) => {
      await open(page, where);
      await overview(page, { requests: [asking("p1")] });
      await id(page, notMe).click();
      const github = id(page, button).filter({ hasText: "Open GitHub" });
      await github.dblclick();
      expect(await page.evaluate(() => (window as unknown as { __openedUrls: string[] }).__openedUrls)).toHaveLength(1);
    });

    test("a request that goes while its code is typed says so", async ({ page }) => {
      await open(page, where);
      await overview(page, { requests: [asking("p1")] });
      await id(page, code).fill("4829");
      await overview(page, {});
      await expect(id(page, answer)).toContainText("The machine no longer asks");
      await id(page, button).click();
      await expect(id(page, answer)).toHaveCount(0);
      expect(await calls(page)).toEqual([]);
    });
  });
}

test("in the popover, a second press does not answer the next machine", async ({ page }) => {
  await open(page, "popover");
  await overview(page, { requests: [asking("p1"), asking("p2"), asking("p3")] });
  await id(page, "account-request-not-me").dblclick();
  await expect.poll(() => calls(page)).toEqual([["requestNotMe", "p1"]]);
  await id(page, "account-request-not-me").focus();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await expect(id(page, "account-popover")).toBeFocused();
  expect(await calls(page)).toEqual([["requestNotMe", "p1"], ["requestNotMe", "p2"]]);
});
