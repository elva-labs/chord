import { expect, test, type Page } from "@playwright/test";
import { installFakeCore } from "./fake";

// Two computers on one machine: this window is laptop's, and studio is
// another Chord app connected to the same machine. What studio starts in a
// project open here shows as a row of its own; what studio does in a
// session says so, quietly.

const HOST = "chord://lab";
const PROJECT = `${HOST}/home/ada/dev/demo`;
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
    // The run the row leaves is stopped, so the session never runs twice.
    await expect
      .poll(() => page.evaluate((id) => (window as unknown as { __integrated: { holds(id: string): boolean } }).__integrated.holds(id), first.id))
      .toBe(false);
    const field = page.getByTestId("composer-input");
    await field.fill("Still here");
    await page.keyboard.press("Enter");
    await expect.poll(async () => (await sends(page)).at(-1)).toEqual([again, "Still here"]);
  });

  test("in a project not open here shows nowhere", async ({ page }) => {
    await installFakeCore(page, { open: [`${HOST}/home/ada/dev/other`], settings: { integrated: ["claude-code"] } });
    await page.goto("/");
    await studioStarts(page, "tok-studio");
    await expect(page.getByTestId("session-row")).toHaveCount(0);
  });
});

type Acting = Fake & {
  __integrated: {
    by: { client: string; label: string } | null;
    send(id: string, message: string, text: string): void;
    startTurn(id: string): void;
    question(id: string, questions: unknown[]): string;
    reply(id: string, request: string, answers: string[][] | null): void;
    stop(id: string): void;
  };
};

/** Studio's session, open here. Hands back its handle. */
async function onStudiosSession(page: Page, settings: Record<string, unknown> = {}): Promise<string> {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], ...settings } });
  await page.goto("/");
  const { id } = await studioStarts(page, "tok-studio");
  await page.getByTestId("session-row").click();
  await expect(page.getByTestId("composer-input")).toBeVisible();
  return id;
}

/** Studio's session, open here, asking a question that studio answers
    first: this window's answer is refused as it lands, and studio's is
    heard when the test calls `__studioAnswers`. Hands back the handle. */
async function asksHere(page: Page): Promise<string> {
  const handle = await onStudiosSession(page);
  await page.evaluate((handle) => {
    const fake = (window as unknown as Acting).__integrated;
    fake.send(handle, "11111111-1111-4111-8111-111111111111", "Add the rate limit tests");
    fake.startTurn(handle);
    const request = fake.question(handle, [
      {
        header: null,
        question: "Should a reset clear every client?",
        options: [
          { label: "Every client", description: null },
          { label: "Only the one that asked", description: null },
        ],
        multiple: false,
      },
    ]);
    const reply = fake.reply.bind(fake);
    const w = window as unknown as { __refused?: boolean; __studioAnswers?: (id: string) => void };
    w.__studioAnswers = (id) => reply(id, request, [["Every client"]]);
    fake.reply = () => {
      w.__refused = true;
      throw new Error("the agent is not waiting on that question");
    };
  }, handle);
  await expect(page.getByTestId("question-dock")).toContainText("Should a reset clear every client?");
  return handle;
}

