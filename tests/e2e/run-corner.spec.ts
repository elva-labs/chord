import { expect, test, type Page } from "@playwright/test";
import { PROJECT, installFakeCore, startNew } from "./fake";

// A command in a code block keeps its Run clear of the block's Copy, which
// shows in the top-right corner on hover. SHOTS names a folder to keep a
// picture of each look in.

const H = "int-1";

for (const look of ["modern", "terminal"] as const)
  for (const appearance of ["light", "dark"] as const)
    for (const name of ["one-line", "long"] as const)
      test(`keeps Run clear of Copy on a ${name} command block, ${look} look in ${appearance}`, async ({ page }) => {
        // The one-line command ends under Copy's corner in either look's font.
        const code = name === "long" ? `! ${"npm run build --workspace=packages/core -- ".repeat(6)}--done` : `! ${"x".repeat(look === "terminal" ? 90 : 77)}_keys"`;
        await installFakeCore(page, { open: [PROJECT], settings: { integrated: ["claude-code"], look, appearance } });
        await page.goto("/");
        await page.getByTestId("start-agent").click();
        await startNew(page);
        await page.getByTestId("composer-input").fill("How?");
        await page.keyboard.press("Enter");
        await page.evaluate(
          ([h, text]) =>
            (window as unknown as { __integrated: Record<string, (...args: unknown[]) => unknown> }).__integrated.turn(h, text),
          [H, "Run:\n\n```sh\n" + code + "\n```"] as const,
        );
        const block = page.locator("div.code[data-copy-host='code']").first();
        const run = block.getByTestId("run-command");
        await expect(run).toBeVisible();
        await block.hover();
        const copy = block.getByTestId("copy-code");
        await expect(copy).toHaveCSS("opacity", "1");
        if (process.env.SHOTS) await block.screenshot({ path: `${process.env.SHOTS}/${name}-${look}-${appearance}.png` });
        const [r, c] = await Promise.all([run.boundingBox(), copy.boundingBox()]);
        expect(r && c).toBeTruthy();
        const apart = r!.x + r!.width <= c!.x || c!.x + c!.width <= r!.x || r!.y + r!.height <= c!.y || c!.y + c!.height <= r!.y;
        expect(apart).toBe(true);
        await run.hover();
        await expect(copy).toHaveCSS("opacity", "1");
        const top = await run.evaluate((el) => {
          const b = el.getBoundingClientRect();
          return document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2)?.closest("[data-testid]")?.getAttribute("data-testid");
        });
        expect(top).toBe("run-command");
        await run.click();
        await expect.poll(() =>
          page.evaluate(() => (window as unknown as { __integrated: { calls: { method: string }[] } }).__integrated.calls.some((c) => c.method === "run")),
        ).toBe(true);
      });
