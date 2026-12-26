import { expect, test } from "@playwright/test";
import { STUDIO, NOW, machine, session } from "../lists";
import { relayDone } from "../conversations";
import { installFakePhone } from "./fake";

for (const scheme of ["light", "dark"] as const) {
  test(`offline listed session, title, model and written time, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    const history = relayDone();
    const written = NOW - 60_000;
    await page.clock.install({ time: NOW });
    await installFakePhone(page, {
      sessions: { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "Studio", { state: "offline", follows: "synced" })], sessions: [session("relay", "Bound the relay's frame queue", { held: false, live: false, running: null, run: null, waits: null })] },
      histories: { [`${STUDIO}/relay`]: { ...history, models: [{ value: "opus", name: "Opus 5.5", description: "", efforts: [] }] } },
      outgoing: JSON.stringify({ version: 1, boxes: [{ machine: STUDIO, token: "relay", text: "", images: [], missingImages: false, doubts: [], unsent: [{ id: "waiting", at: written, text: "Send when the computer returns", images: [], state: "waiting", error: null, alike: 0, doubtful: false, asked: false }] }] }),
    });
    await page.goto("/");
    const row = page.locator('[data-testid="session-row"][data-token="relay"]');
    await expect(row).toBeVisible();
    await page.clock.fastForward(12000);
    await expect(row.getByTestId("session-dot")).toHaveAttribute("data-dot", "away");
    await row.click();
    await expect(page.getByTestId("conversation-title")).toHaveText("Bound the relay's frame queue");
    await expect(page.getByTestId("conversation-stalled")).toBeVisible();
    await expect(page.locator(`time[datetime="${new Date(written).toISOString()}"]`)).toBeVisible();
    await page.getByTestId("composer-controls").click();
    await expect(page.getByTestId("model-pill")).toContainText("Opus 5.5");
    const pill = (await page.getByTestId("model-pill").boundingBox())!;
    expect(pill.width).toBeGreaterThan(300);
    expect(pill.height).toBeGreaterThanOrEqual(48);
  });
}
