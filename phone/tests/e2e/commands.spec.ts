// The commands an agent offers: the mark beside each, the sheet before a
// run, and the row of a run from its press to its end.
import { expect, test, type Page } from "@playwright/test";
import type { IntegratedEventBody } from "../../src/core";
import type { SessionsList } from "../../src/phone";
import { CI, command, DRY, end, FOLDER, gone, LOGIN, NOT_RUN, offer, offering, offeringList, SEND, text, VERY } from "../commands";
import { NOW } from "../lists";
import { drawTextSize, endStarts, heard, installFakePhone, moveInsets, onIphone, setConversation, setSessions, sizeText, tellAgain, tellEvent, tellGate, type FakePhone } from "./fake";

const INSETS = { top: 28, right: 0, bottom: 16, left: 0, keyboard: 0 };

async function open(page: Page, conversation = offering(), { sessions = offeringList(), ...phone }: Partial<Omit<FakePhone, "sessions">> & { sessions?: SessionsList } = {}) {
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { insets: INSETS, sessions, conversations: { rel: conversation }, ...phone });
  await page.goto("/");
  await enter(page);
}

async function enter(page: Page) {
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("conversation-card")).toHaveAttribute("data-phase", "open");
}

const marks = (page: Page) => page.getByTestId("run-command");
const sheet = (page: Page) => page.getByTestId("command-sheet");
const accept = (page: Page) => page.getByTestId("command-accept");
const row = (page: Page) => page.getByTestId("command");
const says = (page: Page) => page.getByTestId("command-state");
const runs = async (page: Page) => (await heard(page)).calls.filter(({ method }) => method === "phone_command_run");
const calls = async (page: Page, of: string) => (await heard(page)).calls.filter(({ method }) => method === of);

/** Loses the computer for longer than the page waits for it. */
async function lose(page: Page, list = gone()) {
  await setSessions(page, list);
  await page.clock.runFor(20_000);
  await expect(page.getByTestId("conversation-stalled")).toBeVisible();
}

/** Waits until what came up takes a press. */
async function rested(page: Page) {
  await page.clock.runFor(600);
  await expect(page.locator("html:not([data-rest])")).toBeAttached();
}

async function look(page: Page, words: string) {
  await rested(page);
  await page.getByRole("button", { name: `Run ${words}`, exact: true }).click();
  await expect(sheet(page)).toBeVisible();
  await rested(page);
}

async function run(page: Page, words: string) {
  await look(page, words);
  await accept(page).click();
  await expect(sheet(page)).toHaveCount(0);
  await rested(page);
}

/** Stops the page's clock, so that nothing comes of waiting. */
async function freeze(page: Page) {
  await page.clock.pauseAt(await page.evaluate(() => Date.now() + 1000));
}

/** A command that waits for the agent, started from here. */
async function waiting(page: Page, became: NonNullable<ReturnType<typeof offering>["commands"]>["became"]) {
  const conversation = offering({ snapshot: { turn: true, state: "working" }, commands: { reply: { state: "queued", reason: null }, became } });
  await open(page, conversation);
  await run(page, DRY);
  const id = (await runs(page))[0].params.id as string;
  await tellEvent(page, command(id, "queued", DRY));
  await expect(says(page)).toContainText("Waiting for the agent");
  await rested(page);
  return id;
}

const DROPPED = { error: "The agent no longer offers this command." };

/** What the phone's disk holds of the session's commands. */
const saved = async (page: Page) => JSON.parse((await heard(page)).outgoing ?? "{}").boxes?.find((box: { token: string }) => box.token === "rel")?.commands ?? null;

async function shoot(page: Page, name: string) {
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (!folder) return;
  await page.evaluate(() => document.fonts.ready);
  await page.clock.runFor(700);
  await page.screenshot({ scale: "device", path: `${folder}/${name}.png` });
}

test("each offered command has a mark, and only those", async ({ page }) => {
  await open(page, offering({ commands: { offers: [offer(LOGIN), offer(DRY), offer(SEND, { block: "b0" })] } }));
  await expect(marks(page)).toHaveCount(2);
  await expect(marks(page).nth(0)).toHaveAccessibleName(`Run ${LOGIN}`);
  await expect(marks(page).nth(1)).toHaveAccessibleName(`Run ${DRY}`);
  const box = (await marks(page).first().boundingBox())!;
  expect(Math.round(box.width)).toBe(22);
  // A turn that ends has them read again.
  await setConversation(page, "rel", offering({ commands: { offers: [offer(CI)] } }));
  await tellEvent(page, { type: "turnStarted", messages: [] });
  await tellEvent(page, end);
  await expect(marks(page)).toHaveCount(1);
  await expect(marks(page)).toHaveAccessibleName(`Run ${CI}`);
});

