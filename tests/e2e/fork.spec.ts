import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew, startWith } from "./fake";

// Forking a conversation Chord runs, on the fake core, one test per frame
// of the approved mockup (.claude/mockups/v2/fork): the row's menu, the
// palette, Fork from here on a message, a new session among the ways to go
// back, the fork on its way, done from the end and from a message, the
// original after it, a refused fork, a terminal session and a turn running.
// The handle of the first session the fake starts is int-1.

const H = "int-1";
const MOD = "ControlOrMeta";

/** Runs a script against the scripted session, as the agent would act. */
function agent(page: Page, script: string) {
  return page.evaluate(`(() => { const f = window.__integrated; ${script} })()`);
}

/** The calls the window made on the scripted session. */
function calls(page: Page): Promise<{ method: string; [field: string]: unknown }[]> {
  return page.evaluate(
    () => (window as unknown as { __integrated: { calls: { method: string }[] } }).__integrated.calls,
  );
}

/** The forks the window asked the core for, as the starts carried them. */
async function forks(page: Page): Promise<unknown[]> {
  return (await calls(page))
    .filter((call) => call.method === "start")
    .map((call) => (call.options as { fork?: unknown }).fork)
    .filter((fork) => fork !== undefined);
}

async function open(page: Page, agentId: "claude-code" | "codex" = "claude-code") {
  await installFakeCore(page, {
    open: [PROJECT],
    settings: { integrated: [agentId] },
    ...(agentId === "codex" ? { agents: ["codex"], integrable: ["codex"] } : {}),
  });
  await page.goto("/");
  await page.locator(`[data-row="project:${PROJECT}"]`).getByTestId("project-new-session").click();
  await startNew(page);
  await expect(view(page).getByTestId("composer-input")).toBeVisible();
}

const SAID = [
  ["The upload client gives up on the first 503. Find where it retries.", "It never retries."],
  ["Add a retry with backoff for 503 and 429.", "Done. Tests pass."],
  ["Make the backoff jittered and cap it at 8 seconds.", "The wait is jittered now."],
];

/** Three messages of the user's, each answered. */
async function talk(page: Page) {
  const field = view(page).getByTestId("composer-input");
  for (const [said, answer] of SAID) {
    await field.fill(said);
    await field.press("Enter");
    await expect(view(page).getByTestId("user-message").filter({ hasText: said })).toBeVisible();
    await agent(page, `f.turn("${H}", ${JSON.stringify(answer)});`);
  }
  await expect(view(page).getByTestId("agent-run")).toHaveCount(3);
}

/** The id the window gave the message that says `text`. */
async function idOf(page: Page, text: string): Promise<string> {
  const sent = (await calls(page)).filter((call) => call.method === "send" && call.text === text);
  return sent[0].message as string;
}

const rows = (page: Page) => page.getByTestId("session-row");

/** The conversation in front; every session's stays mounted behind it. */
const view = (page: Page) => page.locator("[data-testid='conversation']:visible");

/** Opens the menu of the session's row, the only one or the nth. */
async function rowMenu(page: Page, nth = 0) {
  await rows(page).nth(nth).click({ button: "right" });
  await expect(page.getByTestId("session-menu")).toBeVisible();
}

