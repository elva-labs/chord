import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, sessionRowOf, startNew } from "./fake";

// The window tells the core every session it holds, with what another
// device that follows them needs: its run, whether it is a terminal,
// whether it is unread and what it waits on. A session another device read
// is marked read here.

interface Told {
  token: string;
  run: string | null;
  terminal: boolean;
  unread: boolean;
  waits: string | null;
}

/** The rows the window last told the core of. */
function lastTold(page: Page): Promise<Told[]> {
  return page.evaluate(
    () => (window as unknown as { __sessionsHere?: Told[][] }).__sessionsHere?.at(-1) ?? [],
  );
}

async function two(page: Page) {
  await installFakeCore(page);
  await page.goto("/");
  for (let n = 0; n < 2; n++) {
    await page.getByTestId("new-session").click();
    await startNew(page);
  }
  await expect(page.getByTestId("session-row")).toHaveCount(2);
}

test("a session another device read is marked read here, and the window says so", async ({ page }) => {
  await two(page);
  const first = sessionRowOf(page, 1);
  await sessionRowOf(page, 2).click();
  await first.click({ button: "right" });
  await page.getByTestId("session-menu-unread").click();
  await expect(first.locator(".dot")).toHaveClass(/unread/);

  let token = "";
  await expect
    .poll(async () => {
      const unread = (await lastTold(page)).find((row) => row.unread);
      token = unread?.token ?? "";
      return unread === undefined ? null : { terminal: unread.terminal, running: unread.run !== null };
    })
    .toEqual({ terminal: true, running: true });

  await page.evaluate(
    (token) =>
      (window as unknown as { __sessionsHeldRead: (event: { token: string }) => void }).__sessionsHeldRead({
        token,
      }),
    token,
  );
  await expect(first.locator(".dot")).not.toHaveClass(/unread/);
  await expect(first).toBeVisible();
  await expect.poll(async () => (await lastTold(page)).some((row) => row.unread)).toBe(false);
});
