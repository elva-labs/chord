import { expect, test } from "@playwright/test";
import { LAB, NOW, STUDIO, machine, session } from "../lists";
import { installFakePhone, setSessions } from "./fake";
import type { SessionsList } from "../../src/phone";

function fixture(asking = false): SessionsList {
  const kids = ["Check the receipt layout on narrow screens", "Review the new checkout retry policy", "Cover saved cards", "Check guest checkout", "Audit totals", "Review translations", "Check receipt links"];
  return { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "Studio"), machine(LAB, "Travel")], sessions: [
    session("parent", "Polish the checkout flow", { projectName: "Willow shop", running: true }),
    ...kids.map((title, i) => session("kid-" + i, title, { projectName: "Willow shop", starter: "parent", running: !asking && i === 0, live: i === 0, waits: asking && i === 1 ? "permission" : null })),
    session("labels", "Tidy the shipping labels", { projectName: "Willow shop", lastTurn: NOW - 8 * 60_000 }),
    session("catalogue", "Review the spring catalogue", { projectName: "Willow shop", lastTurn: NOW - 9 * 60_000 }),
    ...Array.from({ length: 20 }, (_, i) => session("catalogue-" + i, "Check product photographs " + i, { projectName: "Willow shop", starter: "catalogue", running: i < 3, live: i < 3 })),
    session("search", "Tune the search suggestions", { projectName: "Willow shop", live: false, lastTurn: NOW - 2 * 3_600_000 }),
    session("journal", "Add a weekly reading view", { project: "/journal", projectName: "Pocket journal", lastTurn: NOW - 18 * 60_000 }),
    session("export", "Make the export easier to find", { project: "/journal", projectName: "Pocket journal", lastTurn: NOW - 3 * 3_600_000, live: false }),
  ] };
}
for (const scheme of ["dark", "light"] as const) {
  test("sub-session mockup cases in " + scheme, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await page.clock.install({ time: NOW });
    const list = fixture();
    await installFakePhone(page, { sessions: list });
    await page.goto("/");
    const row = (token: string) => page.locator('[data-testid="session-row"][data-token="' + token + '"]');
    const fold = page.locator('[data-testid="session-branch"][data-token="parent"]').getByTestId("sub-sessions-fold").first();
    const shoot = async (name: string) => {
      if (process.env.CHORD_PHONE_SHOTS) {
        await page.evaluate(() => document.fonts.ready);
        await page.screenshot({ animations: "disabled", scale: "css", path: process.env.CHORD_PHONE_SHOTS + "/sub-sessions-" + scheme + "-" + name + ".png" });
      }
    };
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await expect(fold).toHaveText("1 running, 6 done");
    await expect(row("kid-0")).toHaveCount(0);
    const f = (await fold.boundingBox())!, r = (await row("parent").boundingBox())!;
    expect(f.height).toBeGreaterThanOrEqual(48);
    expect(f.y).toBeGreaterThanOrEqual(r.y + r.height);
    await shoot("01-folded");
    await fold.click();
    await expect(row("kid-0")).toBeVisible();
    expect((await row("kid-0").boundingBox())!.x).toBeGreaterThan(r.x);
    await shoot("02-expanded");
    await row("kid-0").click();
    await expect(page.getByTestId("conversation")).toHaveAttribute("data-token", "kid-0");
    await page.getByTestId("back").click();
    await expect(fold).toHaveAttribute("aria-expanded", "true");
    await setSessions(page, { ...list });
    await expect(fold).toHaveAttribute("aria-expanded", "true");
    await fold.click();
    await setSessions(page, fixture(true));
    await expect(page.getByTestId("needs-you").getByTestId("session-row")).toHaveCount(1);
    await expect(page.getByText("Started by Polish the checkout flow")).toBeVisible();
    await expect(fold).toHaveText("1 needs you, 6 done");
    await expect(page.getByTestId("sub-session-attention")).toHaveCount(0);
    await fold.click();
    await expect(row("kid-1")).toHaveCount(1);
    await fold.click();
    await shoot("03-needs");
    await page.getByTestId("view-button").click();
    await page.getByTestId("view-group-project").click();
    await expect(page.getByTestId("sub-session-attention")).toBeVisible();
    await shoot("04-project");
    await page.getByTestId("sub-session-attention").click();
    await expect(page.getByTestId("conversation")).toHaveAttribute("data-token", "kid-1");
    await page.getByTestId("back").click();
    await expect(fold).toHaveAttribute("aria-expanded", "false");
    await page.getByTestId("sessions-search").fill("Willow shop");
    await expect(row("kid-0")).toBeVisible();
    await page.getByTestId("sessions-search").fill("receipt layout");
    await expect(row("kid-0")).toBeVisible();
    await expect(page.getByText("Started by Polish the checkout flow")).toBeVisible();
    await page.getByTestId("sessions-search").fill("");
    const nested = fixture();
    nested.sessions.push(session("grandchild", "Check the smallest receipt breakpoint and its translated labels", { starter: "kid-0", projectName: "Willow shop" }));
    await setSessions(page, nested);
    await fold.click();
    const inner = page.locator('[data-testid="session-branch"][data-token="kid-0"]').getByTestId("sub-sessions-fold");
    await inner.click();
    await expect(row("grandchild")).toBeVisible();
    expect((await row("grandchild").boundingBox())!.x).toBeGreaterThan((await row("kid-0").boundingBox())!.x);
    await shoot("06-nested");
    await fold.click();
    await page.locator('[data-testid="session-branch"][data-token="catalogue"]').getByTestId("sub-sessions-fold").click();
    await expect(page.locator('[data-testid="session-row"][data-token^="catalogue-"]')).toHaveCount(20);
    await shoot("07-twenty");
    const filtered = fixture();
    filtered.sessions.find(s => s.token === "kid-0")!.machine = LAB;
    await setSessions(page, filtered);
    await page.getByTestId("machine-chip").filter({ hasText: "Travel" }).click();
    await expect(row("kid-0")).toBeVisible();
    await expect(page.getByText("Started by Polish the checkout flow")).toBeVisible();
    await shoot("05-absent");
    await page.getByTestId("machine-chip").filter({ hasText: "Travel" }).click();
    await page.addStyleTag({ content: "html { font-size: 200%; }" });
    await expect(fold).toBeVisible();
    expect((await fold.boundingBox())!.height).toBeGreaterThanOrEqual(48);
    await shoot("08-large-text");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(412);
  });
}

