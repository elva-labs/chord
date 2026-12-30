import { expect, test } from "@playwright/test";
import { relayHistory, relaySnapshot } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { installFakePhone } from "./fake";

test("a read question at turn end opens the message box without choices", async ({ page }) => {
  await page.clock.install({ time: NOW });
  await installFakePhone(page, {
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
  await row.click();
  await expect(page.getByTestId("composer-field")).toBeVisible();
  await page.getByTestId("composer-field").fill("West");
  await expect(page.getByTestId("composer-field")).toHaveValue("West");
});
