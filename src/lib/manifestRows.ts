/**
 * What the Setup tab says about each harness file in `~/.chord/harnesses`.
 *
 * A file that does not read, or whose id is taken, is not loaded: it shows
 * why and has no switch. One that reads shows, first that applies: that it
 * changed since it was turned on, so it is off; that its switch takes
 * effect when Chord starts again; that it is off; that its program is not
 * on the PATH; or the version the running harness reports. A harness that
 * is off is never run, so it has no version.
 */
import type { ManifestHarness, Setup } from "$lib/core";
import type { Icon } from "$lib/setupRows";

/** One of the commands a harness runs, labelled as the Sessions tab
    names where a session runs. */
export interface ManifestCommand {
  label: "In Chord" | "In a terminal" | "Resume";
  text: string;
}

export type ManifestRow =
  | {
      kind: "harness";
      file: string;
      id: string;
      name: string;
      binary: string;
      icon: Icon;
      /** The version, for one in use that reported it. */
      version: string | null;
      /** What the row says after the file's name, and in which tone. */
      status: { text: string; tone: "plain" | "warn" } | null;
      /** The line above the commands, for one that wants something done. */
      say: { before: string; code?: string; after?: string } | null;
      commands: ManifestCommand[];
      /** What it can do, in one line. */
      can: string;
      /** Where its switch is. */
      on: boolean;
    }
  | {
      kind: "error";
      file: string;
      icon: Icon;
      /** Why it was not loaded, as a sentence. */
      problem: string;
    };

/** A reason the core gives as a clause, as a sentence. */
function sentence(text: string): string {
  const trimmed = text.trim();
  const capital = trimmed.charAt(0).toUpperCase() + trimmed.slice(1);
  return /[.!?]$/.test(capital) ? capital : `${capital}.`;
}

/** What the harness can do, in one line. */
export function ability(harness: Pick<ManifestHarness, "integrated" | "heard">): string {
  if (harness.integrated && harness.heard)
    return "Runs in Chord or in a terminal. Chord hears each turn end, so workflows can use it.";
  if (harness.integrated) return "Runs in Chord or in a terminal.";
  if (harness.heard) return "Runs in a terminal only. Chord hears each turn end, so workflows can use it.";
  return "Runs in a terminal only. Chord does not hear its turns end, so workflows cannot use it.";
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
    };
  }
  const name = harness.product ?? harness.id;
  const binary = harness.binary ?? harness.id;
  const commands: ManifestCommand[] = [];
  if (harness.conversation) commands.push({ label: "In Chord", text: harness.conversation });
  if (harness.terminal) commands.push({ label: "In a terminal", text: harness.terminal });
  if (harness.resume) commands.push({ label: "Resume", text: harness.resume });
  const row = {
    kind: "harness" as const,
    file: harness.file,
    id: harness.id,
    name,
    binary,
    commands,
    can: ability(harness),
    on: harness.on,
  };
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
      status: { text: `${harness.on ? "On" : "Off"} when Chord starts again`, tone: "plain" },
      say: null,
    };
  }
  if (!harness.on) {
    return { ...row, icon: "none", version: null, status: { text: "Off", tone: "plain" }, say: null };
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