test("a computer without the support shows what it did", async ({ page }) => {
  await open(page, offering({ more: [command("c9", "running", DRY)] }), { sessions: offeringList({ phoneCommands: undefined }) });
  await expect(page.getByTestId("conversation-card")).toContainText(LOGIN);
  await expect(says(page)).toHaveText("Running");
  await rested(page);
  await expect(marks(page)).toHaveCount(0);
  expect(await calls(page, "phone_command_offers")).toEqual([]);
});

test("the sheet shows what runs and where, and one press runs that", async ({ page }) => {
  await open(page);
  await rested(page);
  await marks(page).nth(2).click();
  await expect(sheet(page).getByRole("heading")).toHaveText("Run this on studio?");
  await expect(sheet(page).getByRole("heading")).toBeFocused();
  await expect(page.getByTestId("command-whole")).toHaveText(DRY);
  await expect(page.getByTestId("command-folder")).toHaveText(FOLDER);
  await expect(sheet(page)).toContainText("If it asks for something, answer on studio.");
  // The second tap of a double tap runs nothing.
  await expect(accept(page)).toBeDisabled();
  await accept(page).click({ force: true });
  expect(await runs(page)).toEqual([]);
  await rested(page);
  await accept(page).click();
  await expect(sheet(page)).toHaveCount(0);
  await expect(row(page).getByTestId("command-line")).toHaveText(`!${DRY}`);
  await expect(says(page)).toHaveText(/^\s*Running\s*Stop\s*$/);
  const sent = await runs(page);
  expect(sent.map(({ params }) => ({ ...params, id: "" }))).toEqual([{ id: "", offer: `offer-${DRY}`, folder: FOLDER }]);
  const id = sent[0].params.id as string;
  await tellEvent(page, { type: "commandOutput", command: id, delta: "checked 214 files\n" } as IntegratedEventBody);
  await expect(page.getByTestId("command-output")).toContainText("checked 214 files");
  await tellEvent(page, command(id, "done", DRY, { exitCode: 1, output: "checked 214 files\nno entry\n" }));
  await expect(page.getByTestId("command-end")).toHaveText("Exit code 1");
  await expect(row(page)).toHaveCount(1);
});

test("a tap beside a mark is the nearest one's", async ({ page }) => {
  await open(page);
  await rested(page);
  const box = (await marks(page).nth(1).boundingBox())!;
  // A mouse, since an engine may move a touch to a button near it by itself.
  await page.mouse.click(box.x + box.width / 2 + 19, box.y + box.height / 2);
  await expect(page.getByTestId("command-whole")).toHaveText(CI);
  await page.getByTestId("command-cancel").click({ force: true });
  await expect(sheet(page)).toBeVisible();
  await rested(page);
  await page.getByTestId("command-cancel").click();
  await expect(sheet(page)).toHaveCount(0);
  await rested(page);
  await page.mouse.click(box.x + box.width / 2 + 60, box.y + box.height / 2);
  await page.clock.runFor(300);
  await expect(sheet(page)).toHaveCount(0);
});

test("Back, Escape and Cancel leave the sheet, to the mark it came from", async ({ page }) => {
  await open(page);
  for (const leave of [() => page.goBack(), () => page.keyboard.press("Escape"), () => page.getByTestId("command-cancel").click()]) {
    await look(page, CI);
    await leave();
    await expect(sheet(page)).toHaveCount(0);
    await expect(page.getByRole("button", { name: `Run ${CI}`, exact: true })).toBeFocused();
    await expect(page.getByTestId("conversation")).toBeVisible();
  }
  expect(await runs(page)).toEqual([]);
});