test("cycles and unknown starters keep every row reachable", async ({ page }) => {
  const list = fixture();
  list.sessions = [session("a", "First", { starter: "b" }), session("b", "Second", { starter: "a" }), session("c", "Orphan", { starter: "unknown" })];
  await installFakePhone(page, { sessions: list });
  await page.goto("/");
  await expect(page.getByTestId("session-row")).toHaveCount(3);
  await expect(page.getByText("Started by", { exact: false })).toHaveCount(2);
  await setSessions(page, { ...list, sessions: [session("old-child", "Old needle", { starter: "missing", lastTurn: NOW - 30 * 86_400_000, live: false })] });
  await page.getByTestId("sessions-search").fill("needle");
  await expect(page.getByTestId("session-row")).toBeVisible();
});

test("rounded rails connect dots and end at each level's last child", async ({ page }) => {
  const list = fixture();
  list.sessions.push(session("grandchild", "Nested review", { starter: "kid-0", projectName: "Willow shop" }));
  await installFakePhone(page, { sessions: list });
  await page.goto("/");
  const branch = (token: string) => page.locator('[data-testid="session-branch"][data-token="' + token + '"]');
  const fold = branch("parent").getByTestId("sub-sessions-fold").first();
  await expect(page.getByTestId("session-rail-in")).toHaveCount(0);
  await expect(page.getByTestId("session-rail-stem")).toHaveCount(0);
  await fold.click();
  await expect(page.getByTestId("session-rail-in")).toHaveCount(7);
  await expect(page.getByTestId("session-rail-on")).toHaveCount(6);
  async function checkRail(parent: string, child: string, last: boolean) {
    const dot = branch(parent).getByTestId("session-dot").first();
    const childDot = branch(child).getByTestId("session-dot").first();
    const incoming = branch(child).locator("..").getByTestId("session-rail-in").first();
    const stem = branch(parent).getByTestId("session-rail-stem").first();
    const [a, b, rail, start] = await Promise.all([dot.boundingBox(), childDot.boundingBox(), incoming.boundingBox(), stem.boundingBox()]);
    expect(Math.abs(rail!.x + 0.5 - (a!.x + a!.width / 2))).toBeLessThan(1);
    expect(Math.abs(rail!.y + rail!.height - 0.5 - (b!.y + b!.height / 2))).toBeLessThan(1);
    expect(Math.abs(rail!.x + rail!.width - b!.x)).toBeLessThan(1);
    expect(Math.abs(start!.y - (a!.y + a!.height))).toBeLessThan(1);
    const style = await incoming.evaluate(el => {
      const css = getComputedStyle(el);
      return { radius: css.borderBottomLeftRadius, expectedRadius: css.getPropertyValue("--radius-sm").trim(), color: css.borderLeftColor, bottom: css.borderBottomColor, width: css.borderLeftWidth };
    });
    expect(style.radius).toBe(style.expectedRadius);
    expect(style.color).toBe(style.bottom);
    expect(style.width).toBe("1px");
    if (last) await expect(branch(child).locator("..").locator(":scope > [data-testid=session-rail-on]")).toHaveCount(0);
  }
  await checkRail("parent", "kid-6", true);
  await branch("kid-0").getByTestId("sub-sessions-fold").click();
  await checkRail("kid-0", "grandchild", true);
  await checkRail("parent", "kid-6", true);
  await fold.click();
  await expect(page.getByTestId("session-rail-in")).toHaveCount(0);
  await expect(page.getByTestId("session-rail-stem")).toHaveCount(0);
});

/** A look with a strong background of its own, dark. */
const DUSK = { look: { look: "modern", palette: "indigo", backgrounds: { indigo: { dots: [{ hue: 282, chroma: 0.85 }, { hue: 352, chroma: 0.8 }], harmony: "free", strength: 0.6, grain: 0.3 } }, cards: { indigo: 0.2 } }, themes: [] };

test("the lines to sub-sessions take the background's own line colour", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.clock.install({ time: NOW });
  await installFakePhone(page, { sessions: fixture(), appearance: DUSK });
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("data-background-rested", /.*/);
  await page.locator('[data-testid="session-branch"][data-token="parent"]').getByTestId("sub-sessions-fold").first().click();
  const rail = page.locator(".rail-in").first();
  await expect(rail).toBeVisible();
  const colours = await rail.evaluate((line) => {
    const probe = document.createElement("i");
    probe.style.color = "var(--tint-part-line-strong)";
    document.body.append(probe);
    const wanted = getComputedStyle(probe).color;
    probe.remove();
    return { line: getComputedStyle(line).borderLeftColor, wanted };
  });
  expect(colours.line).toBe(colours.wanted);
  if (process.env.CHORD_PHONE_SHOTS) await page.screenshot({ animations: "disabled", scale: "css", path: process.env.CHORD_PHONE_SHOTS + "/sub-sessions-dusk.png" });
});
