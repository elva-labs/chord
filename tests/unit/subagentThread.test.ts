import { afterEach, describe, expect, it } from "vitest";
import {
  closeSubagentThread,
  openSubagentThread,
  openThreadOf,
  subagentThread,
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
