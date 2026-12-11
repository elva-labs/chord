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

/** 192 folders in the big folder, each holding 64 files: 12,288 files,
    each folder well short of the most the tree opens of itself, and one
    changed file elsewhere. */
function shape(): string[] {
  const all: string[] = ["src/main.ts"];
  for (let dir = 0; dir < 192; dir++)
    for (let file = 0; file < 64; file++) all.push(`${BIG}/area-${dir}/frame-${file}.png`);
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

type Work = {
  /** Milliseconds from the act to the second frame after it. Logged, never bounded: a shared runner stretches it. */
  time: number;
  /** Text measured on the canvas and boxes read from the page, by which names are cut. */
  measured: number;
  read: number;
  /** Rows the tree put into the page while the act ran. */
  added: number;
};

/** Runs `act` in the page and counts the layout work it caused over the
    next two frames: text measured, boxes read and rows added. The counts
    do not depend on how busy the machine is. */
function counted(page: Page, act: string): Promise<Work> {
  return page.evaluate(
    ({ act, tree }) =>
      new Promise<Work>((done) => {
        const counts = { measured: 0, read: 0, added: 0 };
        const measureText = CanvasRenderingContext2D.prototype.measureText;
        const boxOf = Element.prototype.getBoundingClientRect;
        CanvasRenderingContext2D.prototype.measureText = function (text) {
          counts.measured++;
          return measureText.call(this, text);
        };
        Element.prototype.getBoundingClientRect = function () {
          counts.read++;
          return boxOf.call(this);
        };
        const root = document.querySelector(tree)!;
        const watch = new MutationObserver((records) => {
          for (const record of records)
            for (const node of record.addedNodes)
              if (
                node instanceof Element &&
                (node.matches("[role='treeitem']") ||
                  node.querySelector("[role='treeitem']"))
              )
                counts.added +=
                  node.querySelectorAll("[role='treeitem']").length +
                  (node.matches("[role='treeitem']") ? 1 : 0);
        });
        watch.observe(root, { childList: true, subtree: true });
        const start = performance.now();
        new Function(act)();
        requestAnimationFrame(() =>
          requestAnimationFrame(() => {
            const time = performance.now() - start;
            watch.disconnect();
            CanvasRenderingContext2D.prototype.measureText = measureText;
            Element.prototype.getBoundingClientRect = boxOf;
            done({ time, ...counts });
          }),
        );
      }),
    { act, tree: TREE },
  );
}

test("opening a folder of thousands shows its own entries, none of its folders open", async ({
  page,
}) => {
  await open(page);
  // Thousands of changes beneath: the folder waits to be opened.
  await expect(row(page, BIG)).toHaveAttribute("aria-expanded", "false");
  const took = await counted(
    page,
    `document.getElementById("tree-${BIG}").click()`,
  );
  await expect(row(page, BIG)).toHaveAttribute("aria-expanded", "true");
  await expect(row(page, `${BIG}/area-0`)).toHaveAttribute(
    "aria-expanded",
    "false",
  );
  await expect(row(page, `${BIG}/area-1`)).toHaveAttribute(
    "aria-expanded",
    "false",
  );
  // Its folders' files: none drawn.
  await expect(page.locator(`${TREE} [aria-level='3']`)).toHaveCount(0);
  console.log(`open the folder: ${JSON.stringify(took)}`);
  // Only the folder's own entries are drawn, and only those are measured.
  const shown = await page.locator(`${TREE} [role='treeitem']`).count();
  expect(shown).toBeLessThan(250);
  expect(took.added).toBeLessThanOrEqual(shown);
  expect(took.measured).toBeLessThanOrEqual(shown * 12);
  expect(took.read).toBeLessThanOrEqual(shown + 2);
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
  await expect(row(page, `${BIG}/area-0/frame-0.png`)).toBeVisible();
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
  await expect(row(page, `${BIG}/area-0/frame-0.png`)).toBeVisible();
  const painted = Date.now() - start;

  const tree = page.locator(TREE);
  const drawn = await tree.locator("[role='treeitem']").count();
  console.log(
    `reload to first rows with ${FILES.length} files open: ${painted} ms, ${drawn} rows drawn`,
  );
  expect(drawn).toBeLessThan(200);

  // Halfway down: the rows there are drawn where they belong.
  const scrolled = await counted(
    page,
    `const tree = document.querySelector("${TREE}"); tree.scrollTop = tree.scrollHeight / 2;`,
  );
  console.log(`scroll halfway: ${JSON.stringify(scrolled)}`);
  // A scroll draws the rows now in view and lays out no more than those,
  // never the thousands in the tree.
  const inView = await tree.locator("[role='treeitem']").count();
  expect(inView).toBeLessThan(200);
  expect(scrolled.added).toBeLessThanOrEqual(inView * 2);
  expect(scrolled.measured).toBeLessThanOrEqual(inView * 12);
  expect(scrolled.read).toBeLessThanOrEqual(inView * 2 + 2);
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

test("the tree stays where it was scrolled as its rows change, after a file is selected", async ({
  page,
}) => {
  await open(page);
  await openEveryFolder(page, FILES, BIG);
  const selected = `${BIG}/area-0/frame-3.png`;
  await row(page, selected).click();
  await expect(row(page, selected)).toHaveAttribute("aria-selected", "true");

  const tree = page.locator(TREE);
  await tree.evaluate(async (element) => {
    element.scrollTop = 40_000;
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  });
  const scrolled = await tree.evaluate((element) => element.scrollTop);
  expect(scrolled).toBeGreaterThan(30_000);

  // A folder far from the selection folds, and the tree is read again as
  // the watcher would have it: neither brings the selection back.
  const folded = await tree.evaluate((element) => {
    const view = element.getBoundingClientRect();
    const folder = [...element.querySelectorAll<HTMLElement>("[role='treeitem'][aria-expanded='true']")].find(
      (one) => one.getBoundingClientRect().top > view.top && one.getBoundingClientRect().bottom < view.bottom,
    )!;
    folder.click();
    return folder.id.slice("tree-".length);
  });
  await expect(row(page, folded)).toHaveAttribute("aria-expanded", "false");
  await page.evaluate(() => (window as unknown as { __gitChanged: () => void }).__gitChanged());
  await page.evaluate(() => new Promise((done) => setTimeout(done, 300)));
  expect(await tree.evaluate((element) => element.scrollTop)).toBe(scrolled);
});

test("a read of the tree that did not move carries nothing", async ({ page }) => {
  await open(page);
  const sent = () => page.evaluate(() => (window as unknown as { __treeSent?: number }).__treeSent ?? 0);
  const before = await sent();
  expect(before).toBeGreaterThanOrEqual(FILES.length);
  await page.evaluate(() => (window as unknown as { __gitChanged: () => void }).__gitChanged());
  await page.evaluate(() => new Promise((done) => setTimeout(done, 300)));
  expect(await sent()).toBe(before);
});

test("a read after one file changed carries that file alone, and the tree shows it", async ({
  page,
}) => {
  await open(page);
  const sent = () => page.evaluate(() => (window as unknown as { __treeSent?: number }).__treeSent ?? 0);
  const before = await sent();
  // The fake's fixture, changed in place as a spec would change it.
  await page.evaluate(() => {
    const fixture = (window as unknown as { __fixture: { fixture: { status: { path: string; add: number }[] } } })
      .__fixture.fixture;
    fixture.status.find((file) => file.path === "src/main.ts")!.add = 9;
    (window as unknown as { __gitChanged: () => void }).__gitChanged();
  });
  await expect(row(page, "src/main.ts").getByTestId("tree-stat")).toHaveText("+9");
  expect(await sent()).toBe(before + 1);
});

test("the field for a new file sits after the last row of its folder, out of view or not", async ({
  page,
}) => {
  await open(page);
  await openEveryFolder(page, FILES, BIG);
  await expect(row(page, BIG)).toBeVisible();
  await page.locator(TREE).focus();
  await page.keyboard.press("ControlOrMeta+Shift+E");
  await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "editing");
  // The folder's 12,480 rows run far past the rows drawn.
  await row(page, BIG).click({ button: "right" });
  await page.getByTestId("row-menu-new-file").click();
  const field = page.getByTestId("name-row");
  await expect(page.getByTestId("name-field")).toBeFocused();
  await expect(field).toBeInViewport();

  // Sorted by name, area-99 is its last folder and frame-9 that folder's
  // last file; src follows the big folder's chain.
  const last = row(page, `${BIG}/area-99/frame-9.png`);
  const next = row(page, "src");
  await expect(last).toBeVisible();
  await expect(next).toBeVisible();
  const above = (await last.boundingBox())!;
  const at = (await field.boundingBox())!;
  const below = (await next.boundingBox())!;
  expect(at.y).toBeCloseTo(above.y + above.height, 0);
  expect(below.y).toBeCloseTo(at.y + at.height, 0);
});

test("PageDown and PageUp move the cursor a view of rows at a time", async ({ page }) => {
  await open(page);
  await openEveryFolder(page, FILES, BIG);
  const tree = page.locator(TREE);
  await tree.focus();
  await page.keyboard.press("Home");
  const cursorRow = () => tree.locator(".row.cursor");
  await expect(cursorRow()).toBeInViewport();
  const ids = async () =>
    tree.evaluate((element) => [...element.querySelectorAll("[role='treeitem']")].map((r) => r.id));
  const index = async () => {
    const id = await tree.getAttribute("aria-activedescendant");
    const first = await tree.evaluate((element) => {
      const top = element.querySelector<HTMLElement>("[role='treeitem']")!.getBoundingClientRect();
      const pad = parseFloat(getComputedStyle(element).paddingTop);
      const from = top.top - element.getBoundingClientRect().top + element.scrollTop - pad;
      return Math.round(from / top.height);
    });
    return first + (await ids()).indexOf(id!);
  };
  await page.keyboard.press("PageDown");
  const rowsInPage = await index();
  // Most of a view, short of a row.
  const viewRows = await tree.evaluate(
    (element) =>
      element.clientHeight / element.querySelector("[role='treeitem']")!.getBoundingClientRect().height,
  );
  expect(rowsInPage).toBeGreaterThan(viewRows / 2);
  expect(rowsInPage).toBeLessThan(viewRows);
  await page.keyboard.press("PageDown");
  await expect(cursorRow()).toBeInViewport();
  expect(await index()).toBe(rowsInPage * 2);
  await page.keyboard.press("PageUp");
  await expect(cursorRow()).toBeInViewport();
  expect(await index()).toBe(rowsInPage);
});

test("each row says where it stands among its folder's rows", async ({ page }) => {
  await open(page);
  await row(page, BIG).click();
  // 192 folders.
  await expect(row(page, `${BIG}/area-0`)).toHaveAttribute("aria-posinset", "1");
  await expect(row(page, `${BIG}/area-0`)).toHaveAttribute("aria-setsize", "192");
  await expect(row(page, `${BIG}/area-1`)).toHaveAttribute("aria-posinset", "2");
});

test("names scrolled into view are cut before the frame is painted", async ({ page }) => {
  // Long names, every one wider than the tree.
  const long = "a-very-long-name-of-a-mockup-screenshot-that-runs-past-the-tree";
  const files = Array.from({ length: 3000 }, (_, at) => `shots/${long}-${at}.png`);
  await installFakeCore(page, {
    fixture: {
      files,
      status: files.map((path) => ({ path, status: "A", add: 0, del: 0, binary: true })),
    },
  });
  await page.goto("/");
  await openEveryFolder(page, files, "shots");
  await expect(row(page, files[0])).toBeVisible();
  // The scroll event comes in the frame's own steps, before its animation
  // frame callbacks; what the tree asks for in answer to it runs ahead of
  // a callback asked for after it, and the frame is painted once both ran.
  const overflowing = await page.locator(TREE).evaluate(
    (element) =>
      new Promise<number>((done) => {
        element.addEventListener(
          "scroll",
          () =>
            requestAnimationFrame(() => {
              const view = element.getBoundingClientRect();
              const names = [...element.querySelectorAll<HTMLElement>(".row .name")].filter((name) => {
                const box = name.getBoundingClientRect();
                return box.bottom > view.top && box.top < view.bottom;
              });
              done(names.filter((name) => name.scrollWidth > name.clientWidth + 1).length);
            }),
          { once: true },
        );
        element.scrollTop = element.scrollHeight / 2;
      }),
  );
  expect(overflowing).toBe(0);
});
