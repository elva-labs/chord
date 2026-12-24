import { expect, test, type Page } from "@playwright/test";
import type { IntegratedEventBody } from "../../src/core";
import type { MailState, SessionsList } from "../../src/phone";
import { ASKS_TO_RUN, relayDone, relayHistory, relaySnapshot } from "../conversations";
import { LAB, NOW, STUDIO, machine, session } from "../lists";
import { heard, installFakePhone, onIphone, setMail, setMoved, setSessions, tellEvent, type FakeConversation, type FakePhone } from "./fake";

/** The line under a message that is left in the account: how far it came,
    from the moment it is sent until the agent reads it. */

const RELAY = "relay";
const WORDS = "Then open a PR for it";
const HERE = { state: "online", follows: "held" } as const;
const AWAY = { state: "asleep", follows: "synced" } as const;

function list(over: Parameters<typeof machine>[2] = HERE, name = "studio"): SessionsList {
  const held = over?.follows === "held";
  return {
    inAccount: true,
    relay: { state: "connected" },
    machines: [machine(STUDIO, name, over)],
    sessions: [session(RELAY, "Bound the relay's frame queue", { projectName: "chord", harness: "claude-code", running: held, lastTurn: NOW - 72_000, held })],
  };
}

/** Where the screenshots go when CHORD_PHONE_SHOTS names a folder, in both
    schemes. */
async function shoot(page: Page, name: string) {
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (!folder) return;
  await page.evaluate(() => document.fonts.ready);
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    await page.screenshot({ scale: "css", path: `${folder}/${onIphone(page) ? "iphone" : "phone"}-${name}-${colorScheme}.png` });
  }
  await page.emulateMedia({ colorScheme: "light" });
}

async function open(page: Page, conversation: FakeConversation, options: Partial<FakePhone> = {}) {
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { mail: "waiting", sessions: list(), conversations: { [RELAY]: conversation }, ...options });
  await page.goto("/");
  await page.locator(`[data-testid="session-row"][data-token="${RELAY}"]`).click();
  await expect(page.getByTestId("conversation")).toBeVisible();
}

const idle = (): FakeConversation => ({ snapshot: relaySnapshot(false), history: relayDone() });
const busy = (): FakeConversation => ({ snapshot: relaySnapshot(), history: relayHistory() });
const line = (page: Page) => page.getByTestId("message-standing");
const field = (page: Page) => page.getByTestId("composer-field");

async function send(page: Page, words = WORDS) {
  await field(page).fill(words);
  await page.getByTestId("send").click();
}

/** No word of the line is cut off. */
async function fits(page: Page) {
  expect(await line(page).locator(".words").evaluate((words) => words.scrollWidth - words.clientWidth)).toBeLessThanOrEqual(0);
}

/** Keeps every line the last message had, each once, with where its bubble
    stood from the thread's end and how tall the line was. */
async function watch(page: Page, words = WORDS) {
  await page.evaluate((words) => {
    const seen: { text: string; height: number; top: number }[] = [];
    (window as unknown as { __LINES__: typeof seen }).__LINES__ = seen;
    const look = () => {
      const message = [...document.querySelectorAll<HTMLElement>('[data-testid="user-message"]')].findLast((said) => said.textContent!.includes(words));
      if (!message) return;
      const line = message.querySelector<HTMLElement>(":scope > .state");
      const next = { text: [...(line?.querySelectorAll(".say, .link") ?? (line ? [line] : []))].map((part) => part.textContent!.trim()).join(" ") || (line?.textContent!.trim() ?? ""), height: line?.offsetHeight ?? 0, top: message.offsetTop };
      const last = seen.at(-1);
      if (last?.text !== next.text || last.height !== next.height || last.top !== next.top) seen.push(next);
    };
    new MutationObserver(look).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true });
  }, words);
}
const lines = (page: Page) => page.evaluate(() => (window as unknown as { __LINES__: { text: string; height: number; top: number }[] }).__LINES__);

test("a message goes from Sending to Sent and on, in one row that never changes height", async ({ page }) => {
  await open(page, idle(), { mail: "held" });
  await setSessions(page, list(AWAY));
  await expect(page.getByTestId("conversation-stalled")).toBeVisible();
  await watch(page);
  await send(page);
  await expect(line(page)).toHaveText("Sending");
  await shoot(page, "sending");
  await setMail(page, "waiting");
  await expect(line(page)).toHaveText(/^\s*Sent, waits for studio\s*Take back\s*$/);
  await shoot(page, "away");
  await setMail(page, "waiting", "taken");
  await page.clock.runFor(21_000);
  await expect(line(page)).toHaveText(/On studio/);
  const seen = await lines(page);
  expect(seen.map(({ text }) => text)).toEqual(["Sending", "Sent, waits for studio Take back", "On studio Take back"]);
  expect(new Set(seen.map(({ height }) => height)).size, JSON.stringify(seen)).toBe(1);
  expect(new Set(seen.map(({ top }) => top)).size).toBe(1);
  expect(seen[0].height).toBeLessThan(26);
});

