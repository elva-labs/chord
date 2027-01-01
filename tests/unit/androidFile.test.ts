import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { androidAddress, androidFile, attachesAndroid } from "$lib/androidFile";

/**
 * The app builds the address of its own version's Android file, and the
 * release workflow makes that file. The name is said once, and which
 * versions have a file is said in both, so the two are held together here.
 */
const workflow = readFileSync(".github/workflows/release.yml", "utf8");
const job = /\n {2}android:\n([\s\S]*?)\n {2}\w+:\n/.exec(workflow)![1];

describe("the Android file of a release", () => {
  it("is named by the app's own rule in the workflow", () => {
    expect(job).toContain("node scripts/android-file.mjs");
    expect(workflow).not.toContain("Chord.Android");
    const printed = execFileSync("node", ["scripts/android-file.mjs", "1.0.0-beta.48"], { encoding: "utf8" });
    expect(printed.trim()).toBe(androidFile("1.0.0-beta.48"));
  });

  it("keeps the name the releases out there have", () => {
    expect(androidFile("1.0.0-beta.48")).toBe("Chord.Android.preview.1.0.0-beta.48.arm64.apk");
  });

  it("is attached for the versions the app links to, and no others", () => {
    const condition = /^ {4}if: (.*)$/m.exec(job)![1];
    expect(condition).toContain("(contains(github.ref_name, '-beta.') || !contains(github.ref_name, '-'))");
    for (const version of ["1.0.0-beta.48", "2.1.0-beta.1", "1.0.0", "1.2.3", "1.0.0-rc.1", "1.0.0-test"])
      expect(attachesAndroid(version), version).toBe(version.includes("-beta.") || !version.includes("-"));
  });

  it("is linked to by this app's version, and not where there is none", () => {
    expect(androidAddress("1.0.0-beta.48", false)).toBe(
      "https://github.com/elva-labs/chord/releases/download/v1.0.0-beta.48/Chord.Android.preview.1.0.0-beta.48.arm64.apk",
    );
    expect(androidAddress("1.0.0", false)).toBe(
      "https://github.com/elva-labs/chord/releases/download/v1.0.0/Chord.Android.preview.1.0.0.arm64.apk",
    );
    for (const version of ["1.0.0-test", "1.0.0-rc.1", "", null]) expect(androidAddress(version, false)).toBeNull();
    expect(androidAddress("1.0.0-beta.48", true)).toBeNull();
  });
});

describe("the Chord account in a release", () => {
  it("is in every one, stable or beta", () => {
    expect(workflow).toMatch(/^ {2}VITE_CHORD_ACCOUNT: "1"$/m);
  });
});
