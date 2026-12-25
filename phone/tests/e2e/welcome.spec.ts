import { expect, test } from "@playwright/test";
import { heard, installFakePhone, onIphone, moveInsets } from "./fake";

const box = async (locator: import("@playwright/test").Locator) => (await locator.boundingBox())!;

for (const scheme of ["light", "dark"] as const) {
  test(`Welcome holds what the app is for at the top and the ways in at the foot, ${scheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await installFakePhone(page);
    await page.goto("/");

    const mark = page.getByTestId("welcome-mark");
    const title = page.getByRole("heading", { name: "Your sessions, on your phone" });
    const scan = page.getByTestId("scan");
    const typed = page.getByTestId("type-code");
    await expect(mark).toBeVisible();
    await expect(title).toBeVisible();
    await expect(page.getByTestId("welcome-steps").locator("li")).toHaveCount(3);

    const viewport = page.viewportSize()!;
    const markBox = await box(mark);
    expect(markBox.x).toBeCloseTo(24, 0);
    expect(markBox.y).toBeLessThan(viewport.height / 8);
    expect((await box(title)).y).toBeGreaterThan(markBox.y + markBox.height);

    // The ways in span the page at its foot, the scan over the typed
    // code, where a thumb reaches them.
    const scanBox = await box(scan);
    const typedBox = await box(typed);
    expect(scanBox.width).toBeCloseTo(viewport.width - 48, 0);
    expect(typedBox.y).toBeGreaterThan(scanBox.y + scanBox.height);
    const demo = await box(page.getByTestId("try-demo"));
    expect(demo.y).toBeGreaterThan(typedBox.y + typedBox.height);
    await expect(scan).toBeInViewport({ ratio: 1 });
    await expect(typed).toBeInViewport({ ratio: 1 });
    if (viewport.height >= 740) expect(demo.y + demo.height).toBeCloseTo(viewport.height - 24, 0);
    else expect(demo.y + demo.height).toBeLessThanOrEqual(viewport.height + 24);
    await page.getByTestId("try-demo").click({ trial: true });
    await expect(page.getByText(/account key/)).toHaveCount(0);

    // The page's ground is the desktop's for the scheme, and the bars are
    // told which.
    const ground = await page.evaluate(() => getComputedStyle(document.body).backgroundColor);
    expect(ground).toBe(scheme === "dark" ? "rgb(14, 17, 18)" : "rgb(244, 246, 245)");
    await expect.poll(async () => (await heard(page)).bars.at(-1)).toBe(scheme === "dark");
    await expect(page.getByTestId("welcome-stage")).toHaveCount(0);
  });
}

test("the bars follow the system's appearance as it changes", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await installFakePhone(page);
  await page.goto("/");
  await expect.poll(async () => (await heard(page)).bars).toEqual([false]);
  await page.emulateMedia({ colorScheme: "dark" });
  await expect.poll(async () => (await heard(page)).bars).toEqual([false, true]);
});

test("the page keeps clear of the system's bars by the insets the phone reports", async ({ page }) => {
  await installFakePhone(page, { insets: { top: 52, right: 0, bottom: 48, left: 0 } });
  await page.goto("/");
  const stage = page.getByTestId("welcome-stage");
  const welcome = page.getByTestId("welcome");
  await expect(welcome).toHaveCSS("padding-top", "76px");
  await expect(welcome).toHaveCSS("padding-bottom", "72px");

  await moveInsets(page, { top: 0, right: 48, bottom: 0, left: 30 });
  await expect(welcome).toHaveCSS("padding-top", "24px");
  await expect(welcome).toHaveCSS("padding-right", "72px");
  await expect(welcome).toHaveCSS("padding-left", "54px");
  await expect(stage).toHaveCount(0);
});

test("a page taller than the screen scrolls", async ({ page }) => {
  await page.setViewportSize({ width: 412, height: 240 });
  await installFakePhone(page, { stage: { issuer: null, production: false } });
  await page.goto("/");
  const stage = page.getByTestId("welcome-stage");
  await expect(stage).toHaveText("Development build, no account service");
  const below = await box(stage);
  expect(below.y + below.height).toBeGreaterThan(240);

  if (onIphone(page)) await page.evaluate(() => window.scrollTo(0, 1000)); // A phone's WebKit has no wheel here.
  else await page.mouse.wheel(0, 1000);
  await expect.poll(async () => (await box(stage)).y + (await box(stage)).height).toBeLessThanOrEqual(240);
});

test("a development build says so at the foot of Welcome", async ({ page }) => {
  await installFakePhone(page, { stage: { issuer: "https://dev.example/", production: false } });
  await page.goto("/");
  const stage = page.getByTestId("welcome-stage");
  await expect(stage).toHaveText("Development build");
  await page.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
  await expect(stage).toBeInViewport({ ratio: 1 });
  const viewport = page.viewportSize()!;
  const stageBox = await box(stage);
  expect(stageBox.y + stageBox.height).toBeLessThanOrEqual(viewport.height - 24 + 0.5);
  expect(stageBox.y + stageBox.height).toBeGreaterThan(viewport.height - 40);
});
