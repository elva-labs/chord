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

/** Six folds of src/area0: the middle of their times, each from the click
    to the second frame after it, and the most text measured on the canvas
    and boxes read from the page in any one of them, by which the names are
    cut again after each. */
async function fold(
  page: Page,
): Promise<{ time: number; measured: number; read: number }> {
  // The names are cut once the first frame has laid the tree out.
  await page.evaluate(
    () =>
      new Promise((done) =>
        requestAnimationFrame(() => requestAnimationFrame(done)),
      ),
  );
  const folds: { time: number; measured: number; read: number }[] = [];
  for (let at = 0; at < 6; at++) {
    folds.push(
      await page.evaluate(
        () =>
          new Promise<{ time: number; measured: number; read: number }>(
            (done) => {
              const counts = { measured: 0, read: 0 };
              const measureText =
                CanvasRenderingContext2D.prototype.measureText;
              const boxOf = Element.prototype.getBoundingClientRect;
              CanvasRenderingContext2D.prototype.measureText = function (text) {
                counts.measured++;
                return measureText.call(this, text);
              };
              Element.prototype.getBoundingClientRect = function () {
                counts.read++;
                return boxOf.call(this);
              };
              const start = performance.now();
              document.getElementById("tree-src/area0")!.click();
              requestAnimationFrame(() =>
                requestAnimationFrame(() => {
                  const time = performance.now() - start;
                  CanvasRenderingContext2D.prototype.measureText = measureText;
                  Element.prototype.getBoundingClientRect = boxOf;
                  done({ time, ...counts });
                }),
              );
            },
          ),
      ),
    );
    await page.waitForTimeout(100);
  }
  const times = folds.map((one) => one.time).sort((a, b) => a - b);
  return {
    time: times[3],
    measured: Math.max(...folds.map((one) => one.measured)),
    read: Math.max(...folds.map((one) => one.read)),
  };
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
  // turning. No name is too long for its row, so none is measured again.
  const folded = await fold(page);
  expect(folded.measured).toBe(0);
  expect(folded.time).toBeLessThan(200);
});

test("folds a folder within a few frames when nearly every name is cut", async ({
  page,
}) => {
  const tree = files(15, "-cross-account-readonly-role-with-a-long-tail-x");
  await open(page, tree);
  await expect(page.locator(`${TREE} [aria-label]`).first()).toBeAttached();

  // A fold keeps the cut of every row whose name and room are unchanged,
  // which after the first cut is all of them: nothing is measured and only
  // the first row's boxes are read, where cutting every name afresh makes
  // thousands of each. The time is loose, as the tree has half as many
  // rows again as the short one.
  const folded = await fold(page);
  expect(folded.measured).toBe(0);
  expect(folded.read).toBeLessThanOrEqual(2);
  expect(folded.time).toBeLessThan(400);
});
