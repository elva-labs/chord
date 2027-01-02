import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";

const probe = readFileSync("src-tauri/src/browser/viewport.js", "utf8");
for (const [layout, markup] of [
  ["ordinary", "<style>@media(min-width:1px){main{color:red}} .unused{height:100vh}</style>"],
  ["viewport", "<section style='height:100vh'></section>"],
  ["sticky", "<header style='position:sticky;top:0'>Title</header>"],
  ["nested", "<section style='height:80px;overflow:auto'><div style='height:400px'></div></section>"],
]) {
  test(`relay crop uses actual scroll position without a wheel event on a ${layout} page`, async ({ page }) => {
    await page.setContent(markup + '<main style="height:5000px"></main>');
    await page.evaluate(() => {
      scrollTo(0,100);
      window.requestAnimationFrame = () => { throw Error("display asleep"); };
    });
    const result = await page.evaluate(`(async () => { ${probe} })()`);
    const before = JSON.parse(String(result));
    expect(before.top).toBe(100);
    const size = page.viewportSize()!;
    await page.setViewportSize({...size,height:size.height*2});
    const after = JSON.parse(String(await page.evaluate(`(async () => { ${probe} })()`)));
    expect(before.safe && after.safe && before.geometry === after.geometry).toBe(layout==="ordinary");
  });
}