test("a long command is read to its end before it can run", async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 720 });
  await open(page, offering({ answer: `This sends it out:\n\n\`\`\`\n! ${VERY}\n\`\`\``, commands: { offers: [offer(VERY)] } }));
  await look(page, VERY);
  await expect(accept(page)).toHaveText("Scroll to the end");
  await expect(accept(page)).toBeDisabled();
  const whole = page.getByTestId("command-whole");
  await expect(whole).toHaveText(VERY);
  expect(await whole.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
  await shoot(page, "scroll");
  await whole.evaluate((node) => node.scrollTo(0, node.scrollHeight));
  await expect(accept(page)).toHaveText("Run");
  await expect(accept(page)).toBeEnabled();
});

test("the command and the folder stand in the order they are written, in any script", async ({ page }) => {
  const words = "echo \u05d0\u05d1\u05d2 1 && rm x";
  await open(page, offering({ answer: `\`\`\`\n! ${words}\n\`\`\``, commands: { offers: [offer(words)], folder: "/work/\u05d0\u05d1\u05d2/1" } }));
  await page.evaluate(() => { document.documentElement.dir = "rtl"; });
  await look(page, words);
  for (const id of ["command-whole", "command-folder"]) {
    const lefts = await page.getByTestId(id).evaluate((node) => {
      const text = node.firstChild!;
      return [...text.textContent!].map((_, n) => {
        const range = document.createRange();
        range.setStart(text, n);
        range.setEnd(text, n + 1);
        return range.getBoundingClientRect().left;
      });
    });
    expect(lefts.length).toBeGreaterThan(10);
    expect(lefts).toEqual([...lefts].sort((a, b) => a - b));
  }
  await expect(sheet(page).getByRole("group", { name: "The command" })).toHaveText(words);
});

test("signs that are not drawn show as their number", async ({ page }) => {
  await open(page, offering({ commands: { folder: "/work/a\u202Eb\u200B" } }));
  await look(page, CI);
  await expect(page.getByTestId("command-folder")).toHaveText("/work/a\\u{202e}b\\u{200b}");
});

test("a folder that changed under the sheet is looked at again and pressed again", async ({ page }) => {
  await open(page);
  await look(page, CI);
  await expect(accept(page)).toBeEnabled();
  await setConversation(page, "rel", offering({ commands: { folder: "/Users/me/work/other", offers: [offer(CI, { offer: "new" })] } }));
  await tellAgain(page);
  await expect(page.getByTestId("command-off")).toHaveText("The session is now in another folder.");
  await expect(page.getByTestId("command-folder")).toHaveText(FOLDER);
  await expect(accept(page)).toHaveText("Look again");
  await accept(page).click();
  await expect(page.getByTestId("command-folder")).toHaveText("/Users/me/work/other");
  await expect(accept(page)).toBeDisabled();
  expect(await runs(page)).toEqual([]);
  await rested(page);
  await accept(page).click();
  await expect.poll(async () => (await runs(page)).map(({ params }) => [params.offer, params.folder])).toEqual([["new", "/Users/me/work/other"]]);
});

test("a command that is offered no more can't run from an open sheet", async ({ page }) => {
  await open(page);
  await look(page, CI);
  await setConversation(page, "rel", offering({ commands: { offers: [offer(DRY)] } }));
  await tellAgain(page);
  await expect(page.getByTestId("command-off")).toHaveText("studio no longer offers this.");
  await expect(accept(page)).toBeDisabled();
  await expect(page.getByTestId("command-whole")).toHaveText(CI);
});

for (const [name, snapshot, words] of [
  ["reads only", { settings: { model: "opus", mode: null, effort: "high", readsOnly: true } }, "This session reads only. That holds Claude, not what you run, so this can change files."],
  ["plans", { settings: { model: "opus", mode: "plan", effort: "high" } }, "This session only plans. That holds Claude, not what you run, so this can change files."],
] as const) test(`the sheet says that a session that ${name} does not hold the command`, async ({ page }) => {
  await open(page, offering({ snapshot }));
  await look(page, CI);
  await expect(page.getByTestId("command-holds")).toHaveText(words);
  await expect(accept(page)).toBeEnabled();
});

for (const [state, words] of [["asleep", "studio is asleep. Run it when studio is awake."], ["offline", "studio is away. Run it when it is back."]] as const)
  test(`a computer that is ${state} keeps the marks, and the sheet says why nothing runs`, async ({ page }) => {
    await open(page);
    await expect(marks(page)).toHaveCount(4);
    await lose(page, gone({ state }));
    await expect(marks(page)).toHaveCount(4);
    await look(page, DRY);
    await expect(page.getByTestId("command-off")).toHaveText(words);
    await expect(accept(page)).toBeDisabled();
    await expect(accept(page)).toHaveText("Run");
    await shoot(page, state);
    // Back, it takes the press again, a moment after.
    await setSessions(page, offeringList());
    await tellAgain(page);
    await rested(page);
    await expect(accept(page)).toBeEnabled();
    expect(await runs(page)).toEqual([]);
  });

