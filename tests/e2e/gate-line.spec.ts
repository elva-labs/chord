import { expect, test, type Locator, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// A session in a team run shows the run's steps on one line above the
// composer: the step it is on, why a gate holds, each gate behind it with
// its record, a waiver that says why, and an end where the lead is gone.

type Call = { method: string; options?: Record<string, unknown> };

async function token(page: Page): Promise<string> {
  const calls = await page.evaluate(
    () => (window as unknown as { __integrated: { calls: Call[] } }).__integrated.calls,
  );
  const start = calls.filter((call) => call.method === "start").at(-1);
  return start?.options?.token as string;
}

const VERDICT = {
  id: "v1",
  gate: 1,
  token: "reviewer-token",
  agent: "Researcher",
  agentVersion: null,
  on: "a1b2c3d4e5f6",
  plan: 2,
  folder: null,
  brief: "Review the plan for the refresh tokens.",
  approved: true,
  findings: "The plan covers expiry and rotation.",
  followUps: "",
  tree: null,
  at: 1_790_000_000,
};

function run(lead: string, line: string) {
  return {
    run: { lead, team: { name: "Ship with checks", members: [], gates: [] }, folder: "/projects/demo", base: "abc", at: 1_790_000_000 },
    plan: { version: 2, text: "Rotate the refresh tokens.", paths: [], hash: "plan2", at: 1_790_000_000 },
    places: [
      {
        folder: "/projects/demo",
        base: "abc",
        start: "abc",
        head: "def",
        tree: { ok: "tree" },
        change: { ok: "change" },
        changed: { ok: ["src/tokens.ts"] },
        merged: false,
      },
    ],
    gone: [],
    paths: [],
    gates: [
      {
        gate: { id: 1, who: "Researcher", when: "plan", touches: [], rounds: 3, added: false },
        standing: "approved",
        asks: 0,
        atLimit: false,
        reason: null,
        verdict: VERDICT,
        waiver: null,
        kept: null,
        folders: [],
      },
      {
        gate: { id: 2, who: "Reviewer", when: "change", touches: [], rounds: 3, added: false },
        standing: "waiting",
        asks: 0,
        atLimit: false,
        reason: "Reviewer has not reviewed the change",
        verdict: null,
        waiver: null,
        kept: null,
        folders: [],
      },
      {
        gate: { id: 3, who: "Security", when: "change", touches: ["src/auth/**"], rounds: 3, added: true },
        standing: "notNeeded",
        asks: 0,
        atLimit: false,
        reason: null,
        verdict: null,
        waiver: null,
        kept: null,
        folders: [],
      },
    ],
    line,
    buildingHeld: false,
    handingOverHeld: true,
    uncommittedHeld: false,
    waitsForTheUser: false,
  };
}

async function open(page: Page, lead?: string, settings: Record<string, unknown> = {}) {
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], ...settings } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await expect(page.getByTestId("composer-input")).toBeFocused();
  await expect(page.getByTestId("gate-line")).toHaveCount(0);
  const own = await token(page);
  await page.evaluate(
    ([own, state]) => {
      const w = window as unknown as {
        __runs?: Record<string, unknown>;
        __runChanged: (changed: { lead: string }) => void;
      };
      (w.__runs ??= {})[own] = state;
      w.__runChanged({ lead: own });
    },
    [own, run(lead ?? own, "Gates 1 of 2 · Reviewer has not reviewed the change")] as const,
  );
  await expect(page.getByTestId("gate-line")).toBeVisible();
  return own;
}

test("a team lead starts a reviewer on another harness without a permission card", async ({ page }) => {
  const team = { name: "Ship with checks", members: [{ agent: "Reviewer" }], gates: [{ who: "Reviewer", when: "change" }] };
  const harnesses = ["claude-code", "codex"];
  await installFakeCore(page, {
    open: [PROJECT], agents: harnesses, integrable: harnesses,
    settings: { integrated: harnesses, teams: [team] },
  });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  await page.getByTestId("agent-option").filter({ hasText: team.name }).click();
  await expect(page.locator("[data-testid='agent-chip']:visible")).toHaveText(team.name);
  await page.getByTestId("composer-input").fill("Check the cache");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("gate-line-ended")).toBeVisible();
  const lead = await token(page);
  await page.evaluate(({ lead, state, project }) => {
    const w = window as unknown as { __runs: Record<string, unknown>; __conductRequest: (call: unknown) => void };
    (w.__runs ??= {})[lead] = state;
    w.__conductRequest({
      id: "review", session: lead, cwd: project, tool: "start",
      arguments: { project, agent: "Reviewer", harness: "codex", prompt: "Review it", name: "Review the cache" },
    });
  }, { lead, state: run(lead, "Reviewer has not reviewed the change"), project: PROJECT });
  await expect(page.getByTestId("started-session").filter({ hasText: "Review the cache" })).toBeVisible();
  await expect(page.getByTestId("conduct-allow")).toBeHidden();
});

test("a lead read to be in no run says nothing is held, and that its run ended only once it had one", async ({ page }) => {
  const team = { name: "Ship with checks", members: [{ agent: "Reviewer" }], gates: [{ who: "Reviewer", when: "change" }] };
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [team] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  await page.getByTestId("agent-option").filter({ hasText: "Ship with checks" }).click();
  await expect(page.locator("[data-testid='agent-chip']:visible")).toHaveText("Ship with checks");
  const ended = page.getByTestId("gate-line-ended");
  const why = page.getByTestId("gate-line-ended-why");
  await oneRow(page.getByTestId("team-track"));
  // A new lead nothing was said to has no run to speak of yet.
  await expect(ended).toHaveCount(0);

  // Spoken to with no run read, it claims nothing of the past.
  await page.getByTestId("composer-input").fill("Add refresh tokens");
  await page.keyboard.press("Enter");
  await expect(why).toHaveText("The run of Ship with checks is not running, so nothing is held.");
  await expect(page.getByTestId("gate-line")).toHaveCount(0);

  // Once it has been read in its run, the run's end says it ended.
  const own = await token(page);
  const tell = (state: unknown) =>
    page.evaluate(
      ([own, state]) => {
        const w = window as unknown as {
          __runs?: Record<string, unknown>;
          __runChanged: (changed: { lead: string }) => void;
        };
        w.__runs ??= {};
        if (state === null) delete w.__runs[own];
        else w.__runs[own] = state;
        w.__runChanged({ lead: own });
      },
      [own, state] as const,
    );
  await tell(run(own, "Gates 1 of 2 · Reviewer has not reviewed the change"));
  await expect(page.getByTestId("gate-line")).toBeVisible();
  await expect(ended).toHaveCount(0);
  await tell(null);
  await expect(why).toHaveText(
    "The run of Ship with checks has ended, so nothing is held. It holds again from this session's next start.",
  );
  await expect(page.getByTestId("gate-line")).toHaveCount(0);
  await oneRow(ended);
  const toggle = ended.getByRole("button");
  const full = await why.innerText();
  await expect(toggle).toHaveAttribute("title", full);
  await expect(toggle).toHaveAccessibleName(/has ended.*next start/);
  await toggle.press("Enter");
  await expect(ended.getByTestId("ended-detail")).toHaveText(full);
  await toggle.press("Enter");
  const box = await ended.boundingBox();
  const composer = await page.getByTestId("composer-input").boundingBox();
  expect(box!.y + box!.height).toBeLessThanOrEqual(composer!.y);
});

