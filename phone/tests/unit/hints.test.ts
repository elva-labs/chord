import { beforeEach, expect, it, vi } from "vitest";
import { countSessions, followHints, hintMayCome, hints, hintShown, hintsOn, notificationsKnown, setHintsOn } from "../../src/hints.svelte";
import type { Preferences, System } from "../../src/notifications.svelte";
import type { AccountHints, HintsChange, SessionsList } from "../../src/phone";
import { accountCopy, forgetSettings } from "../../src/settings.svelte";
import { machine, mockupList } from "../lists";
import { fakePhone } from "./fakePhone";

const system: System = { services: true, enabled: false, asked: false, blocked: [] };
const off: Preferences = { choices: { on: false, machines: [], projects: {} }, projects: [] };

function bridge(says: Partial<System> | null) {
  window.ChordSystem = (says === null ? {} : { noticeState: () => JSON.stringify({ ...system, ...says }) }) as typeof window.ChordSystem;
}
function notifications(value: Preferences | null | undefined) {
  accountCopy.data = { name: null, login: null, picture: null, devices: [], notifications: value };
}

const asked: HintsChange[] = [];
let has: AccountHints | null;
let changed = () => {};
async function follow() {
  const { phone } = fakePhone();
  phone.onAppearance = async (heard) => {
    changed = heard;
    return () => {};
  };
  phone.hints = async (change) => {
    if (change) asked.push(change);
    if (has && change?.on !== undefined) has.on = change.on;
    if (has && change?.shown) has.shown.push(change.shown);
    return structuredClone(has);
  };
  const stop = followHints(phone);
  if (has) await vi.waitFor(() => expect(hints.known).toBe(true));
  return stop;
}

beforeEach(() => {
  vi.useRealTimers();
  localStorage.clear();
  forgetSettings();
  asked.length = 0;
  has = { on: null, shown: [] };
  bridge({});
  notifications(off);
  countSessions(mockupList());
});

it("comes only where notifications can be turned on", async () => {
  const stop = await follow();
  expect(hintMayCome(undefined)).toBe(true);
  for (const says of [
    { asked: true }, { asked: null }, { asked: undefined }, { problem: "noFcm" as const }, { problem: "older" as const },
    { services: false }, { enabled: true, blocked: ["finished" as const] },
  ]) {
    bridge(says);
    expect(hintMayCome(undefined), JSON.stringify(says)).toBe(false);
  }
  bridge(null);
  expect(hintMayCome(undefined)).toBe(false);
  bridge({ enabled: true, asked: true });
  expect(hintMayCome(undefined)).toBe(true);
  for (const value of [null, undefined, { ...off, unsupported: true }, { ...off, choices: { ...off.choices, on: true } }]) {
    notifications(value);
    expect(hintMayCome(undefined), JSON.stringify(value)).toBe(false);
  }
  notifications(off);
  expect(hintMayCome(machine("a", "studio", { notifications: false }))).toBe(false);
  expect(hintMayCome(machine("a", "studio"))).toBe(true);
  stop();
});

it("waits for the account's record and forgets it with the account", async () => {
  has = null;
  const stop = await follow();
  expect(hintMayCome(undefined)).toBe(false);
  notificationsKnown();
  setHintsOn(false);
  expect(asked).toEqual([]);
  has = { on: false, shown: ["team"] };
  changed();
  await vi.waitFor(() => expect(hintsOn()).toBe(false));
  expect(hintMayCome(undefined)).toBe(false);
  stop();
  expect(hints.known).toBe(false);
  expect(hintsOn()).toBe(true);
});

it("shows once ever, one a day on this phone, and tells the account once", async () => {
  const stop = await follow();
  hintShown();
  hintShown();
  notificationsKnown();
  expect(hintMayCome(undefined)).toBe(false);
  expect(asked).toEqual([{ shown: "phoneNotifications" }]);
  expect(localStorage.getItem("chord.hintDay")).toMatch(/^\d{4}-\d\d-\d\d$/);
  stop();
});

it("stays over on this phone after signing out, and the next account is told", async () => {
  has = null;
  const offline = await follow();
  hintShown();
  offline();
  localStorage.setItem("chord.hintDay", "2020-01-01");
  has = { on: null, shown: [] };
  const again = await follow();
  expect(hintMayCome(undefined)).toBe(false);
  await vi.waitFor(() => expect(asked).toEqual([{ shown: "phoneNotifications" }]));
  changed();
  again();
  expect(JSON.parse(localStorage.getItem("chord.hintsShown")!)).toEqual(["phoneNotifications"]);
});

it("is not brought back by a write that failed", async () => {
  const { phone } = fakePhone();
  phone.hints = async (change) => {
    if (change) throw new Error("no room");
    return { on: null, shown: [] };
  };
  for (const day of ["2026-12-28", "2020-01-01"]) {
    const stop = followHints(phone);
    await vi.waitFor(() => expect(hints.known).toBe(true));
    if (day === "2026-12-28") hintShown();
    localStorage.setItem("chord.hintDay", day);
    expect(hintMayCome(undefined)).toBe(false);
    stop();
  }
});

it("changes the switch at once, and back where it was not kept", async () => {
  const stop = await follow();
  setHintsOn(false);
  expect(hintsOn()).toBe(false);
  await vi.waitFor(() => expect(asked).toEqual([{ on: false }]));
  stop();
  const { phone } = fakePhone();
  phone.hints = async (change) => {
    if (change) throw new Error("no room");
    return { on: null, shown: [] };
  };
  const other = followHints(phone);
  await vi.waitFor(() => expect(hints.known).toBe(true));
  setHintsOn(false);
  await vi.waitFor(() => expect(hintsOn()).toBe(true));
  other();
});

it("counts from an empty list only where every computer is heard", async () => {
  const stop = await follow();
  localStorage.clear();
  const list = (follows: "held" | "away"): SessionsList => ({ ...mockupList(), sessions: [], machines: [machine("a", "studio", { follows })] });
  countSessions(list("away"));
  expect(localStorage.getItem("chord.firstConversations")).toBeNull();
  countSessions(list("held"));
  expect(localStorage.getItem("chord.firstConversations")).toBe("0");
  // The sessions made since are the first conversations, not old ones.
  countSessions(mockupList());
  expect(hintMayCome(undefined)).toBe(false);
  stop();
});
