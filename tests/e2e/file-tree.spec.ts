import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, PROJECT } from "./fake";
import { LONG_NAME, TREE_FIXTURE } from "./fileTreeFixture";

/**
 * The file tree's rows: one height for every row in each look, a long
 * name cut in the middle with its extension kept and the change stat
 * after it, and the status letters in one column at the end.
 */

const TREE = "[data-testid='file-tree']";

const rowOf = (page: Page, path: string) => page.locator(`${TREE} [id='tree-${path}']`);

async function open(page: Page, look: "modern" | "terminal") {
  await installFakeCore(page, { open: [PROJECT], fixture: TREE_FIXTURE, settings: { look } });
  await page.goto("/");
  await expect(rowOf(page, "github-roles/main.tf")).toBeVisible();
  await page.getByTestId("changes-menu").click();
  await page.getByTestId("menu-scope-all").click();
  await expect(rowOf(page, "github-roles/outputs.tf")).toBeVisible();
}

for (const [look, height] of [
  ["modern", 20],
  ["terminal", 18],
] as const) {
  test(`every row is ${height}px tall in the ${look} look`, async ({ page }) => {
    await open(page, look);
    const heights = await page
      .locator(`${TREE} [role='treeitem']`)
      .evaluateAll((rows) => rows.map((row) => row.getBoundingClientRect().height));
    expect(heights.length).toBeGreaterThan(10);
    expect(new Set(heights)).toEqual(new Set([height]));
  });
}

test("says that a project has no uncommitted changes, in the changed files alone", async ({ page }) => {
  await installFakeCore(page, { open: [PROJECT], fixture: { ...TREE_FIXTURE, status: [] } });
  await page.goto("/");
  const none = page.getByTestId("changes-none");
  await expect(none).toHaveText("No uncommitted changes.");
  await expect(none).toBeInViewport({ ratio: 1 });
  await page.getByTestId("changes-menu").click();
  await page.getByTestId("menu-scope-all").click();
  await expect(rowOf(page, "github-roles")).toBeVisible();
  await expect(none).toHaveCount(0);
});

test("cuts a long name in the middle, keeping its extension, before the change stat", async ({ page }) => {
  await open(page, "modern");
  const row = rowOf(page, `github-roles/${LONG_NAME}`);
  const name = row.locator(".name");
  const shown = await name.textContent();
  expect(shown).toMatch(/^customer-volvo-.+….+\.tf$/);
  expect(shown!.length).toBeLessThan(LONG_NAME.length);
  await expect(name).toHaveAttribute("title", LONG_NAME);
  // Read whole by a screen reader, and the row is named by it.
  await expect(row).toHaveAccessibleName(new RegExp(`^${LONG_NAME}`));

  // The cut text fits its column, which ends before the stat.
  const fits = await name.evaluate((el) => el.scrollWidth <= el.clientWidth);
  expect(fits).toBe(true);
  const nameBox = (await name.boundingBox())!;
  const statBox = (await row.getByTestId("tree-stat").boundingBox())!;
  expect(nameBox.x + nameBox.width).toBeLessThanOrEqual(statBox.x);

  // A short name is drawn whole.
  await expect(rowOf(page, "github-roles/main.tf").locator(".name")).toHaveText("main.tf");
  await expect(rowOf(page, "github-roles/main.tf").locator(".name")).not.toHaveAttribute("title");
});

test("cuts a name again as the tree narrows", async ({ page }) => {
  await open(page, "modern");
  const shown = rowOf(page, `github-roles/${LONG_NAME}`).locator(".name");
  const before = (await shown.textContent())!;
  await page.locator(TREE).evaluate((tree) => ((tree as HTMLElement).style.maxWidth = "220px"));
  await expect.poll(async () => (await shown.textContent())!.length).toBeLessThan(before.length);
  expect(await shown.textContent()).toMatch(/….*\.tf$/);
});

test("cuts a name again as the interface font changes", async ({ page }) => {
  await open(page, "modern");
  const name = rowOf(page, `github-roles/${LONG_NAME}`).locator(".name");
  const fits = () => name.evaluate((el) => el.scrollWidth <= el.clientWidth);
  await page.keyboard.press("ControlOrMeta+,");
  await page.getByTestId("settings-tab-appearance").click();
  for (const sans of ["inter", "plex", "system", "inter"]) {
    await page.getByTestId(`sans-${sans}`).click();
    if (sans === "system") await expect(page.locator("html")).not.toHaveAttribute("data-sans");
    else await expect(page.locator("html")).toHaveAttribute("data-sans", sans);
    await expect.poll(fits).toBe(true);
    await expect(name).toHaveText(/….*\.tf$/);
  }
});

