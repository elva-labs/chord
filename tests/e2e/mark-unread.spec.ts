import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew, sessionRowOf } from "./fake";

const OTHER = "/home/ada/dev/other";

/**
 * A session's row menu marks it unread, and an unread row read: the row is
 * drawn as one that went unread by itself, with the line it last showed
 * under its name, and counts as waiting until the session is next opened.
 * The user did it, so nothing is said of it.
 */

const ROW = "[data-testid='session-row']";
const LINE = "Plugin in main-truck staged, need approvals";

/** A nameless row reads "New session", so "session N" is found by its number. */
const row = (page: Page, name: string) =>
  sessionRowOf(page, Number(name.replace("session ", "")));

/** Two terminal sessions, the second on screen. */
async function two(page: Page, open: string[] = [PROJECT]) {
  await installFakeCore(page, { open, settings: { chime: true } });
  await page.goto("/");
  const newSession = async () => {
    await page.getByTestId("new-session").click();
    await startNew(page);
  };
  await newSession();
  await expect(row(page, "session 1")).toContainText("running");
  await newSession();
  await expect(page.locator(ROW)).toHaveCount(2);
}

/** What the window asked the system to say, and how often it chimed. */
function said(page: Page): Promise<{ notified: number; chimes: number }> {
  return page.evaluate(() => {
    const fake = window as unknown as { __notified?: unknown[]; __chimes?: number };
    return { notified: fake.__notified?.length ?? 0, chimes: fake.__chimes ?? 0 };
  });
}

const weight = (page: Page, name: string) =>
  row(page, name)
    .locator(".label")
    .evaluate((label) => Number(getComputedStyle(label).fontWeight));

test("marks a read session unread from its menu, with its last line, until it is opened", async ({ page }) => {
  await two(page);
  await page.evaluate(
    (text) =>
      (window as unknown as { __notifyRequest: (request: unknown) => void }).__notifyRequest({
        text,
        cwd: "/home/ada/dev/demo",
        session: "session-1",
      }),
    LINE,
  );
  const first = row(page, "session 1");
  await expect(first.getByTestId("session-note")).toHaveText(LINE);
  const unreadWeight = await weight(page, "session 1");

  // Read, then away again: the line goes with the look.
  await first.click();
  await expect(first.locator(".dot")).not.toHaveClass(/unread/);
  await expect(first.getByTestId("session-note")).toHaveCount(0);
  await row(page, "session 2").click();
  const before = await said(page);

  await first.click({ button: "right" });
  const menu = page.getByTestId("session-menu");
  await expect(menu.getByRole("menuitem").first()).toHaveText("Mark as unread");
  await page.getByTestId("session-menu-unread").click();
  await expect(menu).toHaveCount(0);

  // Drawn as it was when it went unread by itself.
  await expect(first.locator(".dot")).toHaveClass(/unread/);
  await expect(first.getByTestId("session-note")).toHaveText(LINE);
  await expect(first.getByTestId("session-note")).toBeVisible();
  expect(await weight(page, "session 1")).toBe(unreadWeight);
  expect(await weight(page, "session 1")).toBeGreaterThan(await weight(page, "session 2"));
  // The line on a line of its own, under the name.
  const name = (await first.locator(".label").boundingBox())!;
  const note = (await first.getByTestId("session-note").boundingBox())!;
  expect(note.y).toBeGreaterThanOrEqual(name.y + name.height - 1);
  await expect(page.locator(`${ROW} .dot.unread`)).toHaveCount(1);
  expect(await said(page)).toEqual(before);

  // Unread, the menu offers the way back.
  await first.click({ button: "right" });
  await expect(menu.getByRole("menuitem").first()).toHaveText("Mark as read");
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);

  // Opening it reads it.
  await first.click();
  await expect(first.locator(".dot")).not.toHaveClass(/unread/);
  await expect(first.getByTestId("session-note")).toHaveCount(0);
  await expect(page.locator(`${ROW} .dot.unread`)).toHaveCount(0);
});

test("keeps the session on screen unread until the user leaves it and comes back", async ({ page }) => {
  await two(page);
  const second = row(page, "session 2");

  // From the keyboard: the menu key on the row under the cursor.
  await second.click({ button: "right" });
  await page.keyboard.press("Escape");
  await page.keyboard.press("Shift+F10");
  await expect(page.getByTestId("session-menu").getByRole("menuitem").first()).toHaveText("Mark as unread");
  await page.keyboard.press("Enter");
  await expect(second.locator(".dot")).toHaveClass(/unread/);

  // Still looking at it: the window losing focus and gaining it again, or
  // a click on its own row, reads nothing.
  await page.evaluate(() => {
    window.dispatchEvent(new Event("blur"));
    window.dispatchEvent(new Event("focus"));
  });
  await second.click();
  await expect(second.locator(".dot")).toHaveClass(/unread/);
  await expect(page.locator(`${ROW} .dot.unread`)).toHaveCount(1);

  // Away to the other and back.
  await row(page, "session 1").click();
  await expect(second.locator(".dot")).toHaveClass(/unread/);
  await second.click();
  await expect(second.locator(".dot")).not.toHaveClass(/unread/);
  await expect(page.locator(`${ROW} .dot.unread`)).toHaveCount(0);
});

test("marks an unread session read from its menu", async ({ page }) => {
  await two(page);
  await page.evaluate(() =>
    (window as unknown as { __notifyRequest: (request: unknown) => void }).__notifyRequest({
      text: "Over to you.",
      cwd: "/home/ada/dev/demo",
      session: "session-1",
    }),
  );
  const first = row(page, "session 1");
  await expect(first.locator(".dot")).toHaveClass(/unread/);
  await first.click({ button: "right" });
  await page.getByTestId("session-menu-read").click();
  await expect(first.locator(".dot")).not.toHaveClass(/unread/);
  await expect(first.getByTestId("session-note")).toHaveCount(0);
  await expect(page.locator(`${ROW} .dot.unread`)).toHaveCount(0);
});

