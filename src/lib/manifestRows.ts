/**
 * What the Setup tab says about each harness file in `~/.chord/harnesses`.
 *
 * A file that does not read, or whose id is taken, is not loaded: it shows
 * why and has no switch, and, where the running core still offers what it
 * read at start, that it runs until Chord starts again. One that reads
 * shows, first that applies: that its program is not on this machine, for
 * one that is off, which then has no switch, since the core refuses to turn
 * it on; that it changed since it was turned on, so it is off, or off from
 * the next start where it still runs; that its switch takes effect when
 * Chord starts again; that it is off; that its program is not on the PATH;
 * or the version the running harness reports. A harness that is off is
 * never run, so it has no version.
 *
 * Every row that was read can be removed, after an ask in the row that
 * says what goes. Where the harness files sync through the Chord account,
 * removing one removes it on every machine, and the ask says on how many.
 *
 * A file that came from another machine through the account and is off
 * here says where it came from, as a label only: the account does not
 * prove which machine wrote it. A harness the running core still offers
 * whose file a removal from another machine deleted shows only its name,
 * where it was removed and that it runs until Chord starts again.
 *
 * A harness whose commands start a shell or an interpreter, as its
 * program or through `env`, says that their arguments are code that
 * program runs.
 *
 * The row shows everything its switch approves that runs: the commands,
 * the arguments added to a start, the checks and sign-in commands, and the
 * hooks file it writes in each project.
 */
import type { ManifestHarness, Setup } from "$lib/core";
import type { Icon } from "$lib/setupRows";
import { apart } from "$lib/relay.svelte";

/** One of the things a harness's switch approves. The commands are
    labelled as the Sessions tab names where a session runs. A `run` is a
    whole command line, an `add` the arguments added to a start, a `path`
    the hooks file inside a project, and an `env` what its conversation
    sets in the environment, as `KEY=value` entries. */
export interface ManifestCommand {
  label:
    | `Running: ${string}`
    | `Outside file: ${string}`
    | "In Chord"
    | "In a terminal"
    | "Resume"
    | "Model"
    | "Effort"
    | "Mode"
    | "Prompt"
    | "Version"
    | "Sign in"
    | "Sign in (browser)"
    | "Status"
    | "Hooks file"
    | "Env";
  text: string;
  kind: "run" | "add" | "path" | "env";
}

/** The ask Remove opens in a row: a question, and what removing does,
    with the file's name in backticks, and the button that removes. */
export interface RemoveAsk {
  question: string;
  body: string;
  confirm: string;
}

export type ManifestRow =
  | {
      kind: "harness";
      file: string;
      id: string;
      name: string;
      binary: string;
      /** The hash of the file as listed, which the switch approves. */
      hash: string | null;
      icon: Icon;
      /** Where it came from through the account, or where it was removed,
          after the file's name. */
      origin: string | null;
      /** The version, for one in use that reported it. */
      version: string | null;
      /** What the row says after the file's name, and in which tone. */
      status: { text: string; tone: "plain" | "warn" } | null;
      /** The line above the commands, for one that wants something done. */
      say: { before: string; code?: string; after?: string } | null;
      commands: ManifestCommand[];
      /** For commands that start a shell or interpreter, the line saying
          their arguments are code it runs, with the programs in backticks. */
      code: string | null;
      /** What it can do, in one line, none for one whose file is gone. */
      can: string | null;
      /** Where its switch is. */
      on: boolean;
      /** Whether it has a switch: one whose program is not on this
          machine has nothing to turn on. */
      switchable: boolean;
      /** The ask before it is removed, where the file was read. */
      remove: RemoveAsk | null;
    }
  | {
      kind: "error";
      file: string;
      icon: Icon;
      /** Why it was not loaded, as a sentence. */
      problem: string;
      /** What the row says after the file's name. */
      status: string;
      /** For one the running core still offers, that it runs until
          Chord starts again. */
      still: string | null;
      /** The hash of the file as listed, which removing it gives back. */
      hash: string | null;
      /** The ask before it is removed, where the file was read. */
      remove: RemoveAsk | null;
    };

/** A reason the core gives as a clause, as a sentence. One that starts
    with a key or a value in backticks keeps it as written. */
export function sentence(text: string): string {
  const trimmed = text.trim();
  const capital = trimmed.startsWith("`") ? trimmed : trimmed.charAt(0).toUpperCase() + trimmed.slice(1);
  return /[.!?]$/.test(capital) ? capital : `${capital}.`;
}

