import { createHash } from "node:crypto";
import { expect, it, vi } from "vitest";
import { amountWords, contents, Files, type Presented } from "../../src/presentations";
import { fakePhone } from "./fakePhone";

const size = 96 * 1024;
const original = Buffer.concat([1, 2, 3, 4, 5].map(i => Buffer.alloc(size, i)).concat(Buffer.from("end")));
const page: Presented = { index: 0, name: "page.html", kind: "page", size: original.length };

function answer(start: number, bytes = original) {
  return { start, total: bytes.length, large: true, mime: "text/html", changed: bytes !== original,
    digest: createHash("sha256").update(bytes).digest("base64url"), snapshot: "open",
    data: bytes.subarray(start, start + size).toString("base64") };
}

function reader(request: (offset: number, params: Record<string, unknown>) => unknown) {
  const { phone } = fakePhone();
  phone.conversationCall = vi.fn(async (_m, _t, _method, p) => request(p.offset, p)) as typeof phone.conversationCall;
  const files = new Files(phone, "machine", "token");
  const show = vi.fn();
  const progress = vi.fn();
  const open = (signal = new AbortController().signal, id = "page") =>
    files.open(id, page, true, signal, show, false, undefined, false, undefined, progress);
  return { open, show, progress };
}

it("counts received bytes across gaps and retries only a lost range", async () => {
  const offsets: number[] = [];
  let lose!: (reason: unknown) => void;
  const { open, show, progress } = reader((offset, params) => {
    if (params.preview) throw { refused: true, message: "This file is not available to the phone." };
    offsets.push(offset);
    if (offset === size) {
      if (params.knownDigest) expect(params.knownDigest).toBe(answer(0).digest);
      else return new Promise((_, reject) => lose = reject);
    }
    return answer(offset);
  });
  progress.mockImplementation((received: number) => {
    if (received === original.length - size) lose({ message: "Disconnected" });
  });
  await open();
  expect(offsets).toEqual([0, size, 2 * size, 3 * size, 4 * size, 5 * size, size]);
  expect(progress.mock.calls.map(([bytes]) => bytes)).toEqual([size, size*2, size*3, size*4, size*4+3, original.length]);
  expect(progress).toHaveBeenLastCalledWith(original.length, original.length);
  expect(show.mock.calls[0][0].data).toBe(original.toString("base64"));
});

it("discards all ranges on a changed digest after a stall", async () => {
  vi.useFakeTimers();
  try {
    const changed = Buffer.from("replacement");
    const { open, show } = reader((offset, params) => {
      if (params.knownDigest) return answer(0, changed);
      if (offset === size) return new Promise(() => {});
      return answer(offset);
    });
    const reading = open();
    await vi.advanceTimersByTimeAsync(15001);
    await reading;
    expect(show).toHaveBeenCalledOnce();
    expect(show.mock.calls[0][0].data).toBe(changed.toString("base64"));
  } finally { vi.useRealTimers(); }
});

it("rejects a corrupt part even when the metadata and length agree", async () => {
  const { open, show } = reader(offset => offset === size ? { ...answer(offset), data: answer(0).data } : answer(offset));
  await expect(open()).rejects.toThrow("Invalid presented file.");
  expect(show).not.toHaveBeenCalled();
});

it("closing releases the next file with two native answers still outstanding", async () => {
  const controller = new AbortController();
  const late: (() => void)[] = [];
  const { open, show } = reader((offset, params) => {
    if (params.id === "next") return answer(0, Buffer.from("new"));
    if (!offset) return answer(0);
    return new Promise(resolve => {
      late.push(() => resolve(answer(offset)));
      if (late.length === 2) controller.abort();
    });
  });
  const first = expect(open(controller.signal)).rejects.toMatchObject({ name: "AbortError" });
  await Promise.all([first, open(undefined, "next")]);
  for (const reply of late) reply();
  expect(show).toHaveBeenCalledOnce();
  expect(atob(show.mock.calls[0][0].data)).toBe("new");
});

