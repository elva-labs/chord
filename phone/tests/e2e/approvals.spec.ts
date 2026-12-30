// A team's approvals: the line and the row in the conversation, the sheet
// over it, and the user's answers.
import { expect, test, type Page } from "@playwright/test";
import type { SessionsList, TeamRunSummary } from "../../src/phone";
import { approval, detail, REV, run, teamConversation, teamList, TEST, waitingRun, waits } from "../approvals";
import { question } from "../conduct";
import { NOW } from "../lists";
import { drawTextSize, endStarts, heard, installFakePhone, moveInsets, onIphone, setConversation, setSessions, sizeText, tellGate, type FakeConversation, type FakePhone } from "./fake";

const INSETS = { top: 32, right: 0, bottom: 24, left: 0, keyboard: 0 };

async function open(page: Page, of: TeamRunSummary, { sessions = teamList(of), conversation = {}, token = "lead", turn, steps, ...phone }: Partial<Omit<FakePhone, "sessions">> & { sessions?: SessionsList; conversation?: Partial<FakeConversation>; token?: string; turn?: boolean; steps?: boolean } = {}) {
  await page.clock.install({ time: NOW });
  const lead = teamConversation(of, conversation, { turn, steps });
  await installFakePhone(page, { insets: INSETS, sessions, conversations: { lead, reviewer: teamConversation(of, conversation), dev: teamConversation(of, conversation) }, ...phone });
  await page.goto("/");
  await page.locator(`[data-testid="session-row"][data-token="lead"]`).first().click();
  await expect(page.getByTestId("conversation-card")).toHaveAttribute("data-phase", "open");
  await expect(page.getByTestId("conversation-card")).toContainText("Sign people out");
  if (token !== "lead") {
    await page.getByTestId("run-line").click();
    await rested(page);
    await page.locator(`[data-go="gate:${REV}"]`).click();
    await rested(page);
    await page.getByTestId("approval-session").click();
    await expect(page.getByTestId("conversation")).toHaveAttribute("data-token", token);
  }
}

/** Waits until what came up takes a press. */
async function rested(page: Page) {
  await page.clock.runFor(600);
  await expect(page.locator("html:not([data-rest])")).toBeAttached();
}

const answers = async (page: Page) => (await heard(page)).calls.filter(({ method }) => method.startsWith("phone_approvals_"));
const reads = async (page: Page) => (await heard(page)).calls.filter(({ method }) => method === "phone_approvals").length;
const line = (page: Page) => page.getByTestId("run-line");
const sheet = (page: Page) => page.getByTestId("run-sheet");
const row = (page: Page) => page.getByTestId("approval-waits");
const problem = (page: Page) => page.getByTestId("approval-problem");

/** Opens the approval that waits from its row. */
async function openWaiting(page: Page) {
  await row(page).click();
  await expect(sheet(page)).toContainText("Check the revoked list on every request.");
  await rested(page);
}

/** Text at about the largest size a person can choose. */
async function enlarge(page: Page) {
  if (!onIphone(page)) return void await page.addStyleTag({ content: "html { font-size: 26px }" });
  await sizeText(page, 28);
  // The page follows the size once it has measured it.
  await expect.poll(() => page.evaluate(() => document.documentElement.style.getPropertyValue("--text-size"))).toBe("135%");
  await drawTextSize(page);
}

async function shoot(page: Page, name: string) {
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (!folder) return;
  await page.evaluate(() => document.fonts.ready);
  await page.clock.runFor(700);
  await page.screenshot({ scale: "css", path: `${folder}/${name}.png` });
}

test("the top bar says the step and the count, and opens the run", async ({ page }) => {
  await open(page, run(), { sessions: teamList(run(), { tester: { running: true }, reviewer: { running: true } }) });
  await expect(line(page)).toContainText("In review · 1 of 3 · shop · studio");
  await expect(row(page)).toHaveCount(0);
  const box = (await line(page).boundingBox())!;
  expect(box.height).toBeGreaterThanOrEqual(48);
  await line(page).click();
  await expect(sheet(page).getByRole("heading")).toHaveText("Ship with checks");
  await expect(sheet(page).getByRole("heading")).toBeFocused();
  await expect(sheet(page).getByTestId("run-row")).toHaveText([/Plan\s*Lead/, /Security reviewer\s*Approved/, /Build\s*Developer/, /Security reviewer\s*Approved/, /Tester\s*Reading/, /Reviewer\s*Reading/, /Hand over/]);
  await expect(sheet(page).getByRole("button", { name: /^Plan Lead/ })).toBeVisible();
  await expect(sheet(page).getByRole("button", { name: /^Build Developer/ })).toBeVisible();
  await rested(page);
  await page.locator('[data-go="plan"]').click();
  await expect(sheet(page)).toContainText("Keep a list of revoked tokens beside the sessions.");
  // Back leaves one view at a time, and the focus goes back to its line.
  await page.goBack();
  await expect(page.locator('[data-go="plan"]')).toBeFocused();
  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await expect(line(page)).toBeFocused();
  await expect(page.getByTestId("conversation")).toBeVisible();
});

