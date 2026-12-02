import { expect, test, type Page } from "@playwright/test";
import { NO_WORKFLOW, PROJECT, installFakeCore, startNew } from "./fake";

// A Claude Code conversation another session started, whose context
// reached the started sessions' figure at rest, goes on from its notes
// before its starter's next line: the run is stopped, a fresh one starts
// on the same row, and the line goes to it under the briefing.

const BRIEFING =
  "From Chord, not the user: this conversation goes on from an earlier one of yours, which was not read again. What you need to go on is below.\n\nYour brief and notes:\n> Bump the client.\n\nEnd of Chord's briefing.";

type Call = { method: string; id?: string; text?: string; options?: { session?: string; compactAt?: number } };

const calls = (page: Page) =>
  page.evaluate(() => (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls);

function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

async function push(page: Page, request: { id: string; tool: string; arguments: Record<string, unknown>; session: string }) {
  await page.evaluate(
    ({ project, request }) =>
      (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
        ...request,
        cwd: project,
      }),
    { project: PROJECT, request },
  );
}

const answerTo = (page: Page, id: string) =>
  page.evaluate(
    (id) =>
      ((window as unknown as { __conductAnswers?: { id: string; content: string | null; error: string | null }[] })
        .__conductAnswers ?? []).find((answer) => answer.id === id) ?? null,
    id,
  );

test("goes on from its notes at the figure before the starter's next line", async ({ page }) => {
  await page.addInitScript((briefing) => {
    const w = window as unknown as { __goingOn: unknown; __notes: unknown };
    w.__goingOn = { context: 310_000, idle: 4, goesOn: true, briefing };
    w.__notes = { "integrated-session-2": { standing: 2, brief: true } };
  }, BRIEFING);
  await installFakeCore(page, { open: [PROJECT], settings: { ...NO_WORKFLOW, integrated: ["claude-code"] } });
  await page.goto("/");
  // The starter, a conversation of the user's.
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();

  await push(page, {
    id: "s-1",
    tool: "start",
    arguments: { project: PROJECT, prompt: "Bump the client" },
    session: "integrated-session-1",
  });
  await expect.poll(async () => (await answerTo(page, "s-1"))?.content ?? "").toContain("integrated-session-2");
  const first = (await calls(page)).filter((call) => call.method === "start").at(-1)!;
  expect(first.options?.compactAt).toBe(400_000);

  // Its turn ends with its context past the figure, and it rests.
  await agent(page, `f.emit("int-2", { type: "context", used: 310000, size: 1000000 }); f.turn("int-2", "Bumped.");`);
  await page.waitForTimeout(200);
  expect((await calls(page)).filter((call) => call.method === "stop")).toHaveLength(0);

  await push(page, {
    id: "s-2",
    tool: "send",
    arguments: { session: "integrated-session-2", text: "Now the server" },
    session: "integrated-session-1",
  });
  await expect
    .poll(async () => (await calls(page)).filter((call) => call.method === "send").at(-1)?.text ?? "")
    .toBe(`${BRIEFING}\n\nNow the server`);
  const all = await calls(page);
  expect(all.filter((call) => call.method === "stop").map((call) => call.id)).toEqual(["int-2"]);
  const fresh = all.filter((call) => call.method === "start").at(-1)!;
  expect(fresh.options?.session).toBeUndefined();
  expect(all.filter((call) => call.method === "send").at(-1)?.id).toBe("int-3");

  // On the started row, the line says it went on, with the starter's line below.
  await page.getByRole("button", { name: /^working Bump the client/ }).click();
  const conversation = page.locator("[data-testid='conversation'].active");
  await expect(conversation.getByTestId("run-began")).toHaveText(/^Went on from its notes here/);
  await expect(conversation.getByText("Now the server")).toBeVisible();
});
