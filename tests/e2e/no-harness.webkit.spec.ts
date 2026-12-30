import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, installFakeCore, startNew } from "./fake";

// What the agent pane says where no harness is found on the machine.

const failures: string[] = [];
test.beforeEach(({ page }) => {
  failures.length = 0;
  page.on("pageerror", (error) => failures.push(String(error)));
});
test.afterEach(() => expect(failures).toEqual([]));

test.describe("with no harness on the machine", () => {
  const set = (page: Page, none: boolean) =>
    page.evaluate((none) => {
      (window as unknown as { __noAgents: boolean }).__noAgents = none;
    }, none);
  const reads = (page: Page) => page.evaluate(() => (window as unknown as { __setupFresh?: boolean[] }).__setupFresh ?? []);
  const lose = (page: Page) =>
    page.addInitScript(() => {
      (window as unknown as { __noAgents: boolean }).__noAgents = true;
    });
  const again = (page: Page) => page.getByTestId("retry-detect");
  const pane = (page: Page) => page.getByTestId("agent-status");

  test("lists each with its command in the middle, and goes on once one is found", async ({ page }) => {
    await lose(page);
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await expect(pane(page).getByRole("heading", { name: "Chord needs a coding agent" })).toBeVisible();
    await expect(pane(page)).toContainText(
      "Chord looked for claude, codex and agy on the PATH that your login shell sets up, and found none.",
    );
    const rows = pane(page).locator("[data-check]");
    await expect(rows).toHaveCount(3);
    await expect(rows.first()).toContainText("install claude");
    await expect(pane(page)).not.toContainText("Not found");
    const list = (await page.getByTestId("setup-lost").boundingBox())!;
    const card = (await page.locator("section[data-pane='agent']").boundingBox())!;
    expect(Math.abs(list.x + list.width / 2 - (card.x + card.width / 2))).toBeLessThan(2);

    // By keyboard, from the list to the button. The first check finds
    // nothing, and the list and the keyboard stay.
    await rows.last().getByRole("button", { name: "Copy the command" }).focus();
    await page.keyboard.press("Tab");
    await expect(again(page)).toBeFocused();
    await page.keyboard.press("Enter");
    await expect.poll(() => reads(page)).toEqual([false, true]);
    await expect(again(page)).toHaveText("Check again");
    await expect(again(page)).toBeFocused();
    await expect(rows).toHaveCount(3);

    // The second finds Claude Code.
    await set(page, false);
    await page.keyboard.press("Enter");
    await expect(pane(page)).toContainText("No session open in demo.");
    await expect(page.getByTestId("start-agent")).toBeFocused();
  });

  test("takes one press while it checks", async ({ page }) => {
    await lose(page);
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await expect(again(page)).toBeVisible();
    await again(page).evaluate((button: HTMLButtonElement) => {
      button.click();
      button.click();
    });
    await expect(again(page)).toHaveText("Check again");
    await expect.poll(() => reads(page)).toEqual([false, true]);
  });

  test("scrolls from its heading in a low window", async ({ page }) => {
    await page.setViewportSize({ width: 1000, height: 330 });
    await lose(page);
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await expect(page.getByRole("heading", { name: "Chord needs a coding agent" })).toBeInViewport({ ratio: 1 });
    await again(page).scrollIntoViewIfNeeded();
    await expect(again(page)).toBeInViewport({ ratio: 1 });
  });

  test("keeps the sentence at the foot of an open session", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], keepWorkspace: true });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await expect(page.getByTestId("session-row")).toHaveCount(1);
    await lose(page);
    await page.reload();
    await expect(page.getByTestId("session-row")).toHaveCount(1);
    await page.getByTestId("session-row").click();
    await expect(pane(page)).toContainText("None of claude, codex or agy was found on your PATH");
    await expect(again(page)).toHaveText("Check again");
    await expect(page.getByTestId("setup-lost")).toHaveCount(0);
    await set(page, false);
    await again(page).click();
    await expect(page.getByText("None of claude, codex or agy")).toHaveCount(0);
  });

  test("goes on by itself once one is found and the window comes forward", async ({ page }) => {
    await lose(page);
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await expect(again(page)).toBeVisible();
    // The welcome found one while this window was hidden behind it.
    await again(page).focus();
    await set(page, false);
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
    await expect(pane(page)).toContainText("No session open in demo.");
    await expect(page.getByTestId("start-agent")).toBeFocused();
    await expect(page.locator(`[data-row="project:${PROJECT}"]`).getByTestId("project-new-session")).toBeEnabled();
    // The login shell was not read for it.
    expect(await reads(page)).toEqual([false]);
  });

  test("says so where the check could not be made", async ({ page }) => {
    const unchecked = "Chord could not check this machine, so an agent may be here all the same.";
    const fail = (fails: boolean) =>
      page.evaluate((fails) => {
        (window as unknown as { __setupFails: boolean }).__setupFails = fails;
      }, fails);
    await lose(page);
    await page.addInitScript(() => {
      (window as unknown as { __setupFails: boolean }).__setupFails = true;
    });
    await installFakeCore(page, { open: [PROJECT] });
    await page.goto("/");
    await expect(pane(page)).toContainText(unchecked);
    await expect(pane(page)).not.toContainText("found none");

    await fail(false);
    await again(page).click();
    await expect(pane(page)).toContainText("and found none.");
    await expect(pane(page).locator("[data-check]")).toHaveCount(3);

    // The list it has stays when a later check cannot be made.
    await fail(true);
    await again(page).click();
    await expect(pane(page)).toContainText(unchecked);
    await expect(pane(page)).not.toContainText("found none");
    await expect(pane(page).locator("[data-check]")).toHaveCount(3);
  });

  for (const kind of ["conversation", "terminal"] as const) {
    test(`leaves the ${kind} on screen its room, and gives it the keyboard back`, async ({ page }) => {
      await installFakeCore(page, {
        open: [PROJECT],
        keepWorkspace: true,
        settings: { ...NO_WORKFLOW, integrated: kind === "conversation" ? ["claude-code"] : [] },
      });
      await page.goto("/");
      await page.getByTestId("start-agent").click();
      await startNew(page);
      await expect(page.getByTestId("session-row")).toHaveCount(1);
      await lose(page);
      await page.reload();
      await page.getByTestId("session-row").click();
      await expect(again(page)).toHaveText("Check again");

      const under = kind === "conversation" ? page.locator("[data-foot]:visible") : page.locator("[data-terminal]:visible").first();
      await expect(under).toBeVisible();
      await expect
        .poll(async () => {
          const above = (await under.boundingBox())!;
          const bar = (await pane(page).boundingBox())!;
          return above.y + above.height <= bar.y + 0.5;
        })
        .toBe(true);
      const card = (await page.locator("section[data-pane='agent']").boundingBox())!;
      const bar = (await pane(page).boundingBox())!;
      expect(bar.y + bar.height).toBeLessThanOrEqual(card.y + card.height + 0.5);

      await set(page, false);
      await again(page).focus();
      await page.keyboard.press("Enter");
      await expect(again(page)).toHaveCount(0);
      if (kind === "conversation") await expect(page.locator("[data-testid='composer-input']:visible")).toBeFocused();
      else await expect(page.locator("[data-terminal]:visible .xterm-helper-textarea")).toBeFocused();
    });
  }
});
