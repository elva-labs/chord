import { describe, expect, it, vi } from "vitest";
import { Files, Stalled, title, cards, unpaired, closingFor, questionFor, description, relativeImage, type Copy, type Presented } from "../../src/presentations";
import { fakePhone } from "./fakePhone";
import { Conversation } from "$lib/conversation.svelte";
import { end, finish, text } from "../../src/demo/sample";
import { joinHistory } from "../../src/historyParts";

const file: Presented = { index: 3, name: "test.md", size: 2, kind: "document" };
const saved: Copy = { mime: "text/markdown", digest: "old", changed: false, data: btoa("hi") };
const row = { caption: null, id: "one", files: [file], at: 1 };

function transcript(...calls: { id: string; at: number; name?: string; input?: unknown; failed?: boolean }[]) {
  const conversation = new Conversation();
  conversation.apply({ type: "turnStarted", messages: [] }, 0);
  for (const { id: call, at, name = "mcp__chord__present", input = { files: ["dir/test.md"] }, failed } of calls) {
    conversation.apply({ type: "toolStarted", parent: null, call, kind: "mcp", name }, at);
    conversation.apply({ type: "toolInput", parent: null, call, input, delta: null, truncated: false }, at);
    const event = finish(call);
    if (event.type === "toolFinished") event.error = !!failed;
    conversation.apply(event, at);
  }
  return conversation;
}

