import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

// Chord restarted on this computer: the conversations that ran here as it
// quit come back by themselves, as Resume would, each saying in its thread
// that it stopped for the restart. A row left at rest waits to be
// selected, as before.

/** The conversation on screen. */
const thread = (page: Page) => page.getByRole("log", { name: "The conversation" });

/** The conversations the window started, by the id each resumes. */
async function resumed(page: Page): Promise<string[]> {
  const calls = await page.evaluate(
    () => (window as unknown as { __integrated: { calls: { method: string; options?: { session?: string } }[] } }).__integrated.calls,
  );
  return calls.flatMap((call) => (call.method === "start" && call.options?.session ? [call.options.session] : []));
}

/** What was sent to the agents in the window's sessions, in order. */
async function sent(page: Page): Promise<{ id: string; text: string }[]> {
  const calls = await page.evaluate(
    () => (window as unknown as { __integrated: { calls: { method: string; id: string; text: string }[] } }).__integrated.calls,
  );
  return calls.flatMap((call) => (call.method === "send" ? [{ id: call.id, text: call.text }] : []));
}

/** The run the app was on as it quit. */
const RUN = "run-before";

/** A conversation as its transcript reads back, an hour ago: a question
    answered, then one whose turn the quit cut short in the middle of a
    command. */
function transcript(at: number, words: string) {
  const ended = { type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 5000, usage: null };
  return [
    { at, event: { type: "message", message: "m-1", state: "sent", error: null, text: words, images: [] } },
    { at, model: "claude-sonnet-5-5", event: { type: "turnStarted", messages: ["m-1"] } },
    { at: at + 3000, event: { type: "text", block: "b-1", parent: null, text: "Done.", done: true } },
    { at: at + 3000, event: ended },
    { at: at + 60_000, event: { type: "message", message: "m-2", state: "sent", error: null, text: "Run the whole suite", images: [] } },
    { at: at + 60_000, model: "claude-sonnet-5-5", event: { type: "turnStarted", messages: ["m-2"] } },
    { at: at + 61_000, event: { type: "toolStarted", call: "c-2", parent: null, name: "Bash", kind: "command" } },
    { at: at + 61_000, event: { type: "toolInput", call: "c-2", parent: null, delta: null, input: { command: "npm test" }, truncated: false } },
  ];
}

/** The record the app kept as it quit: two conversations that ran, on a
    turn, the first on screen, and one at rest. `goes`: the agent was at
    work on both turns, and the app ended for an update. */
async function quitWith(page: Page, version = "1.0.0-test", goes = false) {
  const at = Date.now() - 3_600_000;
  const said = { auth: "Fix the token refresh", docs: "Tidy the docs", rest: "Rename the counter" };
  const items = Object.fromEntries(Object.entries(said).map(([id, words]) => [id, transcript(at, words)]));
  await page.addInitScript(
    ({ project, version, items, goes, run }) => {
      // The record as the app left it, before this run of it: a reload
      // reads what this run wrote since.
      if (sessionStorage.getItem("test.quit") !== null) return;
      sessionStorage.setItem("test.quit", "1");
      const row = (id: string, more: object) => ({
        project,
        id,
        agent: "claude-code",
        startIn: null,
        model: null,
        account: null,
        kind: "integrated",
        handle: `int-${id}`,
        spoken: true,
        ...more,
      });
      localStorage.setItem(
        "chord.open",
        JSON.stringify({
          open: [
            row("auth", { ran: true, cut: true, ...(goes ? { goes } : {}) }),
            row("docs", { ran: true, cut: true, ...(goes ? { goes } : {}) }),
            row("rest", {}),
          ],
          active: "auth",
          waiting: true,
          version,
          run,
        }),
      );
      if (goes) localStorage.setItem("fake.updateRun", run);
      const fake = (window as unknown as { __integrated: { transcript(id: string, items: unknown[]): void } }).__integrated;
      for (const [id, laid] of Object.entries(items)) fake.transcript(id, laid);
    },
    { project: PROJECT, version, items, goes, run: RUN },
  );
}

