import { describe, expect, it } from "vitest";
import { Conversation } from "$lib/conversation.svelte";
import { cronNext, wakeUpPending } from "$lib/integrated.svelte";
import { fakeIntegrated } from "../fakeIntegrated";

const TEN = new Date(2026, 11, 15, 10, 0).getTime();
const MINUTE = 60_000;

/** A Claude Code session whose events go to a conversation, its clock at
    ten in the morning, local time. */
function played() {
  const fake = fakeIntegrated();
  const conversation = new Conversation(() => TEN);
  fake.subscribe((event) => {
    if (event.id !== "int-1") return;
    const { id: _id, ...body } = event;
    conversation.apply(body as Parameters<Conversation["apply"]>[0]);
  });
  fake.start({ agent: "claude-code", project: "/repo", model: "sonnet" });
  const turn = (calls: (id: string) => void) => {
    fake.startTurn("int-1");
    calls("int-1");
    fake.endTurn("int-1");
  };
  return { fake, conversation, turn };
}

describe("a wake-up of the run's own", () => {
  it("counts a recurring timed prompt until it is deleted", () => {
    const { fake, conversation, turn } = played();
    turn((id) =>
      fake.tool(
        id,
        "CronCreate",
        { cron: "*/5 * * * *", prompt: "check" },
        "Scheduled job a1b2",
      ),
    );
    expect(wakeUpPending(conversation, TEN + 60 * MINUTE)).toBe(true);
    turn((id) => fake.tool(id, "CronDelete", { id: "a1b2" }, "Deleted"));
    expect(wakeUpPending(conversation, TEN + 60 * MINUTE)).toBe(false);
  });

  it("deletes the timed prompt the deletion names", () => {
    const { fake, conversation, turn } = played();
    turn((id) => {
      fake.tool(
        id,
        "CronCreate",
        { cron: "*/5 * * * *", prompt: "a" },
        "Scheduled job aaaa",
      );
      fake.tool(
        id,
        "CronCreate",
        { cron: "30 10 15 12 *", prompt: "b", recurring: false },
        "Scheduled job bbbb",
      );
      fake.tool(id, "CronDelete", { id: "aaaa" }, "Deleted");
    });
    expect(wakeUpPending(conversation, TEN + 15 * MINUTE)).toBe(true);
    expect(wakeUpPending(conversation, TEN + 31 * MINUTE)).toBe(false);
  });

  it("counts a timed prompt that fires once only until its time has passed", () => {
    const { fake, conversation, turn } = played();
    turn((id) =>
      fake.tool(
        id,
        "CronCreate",
        { cron: "12 10 15 12 *", prompt: "once", recurring: false },
        "Scheduled job c3",
      ),
    );
    expect(wakeUpPending(conversation, TEN + 11 * MINUTE)).toBe(true);
    expect(wakeUpPending(conversation, TEN + 15 * MINUTE)).toBe(false);
  });

  it("does not count a timed prompt that failed", () => {
    const { fake, conversation, turn } = played();
    turn((id) => {
      const call = fake.startTool(id, "CronCreate", {
        cron: "not a cron",
        prompt: "check",
      });
      fake.finishTool(id, call, "Invalid cron expression", { error: true });
    });
    expect(wakeUpPending(conversation, TEN)).toBe(false);
  });

  it("does not count a wake-up the same turn stopped, nor one an earlier turn set", () => {
    const { fake, conversation, turn } = played();
    turn((id) => {
      fake.tool(
        id,
        "ScheduleWakeup",
        { delaySeconds: 600, prompt: "again" },
        "scheduled",
      );
      fake.tool(id, "ScheduleWakeup", { stop: true }, "stopped");
    });
    expect(wakeUpPending(conversation, TEN)).toBe(false);
    turn((id) =>
      fake.tool(
        id,
        "ScheduleWakeup",
        { delaySeconds: 600, prompt: "again" },
        "scheduled",
      ),
    );
    expect(wakeUpPending(conversation, TEN)).toBe(true);
    turn((id) => fake.tool(id, "Read", { file_path: "/repo/a" }, "a"));
    expect(wakeUpPending(conversation, TEN)).toBe(false);
  });
});

describe("the next time a cron expression names", () => {
  it("reads fixed, stepped, ranged and listed fields in local time", () => {
    expect(cronNext("12 10 15 12 *", TEN)).toBe(TEN + 12 * MINUTE);
    expect(cronNext("*/5 * * * *", TEN)).toBe(TEN + 5 * MINUTE);
    expect(cronNext("0 9-11 * * *", TEN)).toBe(TEN + 60 * MINUTE);
    expect(cronNext("0 8,9 * * *", TEN)).toBe(
      new Date(2026, 11, 16, 8, 0).getTime(),
    );
    // 15 December 2026 is a Tuesday; the next Monday is the 21st.
    expect(cronNext("0 9 * * 1", TEN)).toBe(
      new Date(2026, 11, 21, 9, 0).getTime(),
    );
    expect(cronNext("0 9 1 1 *", TEN)).toBe(
      new Date(2027, 0, 1, 9, 0).getTime(),
    );
  });

  it("is null for an expression that does not read", () => {
    expect(cronNext("not a cron", TEN)).toBeNull();
    expect(cronNext("61 * * * *", TEN)).toBeNull();
    expect(cronNext("0 0 31 2 *", TEN)).toBeNull();
  });
});
