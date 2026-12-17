import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

/**
 * The frame of a presented page fits a page with a height of its own, and
 * is as tall as the pane can show for one laid out by the viewport, which
 * then scrolls inside.
 */

const doc = (style: string, body: string) =>
  `<!doctype html><html><head><style>*{box-sizing:border-box}body{margin:0}${style}</style></head><body>${body}</body></html>`;

const STAGE = doc(
  ".stage{min-height:100vh;display:grid;place-items:center;background:#223}.card{width:200px;height:120px;background:#fff}",
  '<div class="stage"><div class="card" id="card"></div></div>',
);
const CARD_THEN_MORE = doc(
  "#card{height:100vh;background:#112}#after{height:500px}",
  '<div id="card"></div><div id="after">After</div>',
);
const OWN = doc(
  "#block{height:1300px}",
  `<div id="block"></div><button id="add" onclick="var d=document.createElement('div');d.style.height='300px';document.body.append(d)">Add</button>`,
);

const path = (name: string) => `${PROJECT}/out/${name}.html`;

test.beforeEach(async ({ page }) => {
  await installFakeCore(page);
  await page.addInitScript(
    (pages) => {
      (window as unknown as Record<string, unknown>).__pages = pages;
    },
    { [path("stage")]: STAGE, [path("more")]: CARD_THEN_MORE, [path("own")]: OWN },
  );
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
});

async function present(page: Page, ...names: string[]) {
  await page.evaluate(
    ([files, cwd]) =>
      (window as unknown as { __presentRequest: (request: unknown) => void }).__presentRequest({
        files,
        caption: "Pages.",
        cwd,
      }),
    [names.map(path), PROJECT] as const,
  );
}

/** Each frame's height once none has changed for twenty frames running. */
async function settled(page: Page, count: number) {
  await expect(page.getByTestId("media-page")).toHaveCount(count);
  for (let i = 0; i < count; i++)
    await expect(inner(page, i).locator("body > *").first()).toBeAttached();
  return page.evaluate(
    () =>
      new Promise<number[]>((resolve) => {
        const read = () =>
          [...document.querySelectorAll<HTMLElement>("[data-testid='media-page']")].map(
            (frame) => frame.offsetHeight,
          );
        let last = read();
        let still = 0;
        const look = () => {
          const now = read();
          still = String(now) === String(last) ? still + 1 : 0;
          last = now;
          if (still >= 20) resolve(now);
          else requestAnimationFrame(look);
        };
        requestAnimationFrame(look);
      }),
  );
}

const inner = (page: Page, at = 0) =>
  page.getByTestId("media-page").nth(at).contentFrame().locator("iframe").contentFrame();

/** What of the pane shows a frame: its height under the bar at its top. */
const visible = (page: Page) =>
  page.getByTestId("media-stack").evaluate((stack) => {
    const pane = stack.parentElement!;
    const bar = pane.querySelector<HTMLElement>(":scope > .bar");
    return Math.floor(pane.clientHeight - (bar?.getBoundingClientRect().height ?? 0));
  });

test("a page with a stage as tall as the viewport gets the pane's height", async ({ page }) => {
  await present(page, "stage");
  const room = await visible(page);
  await expect.poll(() => settled(page, 1)).toEqual([room]);

  // The card is in the middle of what the pane shows, and the frame
  // follows the pane.
  const card = (await inner(page).locator("#card").boundingBox())!;
  const frame = (await page.getByTestId("media-page").boundingBox())!;
  expect(Math.abs(card.y + card.height / 2 - (frame.y + frame.height / 2))).toBeLessThan(2);
  await page.setViewportSize({ width: 1440, height: 700 });
  await expect.poll(() => visible(page)).toBeLessThan(room);
  await expect.poll(async () => (await settled(page, 1))[0] - (await visible(page))).toBe(0);
});

test("a card as tall as the viewport is as tall as the pane, with what follows it scrolled to", async ({
  page,
}) => {
  await present(page, "more");
  const room = await visible(page);
  await expect.poll(() => settled(page, 1)).toEqual([room]);
  // The frame's border is drawn around the page.
  expect((await inner(page).locator("#card").boundingBox())!.height).toBe(room - 2);

  const after = inner(page).locator("#after");
  await expect(after).not.toBeInViewport();
  await inner(page).locator("html").evaluate(() => scrollTo(0, document.body.scrollHeight));
  await expect(after).toBeInViewport();
  expect(await settled(page, 1)).toEqual([room]);
});

test("a page with a height of its own is fitted, and again when it grows", async ({ page }) => {
  await present(page, "own");
  const fits = () =>
    inner(page)
      .locator("html")
      .evaluate(() => document.documentElement.scrollHeight <= innerHeight);
  await expect.poll(async () => (await settled(page, 1))[0]).toBeGreaterThan(1300);
  const before = (await settled(page, 1))[0];
  expect(before).toBeLessThan(1400);
  expect(await fits()).toBe(true);

  await inner(page).locator("#add").click();
  await expect.poll(async () => (await settled(page, 1))[0]).toBeGreaterThan(before + 280);
  expect((await settled(page, 1))[0]).toBeLessThan(before + 320);
  expect(await fits()).toBe(true);
});

test("several pages presented at once each settle", async ({ page }) => {
  await present(page, "stage", "own", "more");
  const room = await visible(page);
  await expect
    .poll(async () => {
      const [stage, own, more] = await settled(page, 3);
      return [stage, own > 1300 && own < 1400, more];
    })
    .toEqual([room, true, room]);
});