test("a run the core cannot read says so in a box that opens to why, and one read before stays", async ({ page }) => {
  const team = { name: "Ship with checks", members: [{ agent: "Reviewer" }], gates: [{ who: "Reviewer", when: "change" }] };
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [team] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  await page.getByTestId("agent-option").filter({ hasText: "Ship with checks" }).click();
  const own = await token(page);
  const tell = (state: unknown, fails?: string) =>
    page.evaluate(
      ([own, state, fails]) => {
        const w = window as unknown as {
          __runs?: Record<string, unknown>;
          __runStateFails?: string;
          __runChanged: (changed: { lead: string }) => void;
        };
        w.__runs ??= {};
        if (state === null) delete w.__runs[own];
        else w.__runs[own] = state;
        if (fails === null) delete w.__runStateFails;
        else w.__runStateFails = fails;
        w.__runChanged({ lead: own });
      },
      [own, state, fails ?? null] as const,
    );
  const unread = page.getByTestId("gate-line-unread");
  const WHY = "the run could not be read or written: no such column: a.grant_of in SELECT a.gate, a.folder, a.at, a.covers, a.grant_of, a.id FROM allowed_rounds a JOIN runs r ON r.lead = a.lead AND r.at = a.run_at";
  await tell(null, WHY);
  await page.getByTestId("composer-input").fill("Add refresh tokens");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("gate-line-unread-why")).toHaveText("The team's run can't be read");
  await expect(page.getByTestId("gate-line")).toHaveCount(0);
  await expect(page.getByTestId("gate-line-ended")).toHaveCount(0);
  await oneRow(unread);
  const box = await unread.boundingBox();
  const composer = await page.getByTestId("composer-input").boundingBox();
  expect(box!.y + box!.height).toBeLessThanOrEqual(composer!.y);
  // It stands in the box the run's line has, with an edge and a fill.
  const look = await unread.evaluate((el) => {
    const { boxShadow, backgroundColor } = getComputedStyle(el);
    return { boxShadow, backgroundColor };
  });
  expect(look.boxShadow).toContain("inset");
  expect(look.backgroundColor).not.toBe("rgba(0, 0, 0, 0)");

  // The core's words are a click away, whole within the box, and copied.
  const toggle = page.getByTestId("gate-line-unread-toggle");
  const detail = page.getByTestId("gate-line-unread-detail");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect(detail).toHaveCount(0);
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  await expect(detail).toHaveText(WHY);
  await expect(unread).toContainText(
    "Until it can be read, nothing is approved: this session's pushes, pull requests and the sessions it starts are refused, and its goal waits.",
  );
  expect(await detail.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  const opened = await unread.boundingBox();
  const inside = await detail.boundingBox();
  expect(inside!.x).toBeGreaterThanOrEqual(opened!.x);
  expect(inside!.x + inside!.width).toBeLessThanOrEqual(opened!.x + opened!.width);
  await page.getByTestId("gate-line-unread-copy").click();
  await expect(page.getByTestId("gate-line-unread-copy")).toHaveText("Copied");
  expect(await page.evaluate(() => (window as unknown as { __copied: string[] }).__copied)).toEqual([WHY]);
  await toggle.click();
  await expect(detail).toHaveCount(0);

  // Read again, the run takes the line's place; failing after, it stays.
  await tell(run(own, "Gates 1 of 2 · Reviewer has not reviewed the change"));
  await expect(page.getByTestId("gate-line")).toBeVisible();
  await expect(unread).toHaveCount(0);
  const reads = () =>
    page.evaluate((own) => (window as unknown as { __runReads: Record<string, number> }).__runReads[own] ?? 0, own);
  const before = await reads();
  await tell(run(own, "Gates 1 of 2 · Reviewer has not reviewed the change"), "the store is locked");
  await expect.poll(reads).toBeGreaterThan(before);
  await expect(page.getByTestId("gate-line")).toBeVisible();
  await expect(unread).toHaveCount(0);
});

test("shows the run's gates in one line, and each gate's standing behind it", async ({ page }) => {
  await open(page);
  await expect(page.getByTestId("run-approvals-change")).toHaveText("0 of 1");
  await expect(page.getByTestId("gate-line-why")).toHaveText("Reviewer has not reviewed the change");
  await expect(page.getByTestId("gate-line-end")).toHaveCount(0);

  const toggle = page.getByTestId("gate-line-toggle");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  const rows = page.getByTestId("gate-row");
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0).getByTestId("gate-standing")).toHaveText("Approved");
  await expect(rows.nth(1).getByTestId("gate-standing")).toHaveText("Waiting");
  await expect(rows.nth(2).getByTestId("gate-standing")).toHaveText("Not needed");
  await expect(rows.nth(2)).toContainText("Added by the lead");
  // Only a gate that holds can be waived.
  await expect(rows.nth(0).getByTestId("gate-waive")).toHaveCount(0);

  // The record says what was reviewed, the verdict, the findings, and
  // keeps the rest behind Details.
  await rows.nth(0).getByTestId("gate-open").click();
  const record = page.getByTestId("gate-record");
  await expect(record).toBeVisible();
  await expect(record.locator("h2")).toHaveText("Researcher approved the plan");
  await expect(page.getByTestId("gate-record-verdict")).toContainText("Approved.");
  await expect(page.getByTestId("gate-record-findings")).toHaveText("The plan covers expiry and rotation.");
  await expect(record).toContainText("Plan v2");
  await expect(record).not.toContainText("a1b2c3d");
  await page.getByTestId("gate-record-details").click();
  await expect(record).toContainText("a1b2c3d");
  await expect(page.getByTestId("gate-record-agent")).toHaveText("Researcher");
  await page.keyboard.press("Escape");
  await expect(record).toHaveCount(0);
  await expect(rows.nth(0).getByTestId("gate-open")).toBeFocused();
});

