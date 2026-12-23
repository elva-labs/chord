import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

// Another device of the account, a phone, starts a session that ended
// here again through `sessions_held_resume`: the machine tells every
// client of the start, by the session's token. The window's row for the
// session follows the new run, and tells its core the run, what is unread
// and what it waits on, for the phone to read back through
// `sessions_held`.

const PHONE = { client: "c-phone", label: "Pixel" };

type Fake = {
  __integrated: {
    start(options: Record<string, unknown>): { id: string; sessionId: string | null };
    events: { id: string; type: string; sessionId?: string }[];
    calls: { method: string; id?: string; text?: string }[];
    by: { client: string; label: string } | null;
    send(id: string, message: string, text: string): void;
    turn(id: string, text: string): void;
    startTurn(id: string): void;
    endTurn(id: string): void;
    question(id: string, questions: unknown[]): string;
    holds(id: string): boolean;
    end(id: string, clean?: boolean): void;
  };
  __started?: (entry: unknown) => void;
  __sessionsHere?: Told[][];
};

interface Told {
  token: string;
  conversation: string | null;
  run: string | null;
  running: boolean | null;
  unread: boolean;
  waits: string | null;
}

function lastTold(page: Page): Promise<Told[]> {
  return page.evaluate(() => (window as unknown as Fake).__sessionsHere?.at(-1) ?? []);
}

/** A session started here and ended, its row open; answers the row's
    token, its conversation and the run that ended. */
async function endedHere(page: Page): Promise<{ token: string; conversation: string; ended: string }> {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"] } });
  await page.goto("/");
  await page.waitForFunction(() => (window as unknown as Fake).__started !== undefined);
  await page.getByTestId("new-session").click();
  await page.locator("[data-testid='palette-row'][data-kind='ready']").click();
  const field = page.getByTestId("composer-input");
  await field.fill("Fix the relay");
  await page.keyboard.press("Enter");
  let ran: Told | undefined;
  await expect
    .poll(async () => {
      ran = (await lastTold(page)).find((row) => row.run !== null && row.conversation !== null);
      return ran !== undefined;
    })
    .toBe(true);
  const ended = ran!.run!;
  await page.evaluate((id) => (window as unknown as Fake).__integrated.end(id), ended);
  await expect.poll(async () => (await lastTold(page)).map((row) => row.run)).toEqual([null]);
  return { token: ran!.token, conversation: ran!.conversation!, ended };
}

/** The phone starts the session again from its conversation, as the
    machine's `sessions_held_resume` does, and with `tell`, the window is
    told of the start. Answers the new run. */
async function phoneResumes(page: Page, token: string, conversation: string, tell = true): Promise<string> {
  const run = await page.evaluate(
    ({ project, token, conversation }) =>
      (window as unknown as Fake).__integrated.start({ agent: "claude-code", project, token, session: conversation }).id,
    { project: PROJECT, token, conversation },
  );
  if (tell) await toldOfStart(page, run, token, conversation);
  return run;
}

/** The machine tells the window the phone started `run`. */
async function toldOfStart(page: Page, run: string, token: string, conversation: string) {
  await page.evaluate(
    ({ project, run, token, conversation, phone }) =>
      (window as unknown as Fake).__started?.({
        id: run,
        kind: "integrated",
        startedBy: phone,
        sessionId: conversation,
        about: { kind: "integrated", agent: "claude-code", id: conversation, token, project },
      }),
    { project: PROJECT, run, token, conversation, phone: PHONE },
  );
}

async function sends(page: Page) {
  return page.evaluate(() =>
    (window as unknown as Fake).__integrated.calls.filter((call) => call.method === "send").map((call) => [call.id, call.text]),
  );
}