/** A text split at its backtick spans, each part with whether it is code. */
export function codeSpans(text: string): { text: string; code: boolean }[] {
  return text
    .split(/(`[^`]*`)/)
    .filter((part) => part !== "")
    .map((part) =>
      part.length > 1 && part.startsWith("`") && part.endsWith("`")
        ? { text: part.slice(1, -1), code: true }
        : { text: part, code: false },
    );
}

/** Everything the switch approves that runs, in the order the row shows it. */
function approved(harness: ManifestHarness): ManifestCommand[] {
  const all: [ManifestCommand["label"], string | null | undefined, ManifestCommand["kind"]][] = [
    ["In Chord", harness.conversation, "run"],
    ["In a terminal", harness.terminal, "run"],
    ["Resume", harness.resume, "run"],
    ["Model", harness.model, "add"],
    ["Effort", harness.effort, "add"],
    ["Mode", harness.mode, "add"],
    ["Prompt", harness.prompt, "add"],
    ["Version", harness.version, "run"],
    ["Sign in", harness.signIn, "run"],
    ["Sign in (browser)", harness.signInBrowser, "run"],
    ["Status", harness.status, "run"],
    ["Hooks file", harness.hooksFile, "path"],
    ["Env", harness.env, "env"],
  ];
  return all.flatMap(([label, text, kind]) => (text ? [{ label, text, kind }] : []));
}

/** What the harness can do, in one line. */
export function ability(harness: Pick<ManifestHarness, "integrated" | "heard">): string {
  if (harness.integrated && harness.heard)
    return "Runs in Chord or in a terminal. Chord hears each turn end, so workflows can use it.";
  if (harness.integrated) return "Runs in Chord or in a terminal.";
  if (harness.heard) return "Runs in a terminal only. Chord hears each turn end, so workflows can use it.";
  return "Runs in a terminal only. Chord does not hear its turns end, so workflows cannot use it.";
}

/** The other machines a removal reaches, as a sentence names them. */
function machines(others: number): string {
  return others === 1 ? "your other machine" : `your ${others} other machines`;
}

/** What Remove asks before it removes the file `file`, of the harness
    `name` where it reads: that the file is deleted on this machine and,
    where the files sync to `others` other machines, on each of those too;
    for one that is on, or on another machine, that it is turned off; and,
    for one the running core offers, that it runs until Chord starts
    again. A file's name is in backticks. */
export function removeAsk(
  name: string | null,
  file: string,
  on: boolean,
  running: boolean,
  others: number | null = null,
  reloads = false,
): RemoveAsk {
  const still = running
    ? reloads
      ? " With no session using it, the removal applies at once. A running session keeps the version it started with."
      : " Chord keeps running it here until it starts again."
    : "";
  if (others) {
    const confirm = "Remove everywhere";
    if (name === null) {
      return {
        question: `Remove \`${file}\` everywhere?`,
        body: `The file is deleted on this machine and on ${machines(others)}, where your account has it.${still}`,
        confirm,
      };
    }
    return {
      question: `Remove ${name} everywhere?`,
      body: `Its file, \`${file}\`, is deleted on this machine and on ${machines(others)}, and it is turned off on each.${still}`,
      confirm,
    };
  }
  const off = on ? ", and it is turned off" : "";
  if (name === null) {
    return { question: `Remove \`${file}\`?`, body: `The file is deleted on this machine.${still}`, confirm: "Remove" };
  }
  return {
    question: `Remove ${name}?`,
    body: `Its file, \`${file}\`, is deleted on this machine${off}.${still}`,
    confirm: "Remove",
  };
}

/** A machine's name from the core, or how a sentence names one whose
    name is not known. */
function machine(label: string): string {
  const name = label.trim();
  return name === "" ? "another machine" : apart(name);
}

/** The row for one file, with the version from the machine's checks,
    where they are read and name the harness. */