test.describe("what studio does in a session open here", () => {
  test("says so on studio's messages, and offers no Take back on one that waits", async ({ page }) => {
    const handle = await onStudiosSession(page);
    await page.evaluate(
      ({ handle, studio }) => {
        const fake = (window as unknown as Acting).__integrated;
        fake.by = studio;
        fake.send(handle, "11111111-1111-4111-8111-111111111111", "Run the whole auth suite");
        fake.startTurn(handle);
        fake.send(handle, "22222222-2222-4222-8222-222222222222", "Also check the logout path");
        fake.by = null;
      },
      { handle, studio: STUDIO },
    );
    const said = page.getByTestId("user-message");
    await expect(said).toHaveCount(2);
    await expect(said.first().getByTestId("message-place")).toHaveText("from studio");
    const waiting = page.getByTestId("message-waiting");
    await expect(waiting).toBeVisible();
    await expect(waiting.getByTestId("send-now")).toBeVisible();
    await expect(waiting.getByTestId("take-back")).toHaveCount(0);
  });

  test("closes a question studio answered first, with no error for the click that lost", async ({ page }) => {
    const handle = await asksHere(page);
    await page.getByTestId("question-option").nth(1).click();
    await page.waitForFunction(() => (window as unknown as { __refused?: boolean }).__refused === true);
    // The refusal is in; two frames on, the card still shows no error.
    await page.evaluate(
      () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done(null)))),
    );
    expect(await page.getByTestId("dock-error").count()).toBe(0);
    await page.evaluate(
      ({ handle, studio }) => {
        const fake = (window as unknown as Acting).__integrated;
        fake.by = studio;
        (window as unknown as { __studioAnswers: (id: string) => void }).__studioAnswers(handle);
        fake.by = null;
      },
      { handle, studio: STUDIO },
    );
    const dock = page.getByTestId("question-dock");
    await expect(dock).toHaveCount(0);
    const asked = page.getByTestId("asked");
    await expect(asked).toContainText("Every client");
    await expect(asked.getByTestId("answered-on")).toHaveText("Answered on studio");
  });

  test("shows the refusal where no other answer comes", async ({ page }) => {
    await asksHere(page);
    await page.getByTestId("question-option").nth(1).click();
    await expect(page.getByTestId("dock-error")).toContainText("not waiting");
    await expect(page.getByTestId("question-dock")).toBeVisible();
  });

  test("says studio stopped it", async ({ page }) => {
    const handle = await onStudiosSession(page);
    await page.evaluate(
      ({ handle, studio }) => {
        const fake = (window as unknown as Acting).__integrated;
        fake.by = studio;
        fake.stop(handle);
      },
      { handle, studio: STUDIO },
    );
    await expect(page.getByTestId("session-ended")).toContainText("Stopped from studio.");
  });
});

test("names studio where a message is refused as studio takes the session back", async ({ page }) => {
  await onStudiosSession(page);
  await page.evaluate(
    ({ studio }) => {
      const w = window as unknown as {
        __clients: (news: unknown) => void;
        __integrated: { send: () => void };
      };
      w.__clients({ host: "chord://lab", clients: [{ client: "c-laptop", label: "laptop", since: 1 }, { ...studio, since: 2 }] });
      w.__integrated.send = () => {
        throw new Error("the session is going back");
      };
    },
    { studio: STUDIO },
  );
  await page.getByTestId("composer-input").fill("One more thing");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("user-message").last()).toContainText("studio is taking this session back");
});