test("a lost reply is asked for and never sent again, also after the app was closed", async ({ page }) => {
  const lost = offering({ commands: { reply: "lose", became: "lose" } });
  await open(page, lost);
  await run(page, DRY);
  await expect(says(page)).toContainText("Not known if it started");
  await expect(says(page)).toContainText("Asking studio…");
  await lose(page);
  await expect(says(page)).toContainText("Asks studio when it is back");
  await shoot(page, "lost");
  await look(page, DRY);
  await expect(page.getByTestId("command-off")).toHaveText("Not known if the last one started. Chord asks studio when it is back.");
  await expect(accept(page)).toBeDisabled();
  await page.keyboard.press("Escape");
  const { outgoing } = await heard(page);
  const { params: { id } } = (await runs(page))[0];
  expect(await runs(page)).toHaveLength(1);

  // The app opens again, and the computer answers.
  const next = await page.context().newPage();
  await open(next, offering({ commands: { became: NOT_RUN(null) } }), { outgoing: outgoing!, sessions: offeringList() });
  await expect(says(next)).toContainText("Not run. studio didn’t get it.");
  expect((await calls(next, "phone_command_state")).map(({ params }) => params)).toEqual([{ id }]);
  expect(await runs(next)).toEqual([]);
  await rested(next);
  await next.getByTestId("run-again").click();
  await expect(next.getByTestId("command-whole")).toHaveText(DRY);
  await rested(next);
  await accept(next).click();
  await expect(says(next)).toContainText("Running");
  await expect(row(next)).toHaveCount(1);
  expect((await runs(next))[0].params.id).not.toBe(id);
});

test("where the computer can't tell, the next sheet says so and lets it run", async ({ page }) => {
  await open(page, offering({ commands: { reply: "lose", became: { state: "unknown", reason: null } } }));
  await run(page, DRY);
  await expect(says(page)).toContainText("studio can’t tell whether it ran.");
  await look(page, DRY);
  await expect(page.getByTestId("command-note")).toHaveText("studio can’t tell whether the last one ran.");
  await expect(accept(page)).toBeEnabled();
});

for (const [reason, words, again] of [
  ["folder", "Not run. The session is now in another folder.", true],
  ["offer", "Not run. studio couldn’t find this in the conversation.", false],
  ["removed", "Not run. This phone no longer has access to studio.", false],
  ["account", "Not run. studio couldn’t check this phone with your account.", true],
] as const) test(`a refusal for ${reason} says why and keeps the command`, async ({ page }) => {
  await open(page, offering({ commands: { reply: NOT_RUN(reason) } }));
  await run(page, DRY);
  await expect(says(page)).toContainText(words);
  await expect(row(page).getByTestId("command-line")).toHaveText(`!${DRY}`);
  await expect(page.getByTestId("run-again")).toHaveCount(again ? 1 : 0);
  await page.getByTestId("remove-command").click();
  await expect(row(page)).toHaveCount(0);
});

test("a command that could not leave the phone says so and is asked for no more", async ({ page }) => {
  await open(page, offering({ commands: { reply: "away" } }));
  await run(page, DRY);
  await expect(says(page)).toContainText("Not run. studio was away.");
  expect(await calls(page, "phone_command_state")).toEqual([]);
});

test("a session without a process says that it starts", async ({ page }) => {
  await open(page, offering({ snapshot: null, commands: { reply: "hold" } }));
  await run(page, DRY);
  await expect(says(page)).toHaveText("Starting the session");
  await endStarts(page);
  await expect(says(page)).toContainText("Running");
});

