import { tool } from "../../src/demo/sample";
import { expect, test, type Page } from "@playwright/test";
import { images, journal, pictures, turn } from "../presentationTurn";
import { machine, session, STUDIO, NOW } from "../lists";
import { endStarts, heard, installFakePhone, setConversation, tellAgain, tellEvent, tellGate } from "./fake";

const presented = Object.fromEntries(journal.map(({ id, caption }) => [id + "/0", {
  mime: "text/markdown", digest: id, changed: false, data: Buffer.from("# " + caption + "\n\nHarbour guide").toString("base64"),
}]));

function sessions(online = true) {
  return { inAccount: true, relay: { state: "connected" as const },
    machines: [machine(STUDIO, "Studio", { phonePresentations: online, follows: online ? "held" : "away", state: online ? "online" : "asleep" })],
    sessions: [session("guide", "Harbour guide", { held: online })] };
}

async function check(page: Page, closing: string) {
  const cards = page.getByTestId("presentation-card");
  const folds = page.getByTestId("work-line");
  const answer = page.getByTestId("agent-text");
  await expect(answer).toHaveText(closing);
  await expect(cards).toHaveCount(2);
  await expect(folds).toHaveCount(2);
  await expect(page.getByTestId("work-steps")).toHaveCount(0);
  for (const [i, row] of journal.entries()) {
    await expect(cards.nth(i)).toContainText(row.caption!);
    await expect(cards.nth(i)).toBeInViewport();
  }
  const positions = await Promise.all([folds.first(), cards.first(), folds.last(), cards.last(), answer]
    .map(node => node.evaluate(el => el.getBoundingClientRect().top)));
  expect(positions.every((y, i) => !i || y > positions[i - 1])).toBe(true);
}

const folder = process.env.CHORD_PHONE_SHOTS;
for (const look of folder ? ["modern", "terminal"] : ["modern"])
  for (const appearance of folder ? ["light", "dark"] : ["light"]) {
    test(`cards stay between closed work lines and the reply live and on reread ${look} ${appearance}`, async ({ page }, info) => {
      await installFakePhone(page, { sessions: sessions(), appearance: { look: { look, appearance }, themes: [] },
        conversations: { guide: { snapshot: null, journal, presented, history: { cut: false, items: [] } } } });
      await page.goto("/");
      await page.getByTestId("session-row").first().click();
      await expect(page.getByTestId("thread")).toBeVisible();
      for (const event of turn(true)) await tellEvent(page, event);
      await check(page, "Both files are ready.");
      if (folder && info.project.name === "phone")
        await page.screenshot({ scale: "css", path: `${folder}/${look}-${appearance}.png` });
      await setConversation(page, "guide", { snapshot: null, journal, presented, history: {
        cut: false, items: turn(false).map(event => ({ at: NOW, event })), earlierPresentations: true, presentations: journal.slice(1),
      } });
      await tellAgain(page);
      await check(page, "Saved reply.");
    });
  }

