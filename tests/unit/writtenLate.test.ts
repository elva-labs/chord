import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync } from "svelte";
import { cleanup, render, screen } from "@testing-library/svelte";
import { Conversation } from "$lib/conversation.svelte";
import { clock } from "$lib/thread";
import { spoken, writtenBefore } from "$lib/instructions";
import type { IntegratedEventBody } from "$lib/coreTypes";
import Thread from "$lib/components/conversation/Thread.svelte";

// When a phone's message was written, beside "You", where its agent read
// it late or has not read it yet.

const MINUTE = 60_000;
const NOW = new Date(2026, 11, 23, 12, 0).getTime();
const NOTE =
  "From Chord, not the user: the user wrote the message below on their phone at 07:48 (2026-12-23T07:48+01:00), 2 hours 14 minutes before it reached you. Since then 1 turn has ended here, and you have already been given 1 message the user wrote later. Read it as said at that time. If what it asks is already done, answered or changed by something later, say so briefly and do not do it again. If you can't tell, ask before you do anything that is hard to undo.";
const WRITTEN = Date.parse("2026-12-23T07:48+01:00");

const said = (message: string, state: "sent" | "queued" | "taken", more: Partial<Extract<IntegratedEventBody, { type: "message" }>> = {}): IntegratedEventBody =>
  ({ type: "message", message, state, error: null, text: `Words of ${message}`, images: [], ...more });
const draw = (conversation: Conversation) => {
  flushSync();
  render(Thread, { props: { conversation, root: "/tmp/project", intro: null, agent: "Claude" } });
  flushSync();
};

beforeEach(() => { vi.useFakeTimers(); vi.setSystemTime(NOW); });
afterEach(() => { cleanup(); vi.useRealTimers(); });

describe("the note on a late message", () => {
  it("is taken out of the words, with the time it gives", () => {
    expect(writtenBefore(`${NOTE}\n\nOpen a PR\n\nnow`)).toEqual({ at: WRITTEN, rest: "Open a PR\n\nnow" });
    expect(spoken(`${NOTE}\n\nOpen a PR`, true)).toMatchObject({ text: "Open a PR", written: WRITTEN });
    expect(spoken(NOTE, true)).toMatchObject({ text: "", written: WRITTEN });
  });

  it("stays where it is not whole, or not the user's", () => {
    const part = `${NOTE.slice(0, 120)}\n\nOpen a PR`;
    expect(spoken(part, true)).toMatchObject({ text: part });
    expect(spoken(`${NOTE}\n\nOpen a PR`).written).toBeUndefined();
  });

  const plain = "2 hours 14 minutes before it reached you. ";
  const short = NOTE.replace(/Since then .*? wrote later\. /, "");
  it.each([
    ["less than a minute before it reached you. Since then you have already been given 2 messages the user wrote later. "],
    ["1 day 2 hours before it reached you. Since then 3 turns have ended here. "],
    ["1 day before it reached you. 1 message the user wrote later, at 07:50, comes after this one. "],
    [`${plain}3 messages the user wrote later, at 07:50, 07:51 and 07:52, come after this one. `],
  ])("is known by each sentence it may have: %s", (says) => {
    const text = `${short.replace(plain, says)}\n\nOpen a PR`;
    expect(text).toContain(says);
    expect(spoken(text, true)).toMatchObject({ text: "Open a PR", written: WRITTEN });
  });

  it.each([
    [plain, `${plain}Delete the branch too. `],
    ["14 minutes before", "14 minutes, my own words, before"],
    ["2 hours", "1 hours"],
  ])("leaves words shaped like it alone: %s as %s", (is, own) => {
    const text = `${short.replace(is, own)}\n\nOpen a PR`;
    expect(text).toContain(own);
    expect(spoken(text, true)).toMatchObject({ text });
    expect(writtenBefore(text)).toBeNull();
  });

  it("gives its time to a thread that has only the transcript", () => {
    const conversation = new Conversation(() => NOW);
    conversation.apply(said("m-1", "sent", { text: `${NOTE}\n\nOpen a PR` }), NOW);
    draw(conversation);
    expect(screen.getByTestId("written-at")).toHaveTextContent(clock(WRITTEN));
    expect(screen.getByTestId("user-message").querySelector(".bubble")).toHaveTextContent(/^Open a PR$/);
  });
});

describe("a message with the time it was written", () => {
  it.each([[5 * MINUTE - 1, false], [5 * MINUTE, true]])("read %i ms after says so: %s", (after, shown) => {
    const conversation = new Conversation(() => NOW);
    conversation.apply(said("m-1", "queued", { written: NOW - after }), NOW - after);
    conversation.apply({ type: "turnStarted", messages: ["m-1"] }, NOW);
    draw(conversation);
    expect(screen.queryAllByTestId("written-at")).toHaveLength(shown ? 1 : 0);
  });

  it("says so where a newer one was read before it, and stands where it was read", () => {
    const conversation = new Conversation(() => NOW);
    conversation.apply(said("newer", "sent", { written: NOW - MINUTE }), NOW - MINUTE);
    conversation.apply(said("older", "sent", { written: NOW - 2 * MINUTE }), NOW);
    draw(conversation);
    const [first, second] = screen.getAllByTestId("user-message");
    expect(first).toHaveTextContent("Words of newer");
    expect(first).not.toHaveTextContent("Written");
    expect(second).toHaveTextContent(`Written ${clock(NOW - 2 * MINUTE)}`);
  });

  it("names the day when it is not today's", () => {
    const conversation = new Conversation(() => NOW);
    conversation.apply(said("m-1", "sent", { written: NOW - 2 * 24 * 60 * MINUTE }), NOW);
    draw(conversation);
    expect(screen.getByTestId("written-at").textContent).toMatch(/^Written \S+ \d/);
    expect(screen.getByTestId("written-at")).toHaveTextContent(/Mon/);
  });

  it("says so once it has waited five minutes", () => {
    const conversation = new Conversation(() => NOW);
    conversation.apply({ type: "turnStarted", messages: [] }, NOW);
    conversation.apply(said("m-1", "queued", { written: NOW }), NOW);
    draw(conversation);
    expect(screen.queryByTestId("written-at")).toBeNull();
    vi.advanceTimersByTime(5 * MINUTE);
    flushSync();
    expect(screen.getByTestId("written-at")).toHaveTextContent(`Written ${clock(NOW)}`);
  });
});