test("waives a gate, asking only why", async ({ page }) => {
  const own = await open(page);
  await page.getByTestId("gate-line-toggle").click();
  const waiting = page.getByTestId("gate-row").nth(1);
  await waiting.hover();
  await waiting.getByTestId("gate-waive").click();
  const ask = page.getByTestId("gate-waive-ask");
  await expect(ask).toBeVisible();
  await expect(page.getByTestId("gate-waive-why")).toBeFocused();
  await expect(page.getByTestId("gate-waive-confirm")).toBeDisabled();

  // Escape leaves it as it was.
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  await expect(waiting.getByTestId("gate-waive")).toBeFocused();

  await waiting.getByTestId("gate-waive").click();
  await page.getByTestId("gate-waive-why").fill("Docs only, nothing to review");
  await page.keyboard.press("Enter");
  await expect(ask).toHaveCount(0);
  const waivers = await page.evaluate(
    () => (window as unknown as { __waivers?: unknown[] }).__waivers ?? [],
  );
  expect(waivers).toEqual([{ token: own, gate: 2, reason: "Docs only, nothing to review" }]);

  // The run is read again: the gate stands waived, the line counts it,
  // and its record says why.
  await expect(page.getByTestId("run-approvals-change")).toHaveAttribute("data-state", "done");
  await expect(page.getByTestId("gate-line-why")).toHaveText("Lead hands over");
  await expect(waiting.getByTestId("gate-standing")).toHaveText("Waived");
  await expect(waiting.getByTestId("gate-waive")).toHaveCount(0);
  await waiting.getByTestId("gate-open").click();
  await expect(page.getByTestId("gate-record-waiver")).toContainText("Docs only, nothing to review");
});

test("a waiver given for an earlier change leaves the gate waiting, says so, and offers Waive again", async ({ page }) => {
  const own = await open(page);
  const state = run(own, "Gates 1 of 2 · The user waived Reviewer's gate for an earlier change");
  const reason = "the user waived Reviewer's gate for an earlier change, and Reviewer has not approved the change yet";
  Object.assign(state.gates[1], {
    standing: "waiting",
    reason,
    waiver: { gate: 2, reason: "Docs only, nothing to review", at: 1_790_000_000 },
  });
  await page.evaluate(
    ([own, state]) => {
      const w = window as unknown as {
        __runs: Record<string, unknown>;
        __runChanged: (changed: { lead: string }) => void;
      };
      w.__runs[own] = state;
      w.__runChanged({ lead: own });
    },
    [own, state] as const,
  );
  await page.getByTestId("gate-line-toggle").click();
  const row = page.getByTestId("gate-row").nth(1);
  await expect(row.getByTestId("gate-standing")).toHaveText("Waiting");
  await expect(row.getByTestId("gate-earlier")).toHaveText("Waived by you for an earlier change");
  await expect(row.getByTestId("gate-waive")).toBeVisible();
  await row.getByTestId("gate-open").click();
  const record = page.getByTestId("gate-record");
  await expect(record.locator("h2")).toHaveText("Reviewer before handing over: waived for an earlier change");
  await expect(page.getByTestId("gate-record-waiver")).toContainText("Waived by you for an earlier change");
  await expect(record).toContainText(
    "you waived Reviewer's approval for an earlier change, and Reviewer has not approved the change yet",
  );
  await expect(page.getByTestId("gate-record-foot")).toHaveCount(0);
});

test("a gate at its limit whose waiver is for an earlier change reads as asking for changes, not out of date", async ({ page }) => {
  const own = await open(page);
  const state = run(own, "Gates 1 of 2 · The user waived Reviewer's gate for an earlier change");
  const reason =
    "the user waived Reviewer's gate for an earlier change, and Reviewer asked for changes to the change 3 times; the gate waits for the user, who may allow another round or waive it";
  Object.assign(state.gates[1], {
    standing: "waiting",
    asks: 3,
    atLimit: true,
    reason,
    verdict: { ...VERDICT, id: "v2", gate: 2, plan: null, approved: false, findings: "Fix the expiry." },
    waiver: { gate: 2, reason: "Good enough", at: 1_790_000_000 },
  });
  await page.evaluate(
    ([own, state]) => {
      const w = window as unknown as {
        __runs: Record<string, unknown>;
        __runChanged: (changed: { lead: string }) => void;
      };
      w.__runs[own] = state;
      w.__runChanged({ lead: own });
    },
    [own, state] as const,
  );
  await page.getByTestId("gate-line-toggle").click();
  const row = page.getByTestId("gate-row").nth(1);
  await expect(row.getByTestId("gate-standing")).toHaveText("Waiting");
  await expect(row.getByTestId("gate-limit")).toHaveText(
    "you waived Reviewer's approval for an earlier change, and Reviewer asked for changes to the change 3 times; the approval waits for you: allow another round or waive it",
  );
  await expect(row.getByTestId("gate-earlier")).toHaveCount(0);
  await row.getByTestId("gate-open").click();
  const verdict = page.getByTestId("gate-record-verdict");
  await expect(verdict.locator("b")).toHaveText("Asked for changes.");
  await expect(verdict).not.toContainText("Out of date.");
});

test("a waiver of work that moved since the gates were read is refused, and the run read again", async ({ page }) => {
  const own = await open(page);
  await page.getByTestId("gate-line-toggle").click();
  const waiting = page.getByTestId("gate-row").nth(1);
  await waiting.hover();
  await waiting.getByTestId("gate-waive").click();
  await page.getByTestId("gate-waive-why").fill("Docs only, nothing to review");

  // The work moves while the user writes why; nothing tells the window.
  await page.evaluate((own) => {
    const w = window as unknown as {
      __runs: Record<string, { places: unknown[]; line: string; gates: { reason: string | null }[] }>;
    };
    const now = w.__runs[own];
    now.places = [
      {
        folder: "/projects/demo",
        base: "abc",
        start: "abc",
        head: null,
        tree: { ok: "t2" },
        change: { ok: "c2" },
        changed: { ok: ["src/main.ts"] },
        merged: false,
      },
    ];
    now.line = "Gates 1 of 2 · Reviewer has not reviewed the new change";
    now.gates[1].reason = "Reviewer has not reviewed the new change";
  }, own);
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("gate-waive-problem")).toContainText("The work changed since the approvals were read");
  await expect(page.getByTestId("gate-line-why")).toHaveText("Reviewer has not reviewed the new change");
  const none = await page.evaluate(() => (window as unknown as { __waivers?: unknown[] }).__waivers ?? []);
  expect(none).toEqual([]);

  // Waived again on what the window shows now, it is given.
  await page.getByTestId("gate-waive-confirm").click();
  await expect(page.getByTestId("gate-waive-ask")).toHaveCount(0);
  await expect(waiting.getByTestId("gate-standing")).toHaveText("Waived");
});