describe("presentations", () => {
  it("pairs browser pictures only with explicit presentation calls", () => {
    const name = "mcp__chord__browser_open";
    const url = "http://localhost:5173/shop";
    const c = transcript({id:"check", at:1, name, input:{url}},
      {id:"show", at:2, name, input:{url,present:true}});
    const page = {...row, browser:"localhost:5173", caption:"Basket"};
    expect([...cards(c,[page])]).toEqual([["show",page]]);
    expect(description(page)).toBe("Page · localhost:5173");
  });

  it("uses the selected filename in the viewer and the first on the card unless captioned", () => {
    const files = ["vista.png", "quay.png", null].map((name, index) => ({ ...file, name, index }));
    const three = { ...row, files, caption: "  " };
    expect(title(three)).toBe("vista.png");
    expect(title(three, 1)).toBe("quay.png");
    expect(title(three, 2)).toBe("Presented file");
    expect(title({ ...three, caption: " Harbour " }, 1)).toBe("Harbour");
  });

  it("matches complete streamed arguments when the whole input is absent or shortened", () => {
    const conversation = transcript({ id: "work", name: "Read", at: 1 });
    const input = { files: ["/work/test.md"], caption: "Results" };
    const source = JSON.stringify(input);
    for (const [call, pieces] of [["whole", source], ["shortened", source], ["partial", source.slice(0, -1)]]) {
      conversation.apply({ type: "toolStarted", parent: null, call, kind: "mcp", name: "mcp__chord__present" }, 2);
      for (const delta of [pieces.slice(0, 10), pieces.slice(10)])
        conversation.apply({ type: "toolInput", parent: null, call, input: null, delta, truncated: false }, 2);
      if (call === "shortened")
        conversation.apply({ type: "toolInput", parent: null, call, input: { files: ["/wo"] }, delta: null, truncated: true }, 2);
      conversation.apply(finish(call), 3);
    }
    conversation.apply(text("closing", "Here are the results."), 4);
    conversation.apply(end(), 5);
    const record = { ...row, caption: input.caption, at: 2 };
    expect([...cards(conversation, [record, { ...record, id: "two" }]).keys()].sort()).toEqual(["shortened", "whole"]);
  });

  it("limits closing words to the presented turn even after the next turn ends", () => {
    const c = transcript({id:"first",at:1});
    const shown = cards(c,[row]);
    const notice = {id:row.id, row, finishedAt:3, closing:"…end"};
    c.apply(text("block","The whole end"),2);
    c.apply(end(),3);
    expect(closingFor(c,shown,notice)).toBe("The whole end");
    c.apply({type:"turnStarted",messages:[]},4);
    expect(closingFor(c,shown,notice)).toBeNull();
    c.apply(text("next","Later"),5);
    c.apply(end(),6);
    expect(closingFor(c,shown,notice)).toBeNull();
  });

  it("docks the waiting question on the last card of its turn only", () => {
    const c = transcript({id:"first",at:1}, {id:"second",at:2});
    const shown = cards(c,[row,{...row, id:"two", at:2}]);
    c.apply({type:"questionAsked", request:"r", call:null, parent:null, questions:[]},3);
    expect(questionFor(c,shown,"r")).toBe("two");
    expect(questionFor(c,shown,"another")).toBeUndefined();
    c.apply({type:"withdrawn",request:"r"},4);
    expect(questionFor(c,shown,"r")).toBeUndefined();
  });

  it("joins repeated descriptions by id across parts", () => {
    const part = { ids: ["a"], before: false, after: false, shortened: false, missing: false };
    const earlier = { items: [], cut: false, part, presentations: [row] };
    const read = { ...earlier, earlierPresentations: true, presentations: [row, { ...row, id: "two" }], part: { ...part, ids: [] } };
    expect(joinHistory(earlier, read, "after").presentations?.map(p => p.id)).toEqual(["one", "two"]);
    expect(description(row)).toBe("Document");
    const page = { ...file, kind: "page" as const };
    expect(description({ ...row, files: [page,page] })).toBe("2 mockups");
  });

  it("drops saved ids when a complete host record starts afresh", () => {
    const part = { ids: ["a"], before: false, after: false, shortened: false, missing: false };
    const kept = { items: [], cut: false, part, presentations: [row] };
    const reset = { ...kept, earlierPresentations: false, presentations: [], part: { ...part, ids: [] } };
    expect(joinHistory(kept, reset, "after").presentations).toEqual([]);
    expect(joinHistory(kept, reset, "before").presentations).toEqual([]);
  });

  // Claude Code's tool_use.input, Codex's mcpToolCall.arguments and
  // Antigravity's decoded Arguments all reach ToolInput as the object itself.
  it("matches the unwrapped arguments only on Chord's server", () => {
    const input = { files: ["/work/reports/test.md"], caption: "Results" };
    const conversation = transcript(
      { id: "own", at: 1, name: "mcp__chord__present", input },
      { id: "other", at: 2, name: "mcp__other__present", input },
      { id: "bare", at: 2, name: "present", input },
    );
    const record = { ...row, caption: input.caption, at: 2 };
    expect([...cards(conversation, [record])]).toEqual([["own", record]]);
  });

  it("requires the ordered basenames and caption even when a different call is closer", () => {
    const input = { files: ["a/test.md", "C:\\b\\plot.png"], caption: " Report " };
    const conversation = transcript(
      { id: "good", at: 1, input },
      { id: "reversed", at: 2, input: { ...input, files: [...input.files].reverse() } },
      { id: "caption", at: 3, input: { ...input, caption: "Other" } },
      { id: "extra", at: 4, input: { ...input, files: [...input.files, "other"] } },
      { id: "redacted", at: 5, input: null },
    );
    const match = { ...row, at: 5, caption: "Report", files: [file, { ...file, name: "plot.png" }] };
    expect([...cards(conversation, [match, { ...row, caption: "Media only" }])]).toEqual([["good", match]]);
  });

  it("leaves a failed call between equal successful calls and a call older than the record unmatched", () => {
    const conversation = transcript(
      { id: "old", at: 1 }, { id: "first", at: 20 },
      { id: "failed", at: 21, failed: true }, { id: "last", at: 22 },
    );
    const pairs = cards(conversation, [{ ...row, at: 20 }, { ...row, id: "two", at: 21 }]);
    expect([...pairs].map(([key, p]) => [key, p.id])).toEqual([["last", "two"], ["first", "one"]]);
  });

  it("uses the nearest equal records for partial history and order to settle ties", () => {
    const conversation = transcript({ id: "a", at: 10 }, { id: "b", at: 10 });
    const pairs = cards(conversation, [row, { ...row, at: 10, id: "two" }, { ...row, at: 10, id: "three" }, { ...row, at: 100, id: "four" }]);
    expect(pairs.get("a")?.id).toBe("two");
    expect(pairs.get("b")?.id).toBe("three");
  });

  it("asks only for plain decoded relative image paths", () => {
    expect(relativeImage("./charts/a%20b.png?v=2#top")).toBe("charts/a b.png");
    for (const src of ["../out.png", "%2e%2e/out.png", "/a.png", "//web/a", "https://web/a",
      ".secret/a", "a/%2Foutside", "%252e/a", "C:%5Ctest.png", "broken%", "é".repeat(512) + ".png"]) {
      expect(relativeImage(src)).toBeNull();
    }
  });

  it("shows a saved copy before checking the digest and remembers a changed flag", async () => {
    const {phone} = fakePhone();
    const seen: Copy[] = [];
    phone.presentedCache = vi.fn(async () => saved);
    phone.conversationCall = vi.fn(async () => {
      expect(seen).toEqual([saved]);
      return { ...saved, start: 0, total: 2, changed: true, unchanged: true, data: undefined };
    }) as typeof phone.conversationCall;
    await new Files(phone,"m","t").open("one", file, true, new AbortController().signal, copy => seen.push(copy));
    expect(phone.conversationCall).toHaveBeenCalledWith("m","t","phone_presented_file",expect.objectContaining({ knownDigest:"old", offset:0, index:3 }));
    expect(seen.at(-1)?.changed).toBe(true);
    expect(phone.presentedCache).toHaveBeenLastCalledWith("m","t",expect.any(String),false,seen.at(-1));
  });

  it("finishes each multipart read before starting another, using byte offsets", async () => {
    const {phone} = fakePhone();
    const size = 24576;
    const calls: unknown[] = [];
    phone.conversationCall = vi.fn(async (_m, _t, _method, p) => {
      calls.push([p.id,p.offset]);
      return { ...saved, data: btoa("a".repeat(p.offset ? 2 : size)), start:p.offset, total:size+2 };
    }) as typeof phone.conversationCall;
    const files = new Files(phone,"m","t");
    const show = vi.fn();
    await Promise.all(["a","b"].map(id => files.open(id,file,true,new AbortController().signal,show)));
    expect(calls).toEqual([["a",0],["a",size],["b",0],["b",size]]);
    expect(atob(show.mock.calls[0][0].data).length).toBe(size+2);
  });

  it("abandons a multipart image on navigation without saving a partial copy", async () => {
    const { phone } = fakePhone();
    const files = new Files(phone, "m", "t");
    const controller = new AbortController();
    const show = vi.fn();
    const calls: unknown[] = [];
    phone.presentedCache = vi.fn(async () => null);
    phone.conversationCall = vi.fn(async (_m, _t, _method, p) => {
      calls.push([p.path, p.offset]);
      if (p.path === "old.png") {
        controller.abort();
        return { ...saved, mime: "image/png", data: btoa("x".repeat(24576)), start: 0, total: 25000 };
      }
      return { ...saved, mime: "image/png", start: 0, total: 2 };
    }) as typeof phone.conversationCall;
    const old = files.open("one", file, true, controller.signal, show, false, "old.png");
    const next = files.open("one", file, true, new AbortController().signal, show, false, "next.png");
    await expect(old).rejects.toMatchObject({ name: "AbortError" });
    await next;
    expect(calls).toEqual([["old.png", 0], ["next.png", 0]]);
    expect(show).toHaveBeenCalledOnce();
    expect(phone.presentedCache).toHaveBeenCalledTimes(3);
    expect(phone.presentedCache).toHaveBeenLastCalledWith("m", "t", JSON.stringify(["one", 3, "next.png"]), false, show.mock.calls[0][0]);
  });

  it("rejects a mismatched reply before rendering or caching it", async () => {
    const {phone} = fakePhone();
    phone.conversationCall = vi.fn(async () => ({ ...saved, mime:"text/html", start:0, total:2 })) as typeof phone.conversationCall;
    const show = vi.fn();
    await expect(new Files(phone,"m","t").open("one",file,true,new AbortController().signal,show)).rejects.toThrow();
    expect(show).not.toHaveBeenCalled();
  });
});

