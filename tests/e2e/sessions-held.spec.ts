import { expect, test, type Page } from "@playwright/test";
import { SESSION_STORE_FILE, installFakeCore, sessionRowOf, startNew } from "./fake";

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

/** Starts a session in `project` on another computer, which the window
    shows unread, and answers its row. */
async function startedThere(page: Page, project: string) {
  await installFakeCore(page, { open: [project], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await page.waitForFunction(() => (window as unknown as { __started?: unknown }).__started !== undefined);
  await page.evaluate((project) => {
    const fake = window as unknown as {
      __integrated: { start(options: Record<string, unknown>): { id: string; sessionId: string | null } };
      __started: (entry: unknown) => void;
    };
    const started = fake.__integrated.start({ agent: "claude-code", project, token: "tok-lab" });
    fake.__started({
      id: started.id,
      kind: "integrated",
      startedBy: { client: "c-studio", label: "studio" },
      sessionId: started.sessionId,
      about: { kind: "integrated", project, agent: "claude-code", token: "tok-lab", id: started.sessionId },
    });
  }, project);
  const row = page.getByTestId("session-row");
  await expect(row.locator(".dot")).toHaveClass(/unread/);
  return row;
}

test("a session read on the machine it runs on is marked read here", async ({ page }) => {
  const project = "chord://lab/home/ada/dev/demo";
  const row = await startedThere(page, project);
  const tell = (unread: boolean) =>
    page.evaluate(
      ({ project, unread }) =>
        (
          window as unknown as {
            __sessionsHeld: (event: { rows: unknown[]; gone: string[]; host: string }) => void;
          }
        ).__sessionsHeld({
          rows: [{ token: "tok-lab", project, lastTurn: 5, unread }],
          gone: [],
          host: "chord://lab",
        }),
      { project, unread },
    );
  await tell(true);
  await tell(false);
  await expect(row.locator(".dot")).not.toHaveClass(/unread/);
  const sent = await page.evaluate(() => (window as unknown as { __readMarksSent?: unknown[] }).__readMarksSent ?? []);
  expect(sent).toEqual([]);
});

test("a session of another machine read here is marked read on that machine", async ({ page }) => {
  const project = "chord://lab/home/ada/dev/demo";
  const row = await startedThere(page, project);
  const sent = () =>
    page.evaluate(() => (window as unknown as { __readMarksSent?: { project: string; token: string }[] }).__readMarksSent ?? []);
  expect(await sent()).toEqual([]);

  await row.click();
  await expect(row.locator(".dot")).not.toHaveClass(/unread/);
  await expect.poll(async () => (await sent()).map(({ project, token }) => [project, token])).toEqual([[project, "tok-lab"]]);
});

test("the visible terminal reports its host turn and closes on blur", async ({ page }) => {
  await two(page);
  await sessionRowOf(page, 1).click();
  await expect(page.getByTestId("terminal").filter({ visible: true }).first()).toBeVisible();
  type Reports = {
    __presence?: { token: string; open: boolean }[];
    __seen?: unknown[];
    __wait?: unknown;
  };
  const last = () => page.evaluate(() => (window as unknown as Reports).__presence?.at(-1));
  await expect.poll(last).toMatchObject({ open: true });
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await expect.poll(last).toMatchObject({ open: false });
  const token = (await last())!.token;
  await page.evaluate(() => {
    (window as unknown as Reports).__wait = { turn: 123, requests: [["other", "hidden"]] };
    window.dispatchEvent(new Event("focus"));
  });
  await expect.poll(() => page.evaluate(() => (window as unknown as Reports).__seen))
    .toContainEqual({ token, turn: 123, requests: [] });
});

test("hiding the document closes the visible conversation even without a blur", async ({ page }) => {
  await two(page);
  await expect(page.getByTestId("terminal").filter({ visible: true }).first()).toBeVisible();
  const last = () => page.evaluate(() =>
    (window as unknown as { __presence?: { token: string; open: boolean }[] }).__presence?.at(-1),
  );
  await expect.poll(last).toMatchObject({ open: true });
  const token = (await last())!.token;
  await page.evaluate(() => {
    Object.defineProperty(document, "hidden", { configurable: true, value: true });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect.poll(last).toEqual({ token, open: false });
  await page.evaluate(() => {
    Reflect.deleteProperty(document, "hidden");
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect.poll(last).toEqual({ token, open: true });
});

test("a live stop closes only the named child on the host", async ({ page }) => {
  await two(page);
  const first = sessionRowOf(page, 1);
  await first.click();
  await page.evaluate(key => {
    const data = JSON.parse(localStorage.getItem(key)!);
    data.revision = (data.revision ?? 0) + 1;
    data.usageStarters = ["session-1"];
    data.usageOwners = { "session-1": "lead" };
    (window as unknown as { __sessionStoreChanged: (event: { data: unknown }) => void })
      .__sessionStoreChanged({ data });
  }, SESSION_STORE_FILE);
  const child = async () => (await lastTold(page)).find(row => row.run === "pty-1");
  await expect.poll(child).toMatchObject({ starter: "lead", unread: false });
  await page.evaluate(row => {
    (window as unknown as { __childStopped: (row: unknown) => void }).__childStopped(row);
  }, await child());
  await expect(first).toBeHidden();
  await expect(sessionRowOf(page, 2)).toBeVisible();
});

test("a project made by a phone opens beside the current project without selecting it", async ({ page }) => {
  await installFakeCore(page, { open: ["/work/current"], keepWorkspace: true });
  await page.goto("/");
  const current = page.getByTestId("project-head").filter({ hasText: "current" });
  await expect(current).toHaveClass(/\bon\b/);
  await page.waitForFunction(() => "__phoneProject" in window);
  await page.evaluate(() => (window as unknown as { __phoneProject(path: string): void }).__phoneProject("/work/recipes"));
  await expect(page.getByTestId("project-head").filter({ hasText: "recipes" })).toBeVisible();
  await expect(current).toHaveClass(/\bon\b/);
  await page.reload();
  await expect(page.getByTestId("project-head").filter({ hasText: "recipes" })).toBeVisible();
  await expect(current).toHaveClass(/\bon\b/);
});