test("while the computer is there a message says Sent, then where it is, and nothing once it is read", async ({ page }) => {
  await open(page, { ...idle(), holdSends: true });
  await watch(page);
  await send(page);
  await expect(line(page)).toHaveText(/^\s*Sent\s*Take back\s*$/);
  await shoot(page, "sent");
  const [{ params }] = (await heard(page)).calls.filter((call) => call.method === "integrated_send");
  expect(params.signed).toEqual({ from: "phone", written: Math.floor((params.written as number) / 1000) });
  await tellEvent(page, { type: "message", message: params.message as string, state: "sent", error: null, text: WORDS, images: [] });
  await expect(line(page)).toHaveCount(0);
  await expect(page.getByTestId("user-message").last()).not.toHaveClass(/waiting/);
  expect((await lines(page)).map(({ text }) => text)).toEqual(["Sending", "Sent Take back", ""]);
});

test("a message behind a turn is on the computer, and can go now or come back", async ({ page }) => {
  await open(page, busy());
  await watch(page);
  await send(page);
  await expect(line(page)).toHaveText(/^\s*On studio\s*Send now\s*Take back\s*$/);
  await expect(page.getByTestId("remove-message")).toHaveCount(0);
  expect((await line(page).boundingBox())!.height).toBeLessThan(26);
  await shoot(page, "busy");
  const words = (await lines(page)).map(({ text }) => text);
  expect(words[0]).toBe("Sending");
  expect(words.filter((text) => text.startsWith("Waiting"))).toEqual([]);
  await page.getByTestId("take-back").click();
  await expect(field(page)).toHaveValue(WORDS);
  await expect(line(page)).toHaveCount(0);
});

test("a short drop and return of the computer do not change the line back", async ({ page }) => {
  await open(page, { ...idle(), holdSends: true });
  await setSessions(page, list(AWAY));
  await expect(page.getByTestId("conversation-stalled")).toBeVisible();
  await watch(page);
  await send(page);
  await expect(line(page)).toContainText("Sent, waits for studio");
  for (let turn = 0; turn < 3; turn += 1) {
    await setSessions(page, list());
    await expect(page.getByTestId("conversation-stalled")).toHaveCount(0);
    await setSessions(page, list(AWAY));
    await expect(page.getByTestId("conversation-stalled")).toBeVisible();
  }
  expect((await lines(page)).map(({ text }) => text)).toEqual(["Sending", "Sent, waits for studio Take back"]);
});

test("without internet a message says so after a moment, and goes by itself", async ({ page }) => {
  await open(page, idle(), { mail: "offline" });
  await setSessions(page, list(AWAY));
  await watch(page);
  await send(page);
  await expect(line(page)).toHaveText("Sending");
  await page.clock.runFor(6000);
  await expect(line(page)).toHaveText(/^\s*Waits for internet\s*Take back\s*$/);
  await shoot(page, "offline");
  await setMail(page, "waiting");
  await page.evaluate(() => window.dispatchEvent(new Event("online")));
  await expect(line(page)).toContainText("Sent, waits for studio");
  const seen = await lines(page);
  expect(seen.map(({ text }) => text)).toEqual(["Sending", "Waits for internet Take back", "Sent, waits for studio Take back"]);
  expect(new Set(seen.map(({ height }) => height)).size, JSON.stringify(seen)).toBe(1);
});

test("several wait in the order written, and one of them comes back", async ({ page }) => {
  await open(page, idle());
  await setSessions(page, list(AWAY));
  for (const words of [WORDS, "And tell me when CI is green", "Use the short title"]) await send(page, words);
  await expect(line(page)).toHaveText(Array(3).fill(/Sent, waits for studio\s*Take back/));
  await shoot(page, "several");
  await setMail(page, "held");
  await page.getByTestId("take-back").nth(1).click();
  await expect(line(page).nth(1)).toHaveText("Taking back");
  await expect(field(page)).toHaveValue("");
  await shoot(page, "taking-back");
  await setMail(page, "waiting");
  await expect(field(page)).toHaveValue("And tell me when CI is green");
  await expect(line(page)).toHaveCount(2);
});