it("reuses bounded stills for large previews and shows one before the full read", async () => {
  const {phone} = fakePhone();
  const image = {...file,kind:"image" as const,size:4_000_000};
  const files = new Files(phone,"m","t");
  const show = vi.fn();
  const signal = new AbortController().signal;
  phone.conversationCall = vi.fn(async (_m,_t,_method,p) => ({
    ...saved, mime:"image/jpeg",digest:p.preview ? "small" : "full",start:0,total:2,
  })) as typeof phone.conversationCall;
  const preview = (id:string) => files.open(id,image,true,signal,show,true);
  await preview("one");
  await preview("one");
  expect(phone.conversationCall).toHaveBeenCalledOnce();
  expect(show.mock.lastCall?.[0].digest).toBe("small");
  show.mockClear();
  const opening = files.open("one",image,true,signal,show);
  expect(show.mock.lastCall?.[0].digest).toBe("small");
  await opening;
  expect(show.mock.lastCall?.[0].digest).toBe("full");
  for (let n=0;n<64;n++) await preview(String(n));
  await preview("one");
  expect(phone.conversationCall).toHaveBeenCalledTimes(67);
});

it("places every unmatched journal or Media id once, in time order", () => {
  const old = { ...row, id: "older", at: 0 };
  const newer = { ...row, id: "newer", at: 2 };
  const media = [newer, row, old];
  expect(unpaired([row, newer], media, new Map())).toEqual([old, row, newer]);
  const pairs = cards(transcript({ id: "call", at: 1 }), [row, newer]);
  expect(unpaired([row, newer], media, pairs)).toEqual([old, newer]);
});