test("a waiver names what the gates showed when the user was asked why, so work read again under the sheet is refused", async ({ page }) => {
  const own = await open(page);
  await page.getByTestId("gate-line-toggle").click();
  const waiting = page.getByTestId("gate-row").nth(1);
  await waiting.hover();
  await waiting.getByTestId("gate-waive").click();
  await page.getByTestId("gate-waive-why").fill("Docs only, nothing to review");
  const reads = () =>
    page.evaluate((own) => (window as unknown as { __runReads: Record<string, number> }).__runReads[own], own);
  const before = await reads();

  // The work moves while the user writes why, and the window is told and
  // reads it again under the sheet.
  await page.evaluate((own) => {
    const w = window as unknown as {
      __runs: Record<string, { places: unknown[] }>;
      __runChanged: (changed: { lead: string }) => void;
    };
    w.__runs[own].places = [
      {
        folder: "/projects/demo",
        base: "abc",
        start: "abc",
        head: null,
        tree: { ok: "t3" },
        change: { ok: "c3" },
        changed: { ok: ["src/main.ts"] },
        merged: false,
      },
    ];
    w.__runChanged({ lead: own });
  }, own);
  await expect.poll(reads).toBe(before + 1);
  await page.getByTestId("gate-waive-confirm").click();
  await expect(page.getByTestId("gate-waive-problem")).toContainText("The work changed since the approvals were read");
  const none = await page.evaluate(() => (window as unknown as { __waivers?: unknown[] }).__waivers ?? []);
  expect(none).toEqual([]);

  await page.getByTestId("gate-waive-confirm").click();
  await expect(page.getByTestId("gate-waive-ask")).toHaveCount(0);
  await expect(waiting.getByTestId("gate-standing")).toHaveText("Waived");
});

test("keeps a waiver's reason to the core's limit, and says why one is refused", async ({ page }) => {
  await open(page);
  await page.getByTestId("gate-line-toggle").click();
  const waiting = page.getByTestId("gate-row").nth(1);
  await waiting.hover();
  await waiting.getByTestId("gate-waive").click();
  const why = page.getByTestId("gate-waive-why");
  await expect(why).toHaveAttribute("maxlength", "500");
  // A run gone before the waiver lands is refused, out loud.
  await page.evaluate(() => {
    delete (window as unknown as { __runs: Record<string, unknown> }).__runs[
      Object.keys((window as unknown as { __runs: Record<string, unknown> }).__runs)[0]
    ];
  });
  await why.fill("Docs only");
  await page.keyboard.press("Enter");
  const problem = page.getByTestId("gate-waive-problem");
  await expect(problem).toHaveText("That session is in no run.");
  await expect(problem).toHaveAttribute("role", "alert");
});

test("reads the run once for a burst of moves, and never while the user types", async ({ page }) => {
  const own = await open(page);
  const reads = () =>
    page.evaluate((own) => (window as unknown as { __runReads: Record<string, number> }).__runReads[own], own);
  await expect.poll(reads).toBeGreaterThan(0);
  const before = await reads();
  await page.evaluate((own) => {
    const w = window as unknown as { __runChanged: (changed: { lead: string }) => void };
    for (let at = 0; at < 5; at++) w.__runChanged({ lead: own });
  }, own);
  await expect.poll(reads).toBe(before + 1);
  await page.getByTestId("composer-input").pressSequentially("a plan for the tokens", { delay: 10 });
  await page.waitForTimeout(300);
  expect(await reads()).toBe(before + 1);
});

test("shows an approval of an earlier plan as out of date, in the waiting colour", async ({ page }) => {
  const own = await open(page);
  await page.evaluate((own) => {
    const w = window as unknown as {
      __runs: Record<string, { gates: { standing: string }[] }>;
      __runChanged: (changed: { lead: string }) => void;
    };
    w.__runs[own].gates[0].standing = "outOfDate";
    w.__runChanged({ lead: own });
  }, own);
  await page.getByTestId("gate-line-toggle").click();
  const row = page.getByTestId("gate-row").nth(0);
  await expect(row.getByTestId("gate-standing")).toHaveText("Out of date");
  const waiting = page.getByTestId("gate-row").nth(1).getByTestId("gate-standing");
  const colour = (locator: typeof waiting) => locator.evaluate((node) => getComputedStyle(node).color);
  expect(await colour(row.getByTestId("gate-standing"))).toBe(await colour(waiting));
  await row.getByTestId("gate-open").click();
  await expect(page.getByTestId("gate-record").locator("h2")).toHaveText("Researcher approved an earlier plan");
  await expect(page.getByTestId("gate-record-verdict")).toContainText("Out of date.");
  await expect(page.getByTestId("gate-record-verdict")).not.toContainText("Approved.");
});