test("a message taken back too late stays, filled, and says that it was read", async ({ page }) => {
  await open(page, { ...busy(), withdrawError: "the agent took that message" });
  await send(page);
  await expect(line(page)).toContainText("On studio");
  await setMail(page, "waiting", "taken");
  const id = (await heard(page)).calls.find((call) => call.method === "integrated_send")!.params.message as string;
  await setMail(page, "held", "taken");
  await page.getByTestId("take-back").click();
  await tellEvent(page, { type: "message", message: id, state: "taken", error: null, text: null, images: [] });
  await expect(line(page)).toHaveText("Claude had already read it");
  await expect(page.getByTestId("user-message").last()).not.toHaveClass(/waiting/);
  await expect(field(page)).toHaveValue("");
  await shoot(page, "late");
});

for (const kept of [true, false]) test(`a message the account does not confirm it took back waits for the computer: ${kept ? "as it is asked" : "refused before"}`, async ({ page }) => {
  await open(page, idle(), { mail: "offline" });
  await setSessions(page, list(AWAY));
  await send(page);
  await page.clock.runFor(6000);
  await expect(line(page)).toContainText("Waits for internet");
  await setMail(page, "unfit");
  if (!kept) {
    await page.clock.runFor(60_000);
    await expect(page.getByTestId("conversation")).toContainText("Goes when studio is back");
  }
  await page.getByTestId("take-back").click();
  await expect(line(page)).toHaveText("Not known if it was stopped");
  await expect(field(page)).toHaveValue("");
  await setSessions(page, list());
  await page.clock.runFor(61_000);
  await expect(field(page)).toHaveValue(WORDS);
  await expect(line(page)).toHaveCount(0);
});

test("a message the computer may still give to the agent says that this is not known", async ({ page }) => {
  await open(page, { ...busy(), withdrawError: "no such message" });
  await send(page);
  await expect(line(page)).toContainText("On studio");
  await page.getByTestId("take-back").click();
  await expect(line(page)).toHaveText("Not known if it was stopped");
  await fits(page);
  await expect(field(page)).toHaveValue("");
  await shoot(page, "unsure");
});

for (const [waits, words] of [["account", "On studio, waits for your account"], ["closed", "On studio, closed to other devices"]] as const) {
  test(`a message the computer holds says why it waits: ${waits}`, async ({ page }) => {
    await open(page, { ...idle(), holdSends: true });
    await send(page);
    await expect(line(page)).toContainText("Sent");
    const id = (await heard(page)).calls.find((call) => call.method === "integrated_send")!.params.message as string;
    await tellEvent(page, { type: "message", message: id, state: "queued", waits, error: null, text: WORDS, images: [] } as IntegratedEventBody);
    await expect(line(page)).toHaveText(new RegExp(`^\\s*${words}\\s*Take back\\s*$`));
    expect((await line(page).boundingBox())!.height).toBeLessThan(26);
    await fits(page);
    await shoot(page, `waits-${waits}`);
  });
}

test("a message behind a request says that it waits for the answer", async ({ page }) => {
  await open(page, busy());
  await send(page);
  await expect(line(page)).toContainText("On studio");
  await tellEvent(page, ASKS_TO_RUN);
  await expect(page.getByTestId("conversation-ask")).toBeVisible();
  await expect(line(page)).toHaveText(/^\s*On studio, waits for your answer\s*Take back\s*$/);
  await fits(page);
  expect((await line(page).boundingBox())!.height).toBeLessThan(26);
  await shoot(page, "asked");
});

for (const [state, reason, act] of [
  ["expired", "Not sent. It waited 3 days for studio.", "Put back in the composer"],
  ["computer-gone-unsure", "studio was removed from your account. Chord can’t tell whether Claude read this message.", "Copy the message"],
] as [MailState, string, string][]) {
  test(`a message that ended in the account says so once: ${state}`, async ({ page }) => {
    await open(page, idle());
    await setSessions(page, list(AWAY));
    await send(page);
    await expect(line(page)).toContainText("Sent");
    await setMail(page, "waiting", state);
    await page.clock.runFor(21_000);
    await expect(page.getByTestId("message-failure")).toContainText(reason);
    await expect(page.getByTestId("retry-message")).toHaveText(act);
    await expect(page.getByTestId("remove-message")).toHaveCount(state === "expired" ? 0 : 1);
    await expect(line(page)).toHaveCount(0);
    await shoot(page, state);
    if (state !== "expired") return;
    await page.getByTestId("retry-message").click();
    await expect(field(page)).toHaveValue(WORDS);
    await expect(page.getByTestId("message-failure")).toHaveCount(0);
  });
}

