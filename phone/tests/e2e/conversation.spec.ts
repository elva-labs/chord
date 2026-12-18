import { expect, test, type Page } from "@playwright/test";
import type { SessionsList } from "../../src/phone";
import { ASKS_TO_RUN, relayDone, relayHistory, relaySnapshot } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { heard, installFakePhone, moveInsets, setSessions, tellEvent, tellGate, type FakeConversation } from "./fake";

/** Where the screenshots go when CHORD_PHONE_SHOTS names a folder. */
async function shoot(page: Page, name: string) {
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (folder) await page.screenshot({ path: `${folder}/${name}.png` });
}

const RELAY = "relay";

function list(over: Partial<Parameters<typeof session>[2]> = {}, machineOver: Parameters<typeof machine>[2] = {}): SessionsList {
  return {
    inAccount: true,
    relay: { state: "connected" },
    machines: [machine(STUDIO, "studio", machineOver)],
    sessions: [
      session(RELAY, "Bound the relay's frame queue", {
        projectName: "chord",
        harness: "claude",
        running: true,
        lastTurn: NOW - 72_000,
        ...over,
      }),
    ],
  };
}

async function openConversation(
  page: Page,
  conversation: FakeConversation,
  options: { scheme?: "light" | "dark"; sessions?: SessionsList } = {},
) {
  await page.emulateMedia({ colorScheme: options.scheme ?? "light" });
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { sessions: options.sessions ?? list(), conversations: { [RELAY]: conversation } });
  await page.goto("/");
  await page.locator(`[data-testid="session-row"][data-token="${RELAY}"]`).click();
  await expect(page.getByTestId("conversation")).toBeVisible();
}

for (const scheme of ["light", "dark"] as const) {
  test(`a running conversation is drawn as the mockup draws it, ${scheme}`, async ({ page }) => {
    await openConversation(page, { snapshot: relaySnapshot(), history: relayHistory() }, { scheme });
    await expect(page.getByTestId("conversation-title")).toHaveText("Bound the relay's frame queue");
    await expect(page.locator(".top small")).toHaveText("chord · studio · Claude Code");
    await expect(page.getByText("Doing the host side now")).toBeVisible();
    await expect(page.getByTestId("model-pill")).toHaveText("Opus");
    await expect(page.getByTestId("effort-pill")).toHaveText("High");
    await expect(page.getByTestId("context")).toHaveText("38%");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(412);
    await shoot(page, `conversation-following-${scheme}`);
  });
}

const box = async (page: Page, testid: string) => (await page.getByTestId(testid).boundingBox())!;

const sent = async (page: Page) => (await heard(page)).calls.filter((call) => call.method === "integrated_send");

for (const scheme of ["light", "dark"] as const) {
  test(`a finished turn sends again from the round button, ${scheme}`, async ({ page }) => {
    await openConversation(page, { snapshot: relaySnapshot(false), history: relayDone() }, { scheme });
    await expect(page.getByText("Both sides are capped")).toBeVisible();
    await expect(page.getByTestId("send")).toBeDisabled();
    await page.getByTestId("composer-field").fill("Now open a PR for it");
    await expect(page.getByTestId("send")).toBeEnabled();
    await shoot(page, `conversation-done-${scheme}`);
    await page.getByTestId("send").click();
    await expect(page.getByTestId("composer-field")).toHaveValue("");
    expect((await sent(page)).map((call) => call.params.text)).toEqual(["Now open a PR for it"]);
    await expect(page.getByText("Now open a PR for it")).toBeVisible();
  });
}

test("a message written while a turn runs waits under the thread, goes now, or comes back", async ({ page }) => {
  await openConversation(page, { snapshot: relaySnapshot(), history: relayHistory() });
  await page.getByTestId("composer-field").fill("Keep the cap configurable");
  await page.getByTestId("send").click();
  await expect(page.getByText("Keep the cap configurable")).toBeVisible();
  await expect(page.getByText("Waiting for the agent to finish what it is doing")).toBeVisible();
  await shoot(page, "conversation-queued-light");

  await page.getByTestId("send-now").click();
  await expect.poll(async () => (await heard(page)).calls.map((call) => call.method)).toContain("integrated_send_now");

  await page.getByTestId("take-back").click();
  await expect(page.getByTestId("composer-field")).toHaveValue("Keep the cap configurable");
  const withdrawn = (await heard(page)).calls.find((call) => call.method === "integrated_withdraw");
  expect(withdrawn?.params.message).toBe((await sent(page))[0].params.message);
});

test("the model and the effort are changed from their sheets", async ({ page }) => {
  await openConversation(page, { snapshot: relaySnapshot(), history: relayHistory() });
  await page.getByTestId("model-pill").click();
  const sheet = page.getByTestId("model-sheet");
  await expect(sheet.getByTestId("model-sheet-choice")).toHaveCount(3);
  await expect(sheet.locator('[aria-selected="true"]')).toContainText("Opus");
  await shoot(page, "conversation-model-light");
  await sheet.getByTestId("model-sheet-choice").filter({ hasText: "Sonnet" }).click();
  await expect(page.getByTestId("model-sheet")).toHaveCount(0);
  await expect(page.getByTestId("model-pill")).toHaveText("Sonnet");

  await page.getByTestId("effort-pill").click();
  await page.getByTestId("effort-sheet").locator('[data-value="low"]').click();
  await expect(page.getByTestId("effort-pill")).toHaveText("Low");
  const changes = (await heard(page)).calls.filter((call) => call.method === "integrated_configure").map((call) => call.params);
  expect(changes).toEqual([{ model: "sonnet" }, { effort: "low" }]);
});