test("shows an approval the lead kept apart from one given on the change, with why and the follow-ups", async ({ page }) => {
  const own = await open(page);
  await page.evaluate((own) => {
    const w = window as unknown as {
      __runs: Record<string, { gates: Record<string, unknown>[]; line: string }>;
      __runChanged: (changed: { lead: string }) => void;
    };
    const state = w.__runs[own];
    Object.assign(state.gates[1], {
      standing: "kept",
      asks: 1,
      reason: "the lead kept Reviewer's approval of the change: renamed a local, as the review asked",
      verdict: {
        id: 7,
        gate: 2,
        token: "reviewer-token",
        agent: "Reviewer",
        agentVersion: null,
        on: "c0ffee123456",
        plan: null,
        folder: "/projects/demo",
        base: "abc",
        brief: "Review the change.",
        approved: true,
        findings: "",
        followUps: "Rename tmp in src/auth.ts:12 to token.",
        at: 1_790_000_000,
      },
      kept: {
        id: 1,
        gate: 2,
        verdict: 7,
        token: own,
        folder: "/projects/demo",
        on: "beefcafe9876",
        base: "abc",
        reason: "renamed a local, as the review asked",
        at: 1_790_000_100,
      },
    });
    state.line = "Gates 2 of 2 · The lead kept Reviewer's approval of the change: renamed a local, as the review asked";
    w.__runChanged({ lead: own });
  }, own);
  await expect(page.getByTestId("run-approvals-change")).toHaveAttribute("data-state", "done");
  await expect(page.getByTestId("gate-line-why")).toContainText("The lead kept Reviewer's approval");
  // The closed strip is one line high in a narrow column: the line is cut
  // there, and is whole on hover and in the opened steps.
  const why = page.getByTestId("gate-line-why");
  await page.getByTestId("gate-line").evaluate((node) => ((node as HTMLElement).style.maxWidth = "420px"));
  expect(await why.evaluate((node) => node.scrollWidth > node.clientWidth)).toBe(true);
  expect(Math.round(await why.evaluate((node) => node.clientHeight / parseFloat(getComputedStyle(node).lineHeight)))).toBe(1);
  await expect(why).toHaveAttribute("title", /renamed a local, as the review asked/);
  await page.getByTestId("gate-line").evaluate((node) => ((node as HTMLElement).style.maxWidth = ""));

  await page.getByTestId("gate-line-toggle").click();
  const row = page.getByTestId("gate-row").nth(1);
  await expect(row).toHaveAttribute("data-standing", "kept");
  await expect(row.getByTestId("gate-standing")).toHaveText("Approved, kept");
  await expect(row.getByTestId("gate-kept")).toHaveText("Kept by the lead: renamed a local, as the review asked");
  // Kept holds nothing, so there is nothing to waive, and it is not in
  // the green of an approval given on the change.
  await expect(row.getByTestId("gate-waive")).toHaveCount(0);
  const approved = page.getByTestId("gate-row").nth(0).getByTestId("gate-standing");
  const colour = (locator: Locator) => locator.evaluate((node) => getComputedStyle(node).color);
  expect(await colour(row.getByTestId("gate-standing"))).not.toBe(await colour(approved));
  // Its icon differs in shape, not in colour alone.
  const icon = (at: Locator) => at.locator(".nd path").getAttribute("d");
  expect(await icon(row)).not.toBe(await icon(page.getByTestId("gate-row").nth(0)));

  await row.getByTestId("gate-open").click();
  const record = page.getByTestId("gate-record");
  await expect(record.locator("h2")).toHaveText("Reviewer approved an earlier change, kept by the lead");
  await expect(page.getByTestId("gate-record-keep")).toContainText("Kept by the lead,");
  // The reason follows a full stop there, so it starts a sentence.
  await expect(page.getByTestId("gate-record-keep")).toContainText(". Renamed a local, as the review asked");
  await expect(page.getByTestId("gate-record-verdict")).toContainText("Approved on an earlier change.");
  await expect(page.getByTestId("gate-record-follow-ups")).toHaveText("Rename tmp in src/auth.ts:12 to token.");
  // A gate that once asked for changes still warns of what ends the keep.
  await expect(page.getByTestId("gate-record-foot")).toHaveText("Asked for changes once · Out of date if the work changes again");
  await page.getByTestId("gate-record-details").click();
  await expect(record).toContainText("beefcaf");
});

test("names the folder a keep is in when the gate is judged in more than one", async ({ page }) => {
  const own = await open(page);
  await page.evaluate((own) => {
    const w = window as unknown as {
      __runs: Record<string, { gates: Record<string, unknown>[]; line: string }>;
      __runChanged: (changed: { lead: string }) => void;
    };
    const state = w.__runs[own];
    Object.assign(state.gates[1], {
      standing: "outOfDate",
      reason: "Reviewer's approval of the change in /projects/api is out of date",
      folders: [
        { folder: "/projects/demo", standing: "kept", reason: "the lead kept Reviewer's approval of the change in /projects/demo: a rename", asks: 0, atLimit: false },
        { folder: "/projects/api", standing: "outOfDate", reason: "Reviewer's approval of the change in /projects/api is out of date", asks: 0, atLimit: false },
      ],
      kept: {
        id: 1,
        gate: 2,
        verdict: 7,
        token: own,
        folder: "/projects/demo",
        on: "beefcafe9876",
        base: "abc",
        reason: "a rename",
        at: 1_790_000_100,
      },
    });
    w.__runChanged({ lead: own });
  }, own);
  await page.getByTestId("gate-line-toggle").click();
  const row = page.getByTestId("gate-row").nth(1);
  await expect(row.getByTestId("gate-standing")).toHaveText("Out of date");
  await expect(row.getByTestId("gate-kept")).toHaveText("Kept in demo by the lead: a rename");
  await expect(row).toContainText("api: out of date");
});

test("names the folder a gate waits for the user in and counts its asks there", async ({ page }) => {
  const own = await open(page);
  await page.evaluate((own) => {
    const w = window as unknown as {
      __runs: Record<string, { gates: Record<string, unknown>[] }>;
      __runChanged: (changed: { lead: string }) => void;
    };
    Object.assign(w.__runs[own].gates[1], {
      standing: "waiting",
      asks: 3,
      atLimit: false,
      reason: "Reviewer has not approved the change in /projects/demo yet",
      verdict: { id: "v2", gate: 2, token: "reviewer-token", agent: "Reviewer", agentVersion: null, on: "beefcafe", plan: null, folder: "/projects/api", brief: "", approved: false, findings: "Fix it.", followUps: "", tree: null, at: 1_790_000_000 },
      folders: [
        { folder: "/projects/demo", standing: "waiting", reason: "Reviewer has not approved the change in /projects/demo yet", asks: 0, atLimit: false },
        { folder: "/projects/api", standing: "waiting", reason: "Reviewer asked for changes to the change in /projects/api 3 times; the gate waits for the user, who may allow another round or waive it", asks: 3, atLimit: true },
      ],
    });
    w.__runChanged({ lead: own });
  }, own);
  await page.getByTestId("gate-line-toggle").click();
  const row = page.getByTestId("gate-row").nth(1);
  await expect(row).toContainText("demo: waiting");
  await expect(row).toContainText("api: waits for you");
  await row.getByTestId("gate-open").click();
  await expect(page.getByTestId("gate-record-foot")).toHaveText("Asked for changes at most 3 times in one folder");
});

test("says Copied once a gate's summary is copied", async ({ page }) => {
  await open(page);
  await page.getByTestId("gate-line-toggle").click();
  await page.getByTestId("gate-row").nth(0).getByTestId("gate-open").click();
  const copy = page.getByTestId("gate-record-copy");
  await expect(copy).toHaveText("Copy summary");
  await copy.click();
  await expect(copy).toHaveText("Copied");
  const copied = await page.evaluate(() => (window as unknown as { __copied?: string[] }).__copied ?? []);
  expect(copied.at(-1)).toContain("Researcher approved the plan");
  await expect(copy).toHaveText("Copy summary", { timeout: 3000 });
});

