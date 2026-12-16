import { beforeEach, describe, expect, it } from "vitest";
import type { Core, ManifestHarness, Setup } from "$lib/core";
import { ability, addedIds, codeSpans, manifestRow, removeAsk, sentence } from "$lib/manifestRows";
import { chordAccount } from "$lib/chordAccount.svelte";
import {
  checkAgain,
  manifests,
  readManifests,
  removeManifest,
  showManifestFolder,
  turnManifest,
} from "$lib/manifests.svelte";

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

  it("says a file that is off and whose program is not on this machine has nothing to turn on", () => {
    const row = manifestRow({ ...WREN, found: null }, null);
    expect(row).toMatchObject({
      kind: "harness",
      icon: "need",
      status: { text: "Not on this machine", tone: "warn" },
      switchable: false,
      say: {
        before: "Chord could not find ",
        code: "wren",
        after: " on this machine's PATH, so there is nothing to turn on here. Install Wren CLI, then Check again.",
      },
    });
    // It wins over a change since it was turned on, which could not be
    // turned on again either.
    expect(manifestRow({ ...WREN, found: null, changed: true }, null)).toMatchObject({
      status: { text: "Not on this machine" },
      switchable: false,
    });
    // One that is on keeps its switch, so it can be turned off.
    expect(manifestRow({ ...WREN, found: null, on: true, running: true }, null)).toMatchObject({
      status: { text: "Not found on your PATH" },
      switchable: true,
    });
    expect(manifestRow(WREN, null)).toMatchObject({ switchable: true });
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
      hash: "aa11",
      remove: {
        question: "Remove `wren.toml`?",
        body: "The file is deleted on this machine. Chord keeps running it here until it starts again.",
        confirm: "Remove",
      },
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
      hash: "aa11",
      remove: { question: "Remove `wren.toml`?", body: "The file is deleted on this machine.", confirm: "Remove" },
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

  it("asks before it removes a file, saying what goes", () => {
    expect(manifestRow(WREN, null)).toMatchObject({
      remove: { question: "Remove Wren CLI?", body: "Its file, `wren.toml`, is deleted on this machine." },
    });
    expect(manifestRow({ ...WREN, on: true, running: true }, null)).toMatchObject({
      remove: {
        body: "Its file, `wren.toml`, is deleted on this machine, and it is turned off. Chord keeps running it here until it starts again.",
      },
    });
    expect(removeAsk("Wren CLI", "wren.toml", true, false).body).toBe(
      "Its file, `wren.toml`, is deleted on this machine, and it is turned off.",
    );
    expect(manifestRow({ ...WREN, id: null, error: "it is not UTF-8 text" }, null)).toMatchObject({
      remove: { question: "Remove `wren.toml`?", body: "The file is deleted on this machine." },
    });
    // A file that could not be read has no hash to remove it by.
    expect(manifestRow({ ...WREN, hash: null }, null)).toMatchObject({ remove: null });
    expect(manifestRow({ ...WREN, id: null, hash: null, error: "it could not be read" }, null)).toMatchObject({
      remove: null,
    });
  });

  it("asks to remove everywhere where the files sync, naming how many machines", () => {
    expect(manifestRow({ ...WREN, others: 2 }, null)).toMatchObject({
      remove: {
        question: "Remove Wren CLI everywhere?",
        body: "Its file, `wren.toml`, is deleted on this machine and on your 2 other machines, and it is turned off on each.",
        confirm: "Remove everywhere",
      },
    });
    expect(removeAsk("Wren CLI", "wren.toml", true, true, 1).body).toBe(
      "Its file, `wren.toml`, is deleted on this machine and on your other machine, and it is turned off on each. Chord keeps running it here until it starts again.",
    );
    expect(removeAsk(null, "wren.toml", false, false, 3)).toEqual({
      question: "Remove `wren.toml` everywhere?",
      body: "The file is deleted on this machine and on your 3 other machines, where your account has it.",
      confirm: "Remove everywhere",
    });
    // No other machine: the ask is this machine's alone.
    expect(manifestRow({ ...WREN, others: 0 }, null)).toMatchObject({
      remove: { question: "Remove Wren CLI?", confirm: "Remove" },
    });
  });

  it("says where a file that arrived through the account came from while it is off", () => {
    const arrived = manifestRow({ ...WREN, from: "MacBook Pro" }, null);
    expect(arrived).toMatchObject({
      kind: "harness",
      origin: "From MacBook Pro",
      status: { text: "Off" },
      switchable: true,
      say: {
        before:
          "Synced from MacBook Pro through your Chord account. It stays off on this machine until you turn it on here: check the commands below first.",
      },
    });
    expect(manifestRow({ ...WREN, from: "" }, null)).toMatchObject({ origin: "From another machine" });
    expect(manifestRow({ ...WREN, from: "MacBook Pro", on: true }, null)).toMatchObject({ origin: null });
    expect(manifestRow(WREN, null)).toMatchObject({ origin: null });
    // A missing program still says so first, and keeps where it came from.
    expect(manifestRow({ ...WREN, from: "MacBook Pro", found: null }, null)).toMatchObject({
      origin: "From MacBook Pro",
      status: { text: "Not on this machine" },
      switchable: false,
    });
  });

  it("says that a shell or interpreter runs the arguments as code, and nothing of a harness binary", () => {
    expect(manifestRow({ ...WREN, binary: "bash", interpreter: "bash" }, null)).toMatchObject({
      code: "`bash` is a shell or interpreter, so the arguments below are code it runs.",
    });
    expect(manifestRow({ ...WREN, binary: "env", interpreter: "python3" }, null)).toMatchObject({
      code: "`env` starts `python3`, a shell or interpreter, so the arguments below are code it runs.",
    });
    expect(manifestRow(WREN, null)).toMatchObject({ code: null });
    expect(manifestRow({ ...WREN, interpreter: null }, null)).toMatchObject({ code: null });
  });

  it("shows one removed on another machine by its name alone, with no switch, commands or Remove", () => {
    const removed = manifestRow(
      {
        file: "wren.toml",
        id: "wren",
        product: "Wren CLI",
        integrated: false,
        heard: false,
        on: false,
        changed: false,
        running: true,
        removedBy: "MacBook Pro",
      },
      null,
    );
    expect(removed).toEqual({
      kind: "harness",
      file: "wren.toml",
      id: "wren",
      name: "Wren CLI",
      binary: "wren",
      hash: null,
      icon: "none",
      origin: "Removed on MacBook Pro",
      version: null,
      status: { text: "On until Chord starts again", tone: "warn" },
      say: {
        before:
          "Wren CLI was removed on MacBook Pro, so its file is gone from this machine too and it is off. Chord keeps running it until it starts again.",
      },
      commands: [],
      can: null,
      code: null,
      on: false,
      switchable: false,
      remove: null,
    });
  });

  it("names a machine called the same as this one the other", () => {
    const here = chordAccount.overview.machineName;
    chordAccount.overview.machineName = "MacBook Pro";
    try {
      expect(manifestRow({ ...WREN, from: "MacBook Pro" }, null)).toMatchObject({ origin: "From the other MacBook Pro" });
      expect(manifestRow({ ...WREN, removedBy: "MacBook Pro" }, null)).toMatchObject({
        origin: "Removed on the other MacBook Pro",
      });
    } finally {
      chordAccount.overview.machineName = here;
    }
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
  /** Answers the machine's checks the store is waiting on. */
  let checked: (found: Setup) => void;

  beforeEach(() => {
    held = [{ ...WREN }];
    calls = [];
    failing = null;
    manifests.list = null;
    manifests.error = null;
    manifests.asking = null;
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
      setupChecks: (fresh?: boolean) => {
        calls.push(`setup ${fresh}`);
        return new Promise<Setup>((resolve) => (checked = resolve));
      },
      manifestHarnessRemove: async (file: string, hash: string) => {
        calls.push(`remove ${file} ${hash}`);
        if (failing) throw new Error(failing);
        held = held.filter((harness) => harness.file !== file);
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

  it("removes a file, closes its ask and reads the list again", async () => {
    await readManifests();
    manifests.asking = "wren.toml";
    await removeManifest("wren.toml", "aa11");
    expect(calls).toEqual(["list", "remove wren.toml aa11", "list"]);
    expect(manifests.list).toEqual([]);
    expect(manifests.asking).toBeNull();
    expect(manifests.removing).toBeNull();
  });

  it("keeps why a file could not be removed, and reads the list again", async () => {
    failing = "the file changed; check it again";
    manifests.asking = "wren.toml";
    await removeManifest("wren.toml", "stale");
    expect(calls).toEqual(["remove wren.toml stale", "list"]);
    expect(manifests.error).toBe("The file changed; check it again.");
    expect(manifests.list).toHaveLength(1);
    expect(manifests.asking).toBeNull();
    expect(manifests.removing).toBeNull();
  });

  it("reads the folder again only once the machine was read afresh", async () => {
    const again = checkAgain();
    await Promise.resolve();
    // The list searches the PATH the fresh read takes, so it waits for it.
    expect(calls).toEqual(["setup true"]);
    checked({ checks: [] } as unknown as Setup);
    await again;
    expect(calls).toEqual(["setup true", "list"]);
    expect(manifests.list).toEqual([WREN]);
  });

  it("makes the folder before it shows it", async () => {
    await showManifestFolder();
    expect(calls).toEqual(["folder", "reveal /home/ada/.chord/harnesses"]);
  });
});
