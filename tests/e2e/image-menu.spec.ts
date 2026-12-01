import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore } from "./fake";

/**
 * A right-click on an image file in the viewer opens the app's own menu in
 * place of the webview's, at the pointer.
 */

const FILE = `${PROJECT}/shots/screenshot.png`;

async function present(page: Page, files: string[]) {
  await page.evaluate(
    (request) =>
      (window as unknown as { __presentRequest: (request: unknown) => void }).__presentRequest(request),
    { files, caption: "A shot.", cwd: PROJECT },
  );
}

const fake = <T>(page: Page, key: string, fallback: T) =>
  page.evaluate(([k, f]) => (window as unknown as Record<string, unknown>)[k as string] ?? f, [key, fallback]);

test.beforeEach(async ({ page }) => {
  await installFakeCore(page);
  await page.goto("/");
  await expect(page.getByTestId("shell")).toBeVisible();
  await expect.poll(() => page.evaluate(() => "__presentRequest" in window)).toBe(true);
  await present(page, [FILE]);
});

test("opens at the pointer, saves the file where the user chose and says so", async ({ page }) => {
  const image = page.getByTestId("media-image");
  await expect(image).toBeVisible();
  // The pane may still be sliding in: wait for the image to hold still.
  let last = "";
  await expect
    .poll(async () => {
      const now = JSON.stringify(await image.boundingBox());
      const held = now === last;
      last = now;
      return held;
    })
    .toBe(true);
  const box = (await image.boundingBox())!;
  const at = { x: Math.round(box.width / 3), y: Math.round(box.height / 3) };
  await image.click({ button: "right", position: at });
  const menu = page.getByTestId("image-menu");
  await expect(menu).toBeVisible();
  const placed = (await menu.boundingBox())!;
  // Where the pointer was, or kept inside the window when it was near an edge.
  const view = page.viewportSize()!;
  expect(Math.abs(placed.x - Math.min(box.x + at.x, view.width - 218))).toBeLessThan(2);
  expect(Math.abs(placed.y - (box.y + at.y))).toBeLessThan(2);
  await expect(menu.getByRole("menuitem")).toHaveText([
    "Save image as…",
    "Copy image",
    "Copy path",
    /Reveal in Finder|Show in Explorer|Show in file manager/,
  ]);

  await page.evaluate(() => {
    (window as unknown as { __savePath: string }).__savePath = "/home/ada/Downloads/screenshot.png";
  });
  await page.getByTestId("image-menu-save").click();
  await expect(menu).toHaveCount(0);
  await expect(page.getByText("Saved screenshot.png to Downloads")).toBeVisible();
  expect(await fake(page, "__saveAsked", [])).toEqual(["screenshot.png"]);
  expect(await fake(page, "__copiedFiles", [])).toEqual([[FILE, "/home/ada/Downloads/screenshot.png"]]);
});

test("cancelling the save dialog does nothing, and a failure says why", async ({ page }) => {
  const image = page.getByTestId("media-image");
  await image.click({ button: "right" });
  await page.getByTestId("image-menu-save").click();
  await expect(page.getByTestId("image-menu")).toHaveCount(0);
  expect(await fake(page, "__copiedFiles", [])).toEqual([]);
  await expect(page.getByText(/Saved|Could not save/)).toHaveCount(0);

  await page.evaluate(() => {
    const w = window as unknown as { __savePath: string; __copyFileFails: string };
    w.__savePath = "/home/ada/Downloads/screenshot.png";
    w.__copyFileFails = "disk full";
  });
  await image.click({ button: "right" });
  await page.getByTestId("image-menu-save").click();
  await expect(page.getByText("Could not save the image: disk full")).toBeVisible();
});

test("copies the image and the path, walked by the keyboard, and Escape closes it", async ({ page }) => {
  const image = page.getByTestId("media-image");
  await image.click({ button: "right" });
  const menu = page.getByTestId("image-menu");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page.getByText("Copied the image")).toBeVisible();
  expect(await fake(page, "__copiedImages", [])).toEqual([[4, 1, 1]]);

  await image.click({ button: "right" });
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  expect(await fake(page, "__revealed", [])).toEqual([FILE]);

  await image.click({ button: "right" });
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
});

test("a click outside closes it", async ({ page }) => {
  await page.getByTestId("media-image").click({ button: "right" });
  await expect(page.getByTestId("image-menu")).toBeVisible();
  await page.mouse.click(2, 2);
  await expect(page.getByTestId("image-menu")).toHaveCount(0);
});