test("a message whose computer was removed before the account had it is not sent", async ({ page }) => {
  await open(page, idle(), { mail: "computer-gone" });
  await setSessions(page, list(AWAY));
  await send(page);
  await expect(page.getByTestId("message-failure")).toContainText("Not sent. studio was removed from your account.");
  await expect(page.getByTestId("retry-message")).toHaveText("Copy the message");
});

test("a message reads the same when the app is opened again", async ({ page, context }) => {
  await open(page, idle());
  await setSessions(page, list(AWAY));
  await send(page);
  await expect(line(page)).toContainText("Sent, waits for studio");
  await expect.poll(async () => (await heard(page)).outgoing ?? "").toContain('"reached":"away"');
  const outgoing = (await heard(page)).outgoing!;
  const later = await context.newPage();
  await open(later, idle(), { outgoing, mail: "held", sessions: list(AWAY) });
  await expect(line(later)).toHaveText(/^\s*Sent, waits for studio\s*Take back\s*$/);
});

test("a message that left with the app closed reads as sent when it is opened", async ({ page, context }) => {
  await open(page, idle(), { mail: "offline" });
  await setSessions(page, list(AWAY));
  await send(page);
  await page.clock.fastForward(6000);
  await expect(line(page)).toContainText("Waits for internet");
  await expect.poll(async () => (await heard(page)).outgoing ?? "").toContain('"offline":true');
  const outgoing = (await heard(page)).outgoing!;
  const later = await context.newPage();
  await open(later, idle(), { outgoing, mail: "held", said: "waiting", sessions: list(AWAY) });
  await expect(line(later)).toHaveText(/^\s*Sent, waits for studio\s*Take back\s*$/);
  expect((await heard(later)).mail.filter((ask) => ask.ask === "deposit")).toEqual([]);
});

for (const width of [360, 412]) {
  test(`a long name of a computer keeps the line in one row at ${width} px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await open(page, idle(), { sessions: list(HERE, "The workshop's MacBook Pro 16 on the second floor") });
    await setSessions(page, list(AWAY, "The workshop's MacBook Pro 16 on the second floor"));
    await send(page);
    await expect(line(page)).toContainText("Sent, waits for");
    expect((await line(page).boundingBox())!.height).toBeLessThan(26);
    const back = (await page.getByTestId("take-back").boundingBox())!;
    expect(back.x + back.width).toBeLessThanOrEqual(width);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    await shoot(page, `long-${width}`);
  });
}

/** The session is at juniper now, where it was at studio before. */
function moved(over: Parameters<typeof machine>[2] = AWAY): SessionsList {
  const before = list(AWAY);
  return {
    ...before,
    machines: [...before.machines, machine(LAB, "juniper", over)],
    sessions: before.sessions.map((row) => ({ ...row, machine: LAB })),
  };
}

test("a message whose session moved says where it goes on to, and is then sent there", async ({ page }) => {
  await open(page, idle());
  await setSessions(page, list(AWAY));
  await watch(page);
  await send(page);
  await expect(line(page)).toContainText("Sent, waits for studio");
  await setSessions(page, moved());
  await setMoved(page, { to: LAB, may: "later" });
  await setMail(page, "waiting", "refused");
  await page.clock.runFor(21_000);
  await expect(line(page)).toHaveText(/^\s*Goes on to juniper\s*Take back\s*$/);
  expect((await line(page).boundingBox())!.height).toBeLessThan(26);
  await fits(page);
  await shoot(page, "onward");
  const seen = await lines(page);
  expect(seen.map(({ text }) => text)).toEqual(["Sending", "Sent, waits for studio Take back", "Goes on to juniper Take back"]);
  expect(new Set(seen.map(({ height }) => height)).size, JSON.stringify(seen)).toBe(1);
  await expect(page.getByTestId("message-failure")).toHaveCount(0);

  await setMoved(page, { to: LAB, may: "collects" });
  await page.clock.runFor(61_000);
  await expect(line(page)).toHaveCount(0);
  await page.getByTestId("back").click();
  await page.locator(`[data-testid="session-row"][data-token="${RELAY}"]`).click();
  await expect(line(page)).toHaveText(/^\s*Sent, waits for juniper\s*Take back\s*$/);
  await expect(page.getByTestId("user-message").last()).toContainText(WORDS);
  const seals = (await heard(page)).mail.filter((ask) => ask.ask === "seal");
  expect(seals.map(({ machine }) => machine)).toEqual([STUDIO, LAB]);
});

test("a message goes on to be taken back until it has gone", async ({ page }) => {
  await open(page, idle());
  await setSessions(page, list(AWAY));
  await send(page);
  await expect(line(page)).toContainText("Sent, waits for studio");
  await setSessions(page, moved());
  await setMoved(page, { to: LAB, may: "later" });
  await setMail(page, "waiting", "refused");
  await page.clock.runFor(21_000);
  await expect(line(page)).toContainText("Goes on to juniper");
  await page.getByTestId("take-back").click();
  await expect(field(page)).toHaveValue(WORDS);
  await expect(line(page)).toHaveCount(0);
});

for (const [to, may, name, act] of [
  [LAB, "collects-none", "juniper", "Send it there"],
  // The list still has it, and the account no more.
  [LAB, "gone", "juniper", "Copy the message"],
  ["0909090909090909", "gone", "another machine", "Copy the message"],
] as const) {
  test(`a message that can't go on says so once: ${name}, ${may}`, async ({ page }) => {
    await open(page, idle());
    await setSessions(page, list(AWAY));
    await send(page);
    await expect(line(page)).toContainText("Sent, waits for studio");
    await setSessions(page, moved());
    await setMoved(page, { to, may });
    await setMail(page, "waiting", "refused");
    await page.clock.runFor(21_000);
    await expect(page.getByTestId("message-failure")).toContainText(`Not sent. The session moved to ${name}.`);
    await expect(page.getByTestId("retry-message")).toHaveText(act);
    await expect(page.getByTestId("remove-message")).toHaveCount(1);
    await expect(line(page)).toHaveCount(0);
    await shoot(page, `moved-${name.replace(" ", "-")}-${may}`);
    if (may === "gone") return;
    await page.getByTestId("retry-message").click();
    await expect(page.getByTestId("message-failure")).toHaveCount(0);
    await expect.poll(async () => (await heard(page)).mail.filter((ask) => ask.ask === "seal").at(-1)?.machine).toBe(LAB);
  });
}

