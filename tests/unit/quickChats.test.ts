import { describe, expect, it } from "vitest";
import { clickChat, windowKey } from "$lib/quickChats.svelte";
import type { Session } from "$lib/sessions.svelte";
const row = (key: string, extra = {}) => ({ key, needs: null, unread: false, ...extra }) as Session;
describe("quick chat selection", () => {
  it("opens asking before unread before last used", () => {
    const last = row("last"), unread = row("unread", { unread: true }), asking = row("asking", { needs: "permission" });
    expect(clickChat([last, unread, asking], "last")).toBe(asking);
    expect(clickChat([last, unread], "last")).toBe(unread);
    expect(clickChat([unread, last], "last")).toBe(unread);
    expect(clickChat([row("other"), last], "last")).toBe(last);
    expect(clickChat([], null)).toBeNull();
  });
  it("claims only the local new and list modifier chords", () => {
    const event = { key: "n", metaKey: true, ctrlKey: false, altKey: false, shiftKey: false };
    expect(windowKey(event, true)).toBe("new");
    expect(windowKey({ ...event, key: "k" }, true)).toBe("list");
    expect(windowKey({ ...event, key: "k" }, true, true)).toBeNull();
    expect(windowKey({ ...event, key: "k", shiftKey: true }, true, true)).toBe("list");
    expect(windowKey({ ...event, metaKey: false, ctrlKey: true }, true)).toBeNull();
    expect(windowKey({ ...event, metaKey: false, ctrlKey: true }, false)).toBe("new");
    expect(windowKey({ ...event, shiftKey: true }, true)).toBeNull();
    expect(windowKey({ ...event, metaKey: false }, true)).toBeNull();
  });
});
