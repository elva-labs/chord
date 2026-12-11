import { beforeEach, describe, expect, it } from "vitest";
import { didHear, forgetHeardOf, HEARD_MOST, heardFrom, resetPluginHeard } from "$lib/pluginHeard.svelte";

const heard = (session: string, source = "local", plugin = "github", project = "/p") =>
  heardFrom({ source, plugin, project, session });

beforeEach(() => {
  localStorage.clear();
  resetPluginHeard();
});

describe("the window's record of whom a plugin heard from", () => {
  it("knows a session by its plugin and project, and keeps it between runs", () => {
    heard("s-1");
    expect(didHear("local", "github", "/p", "s-1")).toBe(true);
    expect(didHear("local", "git", "/p", "s-1")).toBe(false);
    expect(didHear("other", "github", "/p", "s-1")).toBe(false);
    expect(didHear("local", "github", "/q", "s-1")).toBe(false);
    resetPluginHeard();
    expect(didHear("local", "github", "/p", "s-1")).toBe(true);
  });

  it(`keeps the ${HEARD_MOST} heard from last`, () => {
    for (let at = 0; at <= HEARD_MOST; at += 1) heard(`s-${at}`);
    // Heard from again, the first is the newest and the second goes.
    heard("s-0");
    heard(`s-${HEARD_MOST + 1}`);
    expect(didHear("local", "github", "/p", "s-0")).toBe(true);
    expect(didHear("local", "github", "/p", "s-1")).toBe(false);
    expect(didHear("local", "github", "/p", "s-2")).toBe(false);
    expect(didHear("local", "github", "/p", "s-3")).toBe(true);
  });

  it("forgets a source's plugins when the source is removed", () => {
    heard("s-1");
    heard("s-2", "kept");
    forgetHeardOf("local");
    expect(didHear("local", "github", "/p", "s-1")).toBe(false);
    expect(didHear("kept", "github", "/p", "s-2")).toBe(true);
    resetPluginHeard();
    expect(didHear("local", "github", "/p", "s-1")).toBe(false);
  });

  it("reads nothing from a record it cannot read", () => {
    localStorage.setItem("chord.plugin-heard", "{not json");
    resetPluginHeard();
    expect(didHear("local", "github", "/p", "s-1")).toBe(false);
    heard("s-1");
    expect(didHear("local", "github", "/p", "s-1")).toBe(true);
  });
});
