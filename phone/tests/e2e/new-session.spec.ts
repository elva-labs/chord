import { expect, test, type Page } from "@playwright/test";
import { relaySnapshot } from "../conversations";
import { heard, moveInsets, tellGate, installFakePhone, setSessions, setConversation } from "./fake";
import { LAB, machine, NUC, STUDIO, session } from "../lists";

async function shot(page: Page, name: string) {
  const folder = process.env.CHORD_PHONE_SHOTS;
  if (!folder) return;
  await page.evaluate(() => document.fonts.ready);
  await page.screenshot({ scale: "css", path: folder + "/" + test.info().project.name + "-" + name + ".png" });
}

test("the demo starts offline and keeps the words through Back", async ({ page }) => {
  await installFakePhone(page);
  await page.goto("/");
  await page.getByTestId("try-demo").click();
  const plus = page.getByRole("button", { name: "New session" });
  await expect(plus).toBeVisible();
  const rect = await plus.boundingBox();
  expect(Math.min(rect!.height, rect!.width)).toBeGreaterThanOrEqual(48);
  await plus.click();
  const message = page.getByTestId("new-message");
  await message.fill("Add the ferry timetable");
  await page.getByTestId("back").click();
  await plus.click();
  await expect(message).toHaveValue("Add the ferry timetable");
  await expect(page.getByTestId("pick-Agent")).toBeDisabled();
  await page.getByTestId("pick-Project").click();
  await page.getByRole("option", { name: "website" }).click();
  await expect(page.getByTestId("pick-Project")).toContainText("website");
  await page.getByRole("button", { name: "Start on Sample computer" }).click();
  await expect(page.getByTestId("conversation-card")).toContainText("Add the ferry timetable");
  await expect(page.getByTestId("conversation-card")).toContainText("prepared reply");
});

for (const look of ["modern", "terminal"]) for (const appearance of ["light", "dark"]) {
  test(look + " " + appearance + " shows availability and keeps a refused message", async ({ page }) => {
    await page.setViewportSize(look === "terminal" ? { width: 320, height: 568 } : { width: 390, height: 800 });
    await installFakePhone(page, {
      appearance: { look: { look, appearance }, themes: [] },
      sessions: { inAccount: true, relay: { state: "connected" }, sessions: [], machines: [
        machine(STUDIO, "Studio", { phoneStart: true }), machine(LAB, "Lab"),
        machine(NUC, "Attic", { state: "asleep", follows: "synced" }),
      ] },
    });
    await page.goto("/");
    const plus = page.getByTestId("new-session-button");
    await expect(plus).toBeInViewport({ ratio: 1 });
    await shot(page, look + "-" + appearance + "-list");
    await plus.click();
    await page.getByTestId("pick-On").click();
    await expect(page.getByRole("option", { name: /Lab.*Update/ })).toBeDisabled();
    await expect(page.getByRole("option", { name: /Attic.*away/ })).toBeDisabled();
    await page.getByTestId("new-choices-shade").click({ position: { x: 10, y: 10 } });
    await page.getByTestId("pick-Agent").click();
    await page.getByRole("option", { name: "Claude Code" }).click();
    const message = page.getByTestId("new-message");
    await message.fill("Add the ferry timetable next to the tides");
    const start = page.getByTestId("start-session");
    await expect(start).toBeInViewport({ ratio: 1 });
    await shot(page, look + "-" + appearance);
    await start.click();
    await expect(page.getByRole("alert")).toContainText("folder trust");
    await expect(message).toHaveValue("Add the ferry timetable next to the tides");
  });
}

test("a lost start reply can be retried before the desktop reports its row", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  const host = machine(STUDIO, "Studio", { phoneStart: true });
  const list = { inAccount: true, relay: { state: "connected" as const }, machines: [host], sessions: [] };
  await installFakePhone(page, { sessions: list, lostStart: "new" });
  await page.goto("/");
  const title = page.getByRole("heading", { name: "Projects & sessions" });
  await expect(title).toBeVisible();
  expect(await title.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true);
  await shot(page, "small-list");
  await page.getByTestId("new-session-button").click();
  await page.getByTestId("new-message").fill("Check the timetable");
  const start = page.getByTestId("start-session");
  await start.click();
  await expect(page.getByRole("alert")).toContainText("connection closed");
  await setSessions(page, { ...list, machines: [{ ...host, state: "offline", follows: "synced" }] });
  await expect(start).toBeDisabled();
  await setSessions(page, list);
  await expect(start).toBeEnabled();
  await expect(page.getByText(/may already be running/)).toBeVisible();
  await start.click();
  await expect(page.getByTestId("conversation-card")).toContainText("Check the timetable");
  await setConversation(page, "new", { snapshot: relaySnapshot(), history: { items: [], cut: false } });
  await setSessions(page, { ...list, sessions: [session("new", "Timetable", { held: true })] });
  await expect(page.getByTestId("conversation-title")).toHaveText("Timetable");
  await expect(page.getByTestId("conversation-card")).toHaveAttribute("data-phase", "open");
  await expect(page.getByText("Check the timetable", { exact: true })).toHaveCount(1);
});

test("all three choices survive a drop, a lock and Back and reach the host", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  const lab = machine(LAB, "Lab", { phoneStart: true });
  const studio = machine(STUDIO, "Studio", { phoneStart: true });
  const list = { inAccount: true, relay: { state: "connected" as const }, machines: [studio, lab], sessions: [] };
  await installFakePhone(page, { sessions: list });
  await page.goto("/");
  const plus = page.getByTestId("new-session-button");
  await plus.click();
  const picks = [["On", "Lab"], ["Project", "empty"], ["Agent", "Claude Code"]];
  for (const [field, name] of picks) {
    const button = page.getByTestId("pick-" + field);
    await button.click();
    await page.getByRole("option", { name }).click();
    await expect(button).toContainText(name);
  }
  const message = page.getByTestId("new-message");
  await message.fill("Check the timetable");
  await setSessions(page, { ...list, machines: [studio, { ...lab, state: "offline", follows: "synced" }] });
  await expect(page.getByTestId("pick-Agent")).toContainText("–");
  await setSessions(page, list);
  await expect(page.getByTestId("pick-Agent")).toContainText("Claude Code");
  await tellGate(page, { state: "locked", ask: false });
  await expect(message).toBeHidden();
  await tellGate(page, { state: "open", ask: false });
  await expect(message).toHaveValue("Check the timetable");
  await page.getByTestId("back").click();
  await plus.click();
  for (const [field, name] of picks) await expect(page.getByTestId("pick-" + field)).toContainText(name);
  await message.focus();
  await moveInsets(page, { top: 24, left: 0, right: 0, bottom: 24, keyboard: 250 });
  const start = page.getByTestId("start-session");
  for (const element of [message, start]) {
    await expect.poll(() => element.evaluate(node => node.getBoundingClientRect().bottom)).toBeLessThanOrEqual(318);
  }
  await shot(page, "keyboard");
  await start.click();
  await expect(page.getByRole("alert")).toContainText("folder trust");
  expect((await heard(page)).calls.find(call => call.method === "phone_start")).toMatchObject({
    machine: LAB, params: { project: "/empty", agent: "claude-code", text: "Check the timetable", id: expect.any(String) },
  });
});
