import { beforeEach, describe, expect, it } from "vitest";
import { pluginMark } from "$lib/pluginStarts.svelte";
import { resetSenders, senderOf, sentBy, WORKBENCH } from "$lib/senders.svelte";

beforeEach(() => {
  localStorage.clear();
  resetSenders();
});

describe("who sent a message", () => {
  it("keeps the senders of other sessions' messages however many lines plugins tell", () => {
    // As kept from earlier runs: one of the workbench's, then many of a
    // plugin's.
    const kept: Record<string, string> = { "m-workbench": WORKBENCH };
    for (let at = 0; at < 2499; at += 1) kept[`m-plugin-${at}`] = pluginMark("local", "github");
    localStorage.setItem("chord.senders", JSON.stringify(kept));
    resetSenders();
    sentBy("m-plugin-2499", pluginMark("local", "github"));
    expect(senderOf({ id: "m-workbench" })).toMatchObject({ workbench: true });
    // The plugins' own are kept up to their own bound, the newest.
    expect(senderOf({ id: "m-plugin-2499" })).toMatchObject({ plugin: true });
    expect(senderOf({ id: "m-plugin-1500" })).toMatchObject({ plugin: true });
    expect(senderOf({ id: "m-plugin-1499" })).toBeNull();
    // Kept between runs as well.
    resetSenders();
    expect(senderOf({ id: "m-workbench" })).toMatchObject({ workbench: true });
  });

  it("keeps the newest of the others to their own bound", () => {
    const kept: Record<string, string> = {};
    for (let at = 0; at < 1000; at += 1) kept[`m-${at}`] = WORKBENCH;
    kept["m-plugin"] = pluginMark("local", "github");
    localStorage.setItem("chord.senders", JSON.stringify(kept));
    resetSenders();
    sentBy("m-1000", WORKBENCH);
    expect(senderOf({ id: "m-0" })).toBeNull();
    expect(senderOf({ id: "m-1" })).toMatchObject({ workbench: true });
    expect(senderOf({ id: "m-plugin" })).toMatchObject({ plugin: true });
  });
});

it("uses the core's sender ahead of the legacy local mark", () => {
  sentBy("m", WORKBENCH);
  expect(senderOf({ id: "m", sender: { kind: "plugin", name: "Calendar" } })).toMatchObject({ name: "the Calendar plugin", plugin: true });
  expect(senderOf({ id: "remote", sender: { kind: "session", token: "token", name: "Builder" } })).toMatchObject({ name: "Builder" });
  expect(senderOf({ id: "m", sender: null })).toBeNull();
  expect(senderOf({ id: "m" })).toMatchObject({ workbench: true });
  expect(senderOf({ id: "own" })).toBeNull();
});

it("falls back to the desktop's saved author for a message sent before core authors", () => {
  localStorage.setItem("chord.senders", JSON.stringify({ "before-core": pluginMark("local", "Calendar") }));
  resetSenders();
  expect(senderOf({ id: "before-core" })).toMatchObject({ name: "the Calendar plugin", plugin: true });
  expect(senderOf({ id: "before-core", sender: null })).toBeNull();
  expect(senderOf({ id: "before-core", sender: { kind: "session", token: "token", name: "Builder" } })).toMatchObject({ name: "Builder" });
});
