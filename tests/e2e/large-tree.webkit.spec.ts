import { expect, test, type Page } from "@playwright/test";
import { installFakeCore } from "./fake";

/**
 * A tree of a few thousand changed files stays cheap to lay out. The tree
 * is a flex column, and WebKit walks one in its children once for every
 * distinct order they hold, in each layout and each paint: an order of its
 * own on every row made each walk millions of steps and froze the window
 * for seconds on any layout. What the walks number is counted here, with
 * the name field open among the rows and without it. Every frame of an
 * animation in a row lays the whole column out again, so folding a folder
 * is timed as well, with short names and with names too long for their row,
 * which are cut to fit after every fold.
 */

const TREE = "[data-testid='file-tree']";
const MOD = "ControlOrMeta";

/** The tree's files, `each` to a folder, every name ending in `tail`
    before its extension. */
function files(each = 10, tail = ""): string[] {
  const all: string[] = [];
  for (let area = 0; area < 20; area++)
    for (let part = 0; part < 10; part++)
      for (let file = 0; file < each; file++)
        all.push(
          `src/area${area}/part${part}/file${area}${part}${file}${tail}.ts`,
        );
  return all;
}

const FILES = files();

/** How many times a layout or a paint of the tree walks its rows: once
    for each distinct order among them. */
function walks(page: Page) {
  return page
    .locator(TREE)
    .evaluate(
      (tree) =>
        new Set([...tree.children].map((row) => getComputedStyle(row).order))
          .size,
    );
}

const row = (page: Page, name: string) =>
  page.locator(TREE).getByText(name, { exact: true });

/** Opens the app on a tree of `tree`, every file modified. */
async function open(page: Page, tree = FILES) {
  await installFakeCore(page, {
    fixture: {
      files: tree,
      status: tree.map((path) => ({
        path,
        status: "M",
        add: 3,
        del: 1,
        binary: false,
      })),
    },
  });
  await page.goto("/");
  await expect
    .poll(() => page.locator(`${TREE} [role='treeitem']`).count())
    .toBeGreaterThan(tree.length);
}

/** The middle of six folds of src/area0, each timed from the click to the
    second frame after it. */
async function foldTime(page: Page): Promise<number> {
  const times: number[] = [];
  for (let fold = 0; fold < 6; fold++) {
    times.push(
      await page.evaluate(
        () =>
          new Promise<number>((done) => {
            const start = performance.now();
            document.getElementById("tree-src/area0")!.click();
            requestAnimationFrame(() =>
              requestAnimationFrame(() => done(performance.now() - start)),
            );
          }),
      ),
    );
    await page.waitForTimeout(100);
  }
  times.sort((a, b) => a - b);
  return times[3];
}

test("walks the rows of a large tree once", async ({ page }) => {
  await open(page);
  expect(await walks(page)).toBe(1);
});

test("walks them at most three times with the name field among them, which stays in place and whole", async ({
  page,
}) => {
  await open(page);
  await page.keyboard.press(`${MOD}+Shift+E`);
  await expect(page.getByTestId("shell")).toHaveAttribute(
    "data-mode",
    "editing",
  );
  await row(page, "file734.ts").click();
  await page.getByTestId("tree-new-file").click();
  const field = page.getByTestId("name-field");
  await expect(field).toBeFocused();
  expect(await walks(page)).toBeLessThanOrEqual(3);

  // Just under the folder's last file and above the row after it.
  const around = await page.locator(TREE).evaluate((tree) => {
    const rows = [...tree.querySelectorAll("[role='treeitem']")];
    const at = rows.findIndex((one) => one.textContent?.includes("file739.ts"));
    return {
      last: rows[at].getBoundingClientRect().y,
      next: rows[at + 1].getBoundingClientRect().y,
    };
  });
  const placed = (await page.getByTestId("name-row").boundingBox())!;
  expect(placed.y).toBeGreaterThan(around.last);
  expect(placed.y).toBeLessThan(around.next);

  // The agent adds a file while the field is open: the field is the one
  // being typed in, never made again.
  await page.keyboard.type("new");
  await field.evaluate(
    (input) => ((input as HTMLInputElement & { kept?: boolean }).kept = true),
  );
  await page.evaluate(() =>
    (
      window as unknown as {
        __disk: { write: (file: string, text: string) => void };
      }
    ).__disk.write("src/area0/part0/added.ts", ""),
  );
  await expect(row(page, "added.ts")).toBeVisible();
  expect(
    await field.evaluate(
      (input) => (input as HTMLInputElement & { kept?: boolean }).kept,
    ),
  ).toBe(true);
  await expect(field).toHaveValue("new");
  expect(await walks(page)).toBeLessThanOrEqual(3);

  await page.keyboard.press("Escape");
  await expect(field).toHaveCount(0);
  expect(await walks(page)).toBe(1);
});

test("folds a folder in a large tree within a few frames", async ({ page }) => {
  await open(page);
  // A chevron that turns over several frames lays the column out on each.
  const turn = await page
    .locator(`${TREE} [id='tree-src/area0'] svg`)
    .first()
    .evaluate((chevron) => getComputedStyle(chevron).transitionDuration);
  expect(turn.split(",").every((duration) => parseFloat(duration) === 0)).toBe(
    true,
  );

  // Under 100 ms on a desktop, and several times that with the chevron
  // turning.
  expect(await foldTime(page)).toBeLessThan(200);
});

test("folds a folder within a few frames when nearly every name is cut", async ({
  page,
}) => {
  const tree = files(15, "-cross-account-readonly-role-with-a-long-tail-x");
  await open(page, tree);
  await expect(page.locator(`${TREE} [aria-label]`).first()).toBeAttached();

  // A fold cuts again only the rows whose name or room changed, so it costs
  // about what it does with short names. Cutting every name afresh on each
  // fold takes several times as long.
  expect(await foldTime(page)).toBeLessThan(200);
});