test("the row of a session a phone started again follows the new run", async ({ page }) => {
  const { token, conversation } = await endedHere(page);
  const run = await phoneResumes(page, token, conversation);

  const row = page.getByTestId("session-row");
  await expect(row).toHaveCount(1);
  await expect.poll(async () => (await lastTold(page)).map((told) => [told.token, told.run])).toEqual([[token, run]]);

  // What the new run says streams into the conversation open here.
  await page.evaluate((run) => (window as unknown as Fake).__integrated.turn(run, "Picked up from the phone."), run);
  await expect(page.getByTestId("conversation")).toContainText("Picked up from the phone.");

  // The phone's message shows here, from the phone.
  await page.evaluate(
    ({ run, phone }) => {
      const fake = (window as unknown as Fake).__integrated;
      fake.by = phone;
      fake.send(run, "33333333-3333-4333-8333-333333333333", "Sent from the phone");
      fake.by = null;
    },
    { run, phone: PHONE },
  );
  const said = page.getByTestId("user-message").filter({ hasText: "Sent from the phone" });
  await expect(said).toBeVisible();
  await expect(said.getByTestId("message-place")).toHaveText("from Pixel");

  // The composer here sends to the new run.
  await page.evaluate((run) => (window as unknown as Fake).__integrated.endTurn(run), run);
  const field = page.getByTestId("composer-input");
  await field.fill("And from the desktop");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await sends(page)).at(-1)).toEqual([run, "And from the desktop"]);
  await expect(row).toHaveCount(1);
});

test("a session the phone resumed here still has a local Stop action", async ({ page }) => {
  const { token, conversation } = await endedHere(page);
  const run = await phoneResumes(page, token, conversation);
  await expect.poll(async () => (await lastTold(page)).find(row => row.token === token)?.run).toBe(run);
  const row = page.getByTestId("session-row");
  await row.click({ button: "right" });
  await expect(page.getByTestId("session-menu-close-here")).toHaveCount(0);
  const stop = page.getByTestId("session-menu-stop");
  await expect(stop).toHaveText("Stop");
  await stop.click();
  await expect(row).toHaveCount(0);
  await expect.poll(() => runsOf(page, conversation)).toEqual([]);
});

test("what the new run waits on, and that it is unread, go back to the phone", async ({ page }) => {
  const { token, conversation } = await endedHere(page);
  // Another row in front, so the session's turn leaves it unread.
  await page.getByTestId("new-session").click();
  await page.locator("[data-testid='palette-row'][data-kind='ready']").click();
  await expect(page.getByTestId("session-row")).toHaveCount(2);
  const run = await phoneResumes(page, token, conversation);
  await expect.poll(async () => (await lastTold(page)).find((told) => told.token === token)?.run).toBe(run);

  await page.evaluate((run) => {
    const fake = (window as unknown as Fake).__integrated;
    fake.startTurn(run);
    fake.question(run, [
      {
        header: null,
        question: "Keep the old relay?",
        options: [
          { label: "Keep it", description: null },
          { label: "Drop it", description: null },
        ],
        multiple: false,
      },
    ]);
  }, run);
  await expect
    .poll(async () => {
      const told = (await lastTold(page)).find((row) => row.token === token);
      return told === undefined ? null : { run: told.run, waits: told.waits, running: told.running };
    })
    .toEqual({ run, waits: "question", running: true });
  await page.evaluate((run) => {
    const fake = (window as unknown as Fake).__integrated;
    fake.end(run);
  }, run);
  await expect
    .poll(async () => {
      const told = (await lastTold(page)).find((row) => row.token === token);
      return told === undefined ? null : { run: told.run, unread: told.unread };
    })
    .toEqual({ run: null, unread: true });
});

/** The runs of the session that run, as the machine has them. */
function runsOf(page: Page, conversation: string): Promise<string[]> {
  return page.evaluate((conversation) => {
    const fake = (window as unknown as Fake).__integrated;
    const ready = fake.events.filter((event) => event.type === "ready" && event.sessionId === conversation);
    return [...new Set(ready.map((event) => event.id))].filter((id) => fake.holds(id));
  }, conversation);
}

test("Resume here while the phone starts the session again leaves the row on the phone's run", async ({ page }) => {
  const { token, conversation } = await endedHere(page);
  await page.evaluate((token) => {
    (window as unknown as { __resumingElsewhere?: string[] }).__resumingElsewhere = [token];
  }, token);
  await page.getByTestId("resume-session").click();
  await page.evaluate(() => {
    (window as unknown as { __resumingElsewhere?: string[] }).__resumingElsewhere = [];
  });
  const run = await phoneResumes(page, token, conversation);
  await expect.poll(async () => (await lastTold(page)).map((told) => [told.token, told.run])).toEqual([[token, run]]);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
  expect(await runsOf(page, conversation)).toEqual([run]);
  await sendsToTheRun(page, run);
});