test("offers to end the run from a member when its lead has no row", async ({ page }) => {
  const own = await open(page, "gone-lead-token");
  const end = page.getByTestId("gate-line-end");
  await expect(end).toBeVisible();
  await oneRow(page.getByTestId("gate-line"));
  // The fake keeps the run under the member's token, so ending it by the
  // lead's token is what the test reads.
  await end.click();
  // It asks first; Escape leaves the run as it was.
  const ask = page.getByTestId("gate-end-ask");
  await expect(ask).toContainText("End this run?");
  await expect(ask).toContainText("They hold again if its lead is started again.");
  await expect(page.getByTestId("gate-end-confirm")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(ask).toHaveCount(0);
  await expect(end).toBeFocused();
  const ended = () =>
    page.evaluate(() => (window as unknown as { __runsEnded?: unknown[] }).__runsEnded ?? []);
  expect(await ended()).toEqual([]);

  // A refusal is said where the question was, and the run stands.
  await page.evaluate(() => {
    (window as unknown as { __runEndFails?: string }).__runEndFails = "The run store is busy.";
  });
  await end.click();
  await page.getByTestId("gate-end-confirm").click();
  await expect(page.getByTestId("gate-end-problem")).toHaveText("The run store is busy.");
  await expect(ask).toBeVisible();

  await page.evaluate(() => delete (window as unknown as { __runEndFails?: string }).__runEndFails);
  await page.getByTestId("gate-end-confirm").click();
  await expect.poll(ended).toEqual([{ project: PROJECT, token: "gone-lead-token" }]);
  await expect(ask).toHaveCount(0);
  expect(own).not.toBe("gone-lead-token");
});

for (const look of ["modern", "terminal"])
  test(`over a background the line shows its card and a popover is painted as one, ${look}`, async ({ page }) => {
    const lagoon = { dots: [{ hue: 192, chroma: 0.9 }], harmony: "free", strength: 0.6, grain: 0.25 };
    await open(page, undefined, { look, backgrounds: { teal: lagoon }, cards: { teal: 0.25 } });
    await expect(page.locator(":root")).toHaveAttribute("data-cards", /.*/);
    const paint = (locator: Locator) =>
      locator.evaluate((element) => {
        const style = getComputedStyle(element);
        return `${style.backgroundColor} ${style.backgroundImage} ${style.backgroundAttachment}`;
      });
    const agent = "section[data-pane='agent']";
    const card = await paint(page.locator(look === "modern" ? `${agent} > .body` : agent));
    // The line is filled with a translucent tint, so the card shows through it.
    expect(await paint(page.getByTestId("gate-line"))).toMatch(/^rgba\(.*, 0\.\d+\) none scroll$/);
    await page.getByTestId("gate-line-toggle").click();
    await page.getByTestId("gate-waive").click();
    expect(await paint(page.getByTestId("gate-waive-ask"))).toBe(card);
  });

/** The run of `own` with its Reviewer's gate as `over` has it. */
async function tellGate(page: Page, own: string, over: Record<string, unknown>, waits = true) {
  const state = run(own, "");
  Object.assign(state.gates[1], over);
  state.waitsForTheUser = waits;
  await page.evaluate(
    ([own, state]) => {
      const w = window as unknown as {
        __runs: Record<string, unknown>;
        __runChanged: (changed: { lead: string }) => void;
      };
      w.__runs[own] = state;
      w.__runChanged({ lead: own });
    },
    [own, state] as const,
  );
}

const AT_LIMIT = {
  standing: "waiting",
  asks: 3,
  atLimit: true,
  reason: "Reviewer asked for changes to the change 3 times; the gate waits for the user, who may allow another round or waive it",
  verdict: { ...VERDICT, id: "v3", gate: 2, plan: null, approved: false, findings: "The queue has no tag." },
};

test("a gate at its limit is allowed another round from the closed line, beside Waive, and the lead is told", async ({ page }) => {
  const own = await open(page);
  await tellGate(page, own, AT_LIMIT);
  const another = page.getByTestId("run-another-round");
  const waive = page.getByTestId("run-waive");
  await expect(another).toHaveText("Allow round 4");
  await expect(page.getByTestId("gate-line-why")).toHaveText("Reviewer asked for changes 3 times");
  // The round comes first, on the same line as Waive.
  const [a, w] = [(await another.boundingBox())!, (await waive.boundingBox())!];
  expect(a.x + a.width).toBeLessThanOrEqual(w.x);
  expect(Math.abs(a.y + a.height / 2 - (w.y + w.height / 2))).toBeLessThan(2);

  await another.click();
  await expect(another).toHaveCount(0);
  await expect(waive).toHaveCount(0);
  const allowed = await page.evaluate(() => (window as unknown as { __allowed?: unknown[] }).__allowed);
  expect(allowed).toEqual([{ token: own, gate: 2 }]);
  await expect(page.getByTestId("gate-line-why")).not.toHaveText("Reviewer asked for changes 3 times");
  await expect(page.getByTestId("gate-line")).not.toHaveClass(/\bask\b/);
  // The lead hears it as the user's own line.
  await expect(page.getByTestId("user-message").filter({ hasText: "I allowed Reviewer another round on the change." })).toBeVisible();
});

test("a lead's start of an approver that waits asks by the round, in the words of the strip above it", async ({ page }) => {
  const team = { name: "Ship with checks", members: [{ agent: "Reviewer" }], gates: [{ who: "Reviewer", when: "change" }] };
  await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], teams: [team] } });
  await page.goto("/");
  await page.getByTestId("start-agent").click();
  await startNew(page);
  await page.locator("[data-testid='more-chip']:visible").click();
  await page.getByTestId("more-option").filter({ hasText: "Agent" }).click();
  await page.getByTestId("agent-option").filter({ hasText: team.name }).click();
  await page.getByTestId("composer-input").fill("Check the cache");
  await page.keyboard.press("Enter");
  await expect(page.getByTestId("gate-line-ended")).toBeVisible();
  const own = await token(page);
  await page.evaluate(() => void ((window as unknown as { __runs?: Record<string, unknown> }).__runs ??= {}));
  await tellGate(page, own, AT_LIMIT);
  await page.evaluate(({ own, project }) => {
    (window as unknown as { __conductRequest: (call: unknown) => void }).__conductRequest({
      id: "again", session: own, cwd: project, tool: "start",
      arguments: { project, agent: "Reviewer", prompt: "Review it again" },
    });
  }, { own, project: PROJECT });
  await expect(page.getByTestId("conduct-round")).toContainText("its approval waits for you. Allow round 4? The team allows 3 rounds.");
  await expect(page.getByTestId("conduct-allow-round")).toContainText("Allow round 4");
  await expect(page.getByTestId("run-another-round")).toHaveText("Allow round 4");
  await page.getByTestId("conduct-allow-round").click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __allowed?: unknown[] }).__allowed)).toEqual([{ token: own, gate: 2 }]);
});

