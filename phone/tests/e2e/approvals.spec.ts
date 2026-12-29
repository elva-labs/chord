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

test("a refusal says why, keeps the words and answers for the work as it stands", async ({ page }) => {
  const of = waitingRun();
  await open(page, of, { conversation: { decision: { error: "That approval or the work has changed. Read the run again." } } });
  await openWaiting(page);
  await page.getByTestId("approval-waive").click();
  await page.getByTestId("waive-reason").fill("Fixed since");
  await setConversation(page, "lead", { ...teamConversation(of, { decision: { error: "That approval or the work has changed. Read the run again." } }), approvals: detail(of, { [REV]: { seen: "newer" } }) });
  await rested(page);
  await page.getByTestId("waive-send").click();
  await expect(problem(page)).toHaveText("The work changed after you opened this, so nothing was waived. This is how it stands now.");
  await expect(page.getByTestId("waive-reason")).toHaveValue("Fixed since");
  await expect.poll(() => reads(page)).toBeGreaterThan(1);
  await setConversation(page, "lead", { ...teamConversation(of), approvals: detail(of, { [REV]: { seen: "newer" } }) });
  await rested(page);
  await page.getByTestId("waive-send").click();
  await expect(sheet(page)).toHaveCount(0);
  expect((await answers(page)).map(({ params }) => params.seen)).toEqual([`seen-${REV}`, "newer"]);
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
  for (const member of sessions.sessions) delete member.teamRun;
  await open(page, of, { sessions });
  await expect(line(page)).toHaveCount(0);
  await expect(page.locator(".tt")).toContainText("shop · studio · Claude Code");
  await expect(row(page)).toHaveCount(0);
  expect(await reads(page)).toBe(0);
});

test("nothing is cut off or too small to press at 320 px with large text", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  const of = waitingRun({ approvals: [approval(1, "Security and permissions reviewer", "plan", "kept"), ...waitingRun().approvals.slice(1)] });
  await open(page, of);
  const tall = async () => (await line(page).locator("small").boundingBox())!.height;
  const before = await tall();
  if (onIphone(page)) {
    await sizeText(page, 28);
    // The page follows the size once it has measured it.
    await expect.poll(() => page.evaluate(() => document.documentElement.style.getPropertyValue("--text-size"))).toBe("135%");
    await drawTextSize(page);
    await expect.poll(tall).toBeGreaterThan(before * 1.2);
  } else await page.addStyleTag({ content: "html { font-size: 26px }" });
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
