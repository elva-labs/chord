import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, openEveryFolder, paletteChoice } from "./fake";

/**
 * A folder of thousands of new files, the shape of a folder of mockups
 * nobody has committed: 192 entries in it, about 12,300 below. Opening it
 * shows its own entries and none of its folders opened, and with every
 * folder open the tree draws the rows in view, not all of them, so it
 * opens and scrolls without holding the window.
 */

const TREE = "[data-testid='file-tree']";
const BIG = ".claude/mockups/v2";

/** 38 folders and 154 files in the big folder, each folder holding 8
    folders of 40 files: 12,314 files, and one changed file elsewhere. */
function shape(): string[] {
  const all: string[] = ["src/main.ts"];
  for (let file = 0; file < 154; file++) all.push(`${BIG}/shot-${file}.png`);
  for (let dir = 0; dir < 38; dir++)
    for (let sub = 0; sub < 8; sub++)
      for (let file = 0; file < 40; file++)
        all.push(`${BIG}/area-${dir}/part-${sub}/frame-${file}.png`);
  return all;
}

const FILES = shape();

async function open(page: Page) {
  await installFakeCore(page, {
    fixture: {
      files: FILES,
      // A new file each, as git calls a file it does not track.
      status: FILES.map((path) => ({
        path,
        status: path === "src/main.ts" ? "M" : "A",
        add: path === "src/main.ts" ? 3 : 0,
        del: 0,
        binary: path !== "src/main.ts",
      })),
    },
  });
  await page.goto("/");
  await expect(
    page.locator(TREE).getByText("main.ts", { exact: true }),
  ).toBeVisible();
}

const row = (page: Page, path: string) =>
  page.locator(`${TREE} [id='tree-${path}']`);

/** Milliseconds from `act` to the second frame after it. */
function timed(page: Page, act: string): Promise<number> {
  return page.evaluate(
    (act) =>
      new Promise<number>((done) => {
        const start = performance.now();
        new Function(act)();
        requestAnimationFrame(() =>
          requestAnimationFrame(() => done(performance.now() - start)),
        );
      }),
    act,
  );
}

test("opening a folder of thousands shows its own entries, none of its folders open", async ({
  page,
}) => {
  await open(page);
  // Thousands of changes beneath: the folder waits to be opened.
  await expect(row(page, BIG)).toHaveAttribute("aria-expanded", "false");
  const took = await timed(
    page,
    `document.getElementById("tree-${BIG}").click()`,
  );
  await expect(row(page, BIG)).toHaveAttribute("aria-expanded", "true");
  await expect(row(page, `${BIG}/area-0`)).toHaveAttribute(
    "aria-expanded",
    "false",
  );
  await expect(row(page, `${BIG}/area-37`)).toHaveAttribute(
    "aria-expanded",
    "false",
  );
  await expect(page.locator(`${TREE} [aria-level='5']`)).toHaveCount(0);
  console.log(`open the folder: ${took.toFixed(0)} ms`);
  expect(took).toBeLessThan(500);
});

test("closing a folder keeps what was open below it for when it opens again", async ({
  page,
}) => {
  await open(page);
  await row(page, BIG).click();
  await row(page, `${BIG}/area-0`).click();
  await expect(row(page, `${BIG}/area-0`)).toHaveAttribute(
    "aria-expanded",
    "true",
  );
  await row(page, BIG).click();
  await expect(row(page, `${BIG}/area-0`)).toHaveCount(0);
  await row(page, BIG).click();
  await expect(row(page, `${BIG}/area-0`)).toHaveAttribute(
    "aria-expanded",
    "true",
  );
  await expect(row(page, `${BIG}/area-1`)).toHaveAttribute(
    "aria-expanded",
    "false",
  );
});

test("Collapse all folders in the palette closes every folder, those open of themselves too", async ({
  page,
}) => {
  await open(page);
  await expect(row(page, "src")).toHaveAttribute("aria-expanded", "true");
  await row(page, BIG).click();
  await row(page, `${BIG}/area-0`).click();
  await page.keyboard.press("ControlOrMeta+Shift+P");
  await page.keyboard.type("Collapse all");
  await paletteChoice(page, "Collapse all folders").click();
  await expect(row(page, "src")).toHaveAttribute("aria-expanded", "false");
  await expect(row(page, BIG)).toHaveAttribute("aria-expanded", "false");
  await expect(page.locator(`${TREE} [role='treeitem']`)).toHaveCount(2);
  // Nothing opened inside is kept: the folder opens on its own entries.
  await row(page, BIG).click();
  await expect(row(page, `${BIG}/area-0`)).toHaveAttribute(
    "aria-expanded",
    "false",
  );
});

test("every folder open, the tree draws what is in view and scrolls within a frame or two", async ({
  page,
}) => {
  await open(page);
  // Every folder kept open for the project, as if each had been opened.
  const start = Date.now();
  await openEveryFolder(page, FILES, BIG);
  await expect(row(page, `${BIG}/area-0/part-0/frame-0.png`)).toBeVisible();
  const painted = Date.now() - start;

  const tree = page.locator(TREE);
  const drawn = await tree.locator("[role='treeitem']").count();
  console.log(
    `reload to first rows with ${FILES.length} files open: ${painted} ms, ${drawn} rows drawn`,
  );
  expect(drawn).toBeLessThan(200);
  expect(painted).toBeLessThan(5000);

  // Halfway down: the rows there are drawn where they belong.
  const scrolled = await timed(
    page,
    `const tree = document.querySelector("${TREE}"); tree.scrollTop = tree.scrollHeight / 2;`,
  );
  console.log(`scroll halfway: ${scrolled.toFixed(0)} ms`);
  expect(scrolled).toBeLessThan(200);
  const box = (await tree.boundingBox())!;
  const middle = await page.evaluate(
    ({ x, y }) =>
      document.elementFromPoint(x, y)?.closest("[role='treeitem']")?.id ?? null,
    { x: box.x + box.width / 2, y: box.y + box.height / 2 },
  );
  expect(middle).toMatch(/^tree-\.claude\/mockups\/v2\/area-\d+/);

  // The keyboard walks to the end, past the sections under the tree, and
  // back up to its last row, which comes into view.
  await tree.focus();
  await page.keyboard.press("End");
  for (let step = 0; step < 5; step++) {
    if ((await tree.getAttribute("aria-activedescendant"))?.startsWith("tree-"))
      break;
    await page.keyboard.press("ArrowUp");
  }
  await expect(tree).toHaveAttribute(
    "aria-activedescendant",
    "tree-src/main.ts",
  );
  await expect(row(page, "src/main.ts")).toBeInViewport();
  await page.keyboard.press("Home");
  await expect(tree.locator("[role='treeitem']").first()).toBeInViewport();
});
