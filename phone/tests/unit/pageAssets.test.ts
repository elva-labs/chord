import { expect, it, vi } from "vitest";
import { pagePath, pageAssets } from "../../src/pageAssets";
import { pageExcerpt, type Files } from "../../src/presentations";

it("resolves stylesheet references without leaving the presentation folder", () => {
  expect(pagePath("../font%20one.woff2?v=1","css/main.css")).toBe("font one.woff2");
  expect(pagePath("./a.png#one","css/main.css")).toBe("css/a.png");
  for (const bad of ["../../a","/a","//example.org","https://example.org","%2e%2e/a","a%2fb","a%252fb",".hidden","a\\b","file:a","a".repeat(1025)])
    expect(pagePath(bad,"css/main.css")).toBeNull();
});

it("limits distinct assets, shares requests and cancels queued reads", async () => {
  const open = vi.fn(async () => {});
  const miss = vi.fn();
  const assets = pageAssets({open} as unknown as Files, "id",
    {index:0,kind:"page",size:12,name:"a.html"}, true, vi.fn(), miss);
  for (let i=0;i<65;i++) assets.ask(i+".png","");
  assets.ask("0.png","");
  expect(open).toHaveBeenCalledTimes(3);
  expect(miss).toHaveBeenCalledTimes(1);
  assets.stop();
  await Promise.all(open.mock.results.map(r=>r.value));
  expect(open).toHaveBeenCalledTimes(3);
});

it("shows page words in lists without scripts or CSS",()=>{
  const data = btoa("<style>p{}</style><p>Harbour</p><script>doSomething()</script><p>Ferry</p>");
  expect(pageExcerpt({data,mime:"text/html",digest:"one",changed:false})).toBe("Harbour\nFerry");
});