test("a gate's row at its limit offers another round, and says the round allowed and its approval", async ({ page }) => {
  const own = await open(page);
  await tellGate(page, own, AT_LIMIT);
  await page.getByTestId("gate-line-toggle").click();
  const rows = page.getByTestId("gate-row");
  const row = rows.nth(1);
  await expect(row.getByTestId("gate-limit")).toHaveText(
    "Reviewer asked for changes to the change 3 times; the approval waits for you: allow another round or waive it",
  );
  await expect(rows.nth(0).getByTestId("gate-another-round")).toHaveCount(0);
  await row.hover();
  await expect(row.getByTestId("gate-another-round")).toBeVisible();
  await expect(row.getByTestId("gate-waive")).toBeVisible();
  const [a, w] = [(await row.getByTestId("gate-another-round").boundingBox())!, (await row.getByTestId("gate-waive").boundingBox())!];
  expect(a.x + a.width).toBeLessThanOrEqual(w.x);

  await row.getByTestId("gate-another-round").click();
  await expect(row.getByTestId("gate-allowed")).toHaveText("Round 4, allowed by you after it asked for changes 3 times");
  await expect(row.getByTestId("gate-another-round")).toHaveCount(0);
  await expect(row.getByTestId("gate-limit")).toHaveCount(0);

  // Approved in the round allowed: the gate passes, with no waiver.
  await tellGate(
    page,
    own,
    {
      standing: "approved",
      asks: 3,
      atLimit: false,
      allowed: 1,
      // The round that counts here, and a later one given elsewhere.
      allowedAt: 1_790_000_600,
      allowances: [
        { gate: 2, folder: "/projects/demo", at: 1_790_000_600 },
        { gate: 2, folder: "/projects/other", at: 1_790_011_400 },
      ],
      reason: "Reviewer approved the change",
      verdict: { ...VERDICT, id: "v4", gate: 2, plan: null, approved: true, findings: "Every resource has the tag now.", at: 1_790_000_900 },
    },
    false,
  );
  await expect(row.getByTestId("gate-standing")).toHaveText("Approved");
  await expect(row.getByTestId("gate-allowed")).toHaveText("Approved in a 4th round you allowed");
  await row.getByTestId("gate-open").click();
  const note = page.getByTestId("gate-record-allowed");
  await expect(note).toContainText("You allowed a 4th round,");
  await expect(note).toContainText("It asked for changes 3 times before it.");
  // It names when the round that counts was allowed, not the gate's last allowance.
  const [counts, later] = await page.evaluate(() =>
    [1_790_000_600, 1_790_011_400].map((at) => new Date(at * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })),
  );
  await expect(note.locator("b")).toHaveText(`You allowed a 4th round, ${counts}.`);
  expect(counts).not.toBe(later);
  // The note stands between what was reviewed and the verdict.
  const what = note.locator("xpath=preceding-sibling::p[1]");
  const [h, n, t, v] = [
    (await what.boundingBox())!,
    (await note.boundingBox())!,
    (await note.locator("b").boundingBox())!,
    (await page.getByTestId("gate-record-verdict").boundingBox())!,
  ];
  expect(n.y + n.height).toBeLessThanOrEqual(v.y);
  // Its words stand apart from what was reviewed and from the verdict, as the mockup draws them.
  expect(t.y - (h.y + h.height)).toBeGreaterThanOrEqual(20);
  expect(v.y - (t.y + t.height)).toBeGreaterThanOrEqual(20);
  await expect(page.getByTestId("gate-record-waiver")).toHaveCount(0);
});

test("another round the core refuses says why where it was asked, and the run is read again", async ({ page }) => {
  const own = await open(page);
  await tellGate(page, own, AT_LIMIT);
  await expect(page.getByTestId("run-another-round")).toBeVisible();
  // The work moves while the line is on screen; nothing tells the window.
  await page.evaluate((own) => {
    const w = window as unknown as { __runs: Record<string, { places: Record<string, unknown>[] }> };
    const now = w.__runs[own];
    now.places = [{ ...now.places[0], tree: { ok: "t2" }, change: { ok: "moved" } }];
  }, own);
  const reads = () =>
    page.evaluate((own) => (window as unknown as { __runReads: Record<string, number> }).__runReads[own], own);
  const before = await reads();
  await page.getByTestId("run-another-round").click();
  const problem = page.getByTestId("gate-round-problem");
  await expect(problem).toHaveText(
    "The work changed since the approvals were read, so no round is allowed. Look at the approval again, and allow the round again if it still should go ahead.",
  );
  const allowed = await page.evaluate(() => (window as unknown as { __allowed?: unknown[] }).__allowed);
  expect(allowed).toBeUndefined();
  // Read again, the window shows what moved, and the next try goes ahead.
  await expect.poll(reads).toBe(before + 1);
  await expect(page.getByTestId("run-rereading")).toHaveCount(0);
  await page.getByTestId("run-another-round").click();
  await expect(problem).toHaveCount(0);
  await expect(page.getByTestId("run-another-round")).toHaveCount(0);

  await tellGate(page, own, AT_LIMIT);
  await page.evaluate(() => {
    (window as unknown as { __allowRoundFails?: string }).__allowRoundFails = "Reviewer's approval does not wait for the user, so it needs no other round.";
  });
  await page.getByTestId("gate-line-toggle").click();
  const row = page.getByTestId("gate-row").nth(1);
  await row.hover();
  await row.getByTestId("gate-another-round").click();
  await expect(row.getByTestId("gate-round-problem")).toHaveText("Reviewer's approval does not wait for the user, so it needs no other round.");
  await row.getByRole("button", { name: "Close" }).click();
  await expect(page.getByTestId("gate-round-problem")).toHaveCount(0);
});

test("a gate at its raised limit says, in the user's words alone, how many asks came in rounds they allowed", async ({ page }) => {
  const own = await open(page);
  await tellGate(page, own, {
    ...AT_LIMIT,
    asks: 4,
    allowed: 1,
    allowances: [{ gate: 2, folder: "/projects/demo", at: 1_790_000_600 }],
    reason: "Reviewer asked for changes to the change 4 times, once in a round the user allowed; the gate waits for the user, who may allow another round or waive it",
  });
  await expect(page.getByTestId("gate-line-why")).toHaveText("Reviewer asked for changes 4 times");
  await expect(page.getByTestId("run-another-round")).toBeVisible();
  await page.getByTestId("gate-line-toggle").click();
  const row = page.getByTestId("gate-row").nth(1);
  await expect(row.getByTestId("gate-limit")).toHaveText(
    "Reviewer asked for changes to the change 4 times, once in a round you allowed; the approval waits for you: allow another round or waive it",
  );
  await row.hover();
  await expect(row.getByTestId("gate-another-round")).toHaveText("Allow round 5");
});

