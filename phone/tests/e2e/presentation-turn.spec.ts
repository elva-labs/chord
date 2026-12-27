import { tool } from "../../src/demo/sample";
import { expect, test, type Page } from "@playwright/test";
import { images, journal, pictures, turn } from "../presentationTurn";
import { machine, session, STUDIO, NOW } from "../lists";
import { endStarts, heard, installFakePhone, setConversation, tellAgain, tellEvent } from "./fake";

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