test("a step the computer tells next is on screen without a press", async ({ page }) => {
  await open(page, run());
  await line(page).click();
  const next = waitingRun();
  await setConversation(page, "lead", teamConversation(next));
  await setSessions(page, teamList(next));
  await expect(line(page)).toContainText("Waits for you · shop");
  await expect(page.locator(`[data-go="gate:${REV}"]`)).toContainText("Waits for you");
  await rested(page);
  await page.locator(`[data-go="gate:${REV}"]`).click();
  await expect(sheet(page)).toContainText("Check the revoked list on every request.");
});

test("the row opens the approval and one press allows a round", async ({ page }) => {
  const of = waitingRun();
  await open(page, of, { conversation: { decision: "hold" } });
  await expect(row(page)).toHaveText("Reviewer waits for you");
  await openWaiting(page);
  await expect(sheet(page)).toContainText("Asked for changes 3 of 3 times. Last at");
  const allow = page.getByTestId("approval-allow");
  await expect(allow).toHaveText("Allow round 4");
  await allow.dblclick();
  await expect(allow).toHaveText("Allowing…");
  await expect(allow).toBeDisabled();
  await expect(page.getByTestId("approval-waive")).toBeDisabled();
  await endStarts(page);
  await expect(sheet(page)).toHaveCount(0);
  // The list still says that it waits, and the row does not come back.
  await expect(row(page)).toHaveCount(0);
  expect((await answers(page)).map(({ method, params }) => [method, params])).toEqual([["phone_approvals_allow_round", { gate: REV, seen: `seen-${REV}` }]]);
  await page.goBack();
  await expect(page.getByTestId("conversation")).toHaveCount(0);
});

test("a second tap on the row does not answer", async ({ page }) => {
  await open(page, waitingRun());
  const box = (await row(page).boundingBox())!;
  await row(page).click();
  await expect(page.getByTestId("approval-allow")).toBeEnabled();
  const over = (await page.getByTestId("approval-allow").boundingBox())!;
  await page.mouse.click(over.x + over.width / 2, over.y + over.height / 2);
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  await page.getByTestId("approval-allow").evaluate((button: HTMLElement) => button.click());
  await page.clock.runFor(700);
  expect(await answers(page)).toEqual([]);
  await expect(sheet(page)).toHaveAttribute("data-view", "gate");
});

test("a waiver needs a reason, which a lock and a restart keep", async ({ page }) => {
  await open(page, waitingRun());
  await openWaiting(page);
  await page.getByTestId("approval-waive").click();
  const reason = page.getByTestId("waive-reason"), send = page.getByTestId("waive-send");
  await expect(reason).toBeFocused();
  await expect(sheet(page)).toContainText("The change goes on without it.");
  await expect(send).toBeDisabled();
  await reason.fill("  ");
  await expect(send).toBeDisabled();
  await reason.fill("x".repeat(501));
  await expect(sheet(page)).toContainText("501 of 500 characters");
  await expect(send).toBeDisabled();
  await reason.fill("Fixed in the last commit");
  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await tellGate(page, { state: "open", ask: false });
  await expect(reason).toHaveValue("Fixed in the last commit");
  await rested(page);
  await page.goBack();
  await expect(page.getByTestId("approval-allow")).toBeVisible();
  await rested(page);
  await page.getByTestId("approval-waive").click();
  await expect(reason).toHaveValue("Fixed in the last commit");
  await rested(page);
  expect(await answers(page)).toEqual([]);
  await send.click();
  await expect(sheet(page)).toHaveCount(0);
  expect((await answers(page)).map(({ method, params }) => [method, params])).toEqual([["phone_approvals_waive", { gate: REV, seen: `seen-${REV}`, reason: "Fixed in the last commit" }]]);
});

const CHANGED = "That approval or the work has changed. Read the run again.";
const asksFor = (findings: string) => ({ verdict: { token: "reviewer", approved: false, at: NOW / 1000 - 60, findings, followUps: "" } });

/** The work moves on the computer: the run's revision and what a read of it
    answers. Waits until the page has read it. */
