import { expect, test, type Page } from "@playwright/test";
import { PROJECT } from "./fake";
import { FRONT, idOf, quitWithMany } from "./manySessions";

/**
 * A window whose localStorage is at the browser's own limit, which WebKit
 * sets at 5 MiB counted in stored bytes. The records are synthetic, in the
 * shape and size of those of a machine with a long history. The core's
 * database is held here, outside the page, so it outlasts a reload.
 */

/** The token of the front session, which started all the others. */
const LEAD = "10000000-0000-4000-8000-000000000000";
/** How many of the started sessions the full storage still lists. */
const LISTED = 200;

type Record_ = { text?: string | null; taken?: string | null };
type Kept = Record<string, Record_>;

/** The core's database, and whether it is there at all: the version before
    knows of none. */
async function records(page: Page) {
  const db = {
    kept: {} as Kept,
    /** The write is made and the window never hears of it. */
    silent: false,
    /** No read is answered, as while another program holds the file. */
    locked: false,
    setAside: null as string | null,
  };
  await page.exposeFunction("__recordsRead", () => {
    if (db.locked) throw new Error("the database is locked");
    return { records: db.kept, setAside: db.setAside };
  });
  await page.exposeFunction("__recordsWrite", async (write: { records: Kept }) => {
    for (const [key, record] of Object.entries(write.records))
      db.kept[key] = { text: record.text, taken: record.taken ?? db.kept[key]?.taken };
    if (db.silent) await new Promise(() => {});
  });
  await page.addInitScript(() => {
    const w = window as unknown as Record<string, never> & { __CHORD_CORE__: Record<string, unknown> };
    if (sessionStorage.getItem("version-before") !== null) return;
    w.__CHORD_CORE__.windowRecordsRead = w.__recordsRead;
    w.__CHORD_CORE__.windowRecordsWrite = w.__recordsWrite;
  });
  return db;
}

/** Fills the storage before the first start, to the last byte it takes. */
async function fill(page: Page) {
  await page.addInitScript(
    ({ project, lead, listed }) => {
      if (window !== window.top || localStorage.getItem("test.filled") !== null) return;
      localStorage.setItem("test.filled", "1");
      const id = (n: number) => `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`;
      const upTo = (n: number) => Array.from({ length: n }, (_, at) => at);
      const put = (key: string, value: unknown) => localStorage.setItem(`chord.${key}`, JSON.stringify(value));
      put("sessionStoreHandedOver", ["local"]);
      put("started", {
        [lead]: upTo(listed).map((n) => ({
          id: id(24 + n), project, worktree: null, agent: "claude-code", name: `Listed ${n}`, account: null, left: "done",
        })),
      });
      put("media", upTo(900).map((n) => ({
        id: `media-${n}`, owner: id(n), project, files: [`${project}/shots/${n}.png`], caption: `Shot ${n}, räksmörgås`, at: n,
      })));
      put("names", Object.fromEntries(upTo(2500).map((n) => [id(n), `Work item ${n} with a name of the usual length for one`])));
      put("trees", { [lead]: upTo(1200).map((n) => ({ project, path: `${project}/.claude/worktrees/tree-${n}`, id: id(n) })) });
      put("briefings", {});
      // What is left goes to one more record, by halves.
      let filler = "";
      for (let step = 1 << 22; step > 0; step >>= 1)
        try {
          localStorage.setItem("chord.sent-at", JSON.stringify({ filler: filler + "x".repeat(step) }));
          filler += "x".repeat(step);
        } catch {
          // Too much by this step.
        }
    },
    { project: PROJECT, lead: LEAD, listed: LISTED },
  );
}

const stored = (page: Page) =>
  page.evaluate(() => Object.keys(localStorage).filter((key) => key.startsWith("chord.")).reduce((sum, key) => sum + localStorage.getItem(key)!.length, 0));