test.describe("after Chord restarts here", () => {
  test("each conversation that ran comes back by itself, saying it stopped for the restart, and one at rest waits", async ({
    page,
  }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
    await quitWith(page);
    await page.goto("/");

    // Both that ran are resumed, each once, the one on screen too; the
    // one at rest is not.
    await expect.poll(async () => (await resumed(page)).sort()).toEqual(["auth", "docs"]);

    // On screen: what it said before, the line, then where this run began.
    const shown = thread(page);
    const line = shown.getByTestId("read-again");
    await expect(line).toHaveText("Stopped for the restart");
    await expect(shown.getByTestId("run-began")).toHaveText(/^Resumed here, today \d{1,2}:\d{2}/);
    await expect(shown.getByTestId("user-message")).toHaveCount(2);
    const said = (await shown.getByTestId("user-message").last().boundingBox())!;
    const stopped = (await line.boundingBox())!;
    const began = (await shown.getByTestId("run-began").boundingBox())!;
    expect(said.y).toBeLessThan(stopped.y);
    expect(stopped.y + stopped.height).toBeLessThanOrEqual(began.y);
    // The turn the quit cut short is over, and the composer takes a message.
    await expect(shown.getByTestId("now")).toHaveCount(0);
    await expect(page.getByTestId("session-ended")).toHaveCount(0);
    await expect(page.getByTestId("composer-input").filter({ visible: true })).toBeEditable();

    // Each row whose turn was cut short says why it stopped, as the one on
    // screen does until another is opened; the one at rest waits to be
    // selected.
    await expect(page.getByTestId("session-away")).toHaveText(["Stopped for the restart", "Stopped for the restart"]);
  });

  test("says the update where Chord came back on another version", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
    await quitWith(page, "0.9.9");
    await page.goto("/");
    await expect(thread(page).getByTestId("read-again")).toHaveText("Stopped for the update · restarted with Chord 1.0.0-test");
    await expect(page.getByTestId("session-away")).toHaveText(["Stopped for the update", "Stopped for the update"]);
  });

  test("leaves the turns to the user where Chord was quit first and updated later", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
    await quitWith(page, "0.9.9", true);
    // The run ended with no newer version in place.
    await page.addInitScript(() => localStorage.removeItem("fake.updateRun"));
    await page.goto("/");
    await expect.poll(async () => (await resumed(page)).sort()).toEqual(["auth", "docs"]);
    await expect(page.getByTestId("session-away")).toHaveText(["Stopped for the update", "Stopped for the update"]);
    await expect(page.getByTestId("composer-input").filter({ visible: true })).toBeEditable();
    expect(await sent(page)).toEqual([]);
  });

  test("has the turns an update cut go on by themselves, each asked once, and the rows say so", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
    await quitWith(page, "0.9.9", true);
    await page.goto("/");

    await expect.poll(async () => (await sent(page)).length).toBe(2);
    const asked = await sent(page);
    expect(new Set(asked.map((one) => one.id)).size).toBe(2);
    for (const one of asked) expect(one.text).toContain("Chord restarted for an update");
    await page.evaluate(
      (ids) => {
        const fake = (window as unknown as { __integrated: { startTurn(id: string): void } }).__integrated;
        for (const id of ids) fake.startTurn(id);
      },
      asked.map((one) => one.id),
    );

    // The thread: the line of the update, then what Chord asked, as its
    // own message and not the user's.
    const shown = thread(page);
    const line = shown.getByTestId("read-again");
    await expect(line).toHaveText("Stopped for the update · restarted with Chord 1.0.0-test");
    const request = shown.locator("[data-testid='user-message'][data-from='workbench']");
    await expect(request).toContainText("Chord restarted for an update");
    expect((await line.boundingBox())!.y).toBeLessThan((await request.boundingBox())!.y);
    await expect(page.getByTestId("session-away")).toHaveText(["Went on after the update", "Went on after the update"]);

    // Once: the turns end, and nothing more is sent.
    await page.evaluate(
      (ids) => {
        const fake = (window as unknown as { __integrated: { endTurn(id: string): void } }).__integrated;
        for (const id of ids) fake.endTurn(id);
      },
      asked.map((one) => one.id),
    );
    await expect(shown.getByTestId("now")).toHaveCount(0);
    expect(await sent(page)).toHaveLength(2);
  });

  test("says in the row and the thread why a turn an update cut could not go on", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
    await quitWith(page, "0.9.9", true);
    await page.addInitScript(() => {
      const fake = (window as unknown as { __integrated: { send: () => void } }).__integrated;
      fake.send = () => {
        throw new Error("the agent has ended");
      };
    });
    await page.goto("/");
    await expect(page.getByTestId("session-away").first()).toContainText("Stopped for the update. ");
    await expect(page.getByTestId("session-away").first()).toContainText("the agent has ended");
    await expect(thread(page).getByTestId("read-again").last()).toContainText("The turn did not go on by itself.");
  });

  test("a reload of the window starts nothing again", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] }, keepIntegrated: true });
    await quitWith(page);
    await page.goto("/");
    await expect.poll(async () => (await resumed(page)).sort()).toEqual(["auth", "docs"]);
    await expect(thread(page).getByTestId("read-again")).toHaveText("Stopped for the restart");

    await page.reload();
    // Taken up where the core still runs them, not started again.
    await expect(thread(page).getByTestId("user-message").first()).toBeVisible();
    await expect(page.getByTestId("composer-input").filter({ visible: true })).toBeEditable();
    expect(await resumed(page)).toEqual([]);
  });

  test("keeps on record what ran as the app ends, while the sessions it stops end", async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
    await quitWith(page);
    await page.goto("/");
    await expect.poll(async () => (await resumed(page)).sort()).toEqual(["auth", "docs"]);
    const ran = () =>
      page.evaluate(() =>
        (JSON.parse(localStorage.getItem("chord.open")!) as { open: { id: string; ran?: boolean }[] }).open
          .filter((one) => one.ran === true)
          .map((one) => one.id)
          .sort(),
      );
    await expect.poll(ran).toEqual(["auth", "docs"]);

    // The app ends: it says so, then stops each session.
    await page.evaluate(() => {
      (window as unknown as { __appEnding: () => void }).__appEnding();
      const fake = (window as unknown as { __integrated: { end(id: string): void } }).__integrated;
      fake.end("int-1");
      fake.end("int-2");
    });
    await expect(page.getByTestId("session-ended").filter({ visible: true })).toBeVisible();
    expect(await ran()).toEqual(["auth", "docs"]);
  });
});