/** A hook's word on a session, by its id. */
const hook = (page: Page, sessionId: string, kind: string, note?: string) =>
  page.evaluate(
    ({ sessionId, kind, note }) =>
      (window as unknown as { __sessionEvent: (event: unknown) => void }).__sessionEvent({ sessionId, kind, note }),
    { sessionId, kind, note },
  );

const focus = (page: Page, on: boolean) =>
  page.evaluate((on) => window.dispatchEvent(new Event(on ? "focus" : "blur")), on);

test("ends the mark on screen when the user writes to it, and announces news with its own line", async ({ page }) => {
  await two(page);
  const second = row(page, "session 2");
  await hook(page, "session-2", "prompt");
  await hook(page, "session-2", "stop", "First turn line.");
  await second.click({ button: "right" });
  await page.getByTestId("session-menu-unread").click();
  await expect(second.getByTestId("session-note")).toHaveText("First turn line.");

  // A prompt hook can also come from a director. Submitting a line in
  // the terminal reads the session even before its hook arrives.
  const input = page.locator("section[data-pane='agent'] [data-testid='terminal']:not(.hidden) .xterm-helper-textarea");
  await input.focus();
  await expect(second.locator(".dot")).toHaveClass(/unread/);
  await page.keyboard.type("Continue");
  await page.keyboard.press("Enter");
  await expect(second.locator(".dot")).not.toHaveClass(/unread/);
  await hook(page, "session-2", "prompt");
  await focus(page, false);
  await hook(page, "session-2", "stop", "Done.");
  await expect(second.locator(".dot")).toHaveClass(/unread/);
  await focus(page, true);
  await expect(second.locator(".dot")).not.toHaveClass(/unread/);

  // Marked away from it, then a turn of its own ends: the new line, on the
  // row and in the notification.
  const first = row(page, "session 1");
  await hook(page, "session-1", "prompt");
  await hook(page, "session-1", "stop", "Old line.");
  await first.click();
  await second.click();
  await first.click({ button: "right" });
  await page.getByTestId("session-menu-unread").click();
  await expect(first.getByTestId("session-note")).toHaveText("Old line.");
  await focus(page, false);
  await hook(page, "session-1", "stop", "Background job done.");
  await expect(first.getByTestId("session-note")).toHaveText("Background job done.");
  await expect
    .poll(() =>
      page.evaluate(() => (window as unknown as { __notified?: { body: string }[] }).__notified?.at(-1)?.body),
    )
    .toBe("Background job done.");
});

test("leaves an unread session unread when its project is clicked", async ({ page }) => {
  await two(page, [PROJECT, OTHER]);
  const first = row(page, "session 1");
  const header = (path: string) => page.locator(`[data-row="project:${path}"]`);
  const agent = page.locator("section[data-pane='agent']");
  // Both sessions go unread while another project is in front.
  await header(OTHER).click();
  await expect(agent).toContainText("No session open in other.");
  await hook(page, "session-1", "stop", "First done.");
  await hook(page, "session-2", "stop", "Second done.");
  await expect(page.locator(`${ROW} .dot.unread`)).toHaveCount(2);

  await header(PROJECT).click();
  await expect(agent).toContainText("No session open in demo.");
  await expect(first.locator(".dot")).toHaveClass(/unread/);
  await expect(row(page, "session 2").locator(".dot")).toHaveClass(/unread/);
  await expect(page.locator(`${ROW} .dot.unread`)).toHaveCount(2);

  // The keyboard is on the header: Down to a row, Enter opens that one.
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "sessions");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("status-bar")).toHaveAttribute("data-focus", "agent");
  await expect(agent).not.toContainText("No session open");
  await expect(page.locator(`${ROW} .dot.unread`)).toHaveCount(1);
  await expect(page.locator(`${ROW} .dot.unread`)).toHaveCount(1);
});

test("news updates a collapsed project and a notification click marks it", async ({ page }) => {
  await two(page, [PROJECT, OTHER]);
  await page.locator(`[data-row="project:${OTHER}"]`).click();
  const project = page.locator(`[data-row="project:${PROJECT}"]`);
  await project.getByTestId("project-fold").click();
  await focus(page, false);
  await hook(page, "session-1", "permission");
  await hook(page, "session-2", "stop", "Second done.");
  const mark = project.getByTestId("project-summary");
  await expect(mark).toHaveAttribute("title", "1 asks, 1 done");
  await expect(mark).toHaveText("2");
  await expect(mark.locator(".dot")).toHaveClass(/permission/);
  const notice = () => page.evaluate(() =>
    (window as unknown as { __notified?: { body: string; id: string }[] })
      .__notified?.find(one => one.body === "Second done.")?.id,
  );
  await expect.poll(notice).toBeTruthy();
  const id = (await notice())!;
  await focus(page, true);
  await page.evaluate(id => (window as unknown as { __noticeClicked: (id: string) => void }).__noticeClicked(id), id);
  await expect(project).toHaveClass(/\bmarked\b/);
  await expect(project.getByTestId("project-fold")).toHaveAttribute("aria-expanded", "false");
  await project.getByTestId("project-fold").click();
  await expect(row(page, "session 2").locator("..")).toHaveClass(/\bon\b/);
  await expect(project).not.toHaveClass(/\bmarked\b/);
});
