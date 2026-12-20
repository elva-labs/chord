import { expect, test } from "@playwright/test";
import { relayDone, relaySnapshot } from "../conversations";
import { STUDIO, machine, session } from "../lists";
import { installFakePhone, setSessions, setConversation, tellAgain } from "./fake";

test("catching up gives way to the away notice", async ({ page }) => {
  const list = { inAccount: true, relay: { state: "connected" as const }, machines: [machine(STUDIO, "Studio")], sessions: [session("relay", "Relay conversation")] };
  await installFakePhone(page, { sessions: list, conversations: { relay: { history: relayDone(), snapshot: relaySnapshot(false) } } });
  await page.goto("/");
  await page.locator('[data-testid="session-row"][data-token="relay"]').click();
  await expect(page.getByText("Both sides are capped")).toBeVisible();
  await setConversation(page, "relay", { history: null, historyError: "Read interrupted", snapshot: relaySnapshot(false) });
  await tellAgain(page);
  await expect(page.getByTestId("conversation-catching-up")).toBeVisible();
  await setSessions(page, { ...list, machines: [machine(STUDIO, "Studio", { state: "offline", follows: "synced" })], sessions: list.sessions.map(row => ({ ...row, held: false })) });
  await expect(page.getByTestId("conversation-stalled")).toBeVisible();
  await expect(page.getByTestId("conversation-catching-up")).toHaveCount(0);
  const notice = (await page.getByTestId("conversation-stalled").boundingBox())!;
  const card = (await page.getByTestId("conversation-card").boundingBox())!;
  expect(notice.y).toBeGreaterThan(card.y);
  expect(notice.y + notice.height).toBeLessThan(card.y + card.height);
});
