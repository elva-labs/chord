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

test("a changing layout gets two tall attempts per route", async ({page})=>{
  await page.setContent('<main style="height:6000px"></main>');
  const read = async (extended:boolean) => JSON.parse(String(await page.evaluate(
    `(async (extended)=>{ ${probe} })(${extended})`)));
  for(let i=0;i<2;i++){
    expect((await read(false)).safe).toBe(true);
    await page.evaluate(()=>document.querySelector("main")!.style.height=document.body.scrollHeight+50+"px");
    expect((await read(true)).safe).toBe(false);
  }
  expect((await read(false)).safe).toBe(false);
  await page.evaluate(()=>{
    scrollTo(0,200);
    history.replaceState(null,"","#section");
  });
  expect((await read(false)).safe).toBe(false);
  await page.evaluate(()=>location.hash="another");
  expect((await read(false)).safe).toBe(true);
});

test("large documents bound the work per picture",async ({page})=>{
  await page.setContent("<div>line</div>".repeat(40000));
  const count=await page.evaluate(`(async()=>{
    let visits=0;
    const style=window.getComputedStyle;
    window.getComputedStyle=node=>{visits++;return style(node)};
    await (async()=>{${probe}})();
    return visits;
  })()`);
  expect(count).toBeLessThan(3000);
});

test("loading shifts do not spend the layout budget", async ({page}) => {
  await page.setContent('<main style="height:6000px"></main>');
  const read = async (extended:boolean) => JSON.parse(String(await page.evaluate(
    `(async (extended)=>{ ${probe} })(${extended})`)));
  await page.evaluate(() => Object.defineProperty(document, "readyState", {value:"interactive", configurable:true}));
  for (let i=0;i<2;i++) {
    await read(false);
    await page.evaluate(()=>document.querySelector("main")!.style.height=document.body.scrollHeight+50+"px");
    expect((await read(true)).safe).toBe(false);
  }
  await page.evaluate(()=>Reflect.deleteProperty(document,"readyState"));
  expect((await read(false)).safe).toBe(true);
});