/** The session waits on `request`, put with a mark. */
const asking = (request: IntegratedEventBody = ASKS_TO_RUN): FakeConversation => ({ snapshot: { ...relaySnapshot(), instance: "boot", state: "asking", requests: [{ ...request, mark: "mark-1" } as never] }, history: relayHistory() });
const QUESTION = { type: "questionAsked", request: "q", call: null, parent: null, questions: [{ question: "Which end do I bound?", header: "Scope", multiple: false, secret: false, other: true, options: [] }] } as IntegratedEventBody;
const SECRET = { type: "questionAsked", request: "q", call: null, parent: null, questions: [{ question: "What is the passphrase?", header: null, multiple: false, secret: true, other: true, options: [] }] } as IntegratedEventBody;
const sent = (page: Page) => page.getByTestId("answer-standing");
const seals = async (page: Page) => (await heard(page)).mail.flatMap((ask) => ask.ask === "seal" ? [ask] : []);

test("an answer waits for the computer in the request's place, and can be changed", async ({ page }) => {
  await open(page, asking());
  await expect(page.getByTestId("choice-allow")).toBeVisible();
  await setSessions(page, list(AWAY));
  await page.clock.runFor(500);
  await page.getByTestId("choice-allow").click();
  await expect(sent(page)).toHaveText(/^\s*Sent, waits for studio\s*Change\s*$/);
  await expect(page.getByTestId("answer-sent")).toContainText("Allow once cargo test -p chord-core relay::");
  await expect(page.getByTestId("conversation-ask")).toHaveCount(0);
  await expect(field(page)).toHaveCount(0);
  expect(await seals(page)).toMatchObject([{ text: "", answer: { request: "r1", asked: "mark-1", instance: "boot", choice: "allow" } }]);
  await shoot(page, "answer-away");
  await setMail(page, "held");
  await page.getByTestId("answer-change").click();
  await expect(sent(page)).toHaveText("Taking back");
  await setMail(page, "waiting");
  await expect(page.getByTestId("choice-allow")).toBeVisible();
  await expect(page.getByTestId("answer-sent")).toHaveCount(0);
  await expect(page.getByTestId("dock-error")).toHaveCount(0);
  await page.clock.runFor(500);
  await page.getByTestId("choice-allowSession").click();
  await expect(page.getByTestId("answer-sent")).toContainText("Allow for this session");
  expect(await seals(page)).toHaveLength(2);
});

