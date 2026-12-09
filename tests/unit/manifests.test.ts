import { beforeEach, describe, expect, it } from "vitest";
import type { Core, ManifestHarness, Setup } from "$lib/core";
import { ability, addedIds, manifestRow } from "$lib/manifestRows";
import { manifests, readManifests, showManifestFolder, turnManifest } from "$lib/manifests.svelte";

const WREN: ManifestHarness = {
  file: "wren.toml",
  id: "wren",
  product: "Wren CLI",
  binary: "wren",
  conversation: null,
  terminal: "wren --session {session}",
  resume: "wren --resume {session}",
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

  it("says a file changed since it was turned on before anything else", () => {
    expect(status({ changed: true, running: true })).toEqual({
      icon: "need",
      version: null,
      status: "Changed since you turned it on",
      say: true,
    });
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
    });
    expect(manifestRow({ ...WREN, error: "its id is taken." }, null)).toMatchObject({
      kind: "error",
      problem: "Its id is taken.",
    });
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
      manifestHarnessSet: async (file: string, on: boolean) => {
        calls.push(`set ${file} ${on}`);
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
    await turnManifest("wren.toml", true);
    expect(calls).toEqual(["list", "set wren.toml true", "list"]);
    expect(manifests.list?.[0].on).toBe(true);
    expect(manifests.turning).toBeNull();
  });

  it("keeps why a switch could not be saved", async () => {
    failing = "wren.toml cannot be turned on";
    await turnManifest("wren.toml", true);
    expect(manifests.error).toBe("Error: wren.toml cannot be turned on");
    expect(manifests.turning).toBeNull();
  });

  it("makes the folder before it shows it", async () => {
    await showManifestFolder();
    expect(calls).toEqual(["folder", "reveal /home/ada/.chord/harnesses"]);
  });
});
