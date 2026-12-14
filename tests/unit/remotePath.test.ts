import { describe, expect, it } from "vitest";
import { hostOf, isFromSsh, isRemote, parentOf, pathOn } from "$lib/remotePath";

describe("where a path points", () => {
  it("reads a plain path as one here", () => {
    expect(isRemote("/home/ada/dev")).toBe(false);
    expect(hostOf("/home/ada/dev")).toBeNull();
    expect(pathOn("/home/ada/dev")).toBe("/home/ada/dev");
    expect(parentOf("/home/ada/dev")).toBeNull();
  });

  it("reads a relay path's host as the whole chord://<machine id>", () => {
    const path = "chord://m-lab/home/ada/dev";
    expect(isRemote(path)).toBe(true);
    expect(isFromSsh(path)).toBe(false);
    expect(hostOf(path)).toBe("chord://m-lab");
    expect(pathOn(path)).toBe("/home/ada/dev");
    expect(parentOf(path)).toBe("chord://m-lab/home/ada");
    expect(parentOf("chord://m-lab/home")).toBe("chord://m-lab/");
    expect(parentOf("chord://m-lab/")).toBeNull();
    expect(parentOf("chord://m-lab")).toBeNull();
  });

  it("reads a pty id's host up to its #", () => {
    expect(hostOf("chord://m-lab#pty-3")).toBe("chord://m-lab");
    expect(pathOn("chord://m-lab")).toBe("/");
  });

  it("never takes a path kept from ssh for one here", () => {
    const path = "ssh://ada@lab/home/ada/dev";
    expect(isRemote(path)).toBe(true);
    expect(isFromSsh(path)).toBe(true);
    expect(hostOf(path)).toBe("ssh://ada@lab");
    expect(pathOn(path)).toBe("/home/ada/dev");
  });
});
