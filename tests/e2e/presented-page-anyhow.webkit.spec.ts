import { expect, test, type Page } from "@playwright/test";
import { FRAME_ROOT, PROJECT, installFakeCore } from "./fake";

/**
 * A presented page that links a stylesheet above its folder and a script
 * file beside it draws narrow, with both listed and Load anyhow offered;
 * after the click it draws again with both loaded, says so, and lists only
 * what the click still could not load. Presenting it again draws it narrow
 * again. The fake core gives each drawing a base of the form the app
 * serves one at on Windows, and this spec answers for those addresses with
 * a route: a request that reaches it was let through by the page's policy.
 */

const PAGE = `${PROJECT}/mockups/site/index.html`;
const TOKEN = Buffer.from(PAGE).toString("base64").replace(/[^a-z0-9]/gi, "");
/** An address under a drawing: the drawing's number, then the path. */
const DRAWN = new RegExp(`^http://chord-page\\.localhost/${TOKEN}-(\\d+)/(.*)$`);

const HTML = `<!doctype html>
<html><head>
<script>
// What the window tells the page of what did not load, kept from the start.
var heard = [];
function drawHeard() {
  var list = document.getElementById("heard");
  if (!list) return;
  list.textContent = "";
  heard.forEach(function (line) {
    var li = document.createElement("li");
    li.textContent = line;
    list.appendChild(li);
  });
}
addEventListener("message", function (e) {
  var d = e.data && e.data.workbenchWhy;
  if (!d) return;
  heard.push(d.name + " | " + d.why);
  drawHeard();
});
addEventListener("DOMContentLoaded", drawHeard);
</script>
<link rel="stylesheet" href="../styles/x.css">
<link rel="stylesheet" href="../../../outside.css">
</head><body>
<h1 id="title">A mockup</h1>
<p id="ran">waiting</p>
<p id="late">waiting</p>
<ul id="heard"></ul>
<script src="x.js"></script>
<script>
// Once its script file has run, the page asks for one it never named on
// the list.
setTimeout(function () {
  if (document.getElementById("ran").textContent !== "ran") return;
  var late = document.createElement("script");
  late.src = "late.js";
  document.body.appendChild(late);
}, 50);
</script>
</body></html>`;

/** What the core says the page could load anyhow. */
const ANYHOW = {
  folder: ["mockups", "site"],
  files: [
    { file: "../styles/x.css", refused: null },
    { file: "x.js", refused: null },
    { file: "late.js", refused: null },
    { file: "../../../outside.css", refused: "is outside the project the page is in" },
  ],
};

const TEAL = "rgb(0, 128, 128)";

/** The paths under a drawing that were asked for, by the drawing. */
async function serve(page: Page) {
  const asked: string[] = [];
  await page.route("http://chord-page.localhost/**", (route) => {
    const url = route.request().url();
    if (url.startsWith(FRAME_ROOT)) return route.fallback();
    asked.push(url);
    const path = DRAWN.exec(url)?.[2];
    if (path === "mockups/styles/x.css") return route.fulfill({ contentType: "text/css", body: `h1{color:${TEAL}}` });
    if (path === "mockups/site/late.js")
      return route.fulfill({
        contentType: "text/javascript",
        body: `document.getElementById("late").textContent = "ran";`,
      });
    if (path === "mockups/site/x.js")
      return route.fulfill({
        contentType: "text/javascript",
        body: `document.getElementById("ran").textContent = "ran";`,
      });
    return route.fulfill({ status: 404, contentType: "text/plain", body: "is not there" });
  });
  return asked;
}

test.beforeEach(async ({ page }) => {
  await installFakeCore(page);
  await page.addInitScript(
    ([path, html, anyhow]) => {
      const w = window as unknown as Record<string, unknown>;
      w.__pages = { [path as string]: html };
      w.__pageAnyhow = { [path as string]: anyhow };
      // Why the core refuses the script in the narrow drawing, which the
      // window asks when the page tells it the script failed to load.
      w.__pageRefusals = {
        "x.js": "is not a kind a page loads: images, stylesheets, fonts, audio and video",
      };
    },
    [PAGE, HTML, ANYHOW] as const,
  );
  await page.goto("/");
  await expect(page.locator("section[data-pane='agent']")).toBeVisible();
});

async function present(page: Page) {
  await page.evaluate(
    ([path, cwd]) =>
      (window as unknown as { __presentRequest: (request: unknown) => void }).__presentRequest({
        files: [path],
        caption: "The mockup.",
        cwd,
      }),
    [PAGE, PROJECT],
  );
}

const inner = (page: Page) => page.frameLocator("[data-testid='media-page']").frameLocator("iframe");
const colour = (page: Page) =>
  inner(page)
    .locator("#title")
    .evaluate((h1) => getComputedStyle(h1).color);

/** Whether the page drew narrow: unstyled, its script not run, the two
    files listed and Load anyhow offered, and nothing said of anyhow. */
async function drawnNarrow(page: Page) {
  await expect(inner(page).locator("#title")).toHaveText("A mockup");
  const missed = page.getByTestId("media-page-missed");
  await expect(missed).toContainText("../styles/x.css is outside the page's folder");
  // A browser tells of the script as failed or as blocked, whichever it
  // reports first; either way it is listed.
  await expect(missed).toContainText(/x\.js is (a script from a file|not a kind a page loads)/);
  await expect(page.getByTestId("media-page-load-anyhow")).toHaveText("Load 2 anyhow");
  expect(await colour(page)).not.toBe(TEAL);
  await expect(inner(page).locator("#ran")).toHaveText("waiting");
  await expect(page.getByTestId("media-page-anyhow")).toHaveCount(0);
}

