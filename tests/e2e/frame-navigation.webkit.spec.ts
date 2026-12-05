import { expect, test, type Page } from "@playwright/test";
import { installFakeCore } from "./fake";

/**
 * The window's policy, whose `frame-src` names only the addresses the app
 * serves its frames' documents at, stops a frame in the window navigating
 * itself anywhere else, which no policy of the frame's own document can.
 * It runs in Chromium and in WebKit, the app's own webview on macOS.
 */

const AWAY = "https://away.example/";

/** The ways a frame's own document can send its frame somewhere else
    without being given more than scripts. */
const WAYS = {
  location: `<script>location.href = "${AWAY}location"</script>`,
  anchor: `<a href="${AWAY}anchor">go</a><script>document.querySelector("a").click()</script>`,
  refresh: `<meta http-equiv="refresh" content="0;url=${AWAY}refresh">`,
  data: `<script>location.href = 'data:text/html,<script>location.href="${AWAY}data"<\\/script>'</script>`,
};

/** Puts a sandboxed frame holding `body` in the window, its document
    served as the app serves a frame's. It says it ran before it tries to
    leave. */
async function frame(page: Page, body: string) {
  await page.evaluate(async (html) => {
    const w = window as unknown as {
      __ran: number;
      __refused: string[];
      __CHORD_CORE__: { pageFrame: (html: string) => Promise<string> };
    };
    w.__ran = 0;
    w.__refused = [];
    document.addEventListener("securitypolicyviolation", (e) =>
      w.__refused.push(e.effectiveDirective),
    );
    addEventListener("message", (e) => {
      if (e.data === "ran") w.__ran += 1;
    });
    const element = document.createElement("iframe");
    element.sandbox.add("allow-scripts");
    element.src = await w.__CHORD_CORE__.pageFrame(
      `<script>parent.postMessage("ran", "*")</script>${html}`,
    );
    document.body.append(element);
  }, body);
}

const seen = (page: Page) =>
  page.evaluate(() => {
    const w = window as unknown as { __ran: number; __refused: string[] };
    return { ran: w.__ran, refused: w.__refused };
  });

async function open(page: Page) {
  const asked: string[] = [];
  await page.context().route(`${AWAY}**`, (route) => {
    asked.push(route.request().url());
    return route.fulfill({ contentType: "text/html", body: "away" });
  });
  await installFakeCore(page);
  await page.goto("/");
  await page.locator("section[data-pane='agent']").waitFor();
  return asked;
}

for (const [way, body] of Object.entries(WAYS)) {
  test(`a sandboxed frame cannot navigate itself: ${way}`, async ({ page }) => {
    const asked = await open(page);
    await frame(page, body);
    await expect.poll(async () => (await seen(page)).refused).toContain("frame-src");
    expect((await seen(page)).ran).toBe(1);
    expect(asked).toEqual([]);
  });
}

test.describe("without the window's policy", () => {
  test.use({ bypassCSP: true });

  for (const [way, body] of Object.entries(WAYS)) {
    test(`the same frame reaches the address: ${way}`, async ({ page }) => {
      const asked = await open(page);
      await frame(page, body);
      await expect.poll(() => asked).toEqual([`${AWAY}${way}`]);
    });
  }
});
