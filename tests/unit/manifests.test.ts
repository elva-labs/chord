import { beforeEach, describe, expect, it } from "vitest";
import type { Core, ManifestHarness, Setup } from "$lib/core";
import { ability, addedIds, codeSpans, manifestRow, sentence } from "$lib/manifestRows";
import { manifests, readManifests, showManifestFolder, turnManifest } from "$lib/manifests.svelte";

const WREN: ManifestHarness = {
  file: "wren.toml",
  id: "wren",
  product: "Wren CLI",
  binary: "wren",
  conversation: null,
  terminal: "wren --session {session}",
  resume: "wren --resume {session}",
  hash: "aa11",
  integrated: false,
  heard: false,
  on: false,
  changed: false,
  running: false,
  found: "/usr/local/bin/wren",
  error: null,
};

const machine = (version: string | null): Setup => ({
  checks: [
    {
      id: "wren",
      name: "Wren CLI",
      binary: "wren",
      agent: true,
      path: "/usr/local/bin/wren",
      version,
      signedIn: true,
      install: { command: null, link: "" },
    },
  ],
  fromLoginShell: true,
});

const status = (harness: Partial<ManifestHarness>, setup: Setup | null = null) => {
  const row = manifestRow({ ...WREN, ...harness }, setup);
  if (row.kind !== "harness") throw new Error("not a harness row");
  return { icon: row.icon, version: row.version, status: row.status?.text ?? null, say: row.say !== null };
};

describe("a harness file's row", () => {
  it("says off, and nothing of a version, while it is off", () => {
    expect(status({}, machine("1.0.0"))).toEqual({ icon: "none", version: null, status: "Off", say: false });
  });

  it("says a switch turned takes effect when Chord starts again", () => {
    expect(status({ on: true })).toMatchObject({ status: "On when Chord starts again", icon: "none" });
    expect(status({ on: false, running: true })).toMatchObject({ status: "Off when Chord starts again" });
  });

  it("shows the version the machine's checks read for one in use, or that it was found", () => {
    expect(status({ on: true, running: true }, machine("1.4.0"))).toEqual({
      icon: "ok",
      version: "1.4.0",
      status: null,
      say: false,
    });
    expect(status({ on: true, running: true }, machine(null))).toMatchObject({ version: null, status: "Found" });
    expect(status({ on: true, running: true }, null)).toMatchObject({ status: "Found" });
  });

  it("says when its program is not on the PATH", () => {
    expect(status({ on: true, running: true, found: null })).toEqual({
      icon: "need",
      version: null,
      status: "Not found on your PATH",
      say: true,
    });
  });

  it("says when the program found is a different one", () => {
    expect(status({ on: true, running: true, found: null, other: "/usr/local/bin/grok" })).toEqual({
      icon: "need",
      version: null,
      status: "A different program",
      say: true,
    });
  });

  it("says a file changed since it was turned on before anything else", () => {
    expect(status({ changed: true })).toEqual({
      icon: "need",
      version: null,
      status: "Changed since you turned it on",
      say: true,
    });
    const row = manifestRow({ ...WREN, changed: true }, null);
    expect(row.kind === "harness" && row.say?.before).toBe(
      "The file changed, so Wren CLI is off until you turn it on again. Check the commands below first.",
    );
  });

  it("says a changed file the running core still offers runs until Chord starts again", () => {
    const row = manifestRow({ ...WREN, changed: true, running: true }, machine("1.4.0"));
    expect(row).toMatchObject({
      kind: "harness",
      icon: "need",
      version: null,
      status: { text: "Changed since you turned it on", tone: "warn" },
      on: false,
    });
    expect(row.kind === "harness" && row.say?.before).toBe(
      "The file changed. Chord keeps running the version you turned on until it starts again, then it is off until you turn it on again. Check the commands below first.",
    );
  });

  it("says a broken file the running core still offers runs until Chord starts again", () => {
    const broken = { ...WREN, id: null, error: "`terminal.new` names `{model}`", running: true };
    expect(manifestRow(broken, null)).toEqual({
      kind: "error",
      file: "wren.toml",
      icon: "need",
      problem: "`terminal.new` names `{model}`.",
      status: "On until Chord starts again",
      still:
        "Chord keeps running the version you turned on until it starts again. After that it is not loaded until the file reads.",
    });
    expect(manifestRow({ ...broken, running: false }, null)).toMatchObject({ status: "Not loaded", still: null });
  });

  it("shows everything the switch approves, in order, with nothing it lacks", () => {
    const row = manifestRow(
      {
        ...WREN,
        conversation: "wren acp",
        model: "--model {model}",
        effort: "--effort {effort}",
        mode: null,
        prompt: "-p {prompt}",
        version: "wren --version",
        signIn: "wren login",
        signInBrowser: "wren login --web",
        status: "wren whoami",
        hooksFile: ".wren/hooks.json",
        env: "WREN_HOOKS=0",
      },
      null,
    );
    expect(row.kind === "harness" && row.commands).toEqual([
      { label: "In Chord", text: "wren acp", kind: "run" },
      { label: "In a terminal", text: "wren --session {session}", kind: "run" },
      { label: "Resume", text: "wren --resume {session}", kind: "run" },
      { label: "Model", text: "--model {model}", kind: "add" },
      { label: "Effort", text: "--effort {effort}", kind: "add" },
      { label: "Prompt", text: "-p {prompt}", kind: "add" },
      { label: "Version", text: "wren --version", kind: "run" },
      { label: "Sign in", text: "wren login", kind: "run" },
      { label: "Sign in (browser)", text: "wren login --web", kind: "run" },
      { label: "Status", text: "wren whoami", kind: "run" },
      { label: "Hooks file", text: ".wren/hooks.json", kind: "path" },
      { label: "Env", text: "WREN_HOOKS=0", kind: "env" },
    ]);
    expect(row.kind === "harness" && row.hash).toBe("aa11");
  });

  it("lists the commands it has, labelled as the Sessions tab names them", () => {
    const row = manifestRow({ ...WREN, conversation: "wren acp" }, null);
    expect(row.kind === "harness" && row.commands.map((command) => command.label)).toEqual([
      "In Chord",
      "In a terminal",
      "Resume",
    ]);
  });

  it("says why a file was not loaded, as a sentence", () => {
    const row = manifestRow({ ...WREN, id: null, error: "not valid TOML on line 3: expected `=`" }, null);
    expect(row).toEqual({
      kind: "error",
      file: "wren.toml",
      icon: "need",
      problem: "Not valid TOML on line 3: expected `=`.",
      status: "Not loaded",
      still: null,
    });
    expect(manifestRow({ ...WREN, error: "its id is taken." }, null)).toMatchObject({
      kind: "error",
      problem: "Its id is taken.",
    });
  });

  it("keeps a reason that starts with a key as written, and ends it with a period", () => {
    expect(sentence("`protocol` is not a key Chord knows")).toBe("`protocol` is not a key Chord knows.");
    expect(sentence("the id `codex` is Codex's")).toBe("The id `codex` is Codex's.");
    expect(sentence("  done!  ")).toBe("Done!");
  });

  it("splits a reason at its backtick spans", () => {
    expect(codeSpans("`protocol` is not a key, nor is `x`")).toEqual([
      { text: "protocol", code: true },
      { text: " is not a key, nor is ", code: false },
      { text: "x", code: true },
    ]);
    expect(codeSpans("no code here")).toEqual([{ text: "no code here", code: false }]);
    expect(codeSpans("a lone ` stays")).toEqual([{ text: "a lone ` stays", code: false }]);
  });

  it("says what it can do from whether it runs in Chord and is heard", () => {
    expect(ability({ integrated: true, heard: true })).toMatch(/^Runs in Chord or in a terminal\. Chord hears/);
    expect(ability({ integrated: true, heard: false })).toBe("Runs in Chord or in a terminal.");
    expect(ability({ integrated: false, heard: true })).toMatch(/^Runs in a terminal only\. Chord hears/);
    expect(ability({ integrated: false, heard: false })).toMatch(/cannot use it\.$/);
  });

  it("takes the harnesses a file adds to the running core out of the agents", () => {
    expect(addedIds([{ ...WREN, running: true }, { ...WREN, id: "kite", running: false }, { ...WREN, id: null }])).toEqual(
      new Set(["wren"]),
    );
    expect(addedIds(null)).toEqual(new Set());
  });
});

