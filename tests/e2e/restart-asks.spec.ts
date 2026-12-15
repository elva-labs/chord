import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

// A question a conversation waited on when Chord quit comes back after the
// restart: the core puts it back as asked before the restart, the card says
// how its answer reaches the agent, what the user picked survives a reload
// of the window too, and sending it goes to the agent as the user's
// message.

type Fake = {
  calls: { method: string; id?: string; options?: { session?: string }; answers?: string[][] | null; text?: string }[];
  question(id: string, questions: unknown[], parent: string | null, beforeRestart: boolean): string;
};

const fake = (page: Page) => page.evaluate(() => (window as unknown as { __integrated: Fake }).__integrated.calls);

/** The record the app kept as it quit: one conversation that ran, on
    screen, with what its transcript reads back. */
async function quitWaiting(page: Page) {
  const at = Date.now() - 3_600_000;
  const items = [
    { at, event: { type: "message", message: "m-1", state: "sent", error: null, text: "Paint the header", images: [] } },
    { at, model: "claude-sonnet-5-5", event: { type: "turnStarted", messages: ["m-1"] } },
    { at: at + 1000, event: { type: "toolStarted", call: "c-1", parent: null, name: "AskUserQuestion", kind: "other" } },
  ];
  await page.addInitScript(
    ({ project, items }) => {
      if (sessionStorage.getItem("test.quit") !== null) return;
      sessionStorage.setItem("test.quit", "1");
      localStorage.setItem(
        "chord.open",
        JSON.stringify({
          open: [
            {
              project,
              id: "paint",
              agent: "claude-code",
              startIn: null,
              model: null,
              account: null,
              kind: "integrated",
              handle: "int-paint",
              spoken: true,
              ran: true,
              cut: true,
            },
          ],
          active: "paint",
          waiting: true,
          version: "1.0.0-test",
        }),
      );
      (window as unknown as { __integrated: { transcript(id: string, items: unknown[]): void } }).__integrated.transcript(
        "paint",
        items,
      );
    },
    { project: PROJECT, items },
  );
}

test("a question cut off by the restart comes back, keeps what was picked across a reload, and its answer goes as a message", async ({
  page,
}) => {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] }, keepIntegrated: true });
  await quitWaiting(page);
  await page.goto("/");

  // The conversation resumes by itself, and the core puts the question back.
  await expect
    .poll(async () => (await fake(page)).find((call) => call.method === "start" && call.options?.session === "paint")?.id)
    .toBeTruthy();
  const handle = (await fake(page)).find((call) => call.method === "start" && call.options?.session === "paint")!.id!;
  await page.evaluate(
    (handle) =>
      (window as unknown as { __integrated: Fake }).__integrated.question(
        handle,
        [
          {
            header: "Colour",
            question: "Which colour for the header?",
            options: [
              { label: "Teal", description: "Calm" },
              { label: "Amber", description: "Warm" },
            ],
            multiple: false,
          },
          { header: null, question: "Anything else?", options: [], multiple: false, optional: true },
        ],
        null,
        true,
      ),
    handle,
  );

  const card = page.getByTestId("question-dock").filter({ visible: true });
  await expect(card).toBeVisible();
  await expect(card.getByTestId("ask-restarted")).toHaveText(
    "Chord restarted while this waited. Your answer goes to Claude as a message that names the question.",
  );
  // Said under who asks, above the questions.
  const [said, first] = await Promise.all([
    card.getByTestId("ask-restarted").boundingBox(),
    card.getByTestId("question").first().boundingBox(),
  ]);
  expect(said!.y + said!.height).toBeLessThanOrEqual(first!.y);

  await card.getByTestId("question-option").filter({ hasText: "Amber" }).click();
  await card.getByTestId("question-words").last().fill("and bold");

  // The window is reloaded while the core still runs the session: the
  // question is there again, as the user left it.
  await page.reload();
  const again = page.getByTestId("question-dock").filter({ visible: true });
  await expect(again).toBeVisible();
  await expect(again.getByTestId("ask-restarted")).toBeVisible();
  await expect(again.getByTestId("question-option").filter({ hasText: "Amber" })).toHaveAttribute("aria-checked", "true");
  await expect(again.getByTestId("question-words").last()).toHaveValue("and bold");

  await again.getByTestId("question-send").click();
  await expect(again).toHaveCount(0);
  await expect
    .poll(async () => (await fake(page)).filter((call) => call.method === "reply").map((call) => call.answers))
    .toEqual([[["Amber"], ["and bold"]]]);
  // What went to the agent stands in the thread as the user's message.
  const sent = page
    .getByRole("log", { name: "The conversation" })
    .getByTestId("user-message")
    .filter({ hasText: "Chord restarted while your question waited for my answer" });
  await expect(sent).toBeVisible();
  await expect(sent).toContainText("Which colour for the header?");
  await expect(page.getByTestId("composer-input").filter({ visible: true })).toBeEditable();
});
