import { beforeEach, describe, expect, it } from "vitest";
import { SIGNED_OUT, type AccountOverview } from "$lib/core";
import { adding, answerInRow, resetAdding, rowFor, rowsAsking, seat } from "$lib/addingMachine.svelte";

const request = (pairing: string, platform = "macos") => ({ pairing, platform, version: "1.0.0", created: 0, expires: 0 });
const answer = (pairing: string, state = "waiting") => ({ pairing, state, label: null, suggestNewKey: false });
const overview = (fields: Record<string, unknown>) => ({ ...SIGNED_OUT, signedIn: true, ...fields }) as AccountOverview;

beforeEach(resetAdding);

describe("the row a machine asks in", () => {
  it("is the one whose steps are open, and else by its platform", () => {
    expect(rowFor("macos", null, false)).toBe("computer");
    expect(rowFor("linux", null, false)).toBe("server");
    expect(rowFor("linux", "computer", false)).toBe("computer");
    expect(rowFor("macos", "server", false)).toBe("server");
    expect(rowFor("linux", "phone", false)).toBe("server");
  });

  it("is the computer's for Windows, which has no server, and where servers cannot be added", () => {
    expect(rowFor("windows", "server", false)).toBe("computer");
    expect(rowFor("linux", "server", true)).toBe("computer");
  });

  it("stays while it asks and is let in, whichever row is opened", () => {
    adding.open = "server";
    seat(overview({ requests: [request("p1")] }), false);
    adding.open = "computer";
    seat(overview({ requests: [request("p1")] }), false);
    expect(adding.as).toEqual({ p1: "server" });
    const letIn = overview({ answers: [answer("p1")] });
    seat(letIn, false);
    expect([...rowsAsking(letIn)]).toEqual(["server"]);
    expect(answerInRow(answer("p1", "joined") as never)).toBe(false);
  });

  it("is each machine's own, and forgotten with it", () => {
    const both = overview({ requests: [request("p1", "windows"), request("p2", "linux")], phone: { status: "request", pairing: "p3" } });
    adding.open = "phone";
    seat(both, false);
    expect(rowsAsking(both)).toEqual(new Set(["computer", "server", "phone"]));
    adding.folded = ["computer", "phone"];
    seat(overview({ phone: { status: "request", pairing: "p3" } }), false);
    expect(adding.as).toEqual({});
    expect(adding.folded).toEqual(["phone"]);
  });

  it("does not hold an answer whose question was never shown in a row", () => {
    const told = overview({ answers: [answer("p9")] });
    seat(told, false);
    expect(rowsAsking(told).size).toBe(0);
  });
});