test("an answer goes on by itself once the computer is back", async ({ page }) => {
  await open(page, asking());
  await setSessions(page, list(AWAY));
  await page.clock.runFor(500);
  await setMail(page, "offline");
  await page.getByTestId("choice-allow").click();
  await page.clock.runFor(6000);
  await expect(sent(page)).toHaveText(/^\s*Waits for internet\s*Change\s*$/);
  await setSessions(page, list());
  await expect(page.getByTestId("answer-sent")).toHaveCount(0);
  await expect(page.getByTestId("conversation-ask")).toHaveCount(0);
  await expect(field(page)).toBeVisible();
  const answers = (await heard(page)).calls.filter(({ method }) => method === "integrated_answer");
  expect(answers).toMatchObject([{ params: { request: "r1", mark: "mark-1", choice: "allow", signed: { from: "phone" } } }]);
  await expect(page.getByTestId("answer-unused")).toHaveCount(0);
});

test("an answer whose moment passed is said quietly, until something is written", async ({ page }) => {
  await open(page, asking(QUESTION));
  await setSessions(page, list(AWAY));
  await page.getByTestId("question-words").fill("Bound the host");
  await page.clock.runFor(500);
  await page.getByTestId("question-send").click();
  await expect(sent(page)).toContainText("Sent, waits for studio");
  await shoot(page, "answer-question");
  await setMail(page, "waiting", "refused");
  await page.clock.runFor(21_000);
  await expect(page.getByTestId("answer-unused")).toHaveText("Your answer, Bound the host, came too late and was not used.");
  await expect(field(page)).toHaveValue("Bound the host");
  await expect(page.getByTestId("answer-sent")).toHaveCount(0);
  await shoot(page, "answer-late");
  await page.getByTestId("send").click();
  await expect(page.getByTestId("answer-unused")).toHaveCount(0);
});

test("a secret answer waits for the computer, and says why", async ({ page }) => {
  await open(page, asking(SECRET));
  await setSessions(page, list(AWAY));
  await expect(page.getByTestId("secret-away")).toHaveText("A secret answer is never left in your account. Answer when studio is back.");
  await page.getByTestId("question-secret").fill("hunter2");
  await page.clock.runFor(500);
  await shoot(page, "answer-secret");
  await page.getByTestId("question-send").click();
  await expect(page.getByTestId("dock-error")).toContainText("Not sent.");
  expect(await seals(page)).toEqual([]);
  expect((await heard(page)).outgoing ?? "").not.toContain("hunter2");
});

test("a secret typed for one question never answers the ordinary one put in its place", async ({ page }) => {
  await open(page, asking(SECRET));
  await page.clock.runFor(500);
  await page.getByTestId("question-secret").fill("hunter2");
  await tellEvent(page, { ...QUESTION, mark: "mark-2" } as IntegratedEventBody);
  await expect(page.getByTestId("question-words")).toHaveValue("");
  // It settles in as any new one does, and has nothing to send yet.
  await page.getByTestId("question-words").fill("Bound the host");
  await expect(page.getByTestId("question-send")).toBeDisabled();
  await page.clock.runFor(500);
  await page.getByTestId("question-send").click();
  await expect.poll(async () => (await seals(page)).length).toBe(1);
  expect(await seals(page)).toMatchObject([{ answer: { request: "q", asked: "mark-2", answers: [["Bound the host"]] } }]);
  await page.clock.runFor(4000);
  const all = await heard(page);
  expect(JSON.stringify([all.calls, all.mail, all.outgoing ?? ""])).not.toContain("hunter2");
});

test("a question put again in place starts empty", async ({ page }) => {
  await open(page, asking(QUESTION));
  await page.getByTestId("question-words").fill("Bound the host");
  await tellEvent(page, { ...QUESTION, mark: "mark-2" } as IntegratedEventBody);
  await expect(page.getByTestId("question-words")).toHaveValue("");
});

