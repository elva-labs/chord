import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Settings } from "$lib/core";
import { adoptHints, hintMayShow, hintSettled, hintShown, hintsOn, hintsSettings, resetHints, setHintsOn } from "$lib/hints.svelte";
import { browserMoment, LocalPage, localHost } from "$lib/sessionHints.svelte";
import { countConversations } from "$lib/firstConversations";

const sent = vi.hoisted(() => [] as Record<string, unknown>[]);
vi.mock("$lib/persist", async (original) => ({
  ...(await original<typeof import("$lib/persist")>()),
  persist: (change: Partial<Settings>) => {
    sent.push(change);
    return Promise.resolve(null);
  },
}));

beforeEach(() => {
  vi.useFakeTimers({ now: new Date(2026, 11, 29, 12) });
  localStorage.clear();
  resetHints();
  sent.length = 0;
  countConversations(true);
});
afterEach(() => void vi.useRealTimers());

describe("the hints kept with the settings", () => {
  it("wait for the core to tell what was shown", () => {
    expect(hintMayShow("team")).toBe(false);
    adoptHints(undefined, undefined);
    expect(hintMayShow("team")).toBe(true);
    expect(hintsSettings()).toEqual({});
  });

  it("are shown once, and no other the same day on this device", () => {
    adoptHints(undefined, []);
    hintShown("team");
    expect(sent).toEqual([{ hintsShown: ["team"] }]);
    expect(hintMayShow("team")).toBe(false);
    expect(hintMayShow("browser")).toBe(false);
    vi.setSystemTime(new Date(2026, 11, 30, 0, 1));
    expect(hintMayShow("browser")).toBe(true);
    expect(hintMayShow("team")).toBe(false);
  });

  it("end with the feature's use, which leaves the day free", () => {
    adoptHints(undefined, []);
    hintSettled("browser");
    hintSettled("browser");
    expect(sent).toEqual([{ hintsShown: ["browser"] }]);
    expect(hintMayShow("browser")).toBe(false);
    expect(hintMayShow("team")).toBe(true);
  });

  it("end when another device showed them, and never come back", () => {
    adoptHints(true, ["team"]);
    adoptHints(true, []);
    expect(hintMayShow("team")).toBe(false);
    expect(hintMayShow("browser")).toBe(true);
  });

  it("stay over where the settings lost them, which are given them once", () => {
    adoptHints(undefined, []);
    hintShown("team");
    sent.length = 0;
    // The window starts again, and the write had failed.
    resetHints();
    vi.setSystemTime(new Date(2026, 11, 30, 12));
    adoptHints(undefined, ["phoneNotifications"]);
    expect(hintMayShow("team")).toBe(false);
    expect(hintMayShow("browser")).toBe(true);
    expect(sent).toEqual([{ hintsShown: ["phoneNotifications", "team"] }]);
    adoptHints(undefined, ["phoneNotifications"]);
    expect(sent).toHaveLength(1);
  });

  it("are kept on the device by name alone", () => {
    localStorage.setItem("chord.hintsShown", JSON.stringify(["team", "not a name", 4]));
    adoptHints(undefined, []);
    expect(sent).toEqual([{ hintsShown: ["team"] }]);
    localStorage.setItem("chord.hintsShown", "{broken");
    resetHints();
    adoptHints(undefined, ["browser"]);
    expect(JSON.parse(localStorage.getItem("chord.hintsShown")!)).toEqual(["browser"]);
  });

  it("are off with the switch, which is on until chosen", () => {
    adoptHints(undefined, []);
    expect(hintsOn()).toBe(true);
    setHintsOn(false);
    expect(sent).toEqual([{ hints: false }]);
    expect(hintMayShow("team")).toBe(false);
  });
});

describe("a page served on this machine", () => {
  it("is told by its host", () => {
    expect(localHost("http://localhost:5173/invoices?id=1")).toBe("localhost:5173");
    expect(localHost("http://127.0.0.1:8080")).toBe("127.0.0.1:8080");
    for (const other of ["https://example.com/localhost", "http://localhost.example.com", "not a link"])
      expect(localHost(other)).toBeNull();
  });

  it("brings the hint once the user is back from it", () => {
    const page = new LocalPage();
    page.opened("http://localhost:5173/");
    page.returned();
    expect(page.back).toBeNull();
    page.left();
    expect(page.back).toBeNull();
    page.returned();
    const show = vi.fn();
    const moment = browserMoment(page.back, show)!;
    expect(moment.words).toBe("Open localhost:5173 beside this conversation");
    moment.run();
    expect(show).toHaveBeenCalledWith("http://localhost:5173/");
    page.forget();
    expect(browserMoment(page.back, show)).toBeNull();
  });

  it("brings none for a page elsewhere, clicked last", () => {
    const page = new LocalPage();
    page.opened("http://localhost:5173/");
    page.opened("https://example.com/");
    page.left();
    page.returned();
    expect(page.back).toBeNull();
  });
});