it("grows to four quick reads and backs off to two when replies slow down", async () => {
  vi.useFakeTimers();
  try {
    const bytes = Buffer.alloc(15 * size);
    const replies = new Map<number, () => void>();
    const { open } = reader(offset => {
      if (!offset) return answer(0, bytes);
      return new Promise(resolve => replies.set(offset, () => {
        replies.delete(offset);
        resolve(answer(offset, bytes));
      }));
    });
    const reading = open();
    await vi.advanceTimersByTimeAsync(0);
    expect(replies.size).toBe(2);
    for (let i = 1; i <= 5; i++) {
      replies.get(i * size)!();
      await vi.advanceTimersByTimeAsync(0);
    }
    expect(replies.size).toBe(4);
    await vi.advanceTimersByTimeAsync(100);
    for (let i = 6; i <= 9; i++) {
      replies.get(i * size)!();
      await vi.advanceTimersByTimeAsync(0);
    }
    expect(replies.size).toBe(2);
    for (let i = 10; i < 15; i++) {
      replies.get(i * size)!();
      await vi.advanceTimersByTimeAsync(0);
    }
    await reading;
  } finally { vi.useRealTimers(); }
});

it("pauses a snapshot for a waiting small picture and resumes without fetching its prefix again", async () => {
  const { phone } = fakePhone();
  const calls: string[] = [];
  phone.conversationCall = vi.fn(async (_m, _t, _method, p) => {
    calls.push(p.path + "@" + p.offset);
    if (p.path === "big.png" && p.offset === size) expect(p.knownDigest).toBe(answer(0).digest);
    const bytes = p.path === "big.png" ? original : Buffer.from("tiny");
    return { ...answer(p.offset, bytes), mime: "image/png" };
  }) as typeof phone.conversationCall;
  const files = new Files(phone, "machine", "token");
  const show = vi.fn();
  const signal = new AbortController().signal;
  let waiting = true;
  const resource = { yieldToOthers: () => waiting };
  const big = () => files.open("page", page, true, signal, show, false, "big.png", false, resource);
  await Promise.all([big(), files.open("page", page, true, signal, show, false, "small.png")]);
  expect(calls).toEqual(["big.png@0", "small.png@0"]);
  expect(show).toHaveBeenCalledOnce();
  waiting = false;
  await big();
  expect(calls[2]).toBe("big.png@" + size);
  expect(show.mock.calls[1][0].data).toBe(original.toString("base64"));
});

it("decodes UTF-8 across part boundaries without changing the saved bytes", async () => {
  const text = "a".repeat(size - 1) + "船🦀";
  const bytes = Buffer.from(text);
  const { open, show } = reader(offset => answer(offset, bytes));
  await open();
  const copy = show.mock.calls[0][0];
  expect(contents(copy)).toBe(text);
  expect(copy.data).toBe(bytes.toString("base64"));
});

it("counts in the unit of the whole without changing width or finishing early", () => {
  expect(amountWords(0, 2_862_086)).toBe("0.0 of 2.9 MB");
  expect(amountWords(1_899_999, 2_862_086)).toBe("1.8 of 2.9 MB");
  expect(amountWords(2_862_086, 2_862_086)).toBe("2.9 of 2.9 MB");
  expect(amountWords(9_500, 412_000)).toBe("\u2007\u20079 of 412 KB");
  expect(amountWords(0, 20)).toBe("0 of 1 KB");
});

it("resumes an image from what came and reads a page's preview first when no card has", async () => {
  const { phone } = fakePhone();
  const asked: [number, boolean][] = [];
  let lost = true;
  phone.conversationCall = vi.fn(async (_m, _t, _method, p) => {
    asked.push([p.offset as number, !!p.preview]);
    if (p.preview) return { ...answer(0, Buffer.from("small")), large: undefined, mime: p.id === "page" ? "text/html" : "image/jpeg" };
    if (p.offset === 2 * size && lost) throw { refused: true, message: "Gone" };
    return { ...answer(p.offset as number), mime: p.id === "page" ? "text/html" : "image/png" };
  }) as typeof phone.conversationCall;
  const files = new Files(phone, "machine", "token");
  const image: Presented = { ...page, name: "map.png", kind: "image" };
  const read = {}, show = vi.fn();
  const open = () => files.open("image", image, true, new AbortController().signal, show, false, undefined, false, read);
  await expect(open()).rejects.toMatchObject({ message: "Gone" });
  expect(show).toHaveBeenCalledWith(expect.objectContaining({ mime: "image/jpeg" }), true);
  lost = false;
  asked.length = 0;
  await open();
  expect(asked[0]).toEqual([2 * size, false]);
  expect(show.mock.lastCall![0].data).toBe(original.toString("base64"));

  asked.length = 0;
  show.mockClear();
  await files.open("page", page, true, new AbortController().signal, show);
  expect(asked[0]).toEqual([0, true]);
  expect(show.mock.calls[0]).toEqual([expect.objectContaining({ data: Buffer.from("small").toString("base64") }), true]);
});
