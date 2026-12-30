import { expect, test } from "@playwright/test";
import { relayHistory, relaySnapshot } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { installFakePhone } from "./fake";

for (const look of ["modern", "terminal"] as const) for (const appearance of ["light", "dark"] as const) {
  test(`a turn question opens the message box without choices in ${look} ${appearance}`, async ({ page }, info) => {
    await page.clock.install({ time: NOW });
    await installFakePhone(page, {
      appearance: { look: { look, appearance }, themes: [] },
      sessions: {
        inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")],
        sessions: [session("relay", "Choose a region", { running: false, unread: false, waits: "question", waitsFor: "East or west?" })],
      },
      conversations: { relay: { snapshot: relaySnapshot(false), history: relayHistory() } },
    });
    await page.goto("/");
    const needs = page.getByTestId("needs-you");
    await expect(needs.getByRole("heading")).toHaveText("Needs you1");
    const row = needs.getByTestId("session-row");
    await expect(row.locator("em")).toHaveText("East or west?");
    if (process.env.CHORD_SHOTS && info.project.name === "phone")
      await needs.screenshot({ path: `${process.env.CHORD_SHOTS}/phone-${look}-${appearance}.png` });
    await row.click();
    await expect(page.getByTestId("composer-field")).toBeVisible();
    await page.getByTestId("composer-field").fill("West");
    await expect(page.getByTestId("composer-field")).toHaveValue("West");
  });
}
