import { describe, expect, it } from "vitest";
import { SIGNED_OUT, type AccountOverview, type MachineRow } from "$lib/coreTypes";
import { activityLine } from "$lib/machineActivity";
import { claimOffer, hostingOffer } from "$lib/hostingOffer";

const account: AccountOverview = { ...SIGNED_OUT, signedIn: true, keys: "held", sync: { state: "running" } };
const working = { running: true, waits: null, unread: false } as MachineRow;

describe("live machine activity", () => {
  it("counts a running question once and includes unread sessions", () => {
    const rows = [working, working, { ...working, waits: "permission" as const }];
    expect(activityLine({ state: "online", rows })).toBe("2 sessions working, 1 needs you");
    expect(activityLine({ state: "online", rows: [{ ...working, unread: true }, rows[2]] })).toBe("2 need you");
    expect(activityLine({ state: "online", rows: [working] })).toBe("1 session working");
    expect(activityLine({ state: "online", rows: [] })).toBe("nothing running");
  });

  it("never counts cached sessions as working", () => {
    expect(activityLine({ state: "offline", rows: [working] })).toBe("Offline");
    expect(activityLine({ state: "update", rows: [working] })).toBe("Update Chord there");
  });
});

describe("offering to host", () => {
  it("waits for setup and a second device, including on an existing account", () => {
    expect(hostingOffer(SIGNED_OUT, false, true)).toBe("wait");
    expect(hostingOffer({ ...account, keys: "notHere" }, false, true)).toBe("wait");
    expect(hostingOffer(account, false, false)).toBe("wait");
    expect(hostingOffer(account, false, true)).toBe("ask");
    expect(hostingOffer(account, true, true)).toBe("settled");
    expect(hostingOffer({ ...account, phone: { status: "added" } as AccountOverview["phone"] }, false, true)).toBe("settled");
  });

  it("reserves the question once across windows, only while eligible", async () => {
    localStorage.clear();
    expect(await claimOffer(() => false)).toBe(false);
    expect(await claimOffer(() => true)).toBe(true);
    expect(await claimOffer(() => true)).toBe(false);
    localStorage.clear();
  });
});