test("a cold offline start draws cards from saved live events", async ({ page }) => {
  await installFakePhone(page, { sessions: sessions(false), histories: { [STUDIO + "/guide"]: {
    cut: false, items: [], live: turn(true).map(event => ({ at: NOW, event })), presentations: journal,
  } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await check(page, "Both files are ready.");
});

test("one presentation followed by the final answer while history is loading", async ({ page }) => {
  await installFakePhone(page, { sessions: sessions(), conversations: { guide: {
    snapshot: null, holdSnapshot: true, journal: journal.slice(0, 1), presented,
    history: { cut: false, items: [], presentations: [] },
  } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await expect.poll(async () => (await heard(page)).calls.some(c => c.method === "integrated_history")).toBe(true);
  for (const event of turn(false)) {
    if ("call" in event && (event.call === "work1" || event.call === "1")) continue;
    await tellEvent(page, event);
  }
  await endStarts(page);
  const card = page.getByTestId("presentation-card");
  await expect(card).toBeInViewport();
  await expect(card).toContainText("Ferry times");
  await expect(page.getByTestId("work-line")).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByTestId("agent-text")).toHaveText("Saved reply.");
});

test("a subagent's card stays outside closed work with a stale list and a changed transcript", async ({ page }) => {
  const list = sessions();
  list.machines[0].phonePresentations = false;
  const data = { snapshot: null, journal: [images] };
  await installFakePhone(page, { sessions: list, conversations: { guide: {
    ...data, history: { cut: false, items: [], presentations: [] },
  } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("thread")).toBeVisible();
  for (const { event } of pictures("nested")) await tellEvent(page, event);
  const card = page.getByTestId("presentation-card");
  await expect(card).toContainText("3 images");
  await expect(card).toBeInViewport();
  await expect(page.getByTestId("work-line")).toHaveAttribute("aria-expanded", "false");
  for (const shape of ["changed", "absent", "direct"] as const) {
    const items = pictures(shape);
    for (const { event } of items) if (event.type === "text" && event.block === "last") event.text = shape;
    await setConversation(page, "guide", { ...data, history: { cut: false, items, presentations: [images] } });
    await tellAgain(page);
    const words = page.getByTestId("agent-text");
    await expect(words.last()).toHaveText(shape);
    await expect(card).toHaveCount(1);
    await expect(card).toBeInViewport();
    const [before, at, after] = await Promise.all([words.first(), card, words.last()].map(node =>
      node.evaluate(el => el.getBoundingClientRect().top)));
    expect(before).toBeLessThan(at);
    expect(at).toBeLessThan(after);
  }
});

test("cold start places a previous conversation's card before the first loaded turn", async ({ page }) => {
  const items = pictures("absent").map(item => ({ ...item, at: item.at + 100 }));
  await installFakePhone(page, { sessions: sessions(false), histories: { [STUDIO + "/guide"]: {
    cut: true, items, presentations: [images], media: [images],
  } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  const card = page.getByTestId("presentation-card");
  await expect(card).toBeInViewport();
  await expect(card).toContainText("3 images");
  expect(await card.evaluate(el => el.getBoundingClientRect().bottom)).toBeLessThanOrEqual(
    await page.getByTestId("agent-text").first().evaluate(el => el.getBoundingClientRect().top));
});

test("a journal row splits closed work at its recorded time on a cold start", async ({ page }) => {
  const events = pictures("absent");
  const items = [events[0], ...tool("before", "ls").map(event => ({ at: NOW - 1, event })),
    ...tool("after", "pwd").map(event => ({ at: NOW + 1, event })), events.at(-1)!];
  await installFakePhone(page, { sessions: sessions(false), histories: { [STUDIO + "/guide"]: {
    cut: false, items, presentations: [images],
  } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  const folds = page.getByTestId("work-line");
  const card = page.getByTestId("presentation-card");
  await expect(folds).toHaveCount(2);
  await expect(page.getByTestId("work-steps")).toHaveCount(0);
  await expect(card).toBeInViewport();
  const [before, at, after] = await Promise.all([folds.first(), card, folds.last()].map(node =>
    node.evaluate(el => el.getBoundingClientRect().top)));
  expect(before).toBeLessThan(at);
  expect(at).toBeLessThan(after);
});

test("a cold journal alone draws a single card without a transcript", async ({ page }) => {
  await installFakePhone(page, { sessions: sessions(false), histories: { [STUDIO + "/guide"]: {
    cut: false, items: [], presentations: [images],
  } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  const card = page.getByTestId("thread").getByTestId("presentation-card");
  await expect(card).toBeInViewport();
  await expect(card).toContainText("3 images");
});

test("the computer can place a card before the step arrives and identify it after a reread", async ({ page }) => {
  const row = { ...images, call: "pictures-call" };
  const data = { snapshot: null, presentationEvents: true };
  await installFakePhone(page, { sessions: sessions(), conversations: { guide: {
    ...data, history: { cut: false, items: [], presentations: [] },
  } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("thread")).toBeVisible();
  const card = page.getByTestId("presentation-card");
  for (let i = 0; i < 2; i++) {
    await page.evaluate(presentation => (window as unknown as {
      __TELL_ITEM__: (item: { presentation: typeof row }) => void
    }).__TELL_ITEM__({ presentation }), row);
    await expect(card).toBeInViewport();
  }
  for (const { event } of pictures("changed")) await tellEvent(page, event);
  await expect(page.getByTestId("agent-text").last()).toHaveText("Pictures ready.");
  await expect(card).toHaveCount(1);
  await expect(page.getByTestId("work-line")).toHaveCount(0);
  await setConversation(page, "guide", { ...data, history: {
    cut: false, items: pictures("nested"), presentations: [row],
  } });
  await tellAgain(page);
  await expect(page.getByTestId("work-line")).toHaveAttribute("aria-expanded", "false");
  await expect(card).toBeInViewport();
});

test("a cold phone uses the saved call id even when the arguments changed", async ({ page }) => {
  const row = { ...images, call: "pictures-call" };
  await installFakePhone(page, { sessions: sessions(false), histories: { [STUDIO + "/guide"]: {
    cut: false, items: pictures("changed"), presentations: [row], media: [row],
  } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("presentation-card")).toBeInViewport();
  await expect(page.getByTestId("work-line")).toHaveCount(0);
});

for (const shape of ["direct", "absent"] as const) {
  test(`an unpaired live card stays inside the running answer despite clock skew, ${shape}`, async ({ page }) => {
    await installFakePhone(page, { sessions: sessions(), conversations: { guide: {
      snapshot: null, presentationEvents: true, history: { items: [], cut: false, presentations: [] },
    } } });
    await page.goto("/");
    await page.getByTestId("session-row").first().click();
    await expect(page.getByTestId("thread")).toBeVisible();
    await tellGate(page, { state: "locked", ask: false });
    await tellEvent(page, { type: "message", message: "ask", text: "Show pictures", state: "sent", images: [], error: null });
    await tellEvent(page, { type: "turnStarted", messages: ["ask"] });
    const steps = pictures(shape).slice(1);
    await tellEvent(page, steps.shift()!.event);
    const row = { ...images, call: null, at: Date.now() - 300000 };
    await page.evaluate(presentation => (window as unknown as {
      __TELL_ITEM__: (item: { presentation: typeof row }) => void
    }).__TELL_ITEM__({ presentation }), row);
    await tellGate(page, { state: "open", ask: false });
    const card = page.getByTestId("agent-run").getByTestId("presentation-card");
    await expect(card).toBeInViewport();
    const before = (await card.boundingBox())!;
    expect(before.y).toBeGreaterThan((await page.getByTestId("user-message").boundingBox())!.y);
    expect(before.y).toBeLessThan((await page.getByTestId("now").boundingBox())!.y);
    for (const { event } of steps) await tellEvent(page, event);
    await expect(page.getByTestId("agent-text").last()).toHaveText("Pictures ready.");
    await expect(page.getByTestId("presentation-card")).toHaveCount(1);
    await expect(page.getByTestId("work-line")).toHaveCount(0);
    expect((await card.boundingBox())!.x).toBeCloseTo(before.x);
  });
}

function pagedConversation() {
  const whole: import("../../src/historyParts").ReadHistory = { items: [], cut: false };
  for (let i = 0; i < 12; i++) {
    const at = NOW + i * 100;
    whole.items.push(
      { at, event: { type: "message", message: "q" + i, text: "Question " + i + ": What comes next?", images: [], state: "sent", error: null } },
      { at: at + 1, event: { type: "turnStarted", messages: ["q" + i] } },
      { at: at + 2, event: { type: "text", block: "a" + i, text: "Answer " + i + ": " + "The next few lines explain the rest of the plan. Follow the marked trail to the harbour. ".repeat(3), parent: null, done: true } },
      { at: at + 3, event: pictures("absent").at(-1)!.event },
    );
  }
  return whole;
}

test("presentation cards appear with their part and keep the first visible message in place", async ({ page }) => {
  const whole = pagedConversation();
  whole.presentations = [0, 4, 6].map(i => ({
    id: String(i), call: null, at: whole.items[i * 4].at + (i ? 0 : -20), caption: "Chart " + i,
    files: [{ index: 0, name: "chart.md", size: 2, kind: "document" as const }],
  }));
  await installFakePhone(page, { sessions: sessions(), conversations: { guide: { history: whole, snapshot: null, partItems: 16 } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  const thread = page.getByTestId("thread");
  const cards = page.getByTestId("presentation-card");
  await expect(page.getByText("Answer 11:", { exact: false })).toBeVisible();
  await expect(cards).toHaveCount(0);
  for (const [question, count] of [[8, 2], [4, 3]]) {
    const anchor = page.getByTestId("user-message").filter({ hasText: "Question " + question + ":" });
    const y = await thread.evaluate((el, node) => {
      el.scrollTop = 100;
      return node!.getBoundingClientRect().y;
    }, await anchor.elementHandle());
    await expect(cards).toHaveCount(count);
    await expect.poll(async () => Math.abs((await anchor.boundingBox())!.y - y)).toBeLessThan(3);
  }
});

async function beginPictures(page: Page) {
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await expect(page.getByTestId("thread")).toBeVisible();
  await tellEvent(page, { type: "message", message: "ask", text: "Show pictures", state: "sent", images: [], error: null });
  await tellEvent(page, { type: "turnStarted", messages: ["ask"] });
  await tellEvent(page, pictures("absent")[1].event);
}

for (const minutes of [-5, 5]) {
  test(`paging back keeps the last live card in its answer with ${minutes} minutes of skew`, async ({ page }) => {
    const data = { history: pagedConversation(), snapshot: null, presentationEvents: true, partItems: 16 };
    await installFakePhone(page, { sessions: sessions(), conversations: { guide: data } });
    await beginPictures(page);
    const row = { ...images, call: null, at: Date.now() + minutes * 60000 };
    await page.evaluate(presentation => (window as unknown as {
      __TELL_ITEM__: (item: { presentation: typeof row }) => void
    }).__TELL_ITEM__({ presentation }), row);
    const answer = page.getByTestId("agent-run").filter({ hasText: "Preparing pictures." });
    const card = answer.getByTestId("presentation-card");
    await expect(card).toBeInViewport();
    const x = (await card.boundingBox())!.x;
    await tellEvent(page, pictures("absent").at(-1)!.event);
    await expect(answer.getByTestId("now")).toHaveCount(0);
    await expect(card).toBeVisible();
    expect((await card.boundingBox())!.x).toBeCloseTo(x);
    data.history.presentations = [row];
    await setConversation(page, "guide", data);
    await page.getByTestId("thread").evaluate(el => { el.scrollTop = 100; });
    await expect(page.getByText("Question 4:", { exact: false })).toBeVisible();
    await expect(card).toBeVisible();
    await expect(page.getByTestId("presentation-card")).toHaveCount(1);
  });
}

test("a missed subagent card follows its replayed answer without a conversation reread", async ({ page }) => {
  const data = { snapshot: null, presentationEvents: true, history: { items: [], cut: false, presentations: [] } };
  await installFakePhone(page, { sessions: sessions(), conversations: { guide: data } });
  await beginPictures(page);
  for (const { event } of pictures("nested").slice(2)) await tellEvent(page, event);
  const row = { ...images, call: "pictures-call", at: Date.now() - 300000 };
  await setConversation(page, "guide", { ...data, journal: [row] });
  await page.evaluate(() => (window as unknown as {
    __TELL_ITEM__: (item: { again: "journal" }) => void
  }).__TELL_ITEM__({ again: "journal" }));
  const card = page.getByTestId("presentation-card");
  await expect(card).toBeInViewport();
  const reply = page.getByTestId("agent-text").last();
  await expect(reply).toHaveText("Pictures ready.");
  expect((await card.boundingBox())!.y).toBeGreaterThan((await reply.boundingBox())!.y);
  expect((await heard(page)).calls.filter(c => c.method === "integrated_history")).toHaveLength(1);
});
