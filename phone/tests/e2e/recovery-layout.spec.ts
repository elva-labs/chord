import { expect, test } from "@playwright/test";
import { relayDone, relaySnapshot } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { heard, installFakePhone, setSessions } from "./fake";
import type { SessionsList } from "../../src/phone";

const list = (away = false): SessionsList => ({ inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio", away ? { state: "asleep", follows: "synced" } : {})], sessions: [session("relay", "Bound the relay's frame queue", { projectName: "chord", harness: "claude-code", running: true, lastTurn: NOW - 72000, ...(away ? { held: false, live: false } : {}) })] });

for (const scheme of ["light", "dark"] as const) {
  for (const state of ["away", "reading", "failed", "lost", "gone", "waiting-away", "waiting-two"] as const) {
    test(`recovery geometry ${state}, ${scheme}`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme });
      await page.clock.install({ time: NOW });
      await installFakePhone(page, { sessions: list(state === "away" || state === "waiting-away"), conversations: { relay: { snapshot: relaySnapshot(false), history: relayDone() } } });
      await page.addInitScript((state) => {
        const phone = window.__CHORD_PHONE__!;
        const call = phone.conversationCall;
        phone.conversationCall = (...args) => {
          if (state === "reading" && args[2] === "integrated_history") return new Promise(() => {});
          if (state === "failed" && args[2] === "integrated_history") return Promise.reject({ message: "The history file could not be read." });
          return call(...args);
        };
      }, state);
      await page.goto("/");
      await page.locator('[data-testid="session-row"][data-token="relay"]').click();
      await expect(page.getByTestId("composer-field")).toBeVisible();
      if (["lost", "gone", "waiting-two"].includes(state)) await expect(page.getByText("Both sides are capped")).toBeVisible();
      if (state === "lost" || state === "waiting-two") await setSessions(page, list(true));
      if (state === "gone") {
        await setSessions(page, { ...list(), sessions: [] });
        await page.clock.runFor(5000);
        await expect(page.getByTestId("conversation-gone")).toBeVisible();
        await expect(page.getByTestId("conversation-stalled")).toHaveCount(0);
      }
      if (state.startsWith("waiting")) {
        const count = state === "waiting-two" ? 2 : 1;
        for (const words of ["Then open a PR for it", "And tell me when CI is green"].slice(0, count)) {
          await page.getByTestId("composer-field").fill(words); await page.getByTestId("send").click();
        }
        await expect(page.getByTestId("message-waiting")).toHaveCount(count);
        await expect(page.getByTestId("take-back")).toHaveCount(count);
        for (const line of await page.getByTestId("message-waiting").all()) await expect(line).toContainText("Goes when studio is back");
        await expect(page.getByTestId("conversation-reading")).toHaveCount(0);
      }
      if (["away", "reading", "failed"].includes(state)) {
        const label = page.getByTestId(state === "failed" ? "conversation-failed" : "conversation-reading");
        await expect(label).toBeVisible();
        await expect(page.getByTestId("conversation-catching-up")).toHaveCount(0);
        await expect(page.getByTestId("conversation-stalled")).toHaveCount(0);
        await expect.poll(async () => {
          const box = await label.boundingBox(); const area = await page.locator(".status").boundingBox();
          return box && area ? Math.abs(box.y + box.height / 2 - (area.y + area.height / 2)) : 999;
        }).toBeLessThan(state === "failed" ? 40 : 2);
        if (state === "failed" || state === "away") {
          expect(await page.getByTestId("conversation-card").evaluate((card) => getComputedStyle(card).boxShadow.includes("inset"))).toBe(false);
        }
        if (state === "failed") {
          const button = await page.getByTestId("conversation-again").boundingBox(); const card = await page.getByTestId("conversation-card").boundingBox();
          expect(button!.width).toBeLessThan(card!.width / 2);
          const line = await label.boundingBox();
          expect(button!.y - (line!.y + line!.height)).toBeGreaterThanOrEqual(11);
          expect(button!.y - (line!.y + line!.height)).toBeLessThanOrEqual(13);
        }
      }
      if (process.env.SHOTS) {
        await page.evaluate(() => document.fonts.ready);
        await page.screenshot({ scale: "css", path: `${process.env.SHOTS}/${state}-${scheme}.png` });
      }
      if (state === "waiting-two") {
        await page.getByTestId("take-back").last().click();
        await expect(page.getByTestId("composer-field")).toHaveValue("And tell me when CI is green");
        await expect(page.getByTestId("message-waiting")).toHaveCount(1);
      }
    });
  }
}

test("only messages still on the phone say they go when the machine returns", { tag: "@state" }, async ({ page }) => {
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { sessions: list(), conversations: { relay: { snapshot: { ...relaySnapshot(false), messages: [{ type: "message", message: "11111111-1111-4111-8111-111111111111", state: "queued", error: null, text: "Already with the machine", images: [] }] }, history: relayDone() } } });
  await page.goto("/"); await page.locator('[data-testid="session-row"][data-token="relay"]').click();
  const held = page.getByTestId("user-message").filter({ hasText: "Already with the machine" });
  await expect(held).toBeVisible(); await setSessions(page, list(true));
  await page.getByTestId("composer-field").fill("Still on the phone"); await page.getByTestId("send").click();
  const local = page.getByTestId("user-message").filter({ hasText: "Still on the phone" });
  await expect(local.getByTestId("message-waiting")).toContainText("Goes when studio is back");
  await expect(held.getByTestId("message-waiting")).not.toContainText("Goes when");
  await expect(held.getByTestId("message-waiting")).toContainText("Waiting for the agent");
});

test("waiting words stay reachable when their session disappears from the list", { tag: "@state" }, async ({ page }) => {
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { sessions: list(true), conversations: { relay: { snapshot: relaySnapshot(false), history: relayDone() } } });
  await page.goto("/"); await page.locator('[data-testid="session-row"][data-token="relay"]').click();
  await page.getByTestId("composer-field").fill("Keep these missing-session words"); await page.getByTestId("send").click();
  await expect(page.getByTestId("message-waiting")).toBeVisible();
  await page.getByTestId("back").click(); await expect(page.getByTestId("sessions")).toBeVisible();
  await setSessions(page, { ...list(true), sessions: [] });
  await expect(page.getByTestId("outgoing-session")).toBeVisible(); await page.getByTestId("outgoing-session").click();
  await expect(page.getByText("Keep these missing-session words", { exact: true })).toBeVisible();
  await page.getByTestId("take-back").click();
  await expect(page.getByTestId("composer-field")).toHaveValue("Keep these missing-session words");
});


test("words queued on an unopened sleeping session send after leaving its page", { tag: "@state" }, async ({ page }) => {
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { sessions: list(true), conversations: { relay: { snapshot: relaySnapshot(false), history: relayDone() } } });
  await page.goto("/"); await page.locator('[data-testid="session-row"][data-token="relay"]').click();
  await page.getByTestId("composer-field").fill("Send after I leave");
  await page.getByTestId("send").click();
  await expect(page.getByTestId("message-waiting")).toBeVisible();
  await page.getByTestId("back").click();
  await expect(page.getByTestId("sessions")).toBeVisible();
  expect((await heard(page)).followed).toBeNull();
  await setSessions(page, list());
  await page.clock.runFor(2500);
  await expect.poll(async () => (await heard(page)).calls.filter((call) => call.method === "integrated_send").map((call) => call.params.text)).toEqual(["Send after I leave"]);
  expect((await heard(page)).followed).toBeNull();
});
