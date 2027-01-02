import { expect, test } from "@playwright/test";
import { relayDone, relaySnapshot } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { installFakePhone, setConversation, tellEvent } from "./fake";
import type { IntegratedHistory } from "../../src/core";

const boundary = { at: 1797750000000, event: { type: "compacted", reason: "asked", tokensBefore: 9000, tokensAfter: 1200 } } as const;
const history = (): IntegratedHistory => ({ ...relayDone(), items: [...relayDone().items, boundary] });
for (const mode of ["live", "parts", "copy"] as const) {
  test(`compaction divider from ${mode} uses the conversation card`, async ({ page }) => {
    const away = mode === "copy";
    await page.clock.install({ time: NOW });
    await installFakePhone(page, {
      sessions: { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "Studio", away ? { state: "offline", follows: "away" } : {})], sessions: [session("relay", "Compacted conversation", away ? { held: false, live: false } : {})] },
      conversations: { relay: { history: mode === "live" ? relayDone() : history(), snapshot: relaySnapshot(false), partItems: mode === "parts" ? 8 : undefined } },
      histories: away ? { [`${STUDIO}/relay`]: history() } : undefined,
    });
    await page.goto("/");
    await page.locator('[data-testid="session-row"][data-token="relay"]').click();
    if (mode === "live") {
      await expect(page.getByText("Both sides are capped")).toBeVisible();
      await page.getByTestId("composer-controls").click();
      await page.getByRole("button", { name: "Compact", exact: true }).click();
      await page.getByRole("button", { name: "Compact conversation", exact: true }).click();
      await tellEvent(page, { type: "compacting" });
      await expect(page.getByTestId("compaction")).toContainText("Compacting the conversation");
      await setConversation(page, "relay", { history: history(), snapshot: relaySnapshot(false) });
      await tellEvent(page, boundary.event);
    }
    const marker = page.getByTestId("compaction");
    await expect(marker).toHaveCount(1);
    await page.getByTestId("thread").evaluate(el => { el.scrollTop = el.scrollHeight; });
    await expect(marker).toBeVisible();
    await expect(marker).toContainText("Conversation compacted");
    await expect(marker).toContainText("9k → 1k tokens");
    const card = (await page.getByTestId("conversation-card").boundingBox())!;
    const line = (await marker.boundingBox())!;
    expect(line.x).toBeGreaterThanOrEqual(card.x);
    expect(line.x + line.width).toBeLessThanOrEqual(card.x + card.width);
    if (away) await page.clock.fastForward(12000);
    if (away) await expect(page.getByTestId("conversation-stalled")).toBeVisible();
  });
}
