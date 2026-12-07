import { describe, expect, it } from "vitest";
import { cutMiddle, ELLIPSIS, kindOf, rowLabel } from "$lib/treeRow";

/** Every character as wide as the next, the ellipsis too. */
const chars = (text: string) => text.length;

describe("a file's kind", () => {
  it("is read from the extension, whatever its case", () => {
    expect(kindOf("README.md")).toBe("text");
    expect(kindOf("notes.TXT")).toBe("text");
    expect(kindOf("main.tf")).toBe("code");
    expect(kindOf("FileTree.svelte")).toBe("code");
    expect(kindOf("config.yml")).toBe("code");
  });

  it("is hidden for a dotfile whose extension says nothing", () => {
    expect(kindOf(".gitignore")).toBe("hidden");
    expect(kindOf(".perm-test")).toBe("hidden");
    expect(kindOf(".eslintrc.json")).toBe("code");
  });

  it("is plain for anything else", () => {
    expect(kindOf("LICENSE")).toBe("plain");
    expect(kindOf("logo.png")).toBe("plain");
    expect(kindOf("trailing.")).toBe("plain");
  });
});

describe("a name cut in the middle", () => {
  const long = "customer-volvo-prod-cross-account-readonly-role.tf";

  it("is left whole when it fits", () => {
    expect(cutMiddle("main.tf", 7, chars)).toBe("main.tf");
    expect(cutMiddle(long, 200, chars)).toBe(long);
  });

  it("keeps the start and the end with the extension, as wide as the room", () => {
    const cut = cutMiddle(long, 28, chars);
    expect(cut).toHaveLength(28);
    expect(cut).toBe(`customer-volvo-pro${ELLIPSIS}y-role.tf`);
  });

  it("keeps the whole extension however little else is kept", () => {
    const cut = cutMiddle("a-long-name-with-a-long-extension.config", 12, chars);
    expect(cut.endsWith(".config")).toBe(true);
    expect(cut.length).toBeLessThanOrEqual(12);
    expect(cut.startsWith("a-lo")).toBe(true);
  });

  it("cuts a name with no extension in the middle too", () => {
    const cut = cutMiddle("customer-volvo-prod-cross-account", 12, chars);
    expect(cut).toBe(`custome${ELLIPSIS}ount`);
  });

  it("cuts at the end when the extension leaves no room before it", () => {
    expect(cutMiddle("variables.config", 7, chars)).toBe(`variab${ELLIPSIS}`);
    expect(cutMiddle("variables.tf", 0, chars)).toBe(ELLIPSIS);
  });

  it("measures what it is given, wide letters taking more room", () => {
    const wide = (text: string) => [...text].reduce((sum, c) => sum + (c === "m" ? 3 : 1), 0);
    const cut = cutMiddle("mmmmmmmmmm-name.ts", 12, wide);
    expect(wide(cut)).toBeLessThanOrEqual(12);
    expect(cut.endsWith(".ts")).toBe(true);
  });
});

describe("a cut through characters of two units", () => {
  it("never splits one", () => {
    const name = "🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀🚀.tf";
    for (let room = 3; room < name.length; room++) {
      const cut = cutMiddle(name, room, chars);
      expect(cut).not.toMatch(/[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/);
    }
  });
});

describe("a row's label", () => {
  it("is the name alone when nothing changed", () => {
    expect(rowLabel("main.tf", { status: null })).toBe("main.tf");
  });

  it("says the status, the change stat and unsaved edits in words", () => {
    expect(rowLabel("main.tf", { status: "M", add: 12, del: 3 })).toBe(
      "main.tf, modified, 12 lines added, 3 lines removed",
    );
    expect(rowLabel("new.tf", { status: "A", add: 1, unsaved: true })).toBe("new.tf, added, 1 line added, unsaved");
    expect(rowLabel("old.tf", { status: "D", del: 4 })).toBe("old.tf, deleted, 4 lines removed");
  });

  it("says a folded folder holds changes", () => {
    expect(rowLabel("github-roles", { status: null, changesInside: true })).toBe("github-roles, changes inside");
  });
});
