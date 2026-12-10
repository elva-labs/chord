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

async function tell(page: Page, session: string, request: string, text: string) {
  await page.waitForFunction(() => "__pluginTell" in window);
  await page.evaluate(
    ({ project, session, request, text }) =>
      (window as unknown as { __pluginTell: (event: unknown) => void }).__pluginTell({
        source: "src-1",
        plugin: "github",
        project,
        request,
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
    expect(sent[0]).toMatchObject({ id: "int-1" });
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
  });
}
