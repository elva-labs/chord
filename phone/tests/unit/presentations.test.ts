import { describe, expect, it, vi } from "vitest";
import { Files, cards, description, type Copy, type Presented } from "../../src/presentations";
import { fakePhone } from "./fakePhone";
import { Conversation } from "$lib/conversation.svelte";
import { finish } from "../../src/demo/sample";
import { joinHistory } from "../../src/historyParts";

const file: Presented = { index: 3, name: "test.md", size: 2, kind: "document" };
const saved: Copy = { mime: "text/markdown", digest: "old", changed: false, data: btoa("hi") };
const row = { caption: null, id: "one", files: [file], at: 1 };

describe("presentations", () => {
  it("joins repeated descriptions, pairing successful calls from the latest end", () => {
    const part = { ids: ["a"], before: false, after: false, shortened: false, missing: false };
    const earlier = { items: [], cut: false, part, presentations: [row] };
    const read = { ...earlier, presentations: [row, { ...row, id: "two" }], part: { ...part, ids: [] } };
    const joined = joinHistory(earlier, read, "after");
    expect(joined.presentations?.map(p => p.id)).toEqual(["one", "two"]);
    const conversation = new Conversation();
    conversation.apply({type:"turnStarted", messages: []}, 0);
    for (const call of ["old", "first", "failed", "last"]) {
      conversation.apply({type:"toolStarted", parent:null, call, kind:"mcp", name:"chord.present"}, 1);
      const event = finish(call);
      if (event.type === "toolFinished") event.error = call === "failed";
      conversation.apply(event, 2);
    }
    const pairs = cards(conversation, joined.presentations!);
    expect([...pairs].map(([key, p]) => [key, p.id])).toEqual([["last", "two"], ["first", "one"]]);
    expect(description(row)).toBe("Document");
    const page = { ...file, kind: "page" as const };
    expect(description({ ...row, files: [page,page] })).toBe("2 mockups");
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

  it("rejects a mismatched reply before rendering or caching it", async () => {
    const {phone} = fakePhone();
    phone.conversationCall = vi.fn(async () => ({ ...saved, mime:"text/html", start:0, total:2 })) as typeof phone.conversationCall;
    const show = vi.fn();
    await expect(new Files(phone,"m","t").open("one",file,true,new AbortController().signal,show)).rejects.toThrow();
    expect(show).not.toHaveBeenCalled();
  });
});