test("a running command is stopped, says when it has gone quiet, and what is known once its computer is away", async ({ page }) => {
  await open(page, offering({ snapshot: { commands: [command("c9", "running", LOGIN)] } }));
  await tellEvent(page, { type: "commandOutput", command: "c9", delta: "Your browser has been opened to visit:\n\n    https://accounts.example/o/oauth2/auth?response_type=code\n" } as IntegratedEventBody);
  await expect(says(page)).toHaveText(/^\s*Running\s*Stop\s*$/);
  await page.clock.runFor(66_000);
  await expect(says(page)).toContainText("Running, nothing new for 1 min");
  await expect(says(page)).toContainText("If it waits for somebody, that is on studio.");
  await shoot(page, "quiet");
  await tellEvent(page, { type: "commandOutput", command: "c9", delta: "Signed in\n" } as IntegratedEventBody);
  await expect(says(page)).toHaveText(/^\s*Running\s*Stop\s*$/);
  await look(page, LOGIN);
  await expect(page.getByTestId("command-note")).toHaveText("This is already running.");
  await page.keyboard.press("Escape");
  // Before the page says that it is away as well.
  await setSessions(page, gone());
  await expect(page.getByTestId("stop-command")).toHaveCount(0);
  await expect(says(page)).toHaveText("Running");
  await lose(page);
  await expect(says(page)).toHaveText("Was running when studio went away");
  await expect(page.getByTestId("stop-command")).toHaveCount(0);
  await shoot(page, "was-running");
  await setSessions(page, offeringList());
  await rested(page);
  await page.getByTestId("stop-command").click();
  await expect(page.getByTestId("command-end")).toHaveText("Stopped");
  expect((await calls(page, "integrated_stop_command")).map(({ params }) => [params.run, params.command])).toEqual([["run-2", "c9"]]);
});

test("a command that waits is taken back", async ({ page }) => {
  await open(page, offering({ snapshot: { turn: true, state: "working", commands: [command("c9", "queued", DRY)] } }));
  await expect(says(page)).toContainText("Waiting for the agent to finish what it is doing");
  await rested(page);
  await page.getByTestId("take-back-command").click();
  await expect(row(page)).toHaveCount(0);
  expect((await calls(page, "integrated_withdraw")).map(({ params }) => params)).toEqual([{ message: "c9" }]);
});

test("the sheet stays through a lock, and is pressed again after", async ({ page }) => {
  await open(page);
  await look(page, CI);
  await tellGate(page, { state: "locked", ask: false });
  await expect(sheet(page)).toHaveCount(0);
  await tellGate(page, { state: "open", ask: false });
  await expect(page.getByTestId("command-whole")).toHaveText(CI);
  await expect(accept(page)).toBeDisabled();
  await rested(page);
  await expect(accept(page)).toBeEnabled();
});

test("the buttons stay in sight on a small screen, over the keyboard and with large text", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await open(page, offering({ answer: `This sends it out:\n\n\`\`\`\n! ${VERY}\n\`\`\``, commands: { offers: [offer(VERY)] }, snapshot: { settings: { model: "opus", mode: "plan", effort: "high" } } }));
  if (onIphone(page)) {
    await sizeText(page, 28);
    await expect.poll(() => page.evaluate(() => document.documentElement.style.getPropertyValue("--text-size"))).toBe("135%");
    await drawTextSize(page);
  } else await page.addStyleTag({ content: "html { font-size: 26px }" });
  await look(page, VERY);
  for (const keyboard of [0, 250]) {
    await moveInsets(page, { ...INSETS, keyboard });
    await page.clock.runFor(300);
    await expect.poll(async () => { const box = (await accept(page).boundingBox())!; return box.y + box.height; }).toBeLessThanOrEqual(568 - Math.max(16, keyboard));
    const top = (await sheet(page).boundingBox())!.y;
    expect(top).toBeGreaterThanOrEqual(0);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await shoot(page, `small-${keyboard}`);
  }
  await expect(accept(page)).toHaveText("Scroll to the end");
  // All of it can be reached, and then it runs.
  await sheet(page).evaluate((node) => {
    for (const part of node.querySelectorAll("pre, .body")) part.scrollTop = part.scrollHeight;
  });
  await expect(accept(page)).toHaveText("Run");
});

for (const theme of ["light", "dark"] as const) for (const look_ of ["modern", "terminal"]) test(`the marks and the sheet, ${look_} ${theme}`, async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 720 });
  await open(page, offering(), { appearance: { look: { look: look_, appearance: theme }, themes: [] } as never });
  await expect(marks(page)).toHaveCount(4);
  await rested(page);
  await shoot(page, `mark-${look_}-${theme}`);
  await look(page, DRY);
  await expect(accept(page)).toBeEnabled();
  const [ground, ink] = await accept(page).evaluate((node) => [getComputedStyle(node).backgroundColor, getComputedStyle(node).color]);
  expect(ground).not.toBe(ink);
  await shoot(page, `sheet-${look_}-${theme}`);
});

