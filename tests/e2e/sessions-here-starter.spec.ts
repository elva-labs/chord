import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// What the window tells the core of the sessions it holds: a session
// another session started names its starter's token, so the account lists
// it through its starter on the user's other machines, and a session the
// user started names none.

interface Told {
  token: string;
  title: string | null;
  starter: string | null;
}

/** A call on one of the conductor's tools, as the core delivers one. */
function conduct(page: Page, request: { id: string; tool: string; arguments?: Record<string, unknown>; session: string }) {
  return page.evaluate(
    ({ project, request }) =>
      (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
        id: request.id,
        tool: request.tool,
        arguments: request.arguments ?? {},
        cwd: project,
        session: request.session,
      }),
    { project: PROJECT, request },
  );
}

/** The sessions the window last told the core of. */
function told(page: Page): Promise<Told[]> {
  return page.evaluate(() => (window as unknown as { __sessionsHere?: Told[][] }).__sessionsHere?.at(-1) ?? []);
}

test("a session another started is told to the core with its starter's token", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.locator("[data-testid='conversation'].active").getByTestId("composer-input")).toBeEnabled();
  await conduct(page, {
    id: "c-start",
    tool: "start",
    arguments: { project: PROJECT, prompt: "Fix the flaky cache test", name: "Fix the cache" },
    session: "integrated-session-1",
  });
  await expect(page.locator("section[data-pane='sessions'] [data-testid='started-session']", { hasText: "Fix the cache" })).toBeVisible();

  await expect.poll(async () => (await told(page)).length).toBe(2);
  const rows = await told(page);
  const started = rows.find((row) => row.title === "Fix the cache");
  const starter = rows.find((row) => row !== started);
  expect(started).toBeDefined();
  expect(starter).toBeDefined();
  expect(starter!.starter).toBeNull();
  await expect.poll(async () => (await told(page)).find((row) => row.title === "Fix the cache")?.starter).toBe(starter!.token);
});