/** Holds the window's next start until `openGate`. */
async function holdStart(page: Page) {
  await page.evaluate(() => {
    const w = window as unknown as { __startGate?: Promise<void>; __openGate?: () => void };
    w.__startGate = new Promise((resolve) => (w.__openGate = resolve));
  });
}

async function openGate(page: Page) {
  await page.evaluate(() => {
    const w = window as unknown as { __startGate?: Promise<void>; __openGate?: () => void };
    w.__startGate = undefined;
    w.__openGate?.();
  });
}

test("a start here that comes up after the row took up the phone's run is stopped", async ({ page }) => {
  const { token, conversation } = await endedHere(page);
  await holdStart(page);
  await page.getByTestId("resume-session").click();
  const run = await phoneResumes(page, token, conversation);
  await openGate(page);
  await expect.poll(() => runsOf(page, conversation)).toEqual([run]);
  await expect.poll(async () => (await lastTold(page)).map((told) => [told.token, told.run])).toEqual([[token, run]]);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
  await sendsToTheRun(page, run);
});

test("a start here that came up before the window heard of the phone's gives way to the phone's run", async ({ page }) => {
  const { token, conversation } = await endedHere(page);
  await holdStart(page);
  await page.getByTestId("resume-session").click();
  const run = await phoneResumes(page, token, conversation, false);
  await openGate(page);
  await expect.poll(() => runsOf(page, conversation).then((runs) => runs.length)).toBe(2);
  await expect.poll(async () => (await lastTold(page)).find((told) => told.token === token)?.run ?? null).not.toBe(null);
  await toldOfStart(page, run, token, conversation);
  await expect.poll(() => runsOf(page, conversation)).toEqual([run]);
  await expect.poll(async () => (await lastTold(page)).map((told) => [told.token, told.run])).toEqual([[token, run]]);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
  await sendsToTheRun(page, run);
});

test("a start here refused after the row took up the phone's run leaves the row on that run", async ({ page }) => {
  const { token, conversation } = await endedHere(page);
  await holdStart(page);
  await page.getByTestId("resume-session").click();
  // The core tells of the phone's start while it still holds the session,
  // and the start here is refused after that.
  await page.evaluate((token) => {
    (window as unknown as { __resumingElsewhere?: string[] }).__resumingElsewhere = [token];
  }, token);
  const run = await phoneResumes(page, token, conversation);
  await expect.poll(async () => (await lastTold(page)).map((told) => [told.token, told.run])).toEqual([[token, run]]);
  await openGate(page);
  await expect
    .poll(() => page.evaluate(() => (window as unknown as Fake).__integrated.calls.filter((call) => call.method === "start").length))
    .toBeGreaterThan(0);
  await expect(page.getByText("being started again on another device")).toHaveCount(0);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
  expect(await runsOf(page, conversation)).toEqual([run]);
  await expect.poll(async () => (await lastTold(page)).map((told) => [told.token, told.run])).toEqual([[token, run]]);
  await sendsToTheRun(page, run);
});

