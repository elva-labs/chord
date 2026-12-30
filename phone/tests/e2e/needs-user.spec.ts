import { expect, test } from "@playwright/test";
import { relayHistory, relaySnapshot } from "../conversations";
import { NOW, STUDIO, machine, session } from "../lists";
import { heard, installFakePhone } from "./fake";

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

for (const look of ["modern", "terminal"] as const) for (const appearance of ["light", "dark"] as const) {
  test(`opening a terminal question reads its line in ${look} ${appearance}`, async ({ page }, info) => {
    await page.clock.install({ time: NOW });
    await installFakePhone(page, {
      appearance: { look: { look, appearance }, themes: [] },
      sessions: {
        inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")],
        sessions: [session("term", "Choose a region", { terminal: true, unread: true, waits: "question", waitsFor: "East or west?" })],
      },
    });
    await page.goto("/");
    const row = page.getByTestId("needs-you").getByTestId("session-row");
    await expect(row.locator("em")).toHaveText("East or west?");
    await expect(row).toHaveCSS("opacity", "1");
    if (process.env.CHORD_SHOTS && info.project.name === "phone")
      await page.getByTestId("needs-you").screenshot({ path: `${process.env.CHORD_SHOTS}/phone-${look}-${appearance}.png` });
    await row.click();
    await expect(page.getByTestId("conversation-terminal")).toContainText("East or west?");
    await expect.poll(async () => (await heard(page)).calls.filter(c => c.method === "sessions_held_read")).toHaveLength(1);
  });
}

test("a terminal question alert reports only the turn while its line is visible", async ({ page }) => {
  await page.clock.install({ time: NOW });
  await installFakePhone(page, {
    sessions: {
      inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio")],
      sessions: [session("term", "Choose a region", { terminal: true, waits: "question", waitsFor: "East or west?" })],
    },
    resolutions: [{ machine: STUDIO, token: "term", request: null, title: "Choose a region", name: "studio", project: "chord" }],
  });
  await page.goto("/");
  await expect(page.getByTestId("conversation-terminal")).toContainText("East or west?");
  const report = async () => (await heard(page)).calls.filter(c => c.method === "conversation_shown").at(-1)?.params;
  await expect.poll(report).toMatchObject({ open: true, terminal: true, finished: true, request: null });
  await page.getByTestId("back").click();
  await expect.poll(report).toMatchObject({ open: false, terminal: true });
  await expect(page.getByTestId("needs-you").getByTestId("session-row")).toBeVisible();
});