export function manifestRow(harness: ManifestHarness, setup: Setup | null): ManifestRow {
  if (harness.error || !harness.id) {
    return {
      kind: "error",
      file: harness.file,
      icon: "need",
      problem: sentence(harness.error ?? "it does not describe a harness"),
      status: harness.running ? (harness.pending ? "On until its sessions end" : "On until Chord starts again") : "Not loaded",
      still: harness.running
        ? (harness.pending ? "The approved change takes effect when its sessions end." : "Chord keeps running the version you turned on until it starts again. After that it is not loaded until the file reads.")
        : null,
      hash: harness.hash ?? null,
      remove: harness.hash ? removeAsk(null, harness.file, false, harness.running, harness.others ?? null, harness.pending != null) : null,
    };
  }
  const name = harness.product ?? harness.id;
  const binary = harness.binary ?? harness.id;
  if (harness.removed || harness.removedBy != null) {
    const where = harness.removedBy == null ? "this machine" : machine(harness.removedBy);
    return {
      kind: "harness",
      file: harness.file,
      id: harness.id,
      name,
      binary,
      hash: null,
      icon: "none",
      origin: `Removed on ${where}`,
      version: null,
      status: { text: harness.pending ? "On until its sessions end" : "On until Chord starts again", tone: "warn" },
      say: {
        before: `${name} was removed on ${where}, so its file is gone from this machine too and it is off. ${harness.pending ? "The removal takes effect when its sessions end." : "Chord keeps running it until it starts again."}`,
      },
      commands: [],
      code: null,
      can: null,
      on: false,
      switchable: false,
      remove: null,
    };
  }
  const from = harness.from != null && !harness.on ? machine(harness.from) : null;
  const row = {
    kind: "harness" as const,
    file: harness.file,
    id: harness.id,
    name,
    binary,
    hash: harness.hash ?? null,
    commands: approved(harness),
    code: codeLine(binary, harness.interpreter ?? null),
    can: ability(harness),
    on: harness.on,
    switchable: true,
    origin: from ? `From ${from}` : null,
    remove: harness.hash ? removeAsk(name, harness.file, harness.on, harness.running, harness.others ?? null, harness.pending != null) : null,
  };
  if (harness.loaded && !harness.pending) {
    const loaded = { ...harness, ...harness.loaded };
    return {
      ...row, name: harness.loaded.product, binary: harness.loaded.binary,
      code: codeLine(harness.loaded.binary, harness.loaded.interpreter ?? null),
      can: ability(loaded),
      commands: [
        ...approved(loaded).map(line => ({ ...line, label: `Running: ${line.label}` as const })),
        ...approved(harness).map(line => ({ ...line, label: `Outside file: ${line.label}` as const })),
      ],
      icon: "none", version: null,
      status: { text: "Change when Chord starts again", tone: "plain" },
      say: { before: "The outside file differs from the approved version running here. It waits until Chord starts again unless you approve it here." },
    };
  }
  if (!harness.on && !harness.found && !harness.other) {
    return {
      ...row,
      icon: "need",
      version: null,
      status: { text: "Not on this machine", tone: "warn" },
      say: {
        before: "Chord could not find ",
        code: binary,
        after: ` on this machine's PATH, so there is nothing to turn on here. Install ${name}, then Check again.`,
      },
      switchable: false,
    };
  }
  if (harness.pending && harness.on) {
    return {
      ...row,
      icon: "none",
      version: null,
      status: { text: "On when its sessions end", tone: "plain" },
      say: { before: "A running session uses the version you turned on before. The change takes effect when its sessions end." },
    };
  }
  if (harness.changed && !harness.on && harness.running) {
    return {
      ...row,
      icon: "need",
      version: null,
      status: { text: "Changed since you turned it on", tone: "warn" },
      say: {
        before:
          harness.pending ? "The file changed. The loaded version stays available until its sessions end, then it is off until you turn it on again. Check the commands below first." : "The file changed. Chord keeps running the version you turned on until it starts again, then it is off until you turn it on again. Check the commands below first.",
      },
    };
  }
  if (harness.changed && !harness.on) {
    return {
      ...row,
      icon: "need",
      version: null,
      status: { text: "Changed since you turned it on", tone: "warn" },
      say: {
        before: `The file changed, so ${name} is off until you turn it on again. Check the commands below first.`,
      },
    };
  }
  if (harness.on !== harness.running) {
    return {
      ...row,
      icon: "none",
      version: null,
      status: { text: `${harness.on ? "On" : "Off"} when ${harness.pending ? "its sessions end" : "Chord starts again"}`, tone: "plain" },
      say: null,
    };
  }
  if (!harness.on) {
    return {
      ...row,
      icon: "none",
      version: null,
      status: { text: "Off", tone: "plain" },
      say: from
        ? {
            before: `Synced from ${from} through your Chord account. It stays off on this machine until you turn it on here: check the commands below first.`,
          }
        : null,
    };
  }
  if (!harness.found && harness.other) {
    return {
      ...row,
      icon: "need",
      version: null,
      status: { text: "A different program", tone: "warn" },
      say: {
        before: "The program found as ",
        code: binary,
        after: ` is a different program from ${name}: its version is not what the manifest expects, so Chord does not start it. Remove or rename it, or put ${name} ahead of it on the PATH.`,
      },
    };
  }
  if (!harness.found) {
    return {
      ...row,
      icon: "need",
      version: null,
      status: { text: "Not found on your PATH", tone: "warn" },
      say: { before: "Chord could not find ", code: binary, after: ". Install it, or turn this off." },
    };
  }
  const version = setup?.checks.find((check) => check.id === harness.id)?.version || null;
  return {
    ...row,
    icon: "ok",
    version,
    status: version ? null : { text: "Found", tone: "plain" },
    say: null,
  };
}

/** The ids of the harnesses the running core offers from a file, which
    the Setup tab lists among the added harnesses rather than the agents. */
export function addedIds(harnesses: ManifestHarness[] | null): Set<string> {
  return new Set(
    (harnesses ?? []).filter((harness) => harness.running && harness.id).map((harness) => harness.id!),
  );
}

/** The line saying the commands' arguments are code `interpreter` runs,
    naming `binary` too where it is `env` starting another program. */
function codeLine(binary: string, interpreter: string | null): string | null {
  if (interpreter == null) return null;
  if (interpreter === binary) {
    return `\`${binary}\` is a shell or interpreter, so the arguments below are code it runs.`;
  }
  return `\`${binary}\` starts \`${interpreter}\`, a shell or interpreter, so the arguments below are code it runs.`;
}
