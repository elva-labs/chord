import { expect, test, type Page } from "@playwright/test";
import { installFakeCore, PROJECT, type GitFixture } from "./fake";

/**
 * A Markdown document drawn in the viewer fetches an image from the web
 * only once the user loads it. Until then the image's place says where it
 * is from and shows its address; one click loads it, Load all loads every
 * one, and a document drawn again after a change keeps what was loaded and
 * holds back a new address.
 */

const MOD = "ControlOrMeta";
const AGENT = "section[data-pane='agent']";
const FIXTURE: GitFixture = {
  status: [{ path: "report.md", status: "M", add: 1, del: 1, binary: false }],
  files: ["report.md"],
};
/** A one pixel PNG. */
const PIXEL = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==",
  "base64",
);
const CHART = "https://track.example/chart.png?d=c2VjcmV0";
const LOGO = "https://other.example/logo.png";
const SHOT = "https://track.example/shot.png";
const REPORT = [
  "# Report",
  "",
  `![chart](${CHART})`,
  "",
  `<img src="${LOGO}" alt="logo">`,
  "",
  `![shot](${SHOT})`,
].join("\n");

/** Every request the page sends anywhere but the dev server, each
    answered with a pixel. Read where it reaches the network: Chromium also
    reports a request a frame's policy blocked before it was sent. */
async function watch(page: Page): Promise<string[]> {
  const origin = new URL(test.info().project.use.baseURL!).origin;
  const fetched: string[] = [];
  await page.route(
    (url) => url.origin !== origin,
    (route) => {
      fetched.push(route.request().url());
      return route.fulfill({ status: 200, contentType: "image/png", body: PIXEL });
    },
  );
  return fetched;
}

/** Waits for whatever the page has begun to reach the test. */
async function settle(page: Page) {
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => setTimeout(done, 100))));
}

async function preview(page: Page, markdown: string) {
  await installFakeCore(page, { open: [PROJECT], fixture: FIXTURE });
  await page.goto("/");
  await expect(page.locator(AGENT)).toBeVisible();
  await page.evaluate((text) => {
    (window as unknown as { __markdown?: string }).__markdown = text;
  }, markdown);
  await page.getByTestId("file-tree").getByText("report.md").first().click();
  await expect(page.getByTestId("shell")).toHaveAttribute("data-mode", "reviewing");
  await page.keyboard.press(`${MOD}+p`);
  await page.keyboard.type("preview");
  await page.keyboard.press("Enter");
}

test("fetches an image from the web only once the user loads it", async ({ page }) => {
  const fetched = await watch(page);
  await preview(page, REPORT);
  const document = page.getByTestId("media-document");
  await expect(document.getByRole("heading", { name: "Report" })).toBeVisible();

  const held = document.getByTestId("held-image");
  await expect(held).toHaveCount(3);
  await expect(page.getByTestId("held-all")).toContainText("3 images from the web");
  await expect(document.locator("img")).toHaveCount(0);
  await settle(page);
  expect(fetched).toEqual([]);

  // The place says where the image is from and shows its address whole,
  // inside the document's width.
  const chart = held.first();
  await expect(chart).toBeVisible();
  await expect(chart.locator(".held-what")).toHaveText("The image “chart” from track.example");
  await expect(chart.locator("code.held-address")).toHaveText(CHART);
  // Read in one frame: the viewer may still be sliding in.
  const { area, box } = await document.evaluate((element) => {
    const held = element.querySelector("[data-held]")!;
    return { area: element.getBoundingClientRect().toJSON(), box: held.getBoundingClientRect().toJSON() };
  });
  expect(box.x).toBeGreaterThanOrEqual(area.x);
  expect(box.x + box.width).toBeLessThanOrEqual(area.x + area.width + 0.5);

  // Loaded from the keyboard: that image alone is fetched, and the keyboard
  // moves on to the next one held.
  const load = chart.getByRole("button", { name: "Load the image from track.example" });
  await load.focus();
  await page.keyboard.press("Enter");
  const image = document.getByAltText("chart");
  await expect(image).toHaveJSProperty("complete", true);
  await expect(image).toHaveJSProperty("naturalWidth", 1);
  await expect(held).toHaveCount(2);
  await expect(held.first().getByRole("button", { name: "Load the image from other.example" })).toBeFocused();
  await settle(page);
  expect(fetched).toEqual([CHART]);

  // The document changes on disk and is drawn again: the image loaded
  // stays, and a new address waits.
  const NEW = "https://track.example/new.png?d=bW9yZQ";
  await page.evaluate(
    async ([text]) => {
      (window as unknown as { __markdown?: string }).__markdown = text;
      // The app's own module, as the dev server serves it: the core saw the
      // file change.
      const module: string = "/src/lib/files.svelte.ts";
      const files = (await import(/* @vite-ignore */ module)) as { shownChanged: () => void };
      files.shownChanged();
    },
    [`${REPORT}\n\n![new](${NEW})`],
  );
  await expect(held).toHaveCount(3);
  await expect(held.last().locator("code.held-address")).toHaveText(NEW);
  await expect(document.getByAltText("chart")).toHaveJSProperty("naturalWidth", 1);
  await settle(page);
  expect(fetched.filter((url) => url !== CHART)).toEqual([]);

  // Load all loads every image still held.
  await page.getByTestId("held-load-all").click();
  await expect(held).toHaveCount(0);
  await expect(page.getByTestId("held-all")).toHaveCount(0);
  for (const alt of ["chart", "logo", "shot", "new"])
    await expect(document.getByAltText(alt)).toHaveJSProperty("naturalWidth", 1);
  expect([...new Set(fetched)].sort()).toEqual([CHART, LOGO, NEW, SHOT].sort());
});

test("loads nothing a held image's HTML could reach some other way", async ({ page }) => {
  const fetched = await watch(page);
  await preview(
    page,
    [
      "# Routes",
      "",
      '<picture><source srcset="https://track.example/dark.png"><img src="https://track.example/light.png" alt="pic"></picture>',
      "",
      '<video poster="https://track.example/poster.png"></video> <audio src="https://track.example/a.mp3"></audio>',
      "",
      '<p style="background:url(https://track.example/bg.png)">styled</p> <link rel="prefetch" href="https://track.example/p.png">',
      "",
      '<svg><image href="https://track.example/svg.png"/></svg> <iframe src="https://track.example/frame"></iframe>',
      "",
      "```mermaid",
      'flowchart TD\n  A@{ img: "https://track.example/node.png", label: "A" }',
      "```",
    ].join("\n"),
  );
  const document = page.getByTestId("media-document");
  await expect(document.getByRole("heading", { name: "Routes" })).toBeVisible();
  await expect(document.getByTestId("held-image")).toHaveCount(1);
  await expect(document.getByTestId("held-diagram")).toBeVisible();
  await settle(page);
  expect(fetched).toEqual([]);
});