/** The answer to a call the lead makes on one of its tools. */
async function ask(page: Page, tool: string, args: Record<string, unknown>) {
  const id = `call-${Math.random()}`;
  await page.evaluate(
    ({ id, tool, args, cwd, session }) =>
      (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({ id, tool, arguments: args, cwd, session }),
    { id, tool, args, cwd: PROJECT, session: LEAD },
  );
  let answer: { content: string | null; error: string | null } | undefined;
  await expect
    .poll(async () => {
      answer = await page.evaluate(
        (id) =>
          ((window as unknown as { __conductAnswers?: { id: string; content: string | null; error: string | null }[] }).__conductAnswers ?? []).find(
            (one) => one.id === id,
          ),
        id,
      );
      return answer !== undefined;
    })
    .toBe(true);
  return answer!.content ?? answer!.error ?? "";
}

/** For the first thing a start shows: it reads and moves 5 MiB before that,
    which a busy machine takes long over. */
const START = { timeout: 30_000 };

/** A started session the full storage no longer listed. */
const LOST = idOf(24 + LISTED + 300);

/** The lead has the sessions its list named, and none that it lacked: the
    session store has no mark that those are still the lead's. */
async function knowsListed(page: Page) {
  await expect(page.locator(`[data-pane="sessions"]`)).toBeVisible(START);
  await expect.poll(() => ask(page, "read", { session: idOf(24) }), { timeout: 20_000 }).not.toContain("Chord has no session");
  const list = await ask(page, "sessions", { all: true });
  expect(list).toContain(idOf(24));
  expect(list).toContain(idOf(24 + LISTED - 1));
  expect(list).not.toContain(LOST);
  expect(await ask(page, "read", { session: LOST })).toContain("Chord has no session");
}

test.beforeEach(async ({ page }) => {
  test.slow();
  await quitWithMany(page, { scale: 1, putAway: true });
});

test("a window starts with its storage full, keeps every record it has and has room again", async ({ page }) => {
  const db = await records(page);
  await fill(page);
  await page.goto("/");
  await knowsListed(page);
  await expect.poll(() => stored(page)).toBeLessThan(100_000);
  expect(JSON.parse(db.kept["chord.media"].text!)).toHaveLength(900);
  expect(JSON.parse(db.kept["chord.sent-at"].text!).filler.length).toBeGreaterThan(1_000_000);
  expect(JSON.parse(db.kept["chord.started"].text!)[LEAD]).toHaveLength(LISTED);
  await page.reload();
  await knowsListed(page);
  await expect(page.locator(`[data-session-id="${FRONT}"]`).or(page.locator('[data-pane="agent"]')).first()).toBeVisible();
});

test("a window gone between the write and its answer starts again with nothing lost", async ({ page }) => {
  test.setTimeout(90_000);
  const db = await records(page);
  await fill(page);
  db.silent = true;
  await page.goto("/");
  await expect.poll(() => Object.keys(db.kept).length).toBeGreaterThan(4);
  // The core has it all, and the window still has its own copy.
  expect(await stored(page)).toBeGreaterThan(2_000_000);
  db.silent = false;
  await page.reload();
  await knowsListed(page);
  await expect.poll(() => stored(page)).toBeLessThan(100_000);
  expect(JSON.parse(db.kept["chord.media"].text!)).toHaveLength(900);
});

test("the version before opens every session after the records have moved, and what it does is taken in", async ({ page }) => {
  const db = await records(page);
  await fill(page);
  await page.goto("/");
  await knowsListed(page);
  await expect.poll(() => stored(page)).toBeLessThan(100_000);
  await page.evaluate(() => sessionStorage.setItem("version-before", "1"));
  await page.reload();
  await expect(page.locator('[data-pane="sessions"]')).toContainText("Work item 0");
  await expect.poll(() => page.evaluate(() => localStorage.getItem("chord.names")?.length ?? 0)).toBeGreaterThan(10_000);
  await page.evaluate(() => sessionStorage.removeItem("version-before"));
  await page.reload();
  await knowsListed(page);
  expect(JSON.parse(db.kept["chord.media"].text!)).toHaveLength(900);
  await expect.poll(() => stored(page)).toBeLessThan(100_000);
});

test("the welcome leaves a full storage for the main window to take in", async ({ page }) => {
  const db = await records(page);
  await fill(page);
  await page.goto("/welcome");
  await expect(page.locator('[data-testid="welcome"]')).toBeVisible();
  expect(Object.keys(db.kept)).toHaveLength(0);
  expect(await stored(page)).toBeGreaterThan(2_000_000);
  await page.goto("/");
  await knowsListed(page);
  expect(JSON.parse(db.kept["chord.media"].text!)).toHaveLength(900);
});

test("a start that cannot read the records says so, and the next has them all, with what was stopped still off", async ({ page }) => {
  test.setTimeout(90_000);
  const db = await records(page);
  await fill(page);
  await page.goto("/");
  await knowsListed(page);
  expect(await ask(page, "stop", { session: idOf(24) })).toContain("off your list");
  await expect.poll(() => JSON.parse(db.kept["chord.started"].text!)[LEAD].length).toBe(LISTED - 1);
  await expect.poll(() => stored(page)).toBeLessThan(100_000);
  const before = JSON.parse(db.kept["chord.started"].text!)[LEAD].length;

  db.locked = true;
  await page.reload();
  await expect(page.getByText("started without it")).toBeVisible(START);
  await expect(page.locator('[data-pane="sessions"]')).toBeVisible();
  expect(await ask(page, "read", { session: idOf(24) })).toContain("Chord has no session");

  db.locked = false;
  await page.reload();
  await expect(page.locator('[data-pane="sessions"]')).toBeVisible();
  await expect.poll(() => ask(page, "read", { session: idOf(25) }), { timeout: 20_000 }).not.toContain("Chord has no session");
  expect(await ask(page, "read", { session: idOf(24) })).toContain("Chord has no session");
  expect(JSON.parse(db.kept["chord.started"].text!)[LEAD]).toHaveLength(before);
  await expect.poll(() => page.evaluate(() => localStorage.getItem("chord.recordsUnread"))).toBeNull();
});

test("a damaged file is told of, and the starters have their sessions back from the session store", async ({ page }) => {
  await quitWithMany(page, { scale: 1, putAway: true, links: true });
  const db = await records(page);
  db.setAside = "window.damaged-1.db";
  await page.goto("/");
  await expect(page.getByText("It is kept as window.damaged-1.db")).toBeVisible(START);
  await expect.poll(() => ask(page, "read", { session: LOST }), { timeout: 20_000 }).not.toContain("Chord has no session");
});

for (const links of [true, false])
  test(`an open started session is the same to the pane, the count and the tools, its link ${links ? "kept" : "lost"}`, async ({ page }) => {
    await quitWithMany(page, { scale: 1, putAway: true, links, openStarted: true });
    const db = await records(page);
    if (!links) db.kept["chord.started"] = { text: "{}" };
    await page.goto("/");
    const rows = page.locator('[data-pane="sessions"] [data-testid="session-row"]');
    const lead = rows.filter({ hasText: "Work item 0 with" });
    // Under the lead a session is a line of its own kind, and no row.
    for (const n of [1, 2, 3]) {
      await expect(page.locator('[data-pane="sessions"]')).toContainText(`Work item ${n} with`, { timeout: 20_000 });
      await expect(rows.filter({ hasText: `Work item ${n} with` })).toHaveCount(links ? 0 : 1);
    }
    // Reopened and told nothing yet, they are at rest.
    if (links) await expect(lead).toContainText("3 done");
    else await expect(lead).not.toContainText(/running|done/);
    const list = await ask(page, "sessions", {});
    for (const n of [1, 2, 3]) {
      expect(list.includes(idOf(n))).toBe(links);
      const read = await ask(page, "read", { session: idOf(n) });
      if (links) expect(read).not.toContain("was not started by you");
      else expect(read).toContain("was not started by you");
    }
  });