async function workMoves(page: Page, mark: string, findings: string, decision?: FakeConversation["decision"]) {
  const of = waitingRun({ revision: mark });
  const before = await reads(page);
  await setConversation(page, "lead", { ...teamConversation(of, { decision }), approvals: detail(of, { [REV]: { seen: mark, ...asksFor(findings) } }) });
  await setSessions(page, teamList(of));
  await expect.poll(() => reads(page)).toBeGreaterThan(before);
}

/** Opens the reason step of the approval that waits, with `reason` in it. */
async function writeReason(page: Page, reason: string) {
  await openWaiting(page);
  await page.getByTestId("approval-waive").click();
  await page.getByTestId("waive-reason").fill(reason);
  await rested(page);
}

test("a waiver is only ever for the work that was on screen as it was chosen", async ({ page }) => {
  await open(page, waitingRun(), { conversation: { decision: { error: CHANGED } } });
  await writeReason(page, "Only a typo is left");
  // The page has read the newer work before the press, and says the older.
  await workMoves(page, "second", "Passwords are logged.", { error: CHANGED });
  await rested(page);
  await page.getByTestId("waive-send").click();
  await expect(sheet(page)).toHaveAttribute("data-view", "gate");
  await expect(problem(page)).toHaveText("The work changed after you opened this, so nothing was waived. This is how it stands now.");
  await expect(sheet(page)).toContainText("Passwords are logged.");
  const over = (await problem(page).boundingBox())!, under = (await page.getByTestId("approval-waive").boundingBox())!;
  expect(over.y + over.height).toBeLessThanOrEqual(under.y);
  await workMoves(page, "third", "And tokens too.");
  await expect(sheet(page)).toContainText("And tokens too.");
  await rested(page);
  expect((await answers(page)).map(({ params }) => params.seen)).toEqual([`seen-${REV}`]);
  await page.getByTestId("approval-waive").click();
  await expect(page.getByTestId("waive-reason")).toHaveValue("Only a typo is left");
  await expect(problem(page)).toHaveCount(0);
  await workMoves(page, "fourth", "And the keys.");
  await page.getByTestId("waive-reason").fill("Only two typos are left");
  await rested(page);
  await page.getByTestId("waive-send").click();
  await expect(sheet(page)).toHaveCount(0);
  expect((await answers(page)).map(({ params }) => params.seen)).toEqual([`seen-${REV}`, "third"]);
});

test("a lost waiver of work that has changed goes back to the approval", async ({ page }) => {
  await open(page, waitingRun(), { conversation: { decision: "lose" } });
  await writeReason(page, "Only a typo is left");
  await workMoves(page, "second", "Passwords are logged.", "lose");
  await rested(page);
  await page.getByTestId("waive-send").click();
  await expect(sheet(page)).toHaveAttribute("data-view", "gate");
  await expect(problem(page)).toHaveText("The work has changed, and this still waits for you on studio. This is how it stands now.");
  await expect(sheet(page)).toContainText("Passwords are logged.");
  expect((await answers(page)).map(({ params }) => params.seen)).toEqual([`seen-${REV}`]);
});

test("a refusal that is not about the work stays with the reason", async ({ page }) => {
  await open(page, waitingRun(), { conversation: { decision: { error: "The answer could not be recorded." } } });
  await writeReason(page, "Fixed since");
  await page.getByTestId("waive-send").click();
  await expect(problem(page)).toHaveText("studio could not save your answer, so nothing was waived. Try again.");
  await expect(sheet(page)).toHaveAttribute("data-view", "waive");
  await expect(page.getByTestId("waive-reason")).toHaveValue("Fixed since");
  await setConversation(page, "lead", teamConversation(waitingRun()));
  await rested(page);
  await page.getByTestId("waive-send").click();
  await expect(sheet(page)).toHaveCount(0);
});