test("a double click on Allow round 4 allows one round, and says nothing was refused", async ({ page }) => {
  const own = await open(page);
  await tellGate(page, own, AT_LIMIT);
  // The core takes a while, so the second click lands while the first call is out.
  await page.evaluate(() => {
    (window as unknown as { __allowRoundTakes?: number }).__allowRoundTakes = 300;
  });
  await page.getByTestId("run-another-round").dblclick();
  await expect(page.getByTestId("run-another-round")).toHaveCount(0);
  const allowed = await page.evaluate(() => (window as unknown as { __allowed?: unknown[] }).__allowed);
  expect(allowed).toEqual([{ token: own, gate: 2 }]);
  await expect(page.getByTestId("gate-round-problem")).toHaveCount(0);
});

const reason = "The work on https://github.com/elva-labs/chord/pull/991 changed after the approval";

async function holdReply(page: Page) {
  const reply = await page.evaluateHandle(() => {
    const w = window as unknown as { __runReply: Promise<void> };
    let finish!: () => void;
    w.__runReply = new Promise<void>(resolve => finish = resolve);
    return finish;
  });
  return () => reply.evaluate(finish => finish());
}

async function oneRow(strip: Locator) {
  await expect(strip).toBeVisible();
  const failures = await strip.evaluate(el => {
    const failures: number[] = [];
    for (const width of [740, 621, 620, 520, 501, 500, 431, 430, 340, 320]) {
      el.style.width = width + "px";
      const box = el.getBoundingClientRect();
      // The waiver form floats above the bar while the core answers.
      const bar = el.firstElementChild!;
      const overflow = Array.from(bar.querySelectorAll("button, [data-state]")).some(child => {
        const rect = child.getBoundingClientRect();
        if (!rect.width) return false;
        return rect.left < box.left || rect.right > box.right || rect.top < box.top ||
          rect.bottom > box.bottom || child.scrollWidth > child.clientWidth;
      });
      if (box.width !== width || box.height !== 32 || bar.scrollWidth > width || bar.scrollHeight > 32 || overflow)
        failures.push(width);
    }
    return failures;
  });
  expect(failures).toEqual([]);
}

test("one row keeps the full gate reason for hover, speech and the opened steps", async ({ page }) => {
  const own = await open(page);
  await tellGate(page, own, { reason }, false);
  const why = page.getByTestId("gate-line-why");
  await expect(why).toHaveAttribute("title", reason);
  await oneRow(page.getByTestId("gate-line"));
  await expect(why).toHaveText("The work on chord #991 changed after the approval");
  const toggle = page.getByTestId("gate-line-toggle");
  await expect(toggle).toHaveAccessibleName(/https:\/\/github.com\/elva-labs\/chord\/pull\/991/);
  await toggle.click();
  const detail = page.getByTestId("gate-rows").getByText(reason);
  await expect(detail).toBeVisible();
  expect(await detail.evaluate(el => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight)).toBe(true);
});

test("the opened strip repeats its line only where the bar cuts it off", async ({ page }) => {
  const own = await open(page);
  await tellGate(page, own, AT_LIMIT);
  const why = page.getByTestId("gate-line-why");
  await expect(why).toHaveText("Reviewer asked for changes 3 times");
  await page.getByTestId("gate-line-toggle").click();
  await expect(page.getByTestId("gate-rows")).toBeVisible();
  const whole = page.getByTestId("gate-line-whole");
  await expect(whole).toHaveCount(0);
  await page.getByTestId("gate-line").evaluate(el => {
    el.style.width = "260px";
  });
  await expect.poll(() => why.evaluate(el => el.scrollWidth > el.clientWidth)).toBe(true);
  await expect(whole).toBeVisible();
  await expect(whole).toHaveText("Reviewer asked for changes 3 times");
});

test("one row leaves room for both answers with large type and tracked capitals", async ({ page }) => {
  const own = await open(page);
  const strip = page.getByTestId("gate-line");
  await oneRow(strip);
  await strip.evaluate(el => {
    el.style.setProperty("--conv-meta", "18px");
    el.style.setProperty("--label-case", "uppercase");
    el.style.setProperty("--label-track-fine", "0.12em");
  });
  await tellGate(page, own, AT_LIMIT);
  const waive = page.getByTestId("run-waive");
  await expect(waive).toBeVisible();
  await oneRow(strip);
  const releaseWaiver = await holdReply(page);
  await waive.click();
  await page.getByTestId("gate-waive-why").fill("Docs only");
  await page.getByTestId("gate-waive-confirm").click();
  await expect(waive).toHaveText("Waiving…");
  await oneRow(strip);
  await releaseWaiver();
  await expect(waive).toHaveCount(0);
  await expect(page.getByTestId("run-rereading")).toHaveCount(0);

  await tellGate(page, own, AT_LIMIT);
  const another = page.getByTestId("run-another-round");
  await expect(another).toBeVisible();
  const releaseRound = await holdReply(page);
  await another.click();
  await expect(another).toHaveText("Allowing…");
  await oneRow(strip);
  await releaseRound();
  await expect(another).toHaveCount(0);
});

test("one row reserves the ring through short and long reads", async ({ page }) => {
  const own = await open(page);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.addStyleTag({ content: '[data-testid="run-rereading"] { animation-play-state: paused !important }' });
  const strip = page.getByTestId("gate-line");
  await strip.evaluate(el => el.style.width = "340px");
  const ring = page.getByTestId("run-rereading");
  const geometry = () => Promise.all([strip, page.getByTestId("gate-line-why")].map(el => el.boundingBox()));
  const before = await geometry();
  expect(before[0]?.height).toBe(32);
  for (const long of [false, true]) {
    const release = await holdReply(page);
    await tellGate(page, own, {}, false);
    await expect(ring).toHaveCSS("opacity", "0");
    expect(await geometry()).toEqual(before);
    await ring.evaluate((el, time) => { el.getAnimations()[0].currentTime = time; }, long ? 1100 : 700);
    await expect(ring).toHaveCSS("opacity", long ? "1" : "0");
    await expect(ring).toHaveAccessibleName("Reading the run…");
    await expect(ring).toHaveCSS("transform", "none");
    expect(await geometry()).toEqual(before);
    await release();
    await expect(ring).toHaveCount(0);
    expect(await geometry()).toEqual(before);
  }
});