test("an answer taken back after the computer used it is said to be used", async ({ page }) => {
  await open(page, { ...asking(), loseAnswer: true });
  await page.clock.runFor(500);
  await page.getByTestId("choice-allow").click();
  await expect.poll(async () => (await heard(page)).calls.filter(({ method }) => method === "integrated_answer").length).toBe(1);
  await setSessions(page, list(AWAY));
  await page.getByTestId("answer-change").click();
  await expect(sent(page)).toHaveCount(1);
  await expect(page.getByTestId("conversation-ask")).toHaveCount(0);
  await setSessions(page, list());
  // What the phone missed is told as it follows again.
  await tellEvent(page, { type: "answered", request: "r1", choice: "allow", answers: null, message: null } as IntegratedEventBody);
  await page.clock.runFor(8000);
  await expect(page.getByTestId("answer-unused")).toHaveText("Your answer, Allow once, had already been used.");
  await expect(page.getByTestId("answer-sent")).toHaveCount(0);
  await expect(page.getByTestId("conversation-ask")).toHaveCount(0);
});

test.describe("what waited for a day says when it is dropped", () => {
  test.use({ locale: "en-GB", timezoneId: "Europe/Stockholm" });
  const HOUR = 60 * 60_000;
  const drops = (page: Page) => page.getByTestId("message-drops");
  const clock = (at: number) => new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit", timeZone: "Europe/Stockholm" }).format(at);
  const weekday = (at: number) => new Intl.DateTimeFormat("en-GB", { weekday: "long", timeZone: "Europe/Stockholm" }).format(at);

  test("by itself while the conversation is open, in one quiet row, until it is not sent", async ({ page }) => {
    await open(page, idle());
    await setSessions(page, list(AWAY));
    await send(page);
    await expect(line(page)).toContainText("Sent, waits for studio");
    await page.clock.fastForward(24 * HOUR - 60_000);
    await page.clock.runFor(1000);
    await expect(line(page)).toContainText("Sent, waits for studio");
    await expect(drops(page)).toHaveCount(0);
    const before = (await line(page).boundingBox())!;
    const bubble = (await page.getByTestId("user-message").last().boundingBox())!;

    await page.clock.runFor(90_000);
    await expect(drops(page)).toHaveText(`Dropped ${weekday(NOW + 72 * HOUR)} at ${clock(NOW + 72 * HOUR)} if studio stays away`);
    const row = (await drops(page).boundingBox())!;
    const after = (await line(page).boundingBox())!;
    expect(row.height).toBeLessThan(26);
    expect(after.height).toBe(before.height);
    expect(row.y).toBeGreaterThanOrEqual(after.y + after.height - 3);
    const taller = (await page.getByTestId("user-message").last().boundingBox())!.height - bubble.height;
    expect(taller).toBeGreaterThan(0);
    expect(taller).toBeLessThan(26);
    const look = (found: Element) => { const { color, fontSize, textAlign } = getComputedStyle(found); return { color, fontSize, textAlign }; };
    expect(await drops(page).evaluate(look)).toEqual(await line(page).evaluate(look));

    await page.clock.fastForward(24 * HOUR);
    await expect(drops(page)).toHaveText(`Dropped tomorrow at ${clock(NOW + 72 * HOUR)} if studio stays away`);
    await shoot(page, "drops");
    await page.clock.fastForward(24 * HOUR);
    await page.clock.runFor(21_000);
    await expect(page.getByTestId("message-failure")).toContainText("Not sent. It waited 3 days for studio.");
    await expect(drops(page)).toHaveCount(0);
    await expect(line(page)).toHaveCount(0);
    await page.getByTestId("retry-message").click();
    await expect(field(page)).toHaveValue(WORDS);
  });

  test("when the app comes back, by the time the account names", async ({ page }) => {
    const expires = NOW + 70 * HOUR;
    await open(page, idle(), { expires });
    await setSessions(page, list(AWAY));
    await send(page);
    await expect(line(page)).toContainText("Sent, waits for studio");
    await page.clock.runFor(21_000);
    await expect(drops(page)).toHaveCount(0);
    // The page's timers stood still while the phone slept.
    await page.clock.setSystemTime(NOW + 47 * HOUR);
    await expect(drops(page)).toHaveCount(0);
    await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
    await expect(drops(page)).toHaveText(`Dropped tomorrow at ${clock(expires)} if studio stays away`);
  });

  test("without internet it says so, whole on a narrow phone", async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 800 });
    await open(page, idle(), { mail: "offline" });
    await setSessions(page, list(AWAY));
    await send(page);
    await page.clock.fastForward(48 * HOUR);
    await expect(line(page)).toContainText("Waits for internet");
    await expect(drops(page)).toHaveText(`Dropped tomorrow at ${clock(NOW + 72 * HOUR)} if still offline`);
    expect((await drops(page).boundingBox())!.height).toBeLessThan(26);
    expect(await drops(page).evaluate((row) => row.scrollWidth - row.clientWidth)).toBeLessThanOrEqual(0);
    await shoot(page, "drops-offline");
  });

  test("a long name of a computer keeps it in one row", async ({ page }) => {
    const name = "The workshop's MacBook Pro 16 on the second floor";
    await page.setViewportSize({ width: 360, height: 800 });
    await open(page, idle(), { sessions: list(HERE, name) });
    await setSessions(page, list(AWAY, name));
    await send(page);
    await expect(line(page)).toContainText("Sent, waits for");
    await page.clock.fastForward(48 * HOUR);
    await expect(drops(page)).toContainText(`Dropped tomorrow at ${clock(NOW + 72 * HOUR)}`);
    expect((await drops(page).boundingBox())!.height).toBeLessThan(26);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    await shoot(page, "drops-long");
  });

  test("an answer says it under its own line", async ({ page }) => {
    await open(page, asking());
    await setSessions(page, list(AWAY));
    await page.clock.runFor(500);
    await page.getByTestId("choice-allow").click();
    await expect(sent(page)).toContainText("Sent, waits for studio");
    await expect(page.getByTestId("answer-drops")).toHaveCount(0);
    await page.clock.fastForward(48 * HOUR);
    const row = page.getByTestId("answer-drops");
    await expect(row).toHaveText(`Dropped tomorrow at ${clock(NOW + 72 * HOUR)} if studio stays away`);
    expect((await row.boundingBox())!.height).toBeLessThan(26);
    expect((await row.boundingBox())!.y).toBeGreaterThan((await sent(page).boundingBox())!.y);
    await shoot(page, "answer-drops");
    await page.clock.fastForward(24 * HOUR);
    await page.clock.runFor(21_000);
    await expect(page.getByTestId("answer-sent")).toHaveCount(0);
    await expect(page.getByTestId("conversation")).toContainText("Your answer, Allow once, was not used. It waited 3 days for studio.");
    await shoot(page, "answer-expired");
  });

  test("an answer the computer may have turns to not known by itself after three days", async ({ page }) => {
    await open(page, { ...asking(), loseAnswer: true });
    await page.clock.runFor(500);
    await page.getByTestId("choice-allow").click();
    await expect.poll(async () => (await heard(page)).calls.filter(({ method }) => method === "integrated_answer").length).toBe(1);
    await setSessions(page, list(AWAY));
    await expect(sent(page)).toContainText("Sent, waits for studio");
    await page.clock.fastForward(72 * HOUR);
    await page.clock.runFor(31_000);
    await expect(sent(page)).toContainText("Not known if studio got it");
    await expect(page.getByTestId("answer-drops")).toHaveCount(0);
  });
});

