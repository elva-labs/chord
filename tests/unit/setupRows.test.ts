import { describe, expect, it } from "vitest";
import type { Setup, SetupCheck } from "$lib/core";
import { describeHarnesses, forgetHarnesses } from "$lib/harness.svelte";
import { agentFound, blocked, groups, needsALook, readyWords, row, unsure } from "$lib/setupRows";
import { fakeIntegrated } from "../fakeIntegrated";
import { madeUp } from "../madeUpHarness";

const check = (id: string, binary: string, agent: boolean, over: Partial<SetupCheck> = {}): SetupCheck => ({
  id,
  name: id,
  binary,
  agent,
  path: `/usr/local/bin/${binary}`,
  version: "1.0.0",
  signedIn: agent ? true : null,
  install: { command: `install ${binary}`, link: `https://example.com/${binary}` },
  ...over,
});

const missing = { path: null, version: null, signedIn: null };

const machine = (...checks: SetupCheck[]): Setup => ({ checks, fromLoginShell: true });

describe("setup rows", () => {
  it("lets the app go on with one agent, and demands one when there is none", () => {
    const one = machine(check("claude-code", "claude", true), check("codex", "codex", true, missing));
    expect(agentFound(one)).toBe(true);
    expect(blocked(one)).toBeNull();

    const none = machine(
      check("claude-code", "claude", true, missing),
      check("codex", "codex", true, missing),
      check("git", "git", false),
    );
    expect(agentFound(none)).toBe(false);
    expect(blocked(none)).toBe("Install Claude Code, Codex or Antigravity CLI, then check again.");

    // Names come from the described harnesses, in their order.
    try {
      forgetHarnesses();
      expect(blocked(none)).toBe("Install an agent, then check again.");
      describeHarnesses([madeUp("grok")]);
      expect(blocked(none)).toBe("Install grok CLI, then check again.");
      describeHarnesses([madeUp("pi")]);
      expect(blocked(none)).toBe("Install grok CLI or pi CLI, then check again.");
    } finally {
      forgetHarnesses();
      describeHarnesses(fakeIntegrated().harnesses());
    }
  });

  it("keeps a missing agent quiet beside a found one, and loud when none is found", () => {
    const quiet = groups(machine(check("claude-code", "claude", true), check("codex", "codex", true, missing)));
    expect(quiet.agents[1]).toMatchObject({ icon: "none", status: "Not found", open: false, command: "install codex" });

    const loud = groups(machine(check("claude-code", "claude", true, missing), check("codex", "codex", true, missing)));
    expect(loud.agents.map((row) => [row.icon, row.open])).toEqual([
      ["need", true],
      ["need", true],
    ]);
  });

  it("asks a found agent that is not signed in to be run once", () => {
    const { agents } = groups(machine(check("codex", "codex", true, { signedIn: false })));
    expect(agents[0]).toMatchObject({
      icon: "need",
      extra: { text: "Not signed in", tone: "warn" },
      command: "codex",
      open: true,
      guide: null,
    });
  });

  it("says in the extra slot that a found agent is older than Chord's conversations need", () => {
    const old = groups(machine(check("antigravity", "agy", true, { version: "1.5.19", olderThan: "1.5.20" })));
    expect(old.agents[0]).toMatchObject({
      icon: "ok",
      version: "1.5.19",
      extra: { text: "Chord's conversations need 1.5.20 or newer", tone: "warn" },
      say: `Update ${old.agents[0].name}.`,
    });
    // Signed out is the more pressing thing to say, and it carries the
    // update too. A core that does not say anything is taken as not older.
    const out = groups(machine(check("antigravity", "agy", true, { olderThan: "1.5.20", signedIn: false })));
    expect(out.agents[0].extra).toEqual({ text: "Not signed in", tone: "warn" });
    expect(out.agents[0].say).toContain(`also need 1.5.20 or newer, so update ${out.agents[0].name}`);
    const same = groups(machine(check("antigravity", "agy", true, { olderThan: null })));
    expect(same.agents[0].extra).toEqual({ text: "Signed in", tone: "plain" });
  });

  it("says Found for a program that gave no version, and Signed in for a signed-in agent", () => {
    const { agents } = groups(machine(check("claude-code", "claude", true, { version: null })));
    expect(agents[0]).toMatchObject({ icon: "ok", status: "Found", extra: { text: "Signed in", tone: "plain" } });
  });

  it("puts git under source control and asks for it without holding the app back", () => {
    const setup = machine(check("claude-code", "claude", true), check("git", "git", false, { ...missing, install: { command: null, link: "https://git-scm.com" } }));
    const { agents, tools } = groups(setup);
    expect(agents.map((row) => row.id)).toEqual(["claude-code"]);
    expect(tools[0]).toMatchObject({ icon: "need", binary: null, command: null, guide: "https://git-scm.com", open: true });
    expect(blocked(setup)).toBeNull();
  });

  it("holds the app back only for an agent known to be missing", () => {
    const none = machine(check("claude-code", "claude", true, missing), check("codex", "codex", true, missing));
    expect(unsure(none, null)).toBeNull();

    const unread = { ...none, fromLoginShell: false };
    expect(blocked(unread)).toBeNull();
    expect(unsure(unread, null)).toMatch(/could not read your shell's setup/);

    expect(unsure(null, "the checks could not be made")).toMatch(/could not check this machine/);
    expect(unsure(none, "the checks could not be made")).toMatch(/could not check this machine/);
    expect(unsure(machine(check("claude-code", "claude", true)), "the checks could not be made")).toBeNull();
  });

  it("says nothing about sign-in when it cannot be told", () => {
    const { agents } = groups(machine(check("codex", "codex", true, { signedIn: null })));
    expect(agents[0]).toMatchObject({ icon: "ok", extra: null, command: null, open: false });
  });

  it("names the agents ready in one line, and none that wants something done", () => {
    const claude = check("claude-code", "claude", true, { name: "Claude Code" });
    const codex = check("codex", "codex", true, { name: "Codex" });
    const agy = check("antigravity", "agy", true, { name: "Antigravity CLI" });
    expect(readyWords(machine(claude, { ...codex, ...missing }))).toBe("Claude Code is ready.");
    expect(readyWords(machine(claude, codex))).toBe("Claude Code and Codex are ready.");
    expect(readyWords(machine(claude, codex, agy))).toBe("Claude Code, Codex and Antigravity CLI are ready.");
    expect(readyWords(machine({ ...claude, signedIn: false }, codex))).toBe("Codex is ready.");
    expect(readyWords(machine({ ...claude, ...missing }))).toBeNull();
  });

  it("puts above the ask only what is missing or wants something done", () => {
    const quiet = machine(
      check("claude-code", "claude", true),
      check("codex", "codex", true, missing),
      check("git", "git", false),
    );
    expect(needsALook(quiet)).toEqual([]);

    const noGit = machine(check("claude-code", "claude", true), check("git", "git", false, missing));
    expect(needsALook(noGit).map((row) => row.id)).toEqual(["git"]);

    const none = machine(check("claude-code", "claude", true, missing), check("codex", "codex", true, missing));
    expect(needsALook(none).map((row) => row.id)).toEqual(["claude-code", "codex"]);

    const old = machine(
      check("claude-code", "claude", true, { olderThan: "2.0.0" }),
      check("codex", "codex", true, { signedIn: false }),
    );
    expect(needsALook(old).map((row) => row.id)).toEqual(["claude-code", "codex"]);
  });
});

it("takes the setup sign-in command and words from the description", () => {
  const harness = madeUp("contract-setup-words");
  harness.signIn.setupCommand = "custom-cli setup";
  harness.signIn.setupHint = "Run the account setup.";
  describeHarnesses([harness]);
  const check: SetupCheck = {
    id: harness.id,
    name: harness.product,
    binary: harness.binary,
    agent: true,
    path: "/bin/custom-cli",
    version: "1.0.0",
    signedIn: false,
    olderThan: null,
    install: { command: null, link: "https://example.test" },
  };
  const setup: Setup = { checks: [check], fromLoginShell: true };
  expect(row(check, setup)).toMatchObject({ command: "custom-cli setup", say: "Run the account setup." });
  expect(row({ ...check, olderThan: "2.0.0" }, setup).say).toBe(
    `Run the account setup. Chord's conversations also need 2.0.0 or newer, so update ${harness.product}.`,
  );
});