test("lines the status letters up in one column at the end, tinted by kind", async ({ page }) => {
  await open(page, "modern");
  const letters = page.locator(`${TREE} [role='treeitem'] [data-testid='tree-letter']`);
  const boxes = await letters.evaluateAll((cells) =>
    cells.map((cell) => {
      const box = cell.getBoundingClientRect();
      return { left: Math.round(box.left), right: Math.round(box.right) };
    }),
  );
  expect(new Set(boxes.map((box) => box.left)).size).toBe(1);
  expect(new Set(boxes.map((box) => box.right)).size).toBe(1);

  const colour = (path: string) =>
    rowOf(page, path)
      .getByTestId("tree-letter")
      .evaluate((cell) => getComputedStyle(cell).color);
  const modified = await colour("github-roles/main.tf");
  const added = await colour(`github-roles/${LONG_NAME}`);
  const deleted = await colour("github-roles/legacy-roles.tf");
  await expect(rowOf(page, "github-roles/main.tf").getByTestId("tree-letter")).toHaveText("M");
  // Read in words, not as the bare letter and counts.
  await expect(rowOf(page, "github-roles/main.tf")).toHaveAccessibleName(
    "main.tf, modified, 12 lines added, 3 lines removed",
  );
  expect(new Set([modified, added, deleted]).size).toBe(3);

  // After the stat, on the same line.
  const stat = (await rowOf(page, "github-roles/main.tf").getByTestId("tree-stat").boundingBox())!;
  const letter = (await rowOf(page, "github-roles/main.tf").getByTestId("tree-letter").boundingBox())!;
  expect(letter.x).toBeGreaterThan(stat.x + stat.width);
});

test("gives a row with no status the stat's and letter's room, keeping the letters in line", async ({ page }) => {
  await open(page, "modern");
  await page.locator(TREE).evaluate((tree) => ((tree as HTMLElement).style.maxWidth = "220px"));
  const folder = rowOf(page, "github-roles/customer-volvo-dev").locator(".name");
  await expect(folder).toHaveText("customer-volvo-dev");
  await expect(folder).not.toHaveAttribute("title");
  const letter = (await rowOf(page, "github-roles/main.tf").getByTestId("tree-letter").boundingBox())!;
  const name = (await folder.boundingBox())!;
  expect(name.x + name.width).toBeGreaterThan(letter.x);
  await expect(rowOf(page, "github-roles/outputs.tf").getByTestId("tree-letter")).toHaveCount(0);
});

test("badges a changed file's icon and a folded folder holding a change, not an open one", async ({ page }) => {
  await open(page, "modern");
  await expect(rowOf(page, "github-roles/main.tf").getByTestId("tree-badge")).toBeVisible();
  await expect(rowOf(page, "github-roles/outputs.tf").getByTestId("tree-badge")).toHaveCount(0);
  await expect(rowOf(page, "github-roles").getByTestId("tree-badge")).toHaveCount(0);

  await rowOf(page, "github-roles").click();
  await expect(rowOf(page, "github-roles")).toHaveAttribute("aria-expanded", "false");
  await expect(rowOf(page, "github-roles").getByTestId("tree-badge")).toBeVisible();
  // A folded folder carries no letter.
  await expect(rowOf(page, "github-roles").getByTestId("tree-letter")).toHaveCount(0);
});

test("draws a folder holding no change quieter than one that holds one", async ({ page }) => {
  await open(page, "modern");
  const ink = (path: string) => rowOf(page, path).locator(".name").evaluate((el) => getComputedStyle(el).color);
  expect(await ink("accounts")).not.toBe(await ink("github-roles"));
  expect(await ink("accounts")).toBe(await ink("github-roles/outputs.tf"));
  expect(await ink("github-roles")).toBe(await ink("github-roles/main.tf"));
});

for (const ground of ["plain", "background"] as const) {
  test(`takes the row height, step and modified colour from a user stylesheet on :root, ${ground}`, async ({
    page,
  }) => {
    await installFakeCore(page, {
      open: [PROJECT],
      fixture: TREE_FIXTURE,
      settings: {
        look: "modern",
        userStyles: true,
        ...(ground === "background"
          ? {
              backgrounds: { teal: { dots: [{ hue: 192, chroma: 0.9 }], harmony: "free", strength: 0.6, grain: 0 } },
              cards: { teal: 0.2 },
            }
          : {}),
      },
      styles: ":root { --tree-row: 28px; --tree-step: 30px; --mod: rgb(255, 0, 255); }",
    });
    await page.goto("/");
    const main = rowOf(page, "github-roles/main.tf");
    await expect(main).toBeVisible();
    expect((await main.boundingBox())!.height).toBe(28);
    await expect(main.getByTestId("tree-letter")).toHaveCSS("color", "rgb(255, 0, 255)");
    const step = await page.evaluate(() => {
      const at = (path: string) => document.getElementById(`tree-${path}`)!.querySelector(".kind")!.getBoundingClientRect().x;
      return at("github-roles/main.tf") - at("github-roles");
    });
    expect(step).toBe(30);
  });
}

for (const [appearance, lemon] of [
  ["light", "rgb(168, 150, 28)"],
  ["dark", "rgb(227, 214, 107)"],
] as const) {
  test(`draws modified in a lemon apart from the accent on the amber palette, ${appearance}`, async ({ page }) => {
    await installFakeCore(page, {
      open: [PROJECT],
      fixture: TREE_FIXTURE,
      settings: { look: "modern", palette: "amber", appearance },
    });
    await page.goto("/");
    const letter = rowOf(page, "github-roles/main.tf").getByTestId("tree-letter");
    await expect(letter).toHaveCSS("color", lemon);
    const folder = await rowOf(page, "github-roles")
      .getByTestId("tree-icon")
      .evaluate((icon) => getComputedStyle(icon).color);
    expect(folder).not.toBe(lemon);
  });
}
