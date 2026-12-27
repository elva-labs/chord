import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

/**
 * The frame of a page, one the agent presented or a plugin's, is as tall as
 * the page and never taller than the pane shows at once: a short page is
 * fitted and followed as it changes, and any other stops there and scrolls
 * inside, however its height comes about.
 */

const doc = (style: string, body: string) =>
  `<!doctype html><html><head><style>*{box-sizing:border-box}body{margin:0}${style}</style></head><body>${body}</body></html>`;

/** A canvas a script makes as tall as its window, each time `when` says. */
const canvas = (when: string) =>
  doc(
    "canvas{display:block;width:100%}",
    `<canvas id="first"></canvas><script>var c=document.querySelector("canvas");function size(){if(c.height!==innerHeight){c.height=innerHeight;c.style.height=innerHeight+"px"}}size();${when}</script>`,
  );

const PAGES = {
  stage: doc(
    "#first{min-height:100vh;display:grid;place-items:center;background:#223}#card{width:200px;height:120px;background:#fff}",
    '<div id="first"><div id="card"></div></div>',
  ),
  fixed: doc("#first{position:fixed;inset:0;background:#223}", '<div id="first"></div>'),
  cardThenMore: doc(
    "#first{height:100vh;background:#112}#after{height:500px}",
    '<div id="first"></div><div id="after">After</div>',
  ),
  canvasOnResize: canvas('addEventListener("resize",size)'),
  canvasEachFrame: canvas("(function again(){size();requestAnimationFrame(again)})()"),
  rows: doc(
    "#go{display:block;height:40px}.row{height:20px}",
    `<button id="go" onclick="var n=0,t=setInterval(function(){var d=document.createElement('div');d.className='row';document.body.append(d);if(++n===80){clearInterval(t);document.body.dataset.done=''}},16)">Go</button>`,
  ),
  transition: doc(
    "#first{height:300px;transition:height .6s}#first.tall{height:1200px}",
    `<div id="first" onclick="this.classList.toggle('tall')" ontransitionend="document.body.dataset.done=this.className"></div>`,
  ),
  pulse: doc(
    "#first{animation:pulse .5s linear infinite alternate}@keyframes pulse{from{height:200px}to{height:600px}}",
    '<div id="first"></div>',
  ),
  fills: doc(
    "html,body{height:100%}#first{height:1200px}",
    `<div id="first" onclick="this.style.height=this.offsetHeight>innerHeight?innerHeight-6+'px':'300px'"></div>`,
  ),
  long: doc("#first{height:3000px}#after{height:50px}", '<div id="first"></div><div id="after">End</div>'),
  short: doc("#first{height:240px}", '<div id="first"></div>'),
};
type Name = keyof typeof PAGES;

/** The two places a page is drawn in a frame. */
const HOSTS = {
  presented: {
    frame: "media-page",
    show: (page: Page, name: Name) => present(page, name),
    inner: (page: Page) => page.getByTestId("media-page").contentFrame().locator("iframe").contentFrame(),
  },
  plugin: {
    frame: "plugin-page",
    show: (page: Page, name: Name) =>
      page.evaluate(
        ({ project, html }) =>
          (window as unknown as { __pluginView: (event: unknown) => void }).__pluginView({
            source: "src-1",
            plugin: "github",
            project,
            width: "wide",
            html,
            open: true,
          }),
        { project: PROJECT, html: PAGES[name] },
      ),
    inner: (page: Page) => page.getByTestId("plugin-page").contentFrame(),
  },
};

const path = (name: string) => `${PROJECT}/out/${name}.html`;