it("uses the supplied call across scopes and pairs missing and null ids by arguments", () => {
  const scoped = "a".repeat(64) + ":source";
  const conversation = transcript({ id: "same", at: 1 }, { id: scoped, at: 2, name: "present", input: {} });
  expect([...cards(conversation, [row]).keys()]).toEqual(["same"]);
  expect([...cards(conversation, [{ ...row, call: null }]).keys()]).toEqual(["same"]);
  expect([...cards(conversation, [{ ...row, call: "source" }]).keys()]).toEqual([scoped]);
});

describe("viewer transfers", () => {
  const picture = { ...file, kind: "image" as const, size: 4_000_000 };
  const still = { ...saved, mime: "image/jpeg", digest: "small", start: 0, total: 2 };
  const full = { ...still, mime: "image/png", digest: "full" };
  const never = new Promise<never>(() => {});

  it.each([24576, 98304])("joins %i-byte parts after showing the requested preview", async size => {
    const { phone } = fakePhone();
    const offsets: number[] = [];
    const seen: string[] = [];
    phone.conversationCall = vi.fn(async (_m, _t, _method, p) => {
      if (p.preview) return still;
      offsets.push(p.offset);
      expect(seen).toEqual(["small"]);
      const data = btoa("x".repeat(p.offset ? 2 : size));
      return { ...full, start: p.offset, total: size + 2, data, large: size > 24576 || undefined };
    }) as typeof phone.conversationCall;
    await new Files(phone, "m", "t").open("three", picture, true, new AbortController().signal, copy => {
      seen.push(copy.digest);
      if (copy.digest === "full") expect(atob(copy.data)).toBe("x".repeat(size + 2));
    });
    expect(offsets).toEqual([0, size]);
    expect(seen).toEqual(["small", "full"]);
  });

  it("releases a never answered read on navigation and on inactivity", async () => {
    vi.useFakeTimers();
    try {
      const { phone } = fakePhone();
      const files = new Files(phone, "m", "t");
      const calls: number[] = [];
      phone.conversationCall = vi.fn(async (_m, _t, _method, p) => {
        if (p.preview) return still;
        calls.push(p.index);
        return p.index === 2 ? full : never;
      }) as typeof phone.conversationCall;
      const seen: string[] = [];
      const open = (index: number, controller = new AbortController()) =>
        files.open("a", { ...picture, index }, true, controller.signal, copy => seen.push(copy.digest));
      const first = new AbortController();
      const abandoned = expect(open(0, first)).rejects.toMatchObject({ name: "AbortError" });
      await vi.advanceTimersByTimeAsync(0);
      expect(calls).toEqual([0]);
      first.abort();
      await abandoned;
      const stalled = expect(open(1)).rejects.toBeInstanceOf(Stalled);
      await vi.advanceTimersByTimeAsync(0);
      expect(calls).toEqual([0, 1]);
      const next = open(2);
      await vi.advanceTimersByTimeAsync(15000);
      await Promise.all([stalled, next]);
      expect(calls).toEqual([0, 1, 2]);
      expect(seen).toEqual(["small", "small", "small", "full"]);
    } finally { vi.useRealTimers(); }
  });

  it("retries a busy transfer slot without extending the part deadline", async () => {
    vi.useFakeTimers();
    try {
      const { phone } = fakePhone();
      const busy = { message: "Another presentation is still transferring." };
      phone.conversationCall = vi.fn().mockRejectedValue(busy)
        .mockRejectedValueOnce(busy).mockResolvedValueOnce(still).mockResolvedValueOnce(full);
      const files = new Files(phone, "m", "t");
      const show = vi.fn();
      const open = () => files.open("a", picture, true, new AbortController().signal, show);
      const first = open();
      await vi.advanceTimersByTimeAsync(100);
      await first;
      expect(show.mock.lastCall?.[0].digest).toBe("full");
      const next = expect(open()).rejects.toBeInstanceOf(Stalled);
      await vi.advanceTimersByTimeAsync(15000);
      await next;
      const calls = vi.mocked(phone.conversationCall).mock.calls.length;
      await vi.advanceTimersByTimeAsync(1000);
      expect(phone.conversationCall).toHaveBeenCalledTimes(calls);
    } finally { vi.useRealTimers(); }
  });

  it("opens the next two images while a save holds up cache lookups", async () => {
    vi.useFakeTimers();
    try {
      const { phone } = fakePhone();
      const files = new Files(phone, "m", "t");
      let saving = false;
      phone.presentedCache = async (_m, _t, _key, _preview, copy) => {
        if (copy) saving = true;
        return saving ? never : null;
      };
      phone.conversationCall = vi.fn(async (_m, _t, _method, p) =>
        p.preview ? still : full) as typeof phone.conversationCall;
      const shown: number[] = [];
      const open = (index: number) => files.open("a", { ...picture, index }, true,
        new AbortController().signal, copy => { if (copy.digest === "full") shown.push(index); });
      await open(0);
      expect(saving).toBe(true);
      for (const index of [1, 2]) {
        const opening = open(index);
        await vi.advanceTimersByTimeAsync(500);
        await opening;
      }
      expect(shown).toEqual([0, 1, 2]);
    } finally { vi.useRealTimers(); }
  });
});