test("a start here that comes up while the row takes up a phone's run that is gone keeps its own run", async ({ page }) => {
  const { token, conversation } = await endedHere(page);
  await holdStart(page);
  await page.getByTestId("resume-session").click();
  // The phone's run ended before the window could take it up, and the
  // start here comes up while the window still asks after it.
  const run = await phoneResumes(page, token, conversation, false);
  await page.evaluate((id) => (window as unknown as Fake).__integrated.end(id), run);
  await page.evaluate(() => {
    const w = window as unknown as { __snapshotsAsked?: string[]; __snapshotGate?: Promise<void>; __openSnapshots?: () => void };
    w.__snapshotsAsked = [];
    w.__snapshotGate = new Promise((resolve) => (w.__openSnapshots = resolve));
  });
  await toldOfStart(page, run, token, conversation);
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { __snapshotsAsked?: string[] }).__snapshotsAsked))
    .toEqual([run]);
  await openGate(page);
  await expect
    .poll(() => page.evaluate(() => (window as unknown as Fake).__integrated.calls.filter((call) => call.method === "start").length))
    .toBe(3);
  await page.evaluate(() => {
    const w = window as unknown as { __snapshotGate?: Promise<void>; __openSnapshots?: () => void };
    w.__snapshotGate = undefined;
    w.__openSnapshots?.();
  });
  await expect.poll(() => runsOf(page, conversation).then((runs) => runs.length)).toBe(1);
  const [own] = await runsOf(page, conversation);
  expect(own).not.toBe(run);
  await expect.poll(async () => (await lastTold(page)).map((told) => [told.token, told.run])).toEqual([[token, own]]);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
  await sendsToTheRun(page, own);
});

test("a run here keeps on where the phone's run the row would follow is gone", async ({ page }) => {
  const { token, conversation } = await endedHere(page);
  await page.getByTestId("resume-session").click();
  let own: string | null = null;
  await expect
    .poll(async () => {
      own = (await lastTold(page)).find((told) => told.token === token)?.run ?? null;
      return own;
    })
    .not.toBe(null);
  // The phone started it before it heard of this run, and its run ended
  // before the window could take it up.
  const run = await phoneResumes(page, token, conversation, false);
  await page.evaluate((id) => (window as unknown as Fake).__integrated.end(id), run);
  await page.evaluate(() => ((window as unknown as { __snapshotsAsked?: string[] }).__snapshotsAsked = []));
  await toldOfStart(page, run, token, conversation);
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { __snapshotsAsked?: string[] }).__snapshotsAsked))
    .toEqual([run]);
  expect(await runsOf(page, conversation)).toEqual([own]);
  await expect.poll(async () => (await lastTold(page)).map((told) => [told.token, told.run])).toEqual([[token, own]]);
  await expect(page.getByTestId("session-row")).toHaveCount(1);
  await sendsToTheRun(page, own!);
});

test("what a run here says while the row asks after a phone's run that is gone shows once it keeps its run", async ({ page }) => {
  const { token, conversation } = await endedHere(page);
  await page.getByTestId("resume-session").click();
  let own: string | null = null;
  await expect
    .poll(async () => {
      own = (await lastTold(page)).find((told) => told.token === token)?.run ?? null;
      return own;
    })
    .not.toBe(null);
  const run = await phoneResumes(page, token, conversation, false);
  await page.evaluate((id) => (window as unknown as Fake).__integrated.end(id), run);
  await page.evaluate(() => {
    const w = window as unknown as { __snapshotsAsked?: string[]; __snapshotGate?: Promise<void>; __openSnapshots?: () => void };
    w.__snapshotsAsked = [];
    w.__snapshotGate = new Promise((resolve) => (w.__openSnapshots = resolve));
  });
  await toldOfStart(page, run, token, conversation);
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { __snapshotsAsked?: string[] }).__snapshotsAsked))
    .toEqual([run]);
  // The run here speaks while the window still asks after the phone's.
  await page.evaluate((id) => {
    const fake = (window as unknown as Fake).__integrated;
    fake.turn(id, "Said while the window asked.");
    fake.endTurn(id);
  }, own!);
  await page.evaluate(() => {
    const w = window as unknown as { __snapshotGate?: Promise<void>; __openSnapshots?: () => void };
    w.__snapshotGate = undefined;
    w.__openSnapshots?.();
  });
  await expect(page.getByTestId("conversation")).toContainText("Said while the window asked.");
  expect(await runsOf(page, conversation)).toEqual([own]);
  await sendsToTheRun(page, own!);
});

/** The composer is up, with no error over the conversation, and sends to
    `run`. */
async function sendsToTheRun(page: Page, run: string) {
  const field = page.getByTestId("composer-input");
  await expect(field).toBeVisible();
  await field.fill("Sent from the desktop");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await sends(page)).at(-1)).toEqual([run, "Sent from the desktop"]);
}