test("loads a page's files above its folder and its script once the user says load anyhow, for that presentation", async ({
  page,
}) => {
  const asked = await serve(page);
  await present(page);
  await drawnNarrow(page);
  // The narrow drawing's policy stopped both before a request was made.
  expect(asked).toEqual([]);

  await page.getByTestId("media-page-load-anyhow").click();
  await expect.poll(() => colour(page)).toBe(TEAL);
  await expect(inner(page).locator("#ran")).toHaveText("ran");
  const said = page.getByTestId("media-page-anyhow");
  await expect(said).toBeVisible();
  await expect(said).toHaveText("Loaded anyhow for this presentation: 2 files");
  // It sits under the page, not over it.
  const frame = (await page.getByTestId("media-page").boundingBox())!;
  expect((await said.boundingBox())!.y).toBeGreaterThanOrEqual(frame.y + frame.height);

  // What the click could not load stays listed with the core's reason;
  // what it loaded is gone from the list, and so is the button.
  const missed = page.getByTestId("media-page-missed");
  // It is named as the page wrote it, though its address lands higher.
  await expect(missed).toContainText("../../../outside.css is outside the project the page is in");
  await expect(missed).not.toContainText("x.css");
  await expect(missed).not.toContainText("x.js");
  await expect(page.getByTestId("media-page-load-anyhow")).toHaveCount(0);
  // Both were asked for under the drawing's token, and nothing above it.
  expect(asked.map((url) => DRAWN.exec(url)?.[2])).toEqual(
    expect.arrayContaining(["mockups/styles/x.css", "mockups/site/x.js"]),
  );
  expect(asked.filter((url) => !DRAWN.test(url))).toEqual([]);
  // A file the core allows that the list did not show stays out: the
  // click allows only what the user saw.
  await expect(missed).toContainText("late.js was not on the list when Load anyhow was clicked");
  await expect(inner(page).locator("#late")).toHaveText("waiting");
  expect(asked.map((url) => DRAWN.exec(url)?.[2])).not.toContain("mockups/site/late.js");
  // The page heard of each that it did not load only what the window knows
  // without the disk; the core's reasons, which tell whether a file exists
  // and may load, went to the list alone.
  const heard = inner(page).locator("#heard li");
  await expect(heard.filter({ hasText: "late.js" })).toHaveCount(1);
  await expect(heard.filter({ hasText: "outside.css" })).toHaveCount(1);
  for (const line of await heard.allTextContents()) {
    expect(line).not.toContain("project");
    expect(line).not.toContain("was not on the list");
  }

  // Presented again, it is narrow again, and the drawing loaded anyhow is
  // let go, so its address answers nothing after.
  await present(page);
  await expect(said).toHaveCount(0);
  await drawnNarrow(page);
  const forgotten = () =>
    page.evaluate(() => (window as unknown as { __forgottenDrawings?: string[] }).__forgottenDrawings ?? []);
  await expect.poll(forgotten).toContainEqual(expect.stringMatching(/\/mockups\/site\/$/));
});

test("offers no Load anyhow when the core would load nothing on the list", async ({ page }) => {
  await page.evaluate(() => {
    const w = window as unknown as { __pageAnyhow: Record<string, { files: { refused: string | null }[] }> };
    for (const found of Object.values(w.__pageAnyhow))
      for (const one of found.files) one.refused ??= "is hidden, and hidden files are not loaded";
  });
  await serve(page);
  await present(page);
  const missed = page.getByTestId("media-page-missed");
  await expect(missed).toContainText("x.js is");
  // The core has been asked and said no: the list stays without a button.
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { __pageAnyhowAsked?: number }).__pageAnyhowAsked))
    .toBe(1);
  await expect(page.getByTestId("media-page-load-anyhow")).toHaveCount(0);
});

test("takes no click on Load anyhow just after the page adds to what it would load", async ({ page }) => {
  await serve(page);
  await present(page);
  await drawnNarrow(page);
  const button = page.getByTestId("media-page-load-anyhow");
  await expect(button).toBeEnabled();

  // The page asks for a script it names once the user is about to click:
  // the count on the button changes where the user is looking, and the
  // button holds still a moment before it takes a click.
  await inner(page)
    .locator("body")
    .evaluate(() => {
      const late = document.createElement("script");
      late.src = "late.js";
      document.body.appendChild(late);
    });
  await expect(button).toHaveText("Load 3 anyhow");
  await expect(button).toBeDisabled();
  await expect(button).toBeEnabled();
});

test("lets go a drawing loaded anyhow that comes once the page has moved on", async ({ page }) => {
  await serve(page);
  await present(page);
  await drawnNarrow(page);
  await page.evaluate(() => {
    const w = window as unknown as { __pageAnyhowHeld?: Promise<void>; __release?: () => void };
    w.__pageAnyhowHeld = new Promise((release) => (w.__release = release));
  });
  await page.getByTestId("media-page-load-anyhow").click();
  // Presented again before the drawing loaded anyhow comes.
  await present(page);
  await page.evaluate(() => (window as unknown as { __release: () => void }).__release());
  const bases = () =>
    page.evaluate(() => {
      const w = window as unknown as { __anyhowBases?: string[]; __forgottenDrawings?: string[] };
      return { given: w.__anyhowBases ?? [], forgotten: w.__forgottenDrawings ?? [] };
    });
  await expect.poll(async () => (await bases()).given.length).toBe(1);
  const { given } = await bases();
  await expect.poll(async () => (await bases()).forgotten).toContain(given[0]);
  await expect(page.getByTestId("media-page-anyhow")).toHaveCount(0);
});