test("work that changes under the finger holds the answers again", async ({ page }) => {
  await open(page, waitingRun());
  await openWaiting(page);
  await expect(sheet(page)).toHaveAttribute("data-armed", "");
  await page.clock.pauseAt(NOW + 600_000);
  // The run says that it moved, and what the approver says now comes later.
  const of = waitingRun({ revision: "second" });
  const before = await reads(page);
  await setConversation(page, "lead", { ...teamConversation(of), approvals: undefined });
  await setSessions(page, teamList(of));
  await expect.poll(() => reads(page)).toBeGreaterThan(before);
  await page.clock.runFor(1000);
  await expect(sheet(page)).toHaveAttribute("data-armed", "");
  await setConversation(page, "lead", { ...teamConversation(of), approvals: detail(of, { [REV]: { seen: "second", ...asksFor("Passwords are logged.") } }) });
  await expect.poll(async () => {
    await page.clock.runFor(50);
    return sheet(page).textContent();
  }, { intervals: [20], timeout: 15_000 }).toContain("Passwords are logged.");
  const press = (name: string) => page.getByTestId(name).evaluate((button: HTMLElement) => button.click());
  await press("approval-allow");
  await press("approval-waive");
  await page.clock.runFor(400);
  await press("approval-allow");
  await expect(sheet(page)).toHaveAttribute("data-view", "gate");
  expect(await answers(page)).toEqual([]);
  await page.clock.runFor(200);
  await press("approval-allow");
  await expect(sheet(page)).toHaveCount(0);
  expect((await answers(page)).map(({ params }) => params.seen)).toEqual(["second"]);
});

test("another view of the sheet takes no tap for a moment", async ({ page }) => {
  await open(page, waitingRun());
  await openWaiting(page);
  await page.clock.pauseAt(NOW + 600_000);
  await page.getByTestId("approval-waive").click();
  await expect(sheet(page)).toHaveAttribute("data-view", "waive");
  await expect(page.locator("html[data-rest]")).toBeAttached();
  await rested(page);
});

test("the round on the button is the one its answer is for", async ({ page }) => {
  const of = waitingRun();
  await open(page, of);
  await setConversation(page, "lead", { ...teamConversation(of), approvals: detail(of, { [REV]: { seen: "ahead", asks: 4, allowed: 1, ...asksFor("One more thing.") } }) });
  await row(page).click();
  await expect(sheet(page)).toContainText("One more thing.");
  await expect(page.getByTestId("approval-allow")).toHaveText("Allow round 5");
});

