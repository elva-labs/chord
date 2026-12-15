import { describe, expect, it } from "vitest";
import { compareVersions, isVersion, olderThan } from "$lib/version";

describe("the order of Chord's versions", () => {
  it("orders releases by their numbers", () => {
    expect(compareVersions("0.9.4", "0.9.5")).toBeLessThan(0);
    expect(compareVersions("0.9.10", "0.9.9")).toBeGreaterThan(0);
    expect(compareVersions("1.0", "1.0.0")).toBe(0);
    expect(compareVersions("v1.2.0", "1.2.0")).toBe(0);
  });

  it("puts a pre-release before its release, and pre-releases by their parts", () => {
    expect(compareVersions("1.0.0-beta.22", "1.0.0-beta.24")).toBeLessThan(0);
    expect(compareVersions("1.0.0-beta.24", "1.0.0")).toBeLessThan(0);
    expect(compareVersions("1.0.0", "1.0.0-beta.24")).toBeGreaterThan(0);
    expect(compareVersions("1.0.0-beta.9", "1.0.0-beta.10")).toBeLessThan(0);
    expect(compareVersions("1.0.0-alpha.3", "1.0.0-beta.1")).toBeLessThan(0);
    expect(compareVersions("1.0.0-beta", "1.0.0-beta.1")).toBeLessThan(0);
    expect(compareVersions("1.0.0-1", "1.0.0-beta")).toBeLessThan(0);
    expect(compareVersions("0.9.9", "1.0.0-beta.1")).toBeLessThan(0);
    expect(compareVersions("1.0.0-beta.24", "1.0.0-beta.24")).toBe(0);
  });

  it("ignores build metadata", () => {
    expect(compareVersions("1.0.0-beta.24+abc", "1.0.0-beta.24")).toBe(0);
  });

  it("says a version is older only where both are known", () => {
    expect(olderThan("1.0.0-beta.22", "1.0.0-beta.24")).toBe(true);
    expect(olderThan("1.0.0-beta.24", "1.0.0-beta.24")).toBe(false);
    expect(olderThan("1.0.0", "1.0.0-beta.24")).toBe(false);
    expect(olderThan("", "1.0.0-beta.24")).toBe(false);
    expect(olderThan("1.0.0-beta.22", null)).toBe(false);
    expect(olderThan("dev", "1.0.0-beta.24")).toBe(false);
    expect(olderThan("1.0.0-beta.22", "dev")).toBe(false);
  });

  it("knows what reads as a version", () => {
    for (const version of ["1.0.0", "v1.2", "1.0.0-beta.24", "1.0.0-test", "1.0.0-beta.24+abc"]) expect(isVersion(version)).toBe(true);
    for (const version of ["", " ", "dev", "1.x", "1.0.0-", "beta.22", null]) expect(isVersion(version)).toBe(false);
  });
});
