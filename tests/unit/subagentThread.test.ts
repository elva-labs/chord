import { afterEach, describe, expect, it } from "vitest";
import {
  closeSubagentThread,
  openSubagentThread,
  openThreadOf,
  subagentThread,
  threadReader,
  type ThreadRead,
} from "$lib/subagentThread.svelte";

describe("a subagent's conversation open over its session", () => {
  afterEach(closeSubagentThread);

  it("is open over its own session only, one at a time, until it is left", () => {
    expect(openThreadOf("s1")).toBeNull();
    openSubagentThread({ key: "s1", call: "sp1", thread: "child-1" });
    expect(openThreadOf("s1")).toEqual({ key: "s1", call: "sp1", thread: "child-1" });
    expect(openThreadOf("s2")).toBeNull();
    expect(openThreadOf(null)).toBeNull();
    openSubagentThread({ key: "s2", call: "sp9", thread: "child-9" });
    expect(openThreadOf("s1")).toBeNull();
    expect(subagentThread.open?.thread).toBe("child-9");
    closeSubagentThread();
    expect(openThreadOf("s2")).toBeNull();
  });
});

/** A read the test answers by hand. */
function reads() {
  const asked: { thread: string; answer: (value: string) => void; fail: (error: unknown) => void }[] = [];
  const landed: ThreadRead<string>[] = [];
  const reader = threadReader<string>(
    (thread) => new Promise((answer, fail) => asked.push({ thread, answer: (v) => answer(`${thread}:${v}`), fail })),
    (outcome) => landed.push(outcome),
  );
  const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
  return { asked, landed, reader, flush };
}

describe("reading a subagent's conversation", () => {
  it("has one read out at a time and drops a poll that comes while one is slow", async () => {
    const { asked, landed, reader, flush } = reads();
    reader.request("c1");
    reader.request("c1");
    reader.request("c1");
    expect(asked).toHaveLength(1);
    asked[0].answer("running");
    await flush();
    expect(landed).toEqual([{ ok: true, value: "c1:running" }]);
    reader.request("c1");
    expect(asked).toHaveLength(2);
  });

  it("lets the read that follows a slow one land last, never the older snapshot", async () => {
    const { asked, landed, reader, flush } = reads();
    reader.request("c1");
    reader.request("c1", true);
    expect(asked).toHaveLength(1);
    asked[0].answer("running");
    await flush();
    expect(landed).toEqual([]);
    expect(asked).toHaveLength(2);
    asked[1].answer("stopped");
    await flush();
    expect(landed).toEqual([{ ok: true, value: "c1:stopped" }]);
  });

  it("lets no answer land once disposed, and starts no further read", async () => {
    const { asked, landed, reader, flush } = reads();
    reader.request("c1");
    reader.request("c1", true);
    reader.dispose();
    asked[0].answer("late");
    await flush();
    expect(landed).toEqual([]);
    expect(asked).toHaveLength(1);
    reader.request("c1");
    expect(asked).toHaveLength(1);
  });

  it("lets no failure land once disposed", async () => {
    const { asked, landed, reader, flush } = reads();
    reader.request("c1");
    reader.dispose();
    asked[0].fail("gone");
    await flush();
    expect(landed).toEqual([]);
  });

  it("lands only the answer for the thread last asked for", async () => {
    const { asked, landed, reader, flush } = reads();
    reader.request("c1");
    reader.request("c2");
    asked[0].answer("old");
    await flush();
    expect(landed).toEqual([]);
    expect(asked.map((one) => one.thread)).toEqual(["c1", "c2"]);
    asked[1].answer("new");
    await flush();
    expect(landed).toEqual([{ ok: true, value: "c2:new" }]);
  });

  it("says a read failed", async () => {
    const { asked, landed, reader, flush } = reads();
    reader.request("c1");
    asked[0].fail("no records");
    await flush();
    expect(landed).toEqual([{ ok: false, error: "no records" }]);
    reader.request("c1");
    expect(asked).toHaveLength(2);
  });
});
