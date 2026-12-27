import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { kitConfig } from "../../kit-config.js";
import { framesFor, windowPolicy } from "../../window-policy.js";

/**
 * The window's policy runs only the app's own scripts and reaches no
 * network but the app's own calls. SvelteKit writes it into the page and
 * adds the hash of its start script, so Tauri adds nothing of its own.
 */
describe("window policy", () => {
  const policy = windowPolicy as Record<string, string[]>;
  const network = (sources: string[]) => sources.filter((source) => /^(?:https?|wss?):/.test(source));

  it("is the policy SvelteKit gives the page, by hash", () => {
    expect(kitConfig.csp).toEqual({ mode: "hash", directives: windowPolicy });
  });

  it("is the only one, Tauri adding none", () => {
    const { security } = JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8")).app;
    expect(security.csp).toBeNull();
  });

  it("runs only the app's own scripts", () => {
    expect(policy["script-src"]).toEqual(["self"]);
    expect(policy["default-src"]).toEqual(["self"]);
    expect(policy["worker-src"]).toEqual(["self"]);
  });

  it("reaches no network but the app's own calls and its account picture", () => {
    expect(network(policy["connect-src"])).toEqual(["http://ipc.localhost"]);
    const frames = network(framesFor(process.env.TAURI_ENV_PLATFORM));
    expect(network(policy["img-src"])).toEqual([...frames, "https://avatars.githubusercontent.com"]);
    expect(network(policy["media-src"])).toEqual(frames);
    for (const directive of ["font-src", "style-src", "object-src"])
      expect(network(policy[directive])).toEqual([]);
  });

  it("lets a frame load only what the app serves for frames", () => {
    expect(policy["frame-src"]).toEqual(framesFor(process.env.TAURI_ENV_PLATFORM));
  });

  it("names the frames' scheme only as the platform built for takes it", () => {
    expect(framesFor("darwin")).toEqual(["chord-page:"]);
    expect(framesFor("linux")).toEqual(["chord-page:"]);
    expect(framesFor("windows")).toEqual(["http://chord-page.localhost"]);
    expect(framesFor(undefined)).toEqual(["chord-page:", "http://chord-page.localhost"]);
  });

  it("embeds only a blob the window made, never a data: document", () => {
    expect(policy["object-src"]).toEqual(["blob:"]);
  });
});
