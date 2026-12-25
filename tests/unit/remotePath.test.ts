import { describe, expect, it } from "vitest";
import { asSeenFrom, besideProject, folderAbove, hostOf, isFromSsh, isRemote, parentOf, pathOn } from "$lib/remotePath";

describe("where a path points", () => {
  it("reads a plain path as one here", () => {
    expect(isRemote("/home/ada/dev")).toBe(false);
    expect(hostOf("/home/ada/dev")).toBeNull();
    expect(pathOn("/home/ada/dev")).toBe("/home/ada/dev");
    expect(parentOf("/home/ada/dev")).toBeNull();
  });

  it("keeps drive roots and network shares on their machine", () => {
    expect(folderAbove("/work")).toBe("/");
    expect(folderAbove("D:\\work")).toBe("D:\\");
    expect(folderAbove("D:\\")).toBeNull();
    expect(parentOf("chord://lab/D:\\work")).toBe("chord://lab/D:\\");
    expect(pathOn("chord://lab/D:\\work")).toBe("D:\\work");
    expect(parentOf("chord://lab/\\\\server\\share")).toBeNull();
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

  it("names a path of a project's machine with that machine, once", () => {
    const project = "chord://m-lab/srv/api";
    const tree = "chord://m-lab/srv/api/.claude/worktrees/fix";
    expect(besideProject(project, "/srv/api/.claude/worktrees/fix")).toBe(tree);
    expect(besideProject(project, tree)).toBe(tree);
    expect(besideProject("/srv/api", "/srv/api/.claude/worktrees/fix")).toBe("/srv/api/.claude/worktrees/fix");
  });

  it("gives a path bare to an agent on its own machine, and with its host to any other", () => {
    const tree = "chord://m-lab/srv/api/.claude/worktrees/fix";
    expect(asSeenFrom("chord://m-lab/home/ada", tree)).toBe("/srv/api/.claude/worktrees/fix");
    expect(asSeenFrom("chord://m-den/home/ada", tree)).toBe(tree);
    expect(asSeenFrom("/home/ada", tree)).toBe(tree);
    expect(asSeenFrom("/home/ada", "/srv/api")).toBe("/srv/api");
  });

  it("never takes a path kept from ssh for one here", () => {
    const path = "ssh://ada@lab/home/ada/dev";
    expect(isRemote(path)).toBe(true);
    expect(isFromSsh(path)).toBe(true);
    expect(hostOf(path)).toBe("ssh://ada@lab");
    expect(pathOn(path)).toBe("/home/ada/dev");
  });
});