describe("viewer cache and preview selection", () => {
  const image = { ...file, name: "quay.png", size: 4_000_000, kind: "image" as const };
  const full = { ...saved, mime: "image/png", data: btoa("x".repeat(98305)) };
  const preview = { ...saved, mime: "image/jpeg", digest: "preview", total: 2, start: 0 };

  it.each([{ size: 98304, name: "small.png" }, { size: 200000, name: "map.SVG" }])(
    "requests $name directly", async props => {
      const { phone } = fakePhone();
      phone.conversationCall = vi.fn().mockResolvedValue({ ...preview, mime: "image/png" });
      await new Files(phone, "m", "t").open("a", { ...image, ...props }, true, new AbortController().signal, vi.fn());
      expect(phone.conversationCall).toHaveBeenCalledOnce();
      expect(vi.mocked(phone.conversationCall).mock.calls[0][3]?.preview).toBeUndefined();
    });

  it.each([true, false])("uses a 600 ms cache hit before the first full reply (during preview: %s)", async duringPreview => {
    vi.useFakeTimers();
    try {
      const { phone } = fakePhone();
      const wait = () => new Promise(resolve => setTimeout(resolve, 200));
      phone.presentedCache = vi.fn(() => new Promise<Copy>(resolve => setTimeout(() => resolve(full), 600)));
      phone.conversationCall = vi.fn(async (_m, _t, _method, p) => {
        if (p.preview) {
          if (duringPreview) await wait();
          return preview;
        }
        await wait();
        return { ...full, large: true, start: 0, total: 98305, unchanged: !!p.knownDigest,
          data: p.knownDigest ? undefined : full.data.slice(0, 131072) };
      }) as typeof phone.conversationCall;
      const show = vi.fn();
      const opening = new Files(phone, "m", "t").open("a", image, true, new AbortController().signal, show);
      await vi.advanceTimersByTimeAsync(900);
      await opening;
      expect(vi.mocked(phone.conversationCall).mock.calls[1][3]?.knownDigest).toBe(duringPreview ? full.digest : undefined);
      expect(phone.conversationCall).toHaveBeenCalledTimes(2);
      expect(phone.presentedCache).toHaveBeenCalledOnce();
      expect(show.mock.lastCall?.[0]).toEqual(full);
    } finally { vi.useRealTimers(); }
  });

  it("uses a matching late copy even while the next part goes unanswered", async () => {
    vi.useFakeTimers();
    try {
      const { phone } = fakePhone();
      phone.presentedCache = vi.fn(() => new Promise<Copy>(resolve => setTimeout(() => resolve(full), 600)));
      phone.conversationCall = vi.fn().mockResolvedValueOnce(preview)
        .mockResolvedValueOnce({ ...full, start: 0, total: 98305, large: true, data: full.data.slice(0, 131072) })
        .mockReturnValue(new Promise(() => {}));
      const show = vi.fn();
      const opening = new Files(phone, "m", "t").open("a", image, true, new AbortController().signal, show);
      await vi.advanceTimersByTimeAsync(600);
      await opening;
      expect(phone.conversationCall).toHaveBeenCalledTimes(3);
      expect(phone.presentedCache).toHaveBeenCalledOnce();
      expect(show.mock.lastCall?.[0]).toEqual(full);
    } finally { vi.useRealTimers(); }
  });

  it("uses 24 KiB offsets for the entire retry after a stall", async () => {
    const { phone } = fakePhone();
    const offsets: number[] = [];
    phone.conversationCall = vi.fn(async (_m, _t, _method, p) => {
      if (p.preview) return preview;
      expect(p.smallParts).toBe(true);
      offsets.push(p.offset);
      return { ...full, start: p.offset, total: 98305, data: full.data.slice(p.offset / 3 * 4, p.offset / 3 * 4 + 32768) };
    }) as typeof phone.conversationCall;
    const show = vi.fn();
    await new Files(phone, "m", "t").open("a", image, true, new AbortController().signal, show, false, undefined, true);
    expect(offsets).toEqual([0, 24576, 49152, 73728, 98304]);
    expect(show.mock.lastCall?.[0]).toEqual(full);
  });
});

