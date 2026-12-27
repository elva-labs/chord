import { expect, test, vi } from "vitest";
import { fakePhone } from "./fakePhone";
import { pictureOf } from "../../src/pictures";
import { MissingHistoryImage } from "$lib/historyImages";

const image = {
  ref: "m/0", data: "", mediaType: "image/png", picture: { id: "opaque", width: 40, height: 30 },
  from: { project: "host", session: "s", agent: "claude-code" },
};
const part = { data: "x".repeat(32768), mediaType: "image/png", total: 32772 };

test("only complete pictures enter the cache and cached images open offline", async () => {
  const fake = fakePhone();
  await fake.phone.conversationFollow("host", "s");
  const controller = new AbortController();
  const cache = vi.fn().mockResolvedValue(null);
  fake.phone.pictureCache = cache;
  fake.answerCall("history_images", ({ offset }) => offset === 0 ? part : { ...part, data: "AAAA" });
  const result = await pictureOf(fake.phone, image, true, true, controller.signal);
  expect(result?.data).toEqual(part.data + "AAAA");
  expect(fake.calls.map(c => c.params)).toEqual([0, 32768].map(offset => ({ picture: "opaque", full: true, offset })));
  expect(cache).toHaveBeenLastCalledWith("host", "s", "opaque", true, result);
  cache.mockResolvedValue(result);
  expect(await pictureOf(fake.phone, image, true, false, controller.signal)).toBe(result);
  expect(fake.calls).toHaveLength(2);
});

test("abandoning a picture stops the transfer after the outstanding part", async () => {
  const fake = fakePhone();
  await fake.phone.conversationFollow("host", "s");
  const controller = new AbortController();
  fake.answerCall("history_images", () => { controller.abort(); return part; });
  await expect(pictureOf(fake.phone, image, true, true, controller.signal)).rejects.toMatchObject({ name: "AbortError" });
  expect(fake.calls).toHaveLength(1);
});

test("one thumbnail may not start a full transfer, and missing pictures are final", async () => {
  const fake = fakePhone();
  await fake.phone.conversationFollow("host", "s");
  const read = () => pictureOf(fake.phone, image, false, true, new AbortController().signal);
  fake.answerCall("history_images", () => part);
  await expect(read()).rejects.toThrow("Invalid picture part");
  fake.answerCall("history_images", () => null);
  await expect(read()).rejects.toBeInstanceOf(MissingHistoryImage);
  expect(fake.calls).toHaveLength(2);
});

test("each part of an earlier picture names the transcript that holds it", async () => {
  const fake = fakePhone();
  await fake.phone.conversationFollow("host", "s");
  fake.answerCall("history_images", ({ offset }) => offset === 0 ? part : { ...part, data: "AAAA" });
  const scope = "a".repeat(64);
  await pictureOf(fake.phone, { ...image, ref: `chord:${scope}:m/0` }, true, true, new AbortController().signal);
  expect(fake.calls.map(c => c.params.scope)).toEqual([scope, scope]);
});
