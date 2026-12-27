import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, sessionRowOf, startNew } from "./fake";

/**
 * A plugin tells a session it heard from a line, unasked: the line goes to
 * that session as the plugin's, and the window stays where it was. In both
 * looks.
 */

const LEAD = "From the github plugin, not the user: ";
const TEXT = "#42 in acme/orbit-api: a check failed on the latest push, test (1 of 3).";

/** The calls the window made on the scripted sessions. */
function calls(page: Page): Promise<{ method: string; [field: string]: unknown }[]> {
  return page.evaluate(
    () => (window as unknown as { __integrated: { calls: { method: string }[] } }).__integrated.calls,
  );
}

async function tell(page: Page, session: string, request: string, text: string, heard = true) {
  await page.waitForFunction(() => "__pluginTell" in window && "__pluginHeard" in window);
  // The core tells the window the plugin heard from the session first.
  if (heard)
    await page.evaluate(
      ({ project, session }) =>
        (window as unknown as { __pluginHeard: (event: unknown) => void }).__pluginHeard({
          source: "src-1",
          plugin: "github",
          project,
          session,
        }),
      { project: PROJECT, session },
    );
  await page.evaluate(
    ({ project, session, request, text }) =>
      (window as unknown as { __pluginTell: (event: unknown) => void }).__pluginTell({
        source: "src-1",
        plugin: "github",
        project,
        request,
        message: "00000000-0000-4000-8000-000000000002",
        session,
        text,
      }),
    { project: PROJECT, session, request, text },
  );
}

const told = (page: Page) =>
  page.evaluate(() => (window as unknown as { __pluginTold?: unknown[] }).__pluginTold ?? []);

for (const [appearance, look] of [
  ["dark", "terminal"],
  ["light", "modern"],
] as const) {
  test(`puts a plugin's tell in a session off screen as the plugin's, and leaves the window where it was (${appearance}, ${look})`, async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { appearance, look, integrated: ["claude-code"] } });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await page.getByTestId("new-session").click();
    await startNew(page);
    await expect(page.getByTestId("session-row")).toHaveCount(2);
    const shown = page.locator("[data-testid='conversation']:visible");
    await expect(shown).toHaveCount(1);
    const before = (await shown.boundingBox())!;
    const title = await page.locator("section[data-pane='agent'] > header .title").textContent();

    await tell(page, "integrated-session-1", "tell-1", `${TEXT}\nRead it with gh pr checks 42 --repo acme/orbit-api.`);
    await expect.poll(() => told(page)).toEqual([{ project: PROJECT, request: "tell-1", outcome: "delivered" }]);
    const sent = (await calls(page)).filter((made) => made.method === "send");
    expect(sent).toHaveLength(1);
    expect(sent[0]).toMatchObject({ id: "int-1", message: "00000000-0000-4000-8000-000000000002" });
    expect(sent[0].text).toBe(`${LEAD}${TEXT}\nRead it with gh pr checks 42 --repo acme/orbit-api.`);

    // The window did not move: the same session is shown, where it was.
    await expect(page.locator("section[data-pane='agent'] > header .title")).toHaveText(title!);
    expect(await shown.boundingBox()).toEqual(before);

    // On its own session's thread it reads as the plugin's, without the
    // lead the agent was sent.
    await sessionRowOf(page, 1).click();
    const view = page.locator("[data-testid='conversation']:visible");
    const message = view.getByTestId("user-message").last();
    await expect(message).toHaveAttribute("data-from", "plugin");
    await expect(message.getByTestId("message-sender")).toHaveText("the github plugin");
    await expect(message.locator(".who")).not.toContainText("You");
    await expect(message.locator(".bubble")).toContainText(TEXT);
    await expect(message.locator(".bubble")).not.toContainText("not the user");

    // A session no row is is gone.
    await tell(page, "integrated-session-9", "tell-2", TEXT);
    await expect.poll(async () => (await told(page)).at(-1)).toEqual({ project: PROJECT, request: "tell-2", outcome: "gone" });
    // And so is one the window never heard the plugin hear from, whatever
    // the core says.
    await tell(page, "integrated-session-2", "tell-3", "Another line, a minute on.", false);
    await expect.poll(async () => (await told(page)).at(-1)).toEqual({ project: PROJECT, request: "tell-3", outcome: "gone" });
  });

  test(`queues a plugin's tell under a running turn, to send now or take back (${appearance}, ${look})`, async ({ page }) => {
    await installFakeCore(page, { open: [PROJECT], settings: { appearance, look, integrated: ["claude-code"] } });
    await page.goto("/");
    await page.getByTestId("start-agent").click();
    await startNew(page);
    await expect(page.getByTestId("conversation")).toBeVisible();
    const input = page.getByTestId("composer-input");
    await input.fill("Fix the flaky cache test and watch the pull request.");
    await page.keyboard.press("Enter");
    await page.evaluate(
      `(() => { const f = window.__integrated; f.startTurn("int-1"); f.startTool("int-1", "Bash", { command: "sleep 60" }, { kind: "command" }); })()`,
    );

    await tell(page, "integrated-session-1", "tell-1", TEXT);
    await expect.poll(() => told(page)).toEqual([{ project: PROJECT, request: "tell-1", outcome: "delivered" }]);
    const waiting = page.locator("[data-testid='user-message'][data-state='queued']");
    await expect(waiting).toHaveCount(1);
    await expect(waiting).toHaveAttribute("data-from", "plugin");
    await expect(waiting.getByTestId("message-sender")).toHaveText("the github plugin");
    await expect(waiting.locator(".bubble")).toContainText(TEXT);
    await expect(waiting.getByTestId("send-now")).toBeVisible();
    const take = waiting.getByTestId("take-back");
    await expect(take).toBeVisible();
    await expect(take).toHaveAttribute("title", "Takes it back: the agent is not given it");
    // Both stand on the line under the message, inside the thread.
    const line = (await waiting.getByTestId("message-waiting").boundingBox())!;
    for (const button of [waiting.getByTestId("send-now"), take]) {
      const box = (await button.boundingBox())!;
      expect(box.y).toBeGreaterThanOrEqual(line.y - 1);
      expect(box.y + box.height).toBeLessThanOrEqual(line.y + line.height + 1);
    }

    // Taken back, it is let go of and nothing of it comes to the composer.
    await take.click();
    await expect(waiting).toHaveCount(0);
    await expect(input).toHaveValue("");
    expect((await calls(page)).find((made) => made.method === "withdraw")).toMatchObject({ id: "int-1" });
  });
}