const PIXEL = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

async function sendImages(page: Page) {
  const choosing = page.waitForEvent("filechooser");
  await page.getByTestId("attach").click();
  await (await choosing).setFiles(["one.png", "two.png"].map((name) => ({ name, mimeType: "image/png", buffer: Buffer.from(PIXEL, "base64") })));
  await expect(page.getByTestId("send")).toBeEnabled();
  await send(page);
}

test("a message with images says how many got there, in one row, and can be taken back meanwhile", async ({ page }) => {
  await open(page, idle(), { mail: "held", sentImages: { sent: 1, of: 2 }, sessions: list(AWAY) });
  await watch(page);
  await sendImages(page);
  await expect(line(page)).toHaveText(/^\s*Sending, 1 of 2 images\s*Take back\s*$/);
  await fits(page);
  await shoot(page, "sending-images");
  const [seal] = await seals(page);
  expect(seal.images).toHaveLength(2);
  await setMail(page, "waiting");
  await expect(line(page)).toHaveText(/^\s*Sent, waits for studio\s*Take back\s*$/);
  const seen = await lines(page);
  expect(new Set(seen.map(({ height }) => height)).size, JSON.stringify(seen)).toBe(1);
  expect(new Set(seen.map(({ top }) => top)).size, JSON.stringify(seen)).toBe(1);
});

test("a message with an image that does not read is not sent, and goes back into the composer whole", async ({ page }) => {
  await open(page, idle(), { mail: "unreadable", sessions: list(AWAY) });
  await sendImages(page);
  await expect(page.getByText("Not sent. An image could not be read.")).toBeVisible();
  await shoot(page, "unreadable-image");
  await page.getByRole("button", { name: "Put back in the composer" }).click();
  await expect(field(page)).toHaveValue(WORDS);
  await expect(page.getByText("Not sent. An image could not be read.")).toHaveCount(0);
  await expect(page.getByTestId("remove-image")).toHaveCount(2);
});