describe("the harness files' store", () => {
  let held: ManifestHarness[];
  let calls: string[];
  let failing: string | null;

  beforeEach(() => {
    held = [{ ...WREN }];
    calls = [];
    failing = null;
    manifests.list = null;
    manifests.error = null;
    window.__CHORD_CORE__ = {
      manifestHarnesses: async () => {
        calls.push("list");
        return structuredClone(held);
      },
      manifestHarnessSet: async (file: string, on: boolean, hash: string | null) => {
        calls.push(`set ${file} ${on} ${hash}`);
        if (failing) throw new Error(failing);
        held[0].on = on;
      },
      manifestFolder: async () => {
        calls.push("folder");
        return "/home/ada/.chord/harnesses";
      },
      revealPath: async (path: string) => {
        calls.push(`reveal ${path}`);
      },
    } as unknown as Core;
  });

  it("saves a switch and reads the list again", async () => {
    await readManifests();
    await turnManifest("wren.toml", true, "aa11");
    expect(calls).toEqual(["list", "set wren.toml true aa11", "list"]);
    expect(manifests.list?.[0].on).toBe(true);
    expect(manifests.turning).toBeNull();
  });

  it("keeps why a switch could not be saved, and reads the list again", async () => {
    failing = "the file changed; check it again";
    await turnManifest("wren.toml", true, "stale");
    expect(calls).toEqual(["set wren.toml true stale", "list"]);
    expect(manifests.error).toBe("The file changed; check it again.");
    expect(manifests.list).not.toBeNull();
    expect(manifests.turning).toBeNull();
  });

  it("makes the folder before it shows it", async () => {
    await showManifestFolder();
    expect(calls).toEqual(["folder", "reveal /home/ada/.chord/harnesses"]);
  });
});