test.describe("forking a conversation", () => {
  test("the row's menu forks from the end: the fork opens at the top, under the same name, with a glyph", async ({
    page,
  }) => {
    await open(page);
    await talk(page);
    const name = await rows(page).first().getAttribute("title");
    await rowMenu(page);
    const item = page.getByTestId("session-menu-fork");
    await expect(item).toHaveText("Fork");
    await expect(item).toBeEnabled();
    await expect(item).toHaveAttribute(
      "title",
      "Start a new session that goes on from the end of this conversation. This one stays as it is.",
    );
    await item.click();
    // A second row, at the top, selected, under the original's name with
    // the fork glyph before it; the original keeps none.
    await expect(rows(page)).toHaveCount(2);
    await expect(rows(page).first()).toHaveAttribute("title", name!);
    await expect(rows(page).nth(1)).toHaveAttribute("title", name!);
    await expect(page.locator(".session").first()).toHaveClass(/\bon\b/);
    await expect(rows(page).first().getByTestId("fork-glyph")).toHaveAttribute("title", `Forked from ${name}`);
    await expect(rows(page).nth(1).getByTestId("fork-glyph")).toHaveCount(0);
    expect(await forks(page)).toEqual([{ run: H }]);
    // The thread shows what it goes on from, a line where the fork begins,
    // and the composer is ready.
    await expect(view(page).getByTestId("user-message")).toHaveCount(3);
    const line = view(page).getByTestId("fork-line");
    await expect(line).toHaveCount(1);
    await expect(line).toContainText(/Forked from “.+”, \d\d:\d\d [AP]M\./);
    await expect(line.getByTestId("fork-line-go")).toHaveText("Go to the original");
    const field = view(page).getByTestId("composer-input");
    await expect(field).toBeEditable();
    await expect(field).toHaveValue("");
  });

  test("a fork goes back and forks at the messages it goes on from once something is said in it", async ({
    page,
  }) => {
    await open(page);
    await talk(page);
    await rowMenu(page);
    await page.getByTestId("session-menu-fork").click();
    await expect(rows(page)).toHaveCount(2);
    const messages = view(page).getByTestId("user-message");
    await expect(messages).toHaveCount(3);
    // The harness keeps nothing of the fork yet, so nothing it goes on from
    // can be gone back to or forked from, nor the fork forked.
    await messages.nth(1).hover();
    await expect(messages.nth(1).getByTestId("go-back-here")).toHaveCount(0);
    await expect(messages.nth(1).getByTestId("fork-here")).toHaveCount(0);
    await rowMenu(page);
    await expect(page.getByTestId("session-menu-fork")).toBeDisabled();
    await page.keyboard.press("Escape");
    const field = view(page).getByTestId("composer-input");
    await field.fill("Now cap it at 4 seconds.");
    await field.press("Enter");
    await expect(messages).toHaveCount(4);
    await agent(page, `f.turn("int-2", "Capped at 4 seconds.");`);
    await messages.nth(1).hover();
    await expect(messages.nth(1).getByTestId("go-back-here")).toBeVisible();
    await expect(messages.nth(1).getByTestId("fork-here")).toBeVisible();
  });

  test("the original says where it was forked, and each line goes to the other", async ({ page }) => {
    await open(page);
    await talk(page);
    await rowMenu(page);
    await page.getByTestId("session-menu-fork").click();
    await expect(rows(page)).toHaveCount(2);
    await expect(view(page).getByTestId("fork-line-go")).toHaveText("Go to the original");
    await view(page).getByTestId("fork-line-go").click();
    // The original, now the second row, is in front with its own line.
    await expect(page.locator(".session").nth(1)).toHaveClass(/\bon\b/);
    const line = view(page).getByTestId("fork-line");
    await expect(line).toContainText(/Forked here, \d\d:\d\d [AP]M\./);
    await expect(line.getByTestId("fork-line-go")).toHaveText("Go to the fork");
    await expect(view(page).getByTestId("user-message")).toHaveCount(3);
    await line.getByTestId("fork-line-go").click();
    await expect(page.locator(".session").first()).toHaveClass(/\bon\b/);
    await expect(view(page).getByTestId("fork-line-go")).toHaveText("Go to the original");
  });

  test("the palette forks the session in front", async ({ page }) => {
    await open(page);
    await talk(page);
    await page.getByTestId("project-fold").click();
    await expect(rows(page)).toHaveCount(0);
    await page.keyboard.press(`${MOD}+Shift+P`);
    await page.keyboard.type("fork");
    const row = page.getByTestId("palette-row").filter({ hasText: "Fork this conversation" });
    await expect(row).toHaveCount(1);
    await expect(row.getByTestId("palette-detail")).toHaveText("Claude Code");
    await page.keyboard.press("Enter");
    await expect(page.getByTestId("palette")).toHaveCount(0);
    await expect(rows(page)).toHaveCount(2);
    expect(await forks(page)).toEqual([{ run: H }]);
    await expect(view(page).getByTestId("fork-line")).toContainText("Forked from");
  });

  test("Fork from here stands on the user's later messages and forks from before one, with it in the composer", async ({
    page,
  }) => {
    await open(page);
    await talk(page);
    const second = await idOf(page, SAID[1][0]);
    const messages = view(page).getByTestId("user-message");
    // Not on the first: a fork from before it would be a new conversation.
    await messages.nth(0).hover();
    await expect(messages.nth(0).getByTestId("fork-here")).toHaveCount(0);
    const here = messages.nth(1).getByTestId("fork-here");
    await messages.nth(1).hover();
    await expect(here).toBeVisible();
    await expect(here).toHaveText("Fork from here");
    await here.click();
    await expect(rows(page)).toHaveCount(2);
    expect(await forks(page)).toEqual([{ run: H, message: second }]);
    // The fork's thread ends before the message, which waits to be edited.
    await expect(view(page).getByTestId("user-message")).toHaveCount(1);
    await expect(view(page).getByTestId("fork-line")).toContainText(/Forked before “.+”, \d\d:\d\d [AP]M\./);
    const field = view(page).getByTestId("composer-input");
    await expect(field).toHaveValue(SAID[1][0]);
    // The original is as it was.
    await view(page).getByTestId("fork-line-go").click();
    await expect(view(page).getByTestId("user-message")).toHaveCount(3);
    await expect(view(page).getByTestId("fork-line")).toContainText("Forked here");
  });

  test("a fork nothing was said in comes back after a restart as the same fork, from before the same message", async ({
    page,
  }) => {
    await open(page);
    await talk(page);
    const second = await idOf(page, SAID[1][0]);
    const name = await rows(page).first().getAttribute("title");
    const messages = view(page).getByTestId("user-message");
    await messages.nth(1).hover();
    await messages.nth(1).getByTestId("fork-here").click();
    await expect(rows(page)).toHaveCount(2);
    await expect(view(page).getByTestId("fork-line")).toContainText("Forked before");
    const [forkId, from] = (await page.evaluate(() =>
      [...(window as unknown as { __integrated: { forked: Map<string, { from: string }> } }).__integrated.forked].map(
        ([id, fork]) => [id, fork.from],
      )[0],
    )) as [string, string];
    // The core keeps the original's transcript through the restart; the
    // fork, with nothing said in it, has none.
    const items = await page.evaluate(
      ({ project, session }) =>
        (
          window as unknown as {
            __integrated: { history: (options: object) => Promise<{ items: unknown[] }> };
          }
        ).__integrated
          .history({ agent: "claude-code", project, session })
          .then((history) => history.items),
      { project: PROJECT, session: from },
    );
    await page.addInitScript(
      ({ session, items }) =>
        (window as unknown as { __integrated: { transcript: (id: string, items: unknown[]) => void } }).__integrated.transcript(
          session,
          items,
        ),
      { session: from, items },
    );
    await page.reload();

    // The fork, on screen at the quit, starts again as the fork it was:
    // under its own id, from the same original and message.
    await expect(rows(page)).toHaveCount(2);
    const starts = async () =>
      (await calls(page))
        .filter((call) => call.method === "start")
        .map((call) => call.options as { session?: string; fork?: unknown; forked?: unknown });
    await expect.poll(async () => (await starts()).length).toBe(1);
    const [again] = await starts();
    expect(again.session).toBe(forkId);
    expect(again.fork).toBeUndefined();
    expect(again.forked).toEqual({ from, at: expect.any(Number), message: second, entry: expect.any(String) });
    const forkRow = rows(page).filter({ has: page.getByTestId("fork-glyph") });
    await expect(forkRow).toHaveCount(1);
    await expect(forkRow.getByTestId("fork-glyph")).toHaveAttribute("title", `Forked from ${name}`);
    // Its thread shows what it goes on from, as far as the message, and
    // the composer takes messages.
    await expect(view(page).getByTestId("user-message")).toHaveCount(1);
    await expect(view(page).getByTestId("user-message")).toContainText(SAID[0][0]);
    await expect(view(page).getByTestId("fork-line")).toHaveCount(1);
    const field = view(page).getByTestId("composer-input");
    await expect(field).toBeEditable();

    // Once something is said in it the core keeps it as a fork, and the
    // next restart resumes it as any conversation, still a fork.
    await field.fill("Cap it at 4 seconds.");
    await field.press("Enter");
    await expect(view(page).getByTestId("user-message")).toHaveCount(2);
    await page.reload();
    await expect(rows(page)).toHaveCount(2);
    await expect.poll(async () => (await starts()).length).toBe(1);
    const [resumed] = await starts();
    expect(resumed.session).toBe(forkId);
    expect(resumed.forked).toBeUndefined();
    await expect(rows(page).filter({ has: page.getByTestId("fork-glyph") })).toHaveCount(1);
  });

  test("a new session from here is the second way among the go-back choices, keyed 2", async ({ page }) => {
    await open(page);
    await talk(page);
    const second = await idOf(page, SAID[1][0]);
    const field = view(page).getByTestId("composer-input");
    await field.press("Escape");
    await field.press("Escape");
    await field.press("ArrowUp");
    await field.press("Enter");
    const choices = view(page).getByTestId("back-choices");
    await expect(choices.getByTestId("back-choices-head")).toContainText("Go back or fork, before");
    const way = choices.getByTestId("back-choices-row").nth(1);
    await expect(way).toContainText("A new session from here");
    await expect(way).toContainText(
      "Starts from before this message, with it in the new composer. This conversation stays as it is.",
    );
    await expect(choices.locator(".keys")).toContainText("1 go back 2 fork");
    await field.press("2");
    await expect(choices).toHaveCount(0);
    await expect(rows(page)).toHaveCount(2);
    expect(await forks(page)).toEqual([{ run: H, message: second }]);
    // Nothing went back in the original.
    expect((await calls(page)).filter((call) => call.method === "rewind")).toEqual([]);
    await expect(view(page).getByTestId("composer-input")).toHaveValue(SAID[1][0]);
  });

  test("while the fork is on its way, its thread shows where it goes on from and the composer waits", async ({
    page,
  }) => {
    await open(page);
    await talk(page);
    await page.evaluate(() => ((window as unknown as { __startHeld?: boolean }).__startHeld = true));
    await rowMenu(page);
    await page.getByTestId("session-menu-fork").click();
    await expect(rows(page)).toHaveCount(2);
    await expect(page.locator(".session").first()).toHaveClass(/\bon\b/);
    await expect(rows(page).first().getByTestId("fork-glyph")).toHaveAttribute("title", /^Forking from /);
    await expect(view(page).getByTestId("user-message")).toHaveCount(3);
    await expect(view(page).getByTestId("fork-line")).toContainText(/Forking from the end of “.+”/);
    await expect(view(page).getByTestId("composer")).toHaveClass(/\bforking\b/);
    const field = view(page).getByTestId("composer-input");
    await expect(field).toHaveAttribute("placeholder", "Forking…");
    await expect(field).not.toBeEditable();
  });

  test("a refused fork leaves no row and says why over the original, with Try again", async ({
    page,
  }) => {
    await open(page);
    await talk(page);
    await agent(page, `f.forkRefusal = "the conversation file is locked";`);
    await rowMenu(page);
    await page.getByTestId("session-menu-fork").click();
    const notice = view(page).getByTestId("fork-failed");
    await expect(notice).toBeVisible();
    await expect(notice).toContainText(
      "Could not fork. The conversation file is locked. This conversation is as it was.",
    );
    await expect(rows(page)).toHaveCount(1);
    await expect(page.locator(".session").first()).toHaveClass(/\bon\b/);
    await expect(view(page).getByTestId("user-message")).toHaveCount(3);
    // Dismiss lets it go.
    await view(page).getByTestId("fork-dismiss").click();
    await expect(notice).toHaveCount(0);
    // Again, and Try again forks once the harness lets it.
    await rowMenu(page);
    await page.getByTestId("session-menu-fork").click();
    await expect(notice).toBeVisible();
    await agent(page, `f.forkRefusal = null;`);
    await view(page).getByTestId("fork-again").click();
    await expect(rows(page)).toHaveCount(2);
    await expect(view(page).getByTestId("fork-line")).toContainText("Forked from");
    await view(page).getByTestId("fork-line-go").click();
    await expect(notice).toHaveCount(0);
  });

  test("while a turn runs, Fork is greyed until it ends, and neither the palette nor a message offers it", async ({
    page,
  }) => {
    await open(page);
    await talk(page);
    const field = view(page).getByTestId("composer-input");
    await field.fill("Now add a test for the jitter.");
    await field.press("Enter");
    await expect(view(page).getByTestId("user-message")).toHaveCount(4);
    await rowMenu(page);
    const item = page.getByTestId("session-menu-fork");
    await expect(item).toBeDisabled();
    await expect(page.getByTestId("session-menu-fork-detail")).toHaveText("Once the turn ends");
    await expect(item).toHaveAttribute("title", "Fork once the turn ends.");
    await page.keyboard.press("Escape");
    await view(page).getByTestId("user-message").nth(1).hover();
    await expect(view(page).getByTestId("fork-here")).toHaveCount(0);
    await page.keyboard.press(`${MOD}+Shift+P`);
    await page.keyboard.type("fork");
    await expect(page.getByTestId("palette-row").filter({ hasText: "Fork this conversation" })).toHaveCount(0);
    await page.keyboard.press("Escape");
    // Once it ends, Fork is there.
    await agent(page, `f.turn("${H}", "Added.");`);
    await rowMenu(page);
    await expect(page.getByTestId("session-menu-fork")).toBeEnabled();
    await expect(page.getByTestId("session-menu-fork-detail")).toHaveCount(0);
  });

  test("Codex forks from before a message", async ({ page }) => {
    await open(page, "codex");
    await talk(page);
    const third = await idOf(page, SAID[2][0]);
    const messages = view(page).getByTestId("user-message");
    await messages.nth(2).hover();
    await messages.nth(2).getByTestId("fork-here").click();
    await expect(rows(page)).toHaveCount(2);
    expect(await forks(page)).toEqual([{ run: H, message: third }]);
    await expect(view(page).getByTestId("user-message")).toHaveCount(2);
    await expect(view(page).getByTestId("composer-input")).toHaveValue(SAID[2][0]);
  });
});

test("a session in a terminal shows Fork greyed, with its harness's own way to fork there", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], agents: ["claude-code", "antigravity"] });
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
  await page.getByTestId("start-agent").click();
  await startWith(page, "Antigravity CLI");
  await expect(rows(page)).toHaveCount(1);
  await rowMenu(page);
  const item = page.getByTestId("session-menu-fork");
  await expect(item).toBeDisabled();
  await expect(page.getByTestId("session-menu-fork-detail")).toHaveText("Type /fork in its terminal");
  await expect(item).toHaveAttribute("title", "Antigravity CLI in a terminal forks only from inside: type /fork there.");
});

