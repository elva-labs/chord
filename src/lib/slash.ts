import type { IntegratedCommand } from "$lib/core";
import { rank, type Match } from "$lib/completion";
import { capsOf } from "$lib/harness.svelte";

/**
 * The slash commands and skills an integrated session's agent takes at the
 * start of a message: when a message is one being typed, which of them it
 * leaves, what completing one writes, and which one a message names.
 *
 * Only a slash typed as the very first thing in a message starts one;
 * anywhere else a slash is text. The word runs to the first space.
 */

/** A slash word being typed: what follows the slash up to the caret, and
    where the word ends. */
export interface SlashWord {
  query: string;
  end: number;
}

/** The slash word the caret is in, or null when the message does not begin
    with a slash or the caret is past its first word. */
export function slashWord(draft: string, caret: number): SlashWord | null {
  if (!draft.startsWith("/")) return null;
  const space = draft.search(/\s/);
  const end = space === -1 ? draft.length : space;
  if (caret < 1 || caret > end) return null;
  return { query: draft.slice(1, caret), end };
}

export interface SlashGroup {
  label: "Commands" | "Skills";
  matches: Match<IntegratedCommand>[];
}

/** The commands, then the skills, that a query leaves, each best first,
    and of two as good the agent's own first. A group with nothing in it is
    left out. */
export function slashGroups(commands: readonly IntegratedCommand[], query: string): SlashGroup[] {
  const of = (skill: boolean) =>
    rank(
      commands.filter((command) => command.skill === skill),
      nameOf,
      query,
      (a, b) => Number(b.builtin) - Number(a.builtin),
    );
  const groups: SlashGroup[] = [
    { label: "Commands", matches: of(false) },
    { label: "Skills", matches: of(true) },
  ];
  return groups.filter((group) => group.matches.length > 0);
}

function nameOf(command: IntegratedCommand): string {
  return command.name;
}

/** The message with its slash word made the command's name and a space,
    and where the caret goes: after the space. */
export function complete(draft: string, word: SlashWord, name: string): { text: string; caret: number } {
  const rest = draft.slice(word.end).replace(/^[ \t]/, "");
  const head = `/${name} `;
  return { text: `${head}${rest}`, caret: head.length };
}

/** The command a message begins with, its slash first of all, and the
    words after it, when the agent takes one by that name. */
export function named(
  draft: string,
  commands: readonly IntegratedCommand[],
): { command: IntegratedCommand; rest: string } | null {
  const found = /^\/(\S+)(?:\s+([\s\S]*))?$/.exec(draft.trimEnd());
  if (found === null) return null;
  const command = commands.find((known) => known.name === found[1]);
  return command === undefined ? null : { command, rest: (found[2] ?? "").trim() };
}

/** Whether a line reads as a slash command: a slash, then a name with no
    further slash in it, as a path would have, and nothing or a space
    after it. Such a line is an order to the agent, never a session's
    name. */
export function readsAsCommand(line: string): boolean {
  return /^\/[^\s/]+(?:\s|$)/.test(line.trim());
}

/** A command's name as the agent runs one: what follows a slash that is
    the message's very first character, up to a space or the end. */
const COMMAND_NAME = /^\/([a-zA-Z0-9_][a-zA-Z0-9:_-]*)(?:\s|$)/;

/** Whether a message goes to the agent as a command rather than words:
    its very first character a slash, then the name or another name of a
    command the agent lists, or, before it lists any, a name shaped as
    one; and no images, since the agent reads a message with images as
    words. */
export function goesAsCommand(
  text: string,
  images: number,
  commands: readonly IntegratedCommand[] | null,
): boolean {
  if (images > 0) return false;
  if (commands === null || commands.length === 0) return COMMAND_NAME.test(text);
  const found = /^\/(\S+)(?:\s|$)/.exec(text);
  if (found === null) return false;
  const name = found[1];
  return commands.some((known) => known.name === name || (known.aliases?.includes(name) ?? false));
}

/** The argument hint to show after a command just completed: while the
    message is the command and a space, with nothing typed after it. */
export function waitingHint(draft: string, commands: readonly IntegratedCommand[]): string | null {
  const found = /^\/(\S+) $/.exec(draft);
  if (found === null) return null;
  return commands.find((known) => known.name === found[1])?.hint ?? null;
}

/** Where a command comes from, as the menu says it. */
export function sourceOf(command: IntegratedCommand): string {
  return command.builtin ? "built in" : (command.source ?? "");
}

/** Whether a command named `name` asks the agent of `harness` to compact
    through Chord: the compact command, for an agent Chord can ask. Any
    other agent's compact command goes to it as the command it lists. */
export function asksToCompact(name: string | undefined, harness: string): boolean {
  return name === "compact" && capsOf(harness).compactsWhenAsked;
}

/** Whether a command named `name` asks the agent of `harness` to review
    code through Chord's target picker: the review command, for an agent
    Chord can ask to review. Any other agent's review command goes to it as
    the command it lists. */
export function asksToReview(name: string | undefined, harness: string): boolean {
  return name === "review" && capsOf(harness).reviews;
}
