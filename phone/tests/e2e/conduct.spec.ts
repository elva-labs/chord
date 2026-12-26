import { test, expect } from "@playwright/test";
import { installFakePhone, heard, setSessions } from "./fake";
import { mockupList, STUDIO } from "../lists";
import { relaySnapshot, relayHistory } from "../conversations";
import { question } from "../conduct";

for (const look of ["modern", "terminal"]) for (const appearance of ["light", "dark"]) for (const width of [320, 412]) {
  test(`conduct notification opens its own card, ${look} ${appearance} ${width}`, async ({ page }, info) => {
    await page.setViewportSize({ width, height: width === 320 ? 568 : 915 });
    const sessions = mockupList();
    const row = sessions.sessions.find(r => r.token === "relay")!;
    const first = question(row.token, "conduct-review", "gate");
    const start = question(row.token, "conduct-start");
    Object.assign(row, { run: "run-2", instance: "host", conduct: [first, start] });
    await installFakePhone(page, {
      sessions, appearance: { look: { look, appearance }, themes: [] },
      resolutions: [{ machine: STUDIO, token: row.token, request: start.request, title: "Relay", project: "chord", name: "studio" }],
      conversations: { relay: { snapshot: { ...relaySnapshot(), instance: "host" }, history: relayHistory() } },
    });
    await page.goto("/");
    const card = page.getByTestId("conduct-dock");
    await expect(card).toContainText(start.title);
    await expect(card).toContainText(start.choices[1].remembers!);
    const always = page.getByTestId("choice-allowAlways");
    await expect(always).toBeEnabled();
    expect(await always.locator(".label").evaluate(label => label.scrollWidth <= label.clientWidth)).toBe(true);
    await expect(always).toBeInViewport({ ratio: 1 });
    await expect(page.getByTestId("choice-deny")).toBeInViewport({ ratio: 1 });
    expect(await card.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true);
    const folder = process.env.CHORD_PHONE_SHOTS;
    if (folder) await page.screenshot({ scale: "css", path: `${folder}/${info.project.name}-${look}-${appearance}-${width}.png` });
    await always.click();
    const answers = async () => (await heard(page)).calls.filter(c => c.method === "integrated_answer");
    await expect.poll(answers).toHaveLength(1);
    expect((await answers())[0].params).toMatchObject({ choice: "allowAlways", request: start.request, mark: start.mark, run: "run-2", instance: "host" });
    row.conduct = [first];
    await setSessions(page, sessions);
    await expect(card).toContainText("Allow one more");
    await expect(card).toContainText("Stop here");
    await expect(always).toHaveCount(0);
    row.conduct = [];
    await setSessions(page, sessions);
    await expect(card).toHaveCount(0);
    expect(await answers()).toHaveLength(1);
  });
}
