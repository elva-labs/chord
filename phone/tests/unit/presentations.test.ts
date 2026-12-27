import { describe, expect, it, vi } from "vitest";
import { Files, cards, unpaired, closingFor, questionFor, description, relativeImage, type Copy, type Presented } from "../../src/presentations";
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

it("uses the supplied call across scopes and never infers an unknown call from names", () => {
  const scoped = "a".repeat(64) + ":source";
  const conversation = transcript({ id: "same", at: 1 }, { id: scoped, at: 2, name: "present", input: {} });
  expect([...cards(conversation, [row]).keys()]).toEqual(["same"]);
  expect(cards(conversation, [{ ...row, call: null }]).size).toBe(0);
  expect([...cards(conversation, [{ ...row, call: "source" }]).keys()]).toEqual([scoped]);
});