test("a turn that goes on from a run leaves its row where it stands", async ({ page }) => {
  await open(page);
  await run(page, DRY);
  const id = (await runs(page))[0].params.id as string;
  await tellEvent(page, command(id, "done", DRY, { exitCode: 0, output: "Dry run done.\n" }));
  await tellEvent(page, { type: "turnStarted", messages: [] });
  await tellEvent(page, text("b2", "The dry run is clean."));
  await tellEvent(page, end);
  await expect(page.getByTestId("conversation-card")).toContainText("The dry run is clean.");
  await expect(row(page)).toHaveCount(1);
  await expect(page.getByTestId("command-output")).toContainText("Dry run done.");
});

test("a command dropped after it waited is put away for good by Remove", async ({ page }) => {
  const id = await waiting(page, NOT_RUN("offer"));
  await tellEvent(page, command(id, "dropped", DRY, DROPPED));
  await tellEvent(page, end);
  await expect(says(page)).toContainText("Not run. The conversation went on while it waited.");
  await rested(page);
  await page.getByTestId("remove-command").click();
  await expect(row(page)).toHaveCount(0);
  // The computer tells of it once more, and the conversation is read again.
  await tellEvent(page, command(id, "dropped", DRY, DROPPED));
  await tellEvent(page, text("b2", "Something else."));
  await expect(page.getByTestId("conversation-card")).toContainText("Something else.");
  await expect(row(page)).toHaveCount(0);
  await setConversation(page, "rel", offering({ more: [command(id, "dropped", DRY, DROPPED), text("b3", "Read again.")] }));
  await tellAgain(page);
  await expect(page.getByTestId("conversation-card")).toContainText("Read again.");
  await expect(row(page)).toHaveCount(0);
  await expect.poll(async () => (await saved(page)).away).toEqual([id]);
});

test("a new run stands in place of the one that was dropped", async ({ page }) => {
  const id = await waiting(page, NOT_RUN("offer"));
  await tellEvent(page, command(id, "dropped", DRY, DROPPED));
  await tellEvent(page, end);
  await expect(says(page)).toContainText("Not run.");
  await setConversation(page, "rel", offering());
  await rested(page);
  await page.getByTestId("run-again").click();
  await expect(sheet(page)).toBeVisible();
  await rested(page);
  await accept(page).click();
  await expect(says(page)).toHaveText(/^\s*Running\s*Stop\s*$/);
  await expect(row(page)).toHaveCount(1);
});

test("a dropped command says nothing it does not know while the computer is asked why", async ({ page }) => {
  const id = await waiting(page, "lose");
  await tellEvent(page, command(id, "dropped", DRY, DROPPED));
  await tellEvent(page, end);
  await expect(says(page)).toHaveText("Asking studio…");
  await expect.poll(async () => { await page.clock.runFor(2100); return (await calls(page, "phone_command_state")).length; }).toBeGreaterThan(2);
  await expect(says(page)).toHaveText("Asking studio…");
  await setConversation(page, "rel", offering({ commands: { became: NOT_RUN("offer") } }));
  await expect(says(page)).toContainText("Not run. The conversation went on while it waited.");
});

test("a command taken back is gone, though the computer does not answer for it", async ({ page }) => {
  await waiting(page, "lose");
  await page.evaluate(() => {
    const seen: string[] = (window as unknown as { __SAID__: string[] }).__SAID__ = [];
    new MutationObserver(() => { for (const node of document.querySelectorAll("[data-testid=command-state]")) seen.push(node.textContent!.trim()); })
      .observe(document.body, { subtree: true, childList: true, characterData: true });
  });
  await page.getByTestId("take-back-command").click();
  await expect(row(page)).toHaveCount(0);
  await page.clock.runFor(5000);
  await expect(row(page)).toHaveCount(0);
  expect((await page.evaluate(() => (window as unknown as { __SAID__: string[] }).__SAID__)).filter((said) => /Sending|Not known/.test(said))).toEqual([]);
  await expect.poll(async () => (await saved(page)).runs).toEqual([]);
});

/** The conversation while the agent works, as the computer has it. */
const working = (commands: Partial<NonNullable<ReturnType<typeof offering>["commands"]>>) => offering({ snapshot: { turn: true, state: "working" }, commands });