for (const large of [false, true]) for (const [width, height, keyboard] of [[320, 568, 250], [360, 640, 260], [360, 640, 280], [780, 360, 180]]) {
  test(`the reason and its buttons fit over the keyboard at ${width} x ${height} over ${keyboard}${large ? " with large text" : ""}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    const of = waitingRun({ approvals: run().approvals, passed: 1, waiting: [waits(TEST, "Tester"), waits()] });
    const refused = { decision: { error: "The answer could not be recorded." } };
    await open(page, of, { conversation: refused });
    if (large) await enlarge(page);
    await line(page).click();
    await rested(page);
    await page.locator(`[data-go="gate:${REV}"]`).click();
    await expect(sheet(page)).toContainText("Check the revoked list");
    await rested(page);
    await page.getByTestId("approval-waive").click();
    await moveInsets(page, { ...INSETS, keyboard });
    const inside = (name: string, whole = true) => page.getByTestId(name).evaluate((node, { bottom, whole }) => {
      const at = node.getBoundingClientRect(), body = node.closest(".body")?.getBoundingClientRect();
      const top = body?.top ?? 32, end = Math.min(bottom, body?.bottom ?? bottom);
      return whole ? at.top >= top - 1 && at.bottom <= end + 1 : Math.min(at.bottom, end) - Math.max(at.top, top) >= Math.min(24, at.height - 1);
    }, { bottom: height - keyboard, whole });
    const fits = async (over: string) => {
      await expect.poll(() => inside("waive-send")).toBe(true);
      await expect.poll(() => inside(over, false)).toBe(true);
      expect(await inside("run-sheet-title-row")).toBe(true);
    };
    await fits("waive-reason");
    await page.getByTestId("waive-reason").fill("The rest is fixed in the last commit ".repeat(13));
    await fits("waive-reason");
    await shoot(page, `reason-${test.info().project.name}-${width}-${keyboard}-${large}`);
    await rested(page);
    await page.getByTestId("waive-send").click();
    await expect(problem(page)).toBeVisible();
    await fits("approval-problem");
    await shoot(page, `refused-${test.info().project.name}-${width}-${keyboard}-${large}`);
    // The words above scroll, and the button stays.
    await page.locator("[data-testid=run-sheet] .body").evaluate((body) => { body.scrollTop = 0; });
    await fits("run-sheet");
  });
}

test("a changed approval keeps its findings and buttons on a small phone with large text", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await open(page, waitingRun(), { conversation: { decision: { error: CHANGED } } });
  await enlarge(page);
  await writeReason(page, "Only a typo is left");
  await workMoves(page, "second", "Passwords are logged.", { error: CHANGED });
  await rested(page);
  await page.getByTestId("waive-send").click();
  await expect(sheet(page)).toHaveAttribute("data-view", "gate");
  await expect(problem(page)).toBeVisible();
  await shoot(page, `changed-${test.info().project.name}`);
  const box = async (name: string) => (await page.getByTestId(name).boundingBox())!;
  const body = await box("approval-detail"), allow = await box("approval-allow"), session = await box("approval-session");
  expect(body.height).toBeGreaterThanOrEqual(96);
  expect(allow.y + allow.height).toBeLessThanOrEqual(568);
  expect(session.y + session.height).toBeLessThanOrEqual(568);
});

test("a lost reply is read again and never sent again", async ({ page }) => {
  const of = waitingRun();
  await open(page, of, { conversation: { decision: "lose" } });
  await openWaiting(page);
  // The computer goes with the reply.
  await setConversation(page, "lead", { ...teamConversation(of, { decision: "lose" }), approvals: undefined });
  await page.getByTestId("approval-allow").click();
  await expect(problem(page)).toContainText("No word from studio yet.");
  await expect(problem(page)).not.toContainText("nothing");
  await expect(page.getByTestId("approval-allow")).toBeDisabled();
  await expect(page.getByTestId("approval-waive")).toBeDisabled();
  const next = run({ approvals: of.approvals, revision: "w2", passed: 2 });
  await setConversation(page, "lead", { ...teamConversation(next), approvals: detail(next, { [REV]: { asks: 3, allowed: 1, verdict: { token: "reviewer", approved: false, at: NOW / 1000 - 240, findings: "Fix it.", followUps: "" } } }) });
  await setSessions(page, teamList(next, { reviewer: { running: true } }));
  await expect(sheet(page)).toContainText("Reading the change again. You allowed round 4.");
  await expect(problem(page)).toHaveCount(0);
  await expect(page.getByTestId("approval-allow")).toHaveCount(0);
  expect(await answers(page)).toHaveLength(1);
});

test("someone who went back is left where they are by a slow answer", async ({ page }) => {
  await open(page, waitingRun(), { conversation: { decision: "hold" } });
  await openWaiting(page);
  await page.getByTestId("approval-allow").click();
  await expect(page.getByTestId("approval-allow")).toHaveText("Allowing…");
  await rested(page);
  await page.getByTestId("run-back").click();
  await expect(sheet(page)).toHaveAttribute("data-view", "run");
  await endStarts(page);
  await expect(line(page)).toContainText("2 of 3 approvals");
  await expect(sheet(page)).toHaveAttribute("data-view", "run");
});

test("two that wait are one row, and each keeps its own words", async ({ page }) => {
  const of = waitingRun({ approvals: run().approvals, passed: 1, waiting: [waits(TEST, "Tester"), waits()] });
  await open(page, of);
  await expect(row(page)).toHaveText("2 approvals wait for you");
  await row(page).click();
  await rested(page);
  await page.locator(`[data-go="gate:${REV}"]`).click();
  await rested(page);
  await page.getByTestId("approval-waive").click();
  await expect(sheet(page)).toContainText("The change then waits only for the Tester.");
  await page.getByTestId("waive-reason").fill("For the reviewer");
  await rested(page);
  await page.getByTestId("waive-cancel").click();
  await rested(page);
  await page.getByTestId("run-back").click();
  await rested(page);
  await page.locator(`[data-go="gate:${TEST}"]`).click();
  await rested(page);
  await page.getByTestId("approval-waive").click();
  await expect(page.getByTestId("waive-reason")).toHaveValue("");
  await expect(page.getByTestId("waive-send")).toBeDisabled();
});

test("the lead's question opens what was asked for and goes as any answer", async ({ page }) => {
  const of = waitingRun();
  const asks = { ...question("lead", "round", "gate"), gate: REV, who: "Reviewer", roundId: "x", prompt: "Read the change again: revoked tokens are now checked on every request. ".repeat(4) };
  await open(page, of, { sessions: teamList(of, {}, { run: "run-2", instance: "host", conduct: [asks] }) });
  const card = page.getByTestId("approval-card");
  await expect(card).toContainText("Reviewer asked for changes 3 times");
  await expect(row(page)).toHaveCount(0);
  expect((await card.boundingBox())!.height).toBeLessThanOrEqual(200);
  await page.getByTestId("approval-open").click();
  await expect(sheet(page)).toContainText("The lead tells it, for round 4:");
  await rested(page);
  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await rested(page);
  await page.getByTestId("choice-allow").click();
  await expect.poll(async () => (await heard(page)).calls.filter(({ method }) => method === "integrated_answer").map(({ params }) => params.choice)).toEqual(["allow"]);
  expect(await answers(page)).toEqual([]);
});

const FACT = "In shop. Reviewer asked for changes to the change 3 times, and its approval waits for you. Allow round 4? The team allows 3 rounds.";
const asksRound = { ...question("lead", "round", "gate"), gate: REV, who: "Reviewer", roundId: "x", prompt: "Read it again.", fact: FACT };
const ASKING = { run: "run-2", instance: "host", waits: "permission", conduct: [asksRound] } as const;

test("the lead's question is in the page's words before the run says that it waits", async ({ page }) => {
  const of = waitingRun();
  const before = run({ approvals: of.approvals, revision: "w0", passed: 2 });
  const without = teamList(before, {}, { ...ASKING, conduct: [asksRound] });
  for (const member of without.sessions) delete member.teamRun;
  await open(page, before, { sessions: without });
  const ask = page.getByTestId("conversation-ask");
  await expect(ask).toContainText("Reviewer wants another round");
  await expect(ask).not.toContainText(/gate/i);
  await expect(page.getByTestId("choice-allow")).toHaveText("Allow another round");
  // Nothing opens where there is no run to open.
  await expect(page.getByTestId("approval-open")).toHaveCount(0);
  await setSessions(page, teamList(before, {}, { ...ASKING, conduct: [asksRound] }));
  await expect(page.getByTestId("approval-open")).toHaveText("Reviewer wants another round");
  await expect(ask).not.toContainText(/gate/i);
  await setSessions(page, teamList(of, {}, { ...ASKING, conduct: [asksRound] }));
  await expect(ask).toContainText("Reviewer asked for changes 3 times");
  await expect(page.getByTestId("choice-allow")).toHaveText("Allow round 4");
});

test("the row takes the place of steps left over, and goes with the keyboard", async ({ page }) => {
  const of = waitingRun();
  await open(page, of, { turn: true, steps: true, sessions: teamList(of, {}, { running: true }) });
  await expect(page.getByTestId("steps-box")).toBeVisible();
  await expect(row(page)).toBeVisible();
  await setConversation(page, "lead", teamConversation(of, {}, { steps: true }));
  await page.evaluate(() => (window as unknown as { __TELL_AGAIN__: () => void }).__TELL_AGAIN__());
  await expect(page.getByTestId("steps-box")).toHaveCount(0);
  await expect(row(page)).toBeVisible();
  await moveInsets(page, { ...INSETS, keyboard: 300 });
  await expect(row(page)).toHaveCount(0);
  await expect(line(page)).toContainText("Waits for you");
  await moveInsets(page, INSETS);
  await expect(row(page)).toBeVisible();
});

test("a computer that is away shows how it stood and takes no answer", async ({ page }) => {
  const of = waitingRun({ step: null });
  const sessions = teamList(of, {}, { held: false, live: false, waits: null, waitsFor: null });
  sessions.machines[0] = { ...sessions.machines[0], state: "asleep", follows: "away", phoneApprovals: undefined, lastSeen: NOW / 1000 - 1800 };
  for (const member of sessions.sessions) member.held = member.live = false;
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { insets: INSETS, sessions, conversations: { lead: teamConversation(of) } });
  await page.goto("/");
  const listed = page.locator('[data-testid="session-row"][data-token="lead"]');
  await expect(listed).toContainText("Reviewer waits for you");
  await listed.click();
  await expect(line(page)).toContainText("Waits for you");
  await line(page).click();
  await expect(page.getByTestId("run-away")).toHaveText(/^studio is away\. This is how it stood at \S+/);
  await rested(page);
  await page.locator(`[data-go="gate:${REV}"]`).click();
  await expect(page.getByTestId("approval-away")).toHaveText("studio is away. Answer when it is back.");
  await expect(page.getByTestId("approval-allow")).toBeDisabled();
  await expect(page.getByTestId("approval-waive")).toBeDisabled();
  await expect(sheet(page)).toContainText("Asked for changes 3 of 3 times.");
  expect(await reads(page)).toBe(0);
});

test("a computer that goes away takes no answer, though the approval was read", async ({ page }) => {
  const of = waitingRun();
  await open(page, of);
  await openWaiting(page);
  const gone = teamList(of);
  gone.machines[0] = { ...gone.machines[0], state: "asleep", follows: "away", phoneApprovals: undefined, lastSeen: NOW / 1000 - 60 };
  for (const member of gone.sessions) { member.held = member.live = false; member.waits = member.waitsFor = null; }
  const allow = page.getByTestId("approval-allow"), waive = page.getByTestId("approval-waive");
  await expect(allow).toBeEnabled();
  await setSessions(page, gone);
  await expect(page.getByTestId("approval-away")).toHaveText("studio is away. Answer when it is back.");
  await expect(sheet(page)).toContainText("Check the revoked list on every request.");
  await expect(allow).toBeDisabled();
  await expect(waive).toBeDisabled();
  await setSessions(page, teamList(of));
  await expect(waive).toBeEnabled();
  await rested(page);
  await waive.click();
  await page.getByTestId("waive-reason").fill("Fixed since");
  await expect(page.getByTestId("waive-send")).toBeEnabled();
  await setSessions(page, gone);
  await expect(page.getByTestId("waive-send")).toBeDisabled();
  await expect(page.getByTestId("waive-reason")).toHaveValue("Fixed since");
  expect(await answers(page)).toEqual([]);
});

test("a run that ends under the sheet says so", async ({ page }) => {
  const of = waitingRun();
  await open(page, of);
  await openWaiting(page);
  const over = teamList(of);
  for (const member of over.sessions) { delete member.teamRun; member.waits = null; }
  await setSessions(page, over);
  await expect(page.getByTestId("run-ended")).toContainText("This run has ended on studio.");
  await expect(page.getByTestId("approval-allow")).toHaveCount(0);
  await expect(line(page)).toHaveCount(0);
  await rested(page);
  await page.getByTestId("run-sheet-shade").click({ position: { x: 20, y: 60 } });
  await expect(sheet(page)).toHaveCount(0);
  await expect(page.getByTestId("composer")).toBeVisible();
});

test("a lead that was not told can be told from here, once", async ({ page }) => {
  await open(page, waitingRun(), { conversation: { decision: "untold" } });
  await openWaiting(page);
  await page.getByTestId("approval-allow").click();
  await expect(page.getByTestId("lead-untold")).toBeVisible();
  await rested(page);
  await page.getByTestId("tell-lead").click();
  await expect(page.getByTestId("lead-untold")).toHaveCount(0);
  await expect.poll(async () => (await heard(page)).calls.filter(({ method }) => method === "integrated_send").map(({ params }) => [params.message, params.text]))
    .toEqual([["8f14e45f-ceea-467f-a8d2-3e1b1c1d1a11", "I allowed Reviewer another round on the change."]]);
});

test("the line for the lead goes with its round", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await open(page, waitingRun(), { conversation: { decision: "untold" } });
  await openWaiting(page);
  await page.getByTestId("approval-allow").click();
  const untold = page.getByTestId("lead-untold");
  await expect(untold).toBeVisible();
  const words = (await untold.locator("span").boundingBox())!, card = (await page.getByTestId("conversation-card").boundingBox())!;
  expect(words.x - card.x).toBeGreaterThanOrEqual(12);
  await setSessions(page, teamList(run({ approvals: waitingRun().approvals, revision: "w2", passed: 2 }), { reviewer: { running: true } }));
  await expect(line(page)).toContainText("In review");
  await expect(untold).toBeVisible();
  const ended = teamList(run());
  for (const member of ended.sessions) delete member.teamRun;
  await setSessions(page, ended);
  await expect(untold).toHaveCount(0);
  // The next run of the same lead has approvals of its own.
  await setSessions(page, teamList(run({ approvals: [approval(91, "Designer", "plan", "waiting")], hasPlan: false, hasChange: false, step: "plan", when: "plan", passed: 0, of: 1, revision: "next" })));
  await expect(line(page)).toContainText("Planning");
  await expect(untold).toHaveCount(0);
});

test("a member says what it does and opens the same run", async ({ page }) => {
  const of = waitingRun();
  await open(page, of, { token: "reviewer", sessions: teamList(of, { reviewer: { words: "asked for changes" } }) });
  await expect(line(page)).toContainText("Asked for changes · shop · studio");
  await expect(row(page)).toHaveCount(0);
  await line(page).click();
  await expect(sheet(page).getByRole("heading")).toHaveText("Ship with checks");
  await rested(page);
  await page.goBack();
  await expect(sheet(page)).toHaveCount(0);
  await page.goBack();
  await expect(page.getByTestId("conversation")).toHaveAttribute("data-token", "lead");
});

test("an older computer looks as it did", async ({ page }) => {
  const of = waitingRun();
  const sessions = teamList(of);
  delete sessions.machines[0].phoneApprovals;
  // Only a computer that says that it tells its runs is taken to.
  sessions.sessions[0] = { ...sessions.sessions[0], ...ASKING, conduct: [{ ...asksRound, gate: undefined, who: undefined }] };
  await open(page, of, { sessions });
  await expect(page.getByTestId("conversation-ask")).toContainText("Allow round 4? The team allows 3 rounds.");
  await expect(page.getByTestId("approval-card")).toHaveCount(0);
  sessions.sessions[0] = { ...sessions.sessions[0], waits: null, conduct: [] };
  await setSessions(page, sessions);
  await expect(page.getByTestId("composer")).toBeVisible();
  await expect(line(page)).toHaveCount(0);
  await expect(page.locator(".tt")).toContainText("shop · studio · Claude Code");
  await expect(row(page)).toHaveCount(0);
  expect(await reads(page)).toBe(0);
});

test("a long name leaves the words of its row", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  const who = "Accessibility, security and permissions reviewer of the payments platform";
  await open(page, waitingRun({ waiting: [waits(REV, who)] }));
  await expect(row(page)).toHaveText(`${who} waits for you`);
  expect(await row(page).evaluate((button) => {
    const rest = button.querySelector("em")!, icon = button.querySelector("svg")!.getBoundingClientRect(), at = rest.getBoundingClientRect();
    return rest.scrollWidth <= rest.clientWidth && at.right <= icon.left && at.width > 60;
  })).toBe(true);
});

test("nothing is cut off or too small to press at 320 px with large text", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  const of = waitingRun({ approvals: [approval(1, "Security and permissions reviewer", "plan", "kept"), ...waitingRun().approvals.slice(1)] });
  await open(page, of);
  const tall = async () => (await line(page).locator("small").boundingBox())!.height;
  const before = await tall();
  await enlarge(page);
  if (onIphone(page)) await expect.poll(tall).toBeGreaterThan(before * 1.2);
  const inside = (name: string) => page.getByTestId(name).evaluate((node) => {
    const at = node.getBoundingClientRect();
    return at.left >= 0 && at.right <= innerWidth && at.bottom <= innerHeight && at.height >= 48 && node.scrollWidth <= node.clientWidth + 1;
  });
  await row(page).click();
  await expect(sheet(page)).toContainText("Check the revoked list");
  for (const name of ["approval-allow", "approval-waive", "approval-session", "run-back"]) expect(await inside(name), name).toBe(true);
  expect(await sheet(page).evaluate((node) => [node, ...node.querySelectorAll(".body")].every((part) => part.scrollWidth <= part.clientWidth))).toBe(true);
  await rested(page);
  await page.getByTestId("run-back").click();
  for (const line of await page.getByTestId("run-row").all()) expect(await line.evaluate((node) => node.scrollWidth <= node.clientWidth && node.getBoundingClientRect().height >= 48)).toBe(true);
  await shoot(page, `large-320-${test.info().project.name}`);
});

for (const look of ["modern", "terminal"] as const) for (const appearance of ["light", "dark"] as const) for (const width of [320, 360, 412]) {
  test(`draws ${look} ${appearance} ${width}`, async ({ page }, info) => {
    test.skip(!process.env.CHORD_PHONE_SHOTS, "Only draws where a folder is named.");
    await page.setViewportSize({ width, height: { 320: 568, 360: 780, 412: 860 }[width]! });
    await page.emulateMedia({ colorScheme: appearance });
    const name = (what: string) => `${what}-${info.project.name}-${look}-${appearance}-${width}`;
    const of = waitingRun();
    const asks = { ...question("lead", "round", "gate"), gate: REV, who: "Reviewer", prompt: "Read the change again: revoked tokens are now checked on every request, and there is a test with two devices and one where the first is offline." };
    await open(page, run(), { sessions: teamList(run(), { tester: { running: true }, reviewer: { running: true } }), appearance: { look: { look, appearance }, themes: [] } });
    await shoot(page, name("review"));
    await line(page).click();
    await shoot(page, name("sheet"));
    await rested(page);
    await page.goBack();
    await setConversation(page, "lead", teamConversation(of));
    await setSessions(page, teamList(of));
    await expect(row(page)).toBeVisible();
    await shoot(page, name("waits"));
    await openWaiting(page);
    await shoot(page, name("detail"));
    await page.getByTestId("approval-waive").click();
    await page.getByTestId("waive-reason").fill("Fixed in the last commit");
    await shoot(page, name("waive"));
    await rested(page);
    await page.goBack();
    await rested(page);
    await page.goBack();
    await setSessions(page, teamList(of, {}, { run: "run-2", instance: "host", conduct: [asks] }));
    await expect(page.getByTestId("approval-card")).toBeVisible();
    await shoot(page, name("asks"));
    await rested(page);
    await page.getByTestId("back").click();
    await shoot(page, name("list"));
  });
}
