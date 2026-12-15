import type { Page } from "@playwright/test";
import type { ManifestHarness, Setup } from "../../src/lib/core";

/**
 * Harness files in `~/.chord/harnesses` as the core lists them, in each
 * state the Setup tab draws, with the machine's checks that go with them.
 */

const GROK: ManifestHarness = {
  file: "grok.toml",
  id: "grok",
  product: "Grok Build",
  binary: "grok",
  conversation: "grok agent stdio",
  terminal: "grok -s {session}",
  resume: "grok -r {session}",
  model: "--model {model}",
  effort: null,
  mode: "--permission-mode {mode}",
  prompt: null,
  version: "grok --version",
  signIn: "grok login",
  signInBrowser: null,
  status: "grok auth status",
  hooksFile: ".grok/hooks.json",
  env: "GROK_TELEMETRY=0 GROK_CLIENT=\"chord app\"",
  hash: "6f1c0d2e9a",
  integrated: true,
  heard: true,
  on: false,
  changed: false,
  running: false,
  found: "/usr/local/bin/grok",
  error: null,
};

const KILO: ManifestHarness = {
  file: "kilo.toml",
  id: "kilo",
  product: "Kilo CLI",
  binary: "kilo",
  conversation: null,
  terminal: "kilo --session {session}",
  resume: "kilo --resume {session} --no-update-check --theme dark --log-file ~/.kilo/logs/chord-sessions.log",
  model: null,
  effort: null,
  mode: null,
  prompt: "--prompt {prompt}",
  version: "kilo --version",
  signIn: "kilo",
  signInBrowser: null,
  status: null,
  hooksFile: null,
  env: null,
  hash: "b47e01a5c3",
  integrated: false,
  heard: false,
  on: false,
  changed: false,
  running: false,
  found: "/usr/local/bin/kilo",
  error: null,
};

/** A file that does not load: the core gives no harness, only why, and
    the hash of the bytes it read. */
const broken = (file: string, error: string): ManifestHarness => ({
  file,
  hash: `${file.replace(".toml", "")}-0a1b2c`,
  integrated: false,
  heard: false,
  on: false,
  changed: false,
  running: false,
  error,
});

export const MANIFEST_STATES = {
  empty: [],
  off: [GROK, KILO],
  on: [
    { ...GROK, on: true, running: true },
    { ...KILO, on: true },
  ],
  missing: [{ ...GROK, on: true, running: true, found: null }, KILO],
  /** Kilo CLI's program is not on this machine, and its file is off. */
  absent: [
    { ...GROK, on: true, running: true },
    { ...KILO, found: null },
  ],
  /** The program found under Grok's name prints a version that does not
      match the manifest's pattern. */
  other: [{ ...GROK, on: true, running: true, found: null, other: "/usr/local/bin/grok" }, KILO],
  changed: [
    { ...GROK, changed: true },
    { ...KILO, on: true, running: true },
  ],
  errors: [
    broken("broken.toml", "not valid TOML on line 7: a string has no closing quote"),
    {
      ...KILO,
      file: "codex.toml",
      id: "codex",
      product: "Codex",
      error: "the id `codex` is Codex's, which is built in; give this harness an id of its own",
    },
    GROK,
    broken("hermes.toml", "`protocol` is not a key Chord knows"),
  ],
  /** Grok Build's file changed after Chord started with it on, so the
      running core still offers what it read then. */
  changedRunning: [
    { ...GROK, changed: true, running: true },
    KILO,
  ],
  /** The files sync through the account to two other machines: Grok
      Build's came from MacBook Pro and is off here, Kilo CLI is on. */
  arrived: [
    { ...GROK, from: "MacBook Pro", others: 2 },
    { ...KILO, on: true, running: true, others: 2 },
  ],
  /** Grok Build's file arrived from MacBook Pro with a shell as its
      program, so its commands are code the shell runs. */
  shell: [
    { ...GROK, binary: "bash", from: "MacBook Pro", interpreter: "bash", others: 2 },
    KILO,
  ],
  /** As `arrived`, with Grok Build turned on here and running. */
  syncedOn: [
    { ...GROK, on: true, running: true, others: 2 },
    { ...KILO, on: true, running: true, others: 2 },
  ],
  /** Grok Build was removed on MacBook Pro while Chord runs it here, so
      its file is gone and the core lists only its name. */
  removedElsewhere: [
    {
      file: "grok.toml",
      id: "grok",
      product: "Grok Build",
      integrated: false,
      heard: false,
      on: false,
      changed: false,
      running: true,
      removedBy: "MacBook Pro",
      others: 2,
    },
    { ...KILO, on: true, running: true, others: 2 },
  ],
  /** Grok Build's file broke after Chord started with it on. */
  brokenRunning: [
    { ...broken("grok.toml", "`terminal.new` names `{model}`, which is not a placeholder"), running: true },
    KILO,
  ],
} satisfies Record<string, ManifestHarness[]>;

export type ManifestState = keyof typeof MANIFEST_STATES;

const found = (id: string, name: string, binary: string, agent: boolean, version: string) => ({
  id,
  name,
  binary,
  agent,
  path: `/usr/local/bin/${binary}`,
  version,
  signedIn: agent ? true : null,
  install: { command: `install ${binary}`, link: `https://example.com/${binary}` },
});

/** The machine's checks: the fake's own, with each harness a file adds
    to the running core among the agents, as the core checks it. */
export function machineFor(state: ManifestState): Setup {
  const running = (MANIFEST_STATES[state] as ManifestHarness[]).filter((harness) => harness.running && !harness.error);
  return {
    checks: [
      found("claude-code", "Claude Code", "claude", true, "2.1.34"),
      found("codex", "Codex", "codex", true, "0.118.0"),
      { ...found("antigravity", "Antigravity CLI", "agy", true, ""), path: null, version: null, signedIn: null },
      ...running.map((harness) => ({
        ...found(harness.id!, harness.product!, harness.binary!, true, harness.id === "grok" ? "0.9.2" : "2.4.0"),
        ...(harness.found ? {} : { path: null, version: null, signedIn: null }),
      })),
      found("git", "git", "git", false, "2.51.0"),
    ],
    fromLoginShell: true,
  };
}

/** Puts the state's files and checks on the fake core before the page
    loads. Call before `installFakeCore`. */
export async function holdingManifests(page: Page, state: ManifestState) {
  await page.addInitScript(
    ({ manifests, setup }) => {
      const w = window as unknown as { __manifests: unknown; __setup: unknown };
      w.__manifests = manifests;
      w.__setup = setup;
    },
    { manifests: MANIFEST_STATES[state], setup: machineFor(state) },
  );
}