describe("page previews", () => {
  const page = { ...file, kind: "page" as const, size: 2_000_000 };
  const part = { ...saved, mime: "text/html", start: 0, total: 2 };
  const signal = new AbortController().signal;

  it("uses one part even for a large page and never opens it as the full file", async () => {
    const {phone} = fakePhone();
    const call = vi.fn().mockResolvedValueOnce(part).mockResolvedValueOnce({...part, digest:"full"});
    phone.conversationCall = call;
    const files = new Files(phone,"m","t");
    const show = vi.fn();
    await files.open("one",page,true,signal,show,true);
    await files.open("one",page,true,signal,show,true);
    expect(show).toHaveBeenCalledTimes(2);
    expect(call).toHaveBeenCalledOnce();
    expect(call.mock.calls[0][3]).toMatchObject({preview:true,offset:0,knownDigest:undefined});
    show.mockClear();
    await files.open("one",page,true,signal,show);
    expect(call.mock.calls[1][3].preview).toBeUndefined();
    expect(call.mock.calls[1][3].knownDigest).toBeUndefined();
    expect(show).toHaveBeenCalledOnce();
    expect(show.mock.calls[0][0].digest).toBe("full");
  });

  it("only retries a small page on an image-only host", async () => {
    const {phone} = fakePhone();
    const refused = Error("This file is not available to the phone.");
    const call = vi.fn().mockRejectedValueOnce(refused).mockRejectedValueOnce(refused).mockResolvedValue(part);
    phone.conversationCall = call;
    const files = new Files(phone,"m","t");
    const show = vi.fn();
    await expect(files.open("one",page,true,signal,show,true)).rejects.toThrow(refused);
    await files.open("two",{...page,size:2},true,signal,show,true);
    expect(call.mock.calls.map(args => args[3].preview)).toEqual([true,true,undefined]);
    expect(show).toHaveBeenCalledOnce();
  });

  it("refuses multipart thumbnail replies without reading the next part", async () => {
    const {phone} = fakePhone();
    phone.conversationCall = vi.fn().mockResolvedValue({...part,total:24577,data:btoa("x".repeat(24576))});
    const show = vi.fn();
    await expect(new Files(phone,"m","t").open("one",page,true,signal,show,true)).rejects.toThrow();
    expect(show).not.toHaveBeenCalled();
    expect(phone.conversationCall).toHaveBeenCalledOnce();
  });
});