test("an image picked with the paperclip is scaled down before it is sent", async ({ page }) => {
  await openConversation(page, { snapshot: relaySnapshot(false), history: relayDone() });
  const png = await page.evaluate(async () => {
    const canvas = document.createElement("canvas");
    canvas.width = 3200;
    canvas.height = 2400;
    const drawing = canvas.getContext("2d")!;
    drawing.fillStyle = "#2a7";
    drawing.fillRect(0, 0, 3200, 2400);
    return canvas.toDataURL("image/png").replace(/^data:[^,]*,/, "");
  });
  await page.getByTestId("attach-input").setInputFiles({ name: "shot.png", mimeType: "image/png", buffer: Buffer.from(png, "base64") });
  await expect(page.getByTestId("composer-images").locator("img")).toHaveCount(1);
  await page.getByTestId("send").click();
  const [call] = await sent(page);
  const images = call.params.images as { mediaType: string; data: string }[];
  expect(images).toHaveLength(1);
  const size = await page.evaluate(async (image) => {
    const bytes = Uint8Array.from(atob(image.data), (c) => c.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: image.mediaType }));
    return { width: bitmap.width, height: bitmap.height };
  }, images[0]);
  expect(size).toEqual({ width: 1568, height: 1176 });
});

test("a session with no process starts again when written to, once", async ({ page }) => {
  await openConversation(page, { snapshot: null, history: relayDone() }, { sessions: list({ running: false, live: false }) });
  await expect(page.getByTestId("model-pill")).toBeDisabled();
  await page.getByTestId("composer-field").fill("Now open a PR for it");
  await page.getByTestId("send").click();
  await expect(page.getByText("Now open a PR for it")).toBeVisible();
  const methods = (await heard(page)).calls.map((call) => call.method);
  expect(methods.filter((method) => method === "sessions_held_resume")).toHaveLength(1);
  expect(methods.filter((method) => method === "integrated_send")).toHaveLength(2);
});

test("a machine that is away says the conversation opens when it is back", async ({ page }) => {
  await openConversation(page, { snapshot: relaySnapshot(), history: relayHistory() }, {
    sessions: list({ held: false, live: false }, { state: "asleep", follows: "synced" }),
  });
  await expect(page.getByTestId("conversation-away")).toHaveText("Opens when studio is back.");
  expect((await heard(page)).followed).toBeNull();
  await shoot(page, "conversation-away-light");

  await setSessions(page, list());
  await expect(page.getByText("Doing the host side now")).toBeVisible();
});

test("a terminal session is read on the desktop", async ({ page }) => {
  await openConversation(page, { snapshot: null, history: null }, { sessions: list({ terminal: true, title: "claude" }) });
  await expect(page.getByTestId("conversation-terminal")).toHaveText("Runs in a terminal on studio. Read it on the desktop.");
  expect((await heard(page)).calls).toEqual([]);
});

test("a permission the turn waits on stands in the composer's place", async ({ page }) => {
  await openConversation(page, { snapshot: { ...relaySnapshot(), state: "asking", requests: [ASKS_TO_RUN] }, history: relayHistory() });
  const ask = page.getByTestId("conversation-ask");
  await expect(ask).toContainText("cargo test -p chord-core relay::");
  await expect(page.getByTestId("composer")).toHaveCount(0);
  await shoot(page, "conversation-asks-light");
});

test("what only a window on the machine can settle is answered there", async ({ page }) => {
  await openConversation(page, {
    snapshot: { ...relaySnapshot(), state: "asking", requests: [{ ...ASKS_TO_RUN, tool: "linear", page: "https://linear.app/auth" }] },
    history: relayHistory(),
  });
  await expect(page.getByTestId("answer-there")).toContainText("Answer on studio.");
  await shoot(page, "conversation-answer-there-light");
});

test("the composer rides over the keyboard", async ({ page }) => {
  await openConversation(page, { snapshot: relaySnapshot(false), history: relayDone() });
  const down = await box(page, "composer");
  await moveInsets(page, { top: 24, right: 0, bottom: 48, left: 0, keyboard: 320 });
  await expect.poll(async () => (await box(page, "composer")).y).toBeLessThan(down.y - 250);
  const up = await box(page, "composer");
  expect(up.y + up.height).toBeLessThanOrEqual(915 - 320);
});

test("what came while the app was locked is there once it opens, nothing doubled", async ({ page }) => {
  await openConversation(page, { snapshot: relaySnapshot(), history: relayHistory() });
  await tellGate(page, { state: "locked", ask: false });
  await tellEvent(page, { type: "text", block: "b9", parent: null, text: "Told while locked.", done: true });
  await tellGate(page, { state: "open", ask: false });
  await expect(page.getByText("Told while locked.")).toHaveCount(1);
  await expect(page.getByText("Doing the host side now")).toHaveCount(1);
  expect((await heard(page)).calls.filter((call) => call.method === "integrated_history")).toHaveLength(1);
});

test("a session read here is marked read on its machine", async ({ page }) => {
  await openConversation(page, { snapshot: relaySnapshot(), history: relayHistory() }, { sessions: list({ unread: true }) });
  await expect.poll(async () => (await heard(page)).calls.filter((call) => call.method === "sessions_held_read")).toHaveLength(1);
});

test("back lets the conversation go", async ({ page }) => {
  await openConversation(page, { snapshot: relaySnapshot(), history: relayHistory() });
  await expect.poll(async () => (await heard(page)).followed).toBe(`${STUDIO}/${RELAY}`);
  await page.getByTestId("back").click();
  await expect(page.getByTestId("sessions")).toBeVisible();
  await expect.poll(async () => (await heard(page)).followed).toBeNull();
});
