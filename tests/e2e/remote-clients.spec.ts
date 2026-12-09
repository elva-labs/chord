import { expect, test, type Page } from "@playwright/test";
import { installFakeCore } from "./fake";

// Two computers on one machine: this window is laptop's, and studio is
// another Chord app connected to the same machine. What studio starts in a
// project open here shows as a row of its own; what studio does in a
// session says so, quietly.

const HOST = "lab";
const PROJECT = `ssh://${HOST}/home/ada/dev/demo`;
const STUDIO = { client: "c-studio", label: "studio" };

type Fake = {
  __integrated: {
    start(options: Record<string, unknown>): { id: string; sessionId: string | null };
    events: { id: string; type: string; sessionId?: string }[];
    calls: { method: string; id?: string; text?: string }[];
  };
  __started?: (entry: unknown) => void;
};

/** Studio starts a session in the project, and the window is told so;
    with `resume`, it starts that conversation again, as a restart does.
    Hands back the machine's id for it and the conversation's. */
async function studioStarts(
  page: Page,
  token: string,
  resume?: string,
): Promise<{ id: string; conversation: string | null }> {
  await page.waitForFunction(() => (window as unknown as Fake).__started !== undefined);
  return page.evaluate(
    ({ project, token, studio, resume }) => {
      const fake = window as unknown as Fake;
      const started = fake.__integrated.start({
        agent: "claude-code",
        project,
        token,
        ...(resume === undefined ? {} : { session: resume }),
      });
      const ready = fake.__integrated.events.findLast((e) => e.id === started.id && e.type === "ready");
      const sessionId = started.sessionId ?? ready?.sessionId ?? null;
      fake.__started?.({
        id: started.id,
        kind: "integrated",
        startedBy: studio,
        sessionId,
        about: { kind: "integrated", project, agent: "claude-code", token, id: sessionId },
      });
      return { id: started.id, conversation: sessionId };
    },
    { project: PROJECT, token, studio: STUDIO, resume },
  );
}

async function sends(page: Page) {
  return page.evaluate(() =>
    (window as unknown as Fake).__integrated.calls.filter((call) => call.method === "send").map((call) => [call.id, call.text]),
  );
}

test.describe("a session another computer started", () => {
  test("shows under its project, unread, and takes a message here", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
    await page.goto("/");
    const { id: handle } = await studioStarts(page, "tok-studio");
    const row = page.getByTestId("session-row");
    await expect(row).toHaveCount(1);
    await expect(row.locator(".dot")).toHaveClass(/unread/);
    await row.click();
    const field = page.getByTestId("composer-input");
    await expect(field).toBeVisible();
    await field.fill("Run the suite from here");
    await page.keyboard.press("Enter");
    await expect.poll(() => sends(page)).toEqual([[handle, "Run the suite from here"]]);
  });

  test("started again on studio stays live in its row", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
    await page.goto("/");
    const first = await studioStarts(page, "tok-studio");
    await page.getByTestId("session-row").click();
    const { id: again } = await studioStarts(page, "tok-studio", first.conversation ?? undefined);
    await expect(page.getByTestId("session-row")).toHaveCount(1);
    const field = page.getByTestId("composer-input");
    await field.fill("Still here");
    await page.keyboard.press("Enter");
    await expect.poll(async () => (await sends(page)).at(-1)).toEqual([again, "Still here"]);
  });

  test("in a project not open here shows nowhere", async ({ page }) => {
    await installFakeCore(page, { open: [`ssh://${HOST}/home/ada/dev/other`], settings: { integrated: ["claude-code"] } });
    await page.goto("/");
    await studioStarts(page, "tok-studio");
    await expect(page.getByTestId("session-row")).toHaveCount(0);
  });
});
