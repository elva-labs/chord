import { expect, test, type Page } from "@playwright/test";
import { machine, session, STUDIO, NOW } from "../lists";
import { installFakePhone, setSessions, tellAgain, tellGate } from "./fake";
import type { Presentation } from "../../src/presentations";
import type { SessionsList } from "../../src/phone";

const row: Presentation = {
  id: "guide", caption: "Field guide", at: NOW,
  files: [0, 1].map(index => ({ index, name: index + ".md", kind: "document", size: 4000 })),
};
const copy = (name: string) => ({
  mime: "text/markdown", digest: name, changed: false,
  data: Buffer.from("# " + name + "\n\n" + "A long private paragraph.\n\n".repeat(120)).toString("base64"),
});
function list(online = true): SessionsList {
  return { inAccount: true, relay: { state: "connected" },
    machines: [machine(STUDIO, "Studio", { phonePresentations: true, follows: online ? "held" : "away", state: online ? "online" : "asleep" })],
    sessions: [session("walk", "Walk", { held: online })] };
}
async function open(page: Page) {
  await installFakePhone(page, { sessions: list(), conversations: { walk: {
    snapshot: null, media: [row], history: { cut: false, items: [], presentations: [row] },
    presented: { "guide/0": copy("First"), "guide/1": copy("Second") },
  } } });
  await page.goto("/");
  await page.getByTestId("session-row").first().click();
  await page.getByTestId("presentation-card").click();
  await page.getByTestId("choose-file").last().click();
  const doc = page.getByTestId("presented-document");
  await expect(doc).toContainText("Second");
  await doc.evaluate(el => el.scrollTop = 612);
  await expect.poll(() => doc.evaluate(el => el.scrollTop)).toBe(612);
}
async function lock(page: Page) {
  await tellGate(page, { state: "locked", ask: false });
  await expect(page.getByTestId("locked")).toBeVisible();
  await expect(page.getByTestId("presentation-viewer")).toHaveCount(0);
}
for (const restart of [false, true]) {
  test(`unlock restores the second file and reading position after ${restart ? "a web view restart" : "app lock"}`, async ({ page }) => {
    await open(page);
    await lock(page);
    if (restart) await page.reload();
    else await tellGate(page, { state: "open", ask: false });
    const doc = page.getByTestId("presented-document");
    await expect(doc).toBeVisible();
    await expect(doc).toContainText("Second");
    await expect.poll(() => doc.evaluate(el => el.scrollTop)).toBe(612);
    await page.goBack();
    await expect(page.getByTestId("presentation-viewer")).toHaveCount(0);
    await expect(page.getByTestId("conversation")).toBeVisible();
    await page.goBack();
    await expect(page.getByTestId("sessions")).toBeVisible();
  });
}
