import { describe, expect, it } from "vitest";
import { hostOf, isRelayHost, isRemote, parentOf, pathOn, rootOf } from "$lib/remotePath";

describe("where a path points", () => {
  it("reads a plain path as one here", () => {
    expect(isRemote("/home/ada/dev")).toBe(false);
    expect(hostOf("/home/ada/dev")).toBeNull();
    expect(pathOn("/home/ada/dev")).toBe("/home/ada/dev");
    expect(parentOf("/home/ada/dev")).toBeNull();
  });

  it("reads an ssh path's host as user@host", () => {
    const path = "ssh://ada@lab/home/ada/dev";
    expect(isRemote(path)).toBe(true);
    expect(hostOf(path)).toBe("ada@lab");
    expect(isRelayHost("ada@lab")).toBe(false);
    expect(rootOf("ada@lab")).toBe("ssh://ada@lab");
    expect(pathOn(path)).toBe("/home/ada/dev");
    expect(parentOf(path)).toBe("ssh://ada@lab/home/ada");
  });

  it("reads a relay path's host as the whole chord://<machine id>", () => {
    const path = "chord://m-lab/home/ada/dev";
    expect(isRemote(path)).toBe(true);
    expect(hostOf(path)).toBe("chord://m-lab");
    expect(isRelayHost("chord://m-lab")).toBe(true);
    expect(rootOf("chord://m-lab")).toBe("chord://m-lab");
    expect(pathOn(path)).toBe("/home/ada/dev");
    expect(parentOf(path)).toBe("chord://m-lab/home/ada");
    expect(parentOf("chord://m-lab/home")).toBe("chord://m-lab/");
    expect(parentOf("chord://m-lab/")).toBeNull();
  });

  it("reads a pty id's host up to its #", () => {
    expect(hostOf("chord://m-lab#pty-3")).toBe("chord://m-lab");
    expect(hostOf("ssh://ada@lab#pty-3")).toBe("ada@lab");
    expect(pathOn("chord://m-lab")).toBe("/");
  });
});