test("a command that began before it could be taken back is kept, with Stop", async ({ page }) => {
  const id = await waiting(page, "lose");
  await setConversation(page, "rel", { ...working({ became: "lose" }), withdrawError: "The command runs already." });
  await page.getByTestId("take-back-command").click();
  await expect(page.getByRole("alert")).toHaveText("The command runs already.");
  await expect(says(page)).toContainText("Waiting for the agent");
  await tellEvent(page, command(id, "running", DRY));
  await expect(says(page)).toHaveText(/^\s*Running\s*Stop\s*$/);
  await page.clock.runFor(1000);
  expect((await saved(page)).runs.map((run: { id: string }) => run.id)).toEqual([id]);
});

test("a command taken back as the app locks is gone when it opens", async ({ page }) => {
  await waiting(page, "lose");
  await setConversation(page, "rel", { ...working({ became: "lose" }), lockAfter: "integrated_withdraw" });
  await page.getByTestId("take-back-command").click();
  await expect.poll(async () => (await calls(page, "integrated_withdraw")).length).toBe(1);
  await expect(page.getByTestId("conversation")).toHaveCount(0);
  await tellGate(page, { state: "open", ask: false });
  await expect(page.getByTestId("conversation-card")).toContainText("The build passes.");
  await expect.poll(async () => { await page.clock.runFor(400); return (await saved(page)).runs; }).toEqual([]);
  await expect(row(page)).toHaveCount(0);
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("the row stays away while its command is being taken back", async ({ page }) => {
  await waiting(page, "lose");
  await setConversation(page, "rel", working({ became: "lose", holdWithdraw: true }));
  await page.getByTestId("take-back-command").click();
  await expect(row(page)).toHaveCount(0);
  await tellEvent(page, text("b2", "Something else."));
  await expect(page.getByTestId("conversation-card")).toContainText("Something else.");
  await expect(row(page)).toHaveCount(0);
  await endStarts(page);
  await expect.poll(async () => { await page.clock.runFor(400); return (await saved(page)).runs; }).toEqual([]);
  await expect(row(page)).toHaveCount(0);
});

test("a command that waited and did not run is not said to wait once the conversation is read again", async ({ page }) => {
  await waiting(page, "lose");
  await lose(page);
  await setConversation(page, "rel", offering({ commands: { became: NOT_RUN("restart") } }));
  await setSessions(page, offeringList());
  await tellAgain(page);
  await expect(says(page)).toContainText("Not run. Chord restarted on studio.");
  await rested(page);
  await page.getByTestId("run-again").click();
  await expect(page.getByTestId("command-whole")).toHaveText(DRY);
  await rested(page);
  await expect(accept(page)).toBeEnabled();
  await expect(page.getByTestId("command-note")).toHaveCount(0);
});

test("a command the computer runs, and the conversation has not told of, is said to have got there", async ({ page }) => {
  await open(page, offering({ commands: { reply: { state: "running", reason: null }, became: { state: "running", reason: null } } }));
  await run(page, DRY);
  await expect(says(page)).toHaveText("studio got this");
  const { params: { id } } = (await runs(page))[0];
  await tellEvent(page, command(id as string, "running", DRY));
  await expect(says(page)).toHaveText(/^\s*Running\s*Stop\s*$/);
});

test("a command taken back elsewhere is asked for until the computer answers", async ({ page }) => {
  const id = await waiting(page, "lose");
  await tellEvent(page, command(id, "withdrawn", DRY));
  await expect(says(page)).toHaveText("Asking studio…");
  await expect.poll(async () => { await page.clock.runFor(2100); return (await calls(page, "phone_command_state")).length; }).toBeGreaterThan(2);
  await expect(says(page)).toHaveText("Asking studio…");
  await setConversation(page, "rel", offering({ commands: { became: NOT_RUN("withdrawn") } }));
  await expect(row(page)).toHaveCount(0);
});

test("a run the computer had is never said to be sent again when the app opens", async ({ page }) => {
  const had = { offer: "o", block: "b1", command: DRY, folder: FOLDER, id: "11111111-1111-4111-8111-111111111111", at: NOW - 60_000, phase: "taken" };
  const outgoing = JSON.stringify({ version: 1, start: {}, boxes: [{ machine: offeringList().machines[0].device, token: "rel", text: "", images: [], unsent: [], doubts: [], missingImages: false, commands: { runs: [had], offers: null } }] });
  await open(page, offering({ commands: { became: "lose" } }), { outgoing });
  await expect(says(page)).toHaveText("Asking studio…");
  await expect.poll(async () => { await page.clock.runFor(2100); return (await calls(page, "phone_command_state")).length; }).toBeGreaterThan(2);
  await expect(says(page)).toHaveText("Asking studio…");
  await lose(page);
  await expect(says(page)).toHaveText(/^\s*studio got this\s*Asks studio when it is back\s*$/);
  await setConversation(page, "rel", offering({ commands: { became: { state: "running", reason: null } } }));
  await setSessions(page, offeringList());
  await expect(says(page)).toHaveText("studio got this");
  await lose(page);
  await setConversation(page, "rel", offering({ commands: { became: { state: "ended", reason: null } } }));
  await setSessions(page, offeringList());
  await expect(row(page)).toHaveCount(0);
  expect(await runs(page)).toEqual([]);
});

for (const [name, list] of [
  ["its session was removed", { ...offeringList({ removed: ["rel"] }), sessions: [] }],
  ["its computer left the account", { ...offeringList(), machines: [], sessions: [] }],
] as [string, SessionsList][]) test(`nothing offered stays on the phone once ${name}, and all of it while the computer is away`, async ({ page }) => {
  await open(page);
  await expect(marks(page)).toHaveCount(4);
  await rested(page);
  await page.goBack();
  await expect(page.getByTestId("session-row").first()).toBeVisible();
  await setSessions(page, gone());
  await page.clock.runFor(8000);
  await expect.poll(async () => (await saved(page))?.offers?.offers.length).toBe(4);
  await setSessions(page, list);
  await expect.poll(async () => { await page.clock.runFor(400); return saved(page); }).toBeNull();
  expect((await heard(page)).outgoing).not.toContain(CI);
  expect((await heard(page)).outgoing).not.toContain(FOLDER);
});

test("a computer that stops taking commands has its offers forgotten", async ({ page }) => {
  await open(page);
  await expect(marks(page)).toHaveCount(4);
  await expect.poll(async () => { await page.clock.runFor(400); return (await saved(page))?.offers?.offers.length; }).toBe(4);
  await setSessions(page, offeringList({ phoneCommands: undefined }));
  await expect(marks(page)).toHaveCount(0);
  await expect.poll(async () => { await page.clock.runFor(400); return saved(page); }).toBeNull();
  // Away, it shows none of what it offered before.
  await lose(page);
  await expect(marks(page)).toHaveCount(0);
});

test("after a lost connection Run waits for the offers, and then half a second more", async ({ page }) => {
  await open(page);
  await look(page, CI);
  await expect(accept(page)).toBeEnabled();
  await lose(page);
  await expect(page.getByTestId("command-off")).toHaveText("studio is away. Run it when it is back.");
  const read = (await calls(page, "phone_command_offers")).length;
  await setConversation(page, "rel", offering({ commands: { holdOffers: true } }));
  await setSessions(page, offeringList());
  await tellAgain(page);
  await expect.poll(async () => { await page.clock.runFor(300); return (await calls(page, "phone_command_offers")).length; }).toBeGreaterThan(read);
  await rested(page);
  await expect(page.getByTestId("command-off")).toHaveText("Asking studio…");
  await expect(accept(page)).toBeDisabled();
  await freeze(page);
  await setConversation(page, "rel", offering());
  await endStarts(page);
  await expect(page.getByTestId("command-off")).toHaveCount(0);
  await expect(accept(page)).toBeDisabled();
  await page.clock.runFor(600);
  await expect(accept(page)).toBeEnabled();
});

for (const state of ["running", "waiting"] as const) test(`a note that the command is ${state} comes with a pause before Run`, async ({ page }) => {
  await open(page, offering({ snapshot: { turn: true, state: "working" } }));
  await look(page, DRY);
  await expect(accept(page)).toBeEnabled();
  await freeze(page);
  await tellEvent(page, command("other", state === "running" ? "running" : "queued", DRY));
  await expect(page.getByTestId("command-note")).toHaveText(`This is already ${state}.`);
  await expect(accept(page)).toBeDisabled();
  await page.clock.runFor(600);
  await expect(accept(page)).toBeEnabled();
});