async function present(page: Page, ...names: Name[]) {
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

test.beforeEach(async ({ page }) => {
  await installFakeCore(page);
  await page.addInitScript(
    (pages) => {
      (window as unknown as Record<string, unknown>).__pages = pages;
    },
    Object.fromEntries(Object.entries(PAGES).map(([name, html]) => [path(name), html])),
  );
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
});

/** How tall a frame may be: what the pane shows under the bar at its top,
    less the padding around what it holds. */
const roomIn = (page: Page) =>
  page.getByTestId("viewer").evaluate((pane) => {
    const bar = pane.querySelector(":scope > .bar")!.getBoundingClientRect().height;
    const stack = pane.querySelector("[data-testid='media-stack']");
    const style = stack === null ? null : getComputedStyle(stack);
    const padding = style === null ? 0 : parseFloat(style.paddingTop) + parseFloat(style.paddingBottom);
    return Math.floor(pane.clientHeight - bar - padding);
  });

/** Notes the height of the frame called `id` at every frame drawn from now
    on, each height once until it changes. */
const record = (page: Page, id: string) =>
  page.evaluate((id) => {
    const w = window as unknown as { __heights: number[] };
    const heights: number[] = (w.__heights = []);
    const look = () => {
      if (w.__heights !== heights) return;
      const tall = document.querySelector<HTMLElement>(`[data-testid='${id}']`)?.offsetHeight;
      if (tall !== undefined && tall !== heights.at(-1)) heights.push(tall);
      requestAnimationFrame(look);
    };
    look();
  }, id);

const recorded = (page: Page) =>
  page.evaluate(() => (window as unknown as { __heights: number[] }).__heights);

/** Time for `settled`: a slow machine takes seconds to draw its frames. */
const SETTLING = { timeout: 15_000 };

/** The frame's height once it has held for twenty frames drawn. */
const settled = (page: Page, id: string, at = 0) =>
  page
    .getByTestId(id)
    .nth(at)
    .evaluate(
      (frame: HTMLElement) =>
        new Promise<number>((resolve) => {
          let last = frame.offsetHeight;
          let still = 0;
          const look = () => {
            still = frame.offsetHeight === last ? still + 1 : 0;
            last = frame.offsetHeight;
            if (still >= 20) resolve(last);
            else requestAnimationFrame(look);
          };
          requestAnimationFrame(look);
        }),
    );

const rising = (heights: number[]) => heights.every((tall, i) => i === 0 || tall >= heights[i - 1]);

for (const [host, { frame, show, inner }] of Object.entries(HOSTS)) {
  test.describe(`the frame of a ${host} page`, () => {
    for (const name of [
      "stage",
      "fixed",
      "cardThenMore",
      "canvasOnResize",
      "canvasEachFrame",
      "long",
    ] as const) {
      test(`stops at what the pane shows, and follows it: ${name}`, async ({ page }) => {
        await record(page, frame);
        await show(page, name);
        await expect(inner(page).locator("#first")).toBeVisible();
        const room = await roomIn(page);
        await expect.poll(() => settled(page, frame), SETTLING).toBe(room);
        expect(Math.max(...(await recorded(page)))).toBeLessThanOrEqual(room);

        for (const height of [700, 860]) {
          await page.setViewportSize({ width: 1440, height });
          await expect
            .poll(async () => (await settled(page, frame)) - (await roomIn(page)), SETTLING)
            .toBe(0);
        }
        expect(await roomIn(page)).not.toBe(room);
      });
    }

    test("scrolls a taller page inside, and keeps its height while scrolled", async ({ page }) => {
      await show(page, "long");
      const after = inner(page).locator("#after");
      await expect(after).toBeAttached();
      const room = await roomIn(page);
      await expect.poll(() => settled(page, frame), SETTLING).toBe(room);
      await expect(after).not.toBeInViewport();
      await inner(page).locator("html").evaluate(() => scrollTo(0, document.body.scrollHeight));
      await expect(after).toBeInViewport();
      // The page is measured again as it changes, scrolled as it is.
      await after.evaluate((element) => (element.style.height = "60px"));
      expect(await settled(page, frame)).toBe(room);
    });

    test("fits a short page exactly", async ({ page }) => {
      await show(page, "short");
      // Its block, the 16 px kept under a page's last block, and 2 px more.
      await expect.poll(() => settled(page, frame), SETTLING).toBe(240 + 16 + 2);
      expect(
        await inner(page)
          .locator("html")
          .evaluate(() => document.documentElement.scrollHeight <= innerHeight),
      ).toBe(true);
    });

    test("never shrinks while a script adds rows", async ({ page }) => {
      await show(page, "rows");
      await expect.poll(() => settled(page, frame), SETTLING).toBe(120);
      await record(page, frame);
      await inner(page).locator("#go").click();
      await expect(inner(page).locator("body[data-done]")).toBeAttached();
      const room = await roomIn(page);
      await expect.poll(() => settled(page, frame), SETTLING).toBe(room);
      const heights = await recorded(page);
      expect(heights.length).toBeGreaterThan(3);
      expect(rising(heights), heights.join(", ")).toBe(true);
      expect(heights.at(-1)).toBe(room);
    });

    test("grows and shrinks one way with a page's transition", async ({ page }) => {
      await show(page, "transition");
      await expect.poll(() => settled(page, frame), SETTLING).toBe(318);
      const room = await roomIn(page);

      await record(page, frame);
      await inner(page).locator("#first").click({ position: { x: 5, y: 5 } });
      await expect(inner(page).locator("body[data-done='tall']")).toBeAttached();
      await expect.poll(() => settled(page, frame), SETTLING).toBe(room);
      const up = await recorded(page);
      expect(rising(up), up.join(", ")).toBe(true);

      await record(page, frame);
      await inner(page).locator("#first").click({ position: { x: 5, y: 5 } });
      await expect(inner(page).locator("body[data-done='']")).toBeAttached();
      await expect.poll(() => settled(page, frame), SETTLING).toBe(318);
      const down = await recorded(page);
      expect(rising([...down].reverse()), down.join(", ")).toBe(true);
    });

    test("follows what a page that fills its window holds", async ({ page }) => {
      await show(page, "fills");
      const block = inner(page).locator("#first");
      await expect(block).toBeVisible();
      const room = await roomIn(page);
      await expect.poll(() => settled(page, frame), SETTLING).toBe(room);
      // Just short of the window, which leaves the frame as it is.
      await block.click({ position: { x: 5, y: 5 } });
      expect(await settled(page, frame)).toBe(room);
      await block.click({ position: { x: 5, y: 5 } });
      await expect.poll(() => settled(page, frame), SETTLING).toBe(318);
    });

    test("goes with a pulsing box, and nowhere else", async ({ page }) => {
      await show(page, "pulse");
      await expect(inner(page).locator("#first")).toBeVisible();
      // The first report has come once the frame is shorter than its pane.
      const room = await roomIn(page);
      await expect
        .poll(() => page.getByTestId(frame).evaluate((f: HTMLElement) => f.offsetHeight))
        .toBeLessThan(room);
      await record(page, frame);
      /** How often the box has turned, down below 350 and up above 500. */
      const turns = (heights: number[]) => {
        let low: boolean | null = null;
        let count = 0;
        for (const tall of heights) {
          const now: boolean | null = tall < 350 ? true : tall > 500 ? false : low;
          if (low !== null && now !== low) count += 1;
          low = now;
        }
        return count;
      };
      // A machine that draws a few frames a second misses some of the turns,
      // so the count has several times the three seconds that six take.
      await expect
        .poll(async () => turns(await recorded(page)), { timeout: 15_000 })
        .toBeGreaterThanOrEqual(6);
      const heights = await recorded(page);
      expect(Math.min(...heights)).toBeGreaterThanOrEqual(218);
      expect(Math.max(...heights)).toBeLessThanOrEqual(Math.min(618, room));
    });
  });
}

test("a card as tall as the viewport fills the frame, with what follows it scrolled to", async ({
  page,
}) => {
  await present(page, "cardThenMore");
  const { inner, frame } = HOSTS.presented;
  await expect(inner(page).locator("#first")).toBeVisible();
  const room = await roomIn(page);
  await expect.poll(() => settled(page, frame), SETTLING).toBe(room);
  // The frame's border is drawn around the page.
  expect((await inner(page).locator("#first").boundingBox())!.height).toBe(room - 2);
  const after = inner(page).locator("#after");
  await expect(after).not.toBeInViewport();
  await inner(page).locator("html").evaluate(() => scrollTo(0, document.body.scrollHeight));
  await expect(after).toBeInViewport();
});

test("several pages presented at once are each held to the pane", async ({ page }) => {
  // A sibling can send its height before another frame has its child.
  // Listen in the app window alone, outside the sandboxed documents.
  const errors = await page.evaluateHandle(() => {
    const messages: string[] = [];
    window.addEventListener("error", (event) => messages.push(event.message));
    return messages;
  });
  await present(page, "stage", "short", "long");
  await expect(page.getByTestId("media-page")).toHaveCount(3);
  const room = await roomIn(page);
  for (const [at, tall] of [room, 258, room].entries())
    await expect.poll(() => settled(page, "media-page", at), SETTLING).toBe(tall);
  expect(await errors.jsonValue()).toEqual([]);
});

test("a plugin's page as tall as the pane leaves the pane nothing to scroll", async ({ page }) => {
  await HOSTS.plugin.show(page, "stage");
  await expect(HOSTS.plugin.inner(page).locator("#first")).toBeVisible();
  await expect.poll(() => settled(page, "plugin-page"), SETTLING).toBe(await roomIn(page));
  expect(
    await page.getByTestId("viewer").evaluate((pane) => pane.scrollHeight - pane.clientHeight),
  ).toBe(0);
});