test.describe("an agent's calls another computer carries out", () => {
  test("are left to studio, and the row says the session waits there", async ({ page }) => {
    await onStudiosSession(page);
    const row = page.getByTestId("session-row");
    await page.evaluate(
      ({ project, studio }) => {
        const w = window as unknown as {
          __clients: (news: unknown) => void;
          __conductRequest: (call: unknown) => void;
          __conductAsking: (news: unknown) => void;
        };
        w.__clients({ host: "chord://lab", clients: [{ client: "c-laptop", label: "laptop", since: 1 }, { ...studio, since: 2 }] });
        w.__conductRequest({
          id: "c-1",
          tool: "projects",
          arguments: {},
          cwd: project,
          session: "tok-studio",
          conductor: studio.client,
        });
        w.__conductAsking({ id: "c-2", asking: true, conductor: studio.client, session: "tok-studio", host: "chord://lab" });
      },
      { project: PROJECT, studio: STUDIO },
    );
    await expect(row.getByTestId("session-waits-there")).toHaveText("Waiting for you on studio");
    // Answered there, the row says what it said before.
    await page.evaluate(
      ({ studio }) =>
        (window as unknown as { __conductAsking: (news: unknown) => void }).__conductAsking({
          id: "c-2",
          asking: false,
          conductor: studio.client,
          session: "tok-studio",
          host: "chord://lab",
        }),
      { studio: STUDIO },
    );
    await expect(row.getByTestId("session-waits-there")).toHaveCount(0);
    // A call this window carries out is answered here; studio's never was.
    await page.evaluate(
      ({ project }) =>
        (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
          id: "c-3",
          tool: "projects",
          arguments: {},
          cwd: project,
          session: "tok-studio",
          conductor: "c-laptop",
        }),
      { project: PROJECT },
    );
    await expect
      .poll(() =>
        page.evaluate(() =>
          ((window as unknown as { __conductAnswers?: { id: string }[] }).__conductAnswers ?? []).map((one) => one.id),
        ),
      )
      .toEqual(["c-3"]);
  });

  test("say on their steps that they wait on studio, then that they were done from there", async ({ page }) => {
    const handle = await onStudiosSession(page);
    const args = { project: PROJECT, prompt: "Move token code to auth/tokens" };
    await page.evaluate(
      ({ handle, args }) => {
        const f = (window as unknown as { __integrated: Record<string, (...rest: unknown[]) => unknown> }).__integrated;
        f.startTurn(handle);
        (window as unknown as { __startCall: unknown }).__startCall = f.startTool(handle, "mcp__chord__start", args, {
          kind: "mcp",
        });
      },
      { handle, args },
    );
    await page.evaluate(
      ({ project, studio, args }) => {
        const w = window as unknown as {
          __clients: (news: unknown) => void;
          __conductRequest: (call: unknown) => void;
          __conductAsking: (news: unknown) => void;
        };
        w.__clients({ host: "chord://lab", clients: [{ client: "c-laptop", label: "laptop", since: 1 }, { ...studio, since: 2 }] });
        w.__conductRequest({
          id: "c-1",
          tool: "start",
          arguments: { ...args, deadline: 1 },
          cwd: project,
          session: "tok-studio",
          conductor: studio.client,
        });
        w.__conductAsking({ id: "c-1", asking: true, conductor: studio.client, session: "tok-studio", host: "chord://lab" });
      },
      { project: PROJECT, studio: STUDIO, args },
    );
    await page.getByRole("button", { name: /^Working for/ }).click();
    const step = page.getByTestId("step");
    await expect(step.getByTestId("step-status")).toHaveText("Waiting for you on studio");
    await page.evaluate(
      ({ handle, studio }) => {
        const w = window as unknown as {
          __integrated: Record<string, (...rest: unknown[]) => unknown>;
          __startCall: unknown;
          __conductAsking: (news: unknown) => void;
        };
        w.__conductAsking({ id: "c-1", asking: false, conductor: studio.client, session: "tok-studio", host: "chord://lab" });
        w.__integrated.finishTool(handle, w.__startCall, "Started session integrated-session-9 in demo.");
      },
      { handle, studio: STUDIO },
    );
    await expect(step.getByTestId("step-status")).toHaveText("from studio");
    // This window carried out none of it.
    await expect(page.getByTestId("conduct-ask")).toHaveCount(0);
  });

  test("handed to studio while its question is up here, closes it with no answer", async ({ page }) => {
    await onStudiosSession(page, { askEveryStart: true });
    const start = (conductor: string) =>
      page.evaluate(
        ({ project, conductor }) =>
          (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
            id: "c-start",
            tool: "start",
            arguments: { project, prompt: "Fix the flaky test" },
            cwd: project,
            session: "tok-studio",
            conductor,
          }),
        { project: PROJECT, conductor },
      );
    await start("c-laptop");
    await expect(page.getByTestId("conduct-ask")).toBeVisible();
    // Laptop was away long enough for the machine to give the call to
    // studio, which asks there now.
    await start(STUDIO.client);
    await expect(page.getByTestId("conduct-ask")).toHaveCount(0);
    await page.waitForTimeout(300);
    expect(
      await page.evaluate(() => ((window as unknown as { __conductAnswers?: unknown[] }).__conductAnswers ?? []).length),
    ).toBe(0);
  });
});
