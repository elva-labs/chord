import { afterEach, describe, expect, it } from "vitest";
import { flushSync } from "svelte";
import { cleanup, render, screen } from "@testing-library/svelte";
import { Conversation } from "$lib/conversation.svelte";
import { exactTime, startedIds } from "$lib/thread";
import Thread from "$lib/components/conversation/Thread.svelte";

// A thread drawn where no window gives it a host, as on a device without
// the desktop's sessions: it says only what its conversation holds.

afterEach(cleanup);

const SENT = Date.UTC(2026, 11, 1, 9, 30);

function conversation() {
  const said = new Conversation(() => SENT + 60_000);
  said.apply({ type: "message", message: "m-1", state: "sent", error: null, text: "Look into the build", images: [] }, SENT);
  said.apply({ type: "turnStarted", messages: ["m-1"] }, SENT + 1_000);
  said.apply({ type: "toolStarted", call: "c-1", parent: null, name: "start", kind: "mcp" }, SENT + 2_000);
  said.apply(
    {
      type: "toolFinished",
      call: "c-1",
      parent: null,
      output: "Started session sid-2 in /home/ada/dev/one. It has the prompt.",
      error: false,
      truncated: false,
      changes: [],
    },
    SENT + 3_000,
  );
  said.apply({ type: "text", block: "b-1", parent: null, text: "Started one to look.", done: true }, SENT + 4_000);
  flushSync();
  return said;
}

describe("a thread with no host", () => {
  it("offers no way to another session, no started card, and times only from its events", () => {
    const said = conversation();
    const run = said.entries.find((entry) => entry.kind === "agent");
    expect(run?.kind === "agent" ? startedIds(run.parts) : []).toEqual(["sid-2"]);
    render(Thread, {
      props: {
        conversation: said,
        root: "/home/ada/dev/one",
        intro: null,
        agent: "Claude",
        sender: () => ({ id: "sid-9", name: "Planner", key: "row-9" }),
      },
    });
    const message = screen.getByTestId("user-message");
    expect(screen.getByTestId("message-sender")).toHaveTextContent("Planner");
    expect(screen.queryByTestId("message-sender-go")).toBeNull();
    expect(screen.queryByText("Go to it")).toBeNull();
    expect(screen.getByTestId("agent-run")).toHaveTextContent("Started one to look.");
    expect(screen.queryByTestId("started-sessions")).toBeNull();
    expect(message.querySelector("time")).toHaveTextContent(exactTime(SENT));
  });
});
