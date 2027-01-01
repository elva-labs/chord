import { expect, it, vi } from "vitest";
import { pagePath, pageAssets } from "../../src/pageAssets";
import { fakePhone } from "./fakePhone";
import { pageExcerpt, Files } from "../../src/presentations";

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

it("retries missing files on reconnect without replacing unchanged assets", async () => {
  const missing = vi.fn();
  const send = vi.fn();
  const file = { index:0, kind:"page" as const, size:12, name:"a.html" };
  const open = vi.fn<Files["open"]>(async (_id, _file, online, _signal, show, _preview, path) => {
    if (online || path === "kept.png") show({mime:"image/png", data:btoa("data"), digest:"one", changed:false});
  });
  const assets = pageAssets({open} as unknown as Files, "id", file, false, send, missing);
  assets.ask("kept.png","");
  assets.ask("late.png","");
  await Promise.all(open.mock.results.map(result => result.value));
  expect(missing).not.toHaveBeenCalled();
  send.mockClear();
  assets.connect(true);
  await Promise.all(open.mock.results.map(result => result.value));
  expect(send).toHaveBeenCalledExactlyOnceWith(expect.objectContaining({path:"late.png"}));
  expect(missing).not.toHaveBeenCalled();
  assets.stop();
});

it.each(["same", "changed", "legacy"])("recovers a lost reply while still online (%s host copy)", async mode => {
  vi.useFakeTimers();
  try {
    const { phone } = fakePhone();
    const part = 24576;
    const prefix = btoa("a".repeat(part));
    const first = { start:0, mime:"image/png", data:prefix, total:part+1, digest:"one", changed:false };
    const next = { ...first, data:btoa("b"), start:part };
    const changed = { ...first, data:btoa("new"), total:3, digest:"two", changed:true };
    const read = vi.fn().mockResolvedValueOnce(first).mockRejectedValueOnce({message:"The connection closed.", unsure:true});
    if (mode === "legacy") {
      read.mockRejectedValueOnce({message:"This file is not available to the phone.",refused:true}).mockResolvedValueOnce(first);
    }
    read.mockResolvedValueOnce(mode === "changed" ? changed : next);
    phone.conversationCall = read;
    phone.presentedCache = vi.fn(async () => null);
    const send = vi.fn(), missing = vi.fn();
    const assets = pageAssets(new Files(phone,"m","t"), "id",
      {index:0,kind:"page",size:12,name:"a.html"}, true, send, missing);
    assets.ask("a.png","");
    await vi.advanceTimersByTimeAsync(0);
    expect(read).toHaveBeenCalledTimes(2);
    expect(send).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(500);
    expect(read.mock.calls[2][3]).toMatchObject({offset:part,knownDigest:"one"});
    if (mode === "legacy") expect(read.mock.calls[3][3].offset).toBe(0);
    const data = mode === "changed" ? changed.data : prefix + next.data;
    expect(send).toHaveBeenLastCalledWith({path:"a.png",mime:"image/png",value:"data:image/png;base64,"+data});
    expect(missing).not.toHaveBeenCalled();
    assets.stop();
  } finally { vi.useRealTimers(); }
});

function transfers(count: number) {
  const {phone} = fakePhone();
  const log: string[] = [];
  let down = false;
  phone.conversationCall = vi.fn(async (_m, _t, _method, p) => {
    await new Promise(resolve => setTimeout(resolve,100));
    if (down) throw {message:"The connection closed.", unsure:true};
    const name = p.path, start = p.offset;
    log.push(name+"@"+start);
    const total = name === "big.png" ? 4000000 : 100;
    const size = p.smallParts ? 24576 : 98304;
    const part = {start,mime:"image/png",total,digest:name,changed:false};
    if (!start && p.knownDigest === name) return {...part,unchanged:true};
    return {...part,large:!p.smallParts,data:btoa("a".repeat(Math.min(size,total-start)))};
  }) as typeof phone.conversationCall;
  phone.presentedCache = vi.fn(async () => null);
  const assets = pageAssets(new Files(phone,"m","t"), "id",
    {index:0,kind:"page",size:12,name:"a.html"}, true, vi.fn(), vi.fn());
  assets.ask("big.png","");
  for (let i=0;i<count;i++) assets.ask("s"+i+".png","");
  return {assets,log,phone,drop:(value:boolean) => down=value};
}

it.each([false,true])("a resumed read yields to late small pictures after a blip: %s", async blip => {
  vi.useFakeTimers();
  try {
    const {assets,log,drop} = transfers(blip ? 0 : 1);
    await vi.advanceTimersByTimeAsync(blip ? 450 : 700);
    const before = log.length;
    for (let i=0;i<6;i++) assets.ask("late"+i+".png","");
    if (blip) {
      drop(true);
      await vi.advanceTimersByTimeAsync(900);
      drop(false);
    }
    await vi.advanceTimersByTimeAsync(30000);
    assets.stop();
    expect(log.slice(before,before+9).filter(x=>x.startsWith("late"))).toHaveLength(6);
    expect(log.at(-1)).toMatch(/^big/);
  } finally { vi.useRealTimers(); }
});

it.each([150,4000])("a 4 MB picture advances before forty rechecks on each %i ms connection", async duration => {
  vi.useFakeTimers();
  const {assets,log,drop,phone} = transfers(40);
  try {
    await vi.advanceTimersByTimeAsync(5000);
    phone.presentedCache = async (_machine,_token,key) => {
      if (key.includes("big.png")) await new Promise(resolve => setTimeout(resolve,40));
      return null;
    };
    for (let i=0;i<8;i++) {
      drop(true);
      assets.connect(false);
      await vi.advanceTimersByTimeAsync(200);
      const before = log.length;
      drop(false);
      assets.connect(true);
      await vi.advanceTimersByTimeAsync(duration);
      expect(log[before]).toMatch(/^big[.]png@/);
      const parts = log.filter(x=>x.startsWith("big"));
      expect(new Set(parts).size).toBe(parts.length);
      if (parts.length === 41) break;
    }
  } finally {
    assets.stop();
    vi.useRealTimers();
  }
});
