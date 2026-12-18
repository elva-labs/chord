import type { AccountClash, AccountKeptCopy, AccountWaiting, HarnessId } from "$lib/core";
import { lineDiff } from "$lib/lineDiff";
import { modelLabel } from "$lib/models";
import { apart } from "$lib/relay.svelte";

/**
 * What the window says of a change from another machine that waits for
 * the user's yes: the row's name and line, the offer over the session,
 * what a row opens to, and the row once answered; and what the joining
 * dialog says of the settings and the names both sides hold. The core hands each thing over as the record's
 * fields; this reads them as the settings hold them, and says nothing of a
 * field it does not know.
 */

type Item = Record<string, unknown>;

/** What happened to the thing on the other machine. */
export type Happened = "changed" | "new" | "removed" | "on" | "off";

/** A line of what a row opens to: kept, taken out, put in, or the lines
    between two changes left out. */
export interface ChangeLine {
  kind: "ctx" | "add" | "del" | "gap";
  text: string;
}

/** A field set beside its value here and on the other machine. */
export interface ChangeFact {
  label: string;
  here: string | null;
  incoming: string | null;
}

/** What a row opens to. */
export interface ChangeShown {
  /** The thing's text, as lines taken out and put in. */
  lines: ChangeLine[];
  /** Fields that changed, each with both values. */
  facts: ChangeFact[];
  /** Plugins turned on, by id, with where each comes from. */
  plugins: { id: string; location: string | null }[];
  /** A line beside the answers: what did not change, or what it means. */
  note: string | null;
}

/** How many kept lines stand around a change. */
export const CONTEXT = 2;

/** The kinds of named things and those that wait, as their tag says them. */
export const KIND_NAMES: Record<string, string> = {
  agent: "agent",
  team: "team",
  workflow: "workflow",
  hooks: "hooks",
  plugins: "plugins",
  theme: "theme",
  style: "style sheet",
  harness: "harness",
  "harness-accounts": "harness accounts",
};

/** The single kinds a joining choice covers, as a sentence names them. */
const SINGLE_NAMES: Record<string, string> = {
  look: "look",
  "key-chords": "key chords",
  prefs: "preferences",
  hooks: "hooks",
  "project-hooks": "project hooks",
  plugins: "plugins",
};

/** A field of a kind, as a sentence names it. */
const FIELD_NAMES: Record<string, Record<string, string>> = {
  agent: { title: "title", description: "description", model: "model", effort: "effort", readsOnly: "files" },
  workflow: { orchestrator: "orchestrator", steps: "steps", startOnly: "delegation" },
  team: { lead: "lead", plan: "planner", build: "builder", startOnly: "builder", members: "members", gates: "gates" },
};

/** The fields of an agent drawn as facts rather than as text. */
const AGENT_FACTS = ["model", "effort", "readsOnly"] as const;

function capital(text: string): string {
  return text === "" ? text : text[0].toUpperCase() + text.slice(1);
}

/** Words joined as a sentence lists them: "a, b and c". */
export function listWords(words: string[]): string {
  if (words.length <= 1) return words[0] ?? "";
  return `${words.slice(0, -1).join(", ")} and ${words[words.length - 1]}`;
}

function text(value: unknown): string | null {
  return typeof value === "string" ? value : null;
}

function list(value: unknown): Item[] {
  return Array.isArray(value) ? value.filter((entry): entry is Item => entry !== null && typeof entry === "object") : [];
}

/** A plugin's name, from its id `<source>/<name>`. */
export function pluginName(id: string): string {
  const at = id.lastIndexOf("/");
  return at === -1 ? id : id.slice(at + 1);
}

export function happened(item: AccountWaiting): Happened {
  if (item.kind === "hooks") return item.incoming?.everywhere === true ? "on" : "off";
  if (item.kind === "plugins") return "on";
  if (item.incoming === null) return "removed";
  if (item.here === null) return "new";
  return "changed";
}

/** The thing's name, as the row's first line says it. */
export function rowName(item: AccountWaiting): string {
  if (item.kind === "harness-accounts") return "Harness accounts";
  if (item.kind === "hooks") return "Hooks in every project";
  if (item.kind === "plugins")
    return item.changed.length === 1 ? pluginName(item.changed[0]) : `${item.changed.length} plugins`;
  return item.name ?? `An unnamed ${KIND_NAMES[item.kind] ?? item.kind}`;
}

/** The machine the change was made on. */
export function whereWords(item: AccountWaiting): string {
  return item.fromLabel === null ? "another machine" : apart(item.fromLabel);
}

/** When something was, from milliseconds, as a row's line says it. */
export function whenWords(ms: number, now: number): string {
  const minutes = Math.floor(Math.max(0, now - ms) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return minutes === 1 ? "a minute ago" : `${minutes} minutes ago`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return hours === 1 ? "an hour ago" : `${hours} hours ago`;
  const days = Math.floor(hours / 24);
  if (days === 1) return "yesterday";
  return `${days} days ago`;
}

/** The fields that changed, as a sentence names them; none for a kind
    whose fields have no names here. */
export function fieldWords(item: AccountWaiting): string | null {
  const names = FIELD_NAMES[item.kind];
  if (names === undefined) return null;
  const known = item.changed.map((field) => names[field]).filter((name): name is string => name !== undefined);
  return known.length === 0 ? null : listWords([...new Set(known)]);
}

/** What happened, where and when: the row's second line. */
export function rowLine(item: AccountWaiting, now: number): string {
  const where = whereWords(item);
  const fields = fieldWords(item);
  const what: Record<Happened, string> = {
    changed: fields === null ? `Changed on ${where}` : `Its ${fields} changed on ${where}`,
    new: `New on ${where}`,
    removed: `Removed on ${where}`,
    on: `Turned on from ${where}`,
    off: `Turned off on ${where}`,
  };
  const line = what[happened(item)];
  return item.at === null ? line : `${line}, ${whenWords(item.at, now)}`;
}

/** The name of a thing kept here whose record is gone from the account. */
export function keptName(item: AccountKeptCopy): string {
  if (item.kind === "style") return "Your style sheet";
  if (item.name !== "") return item.name;
  return `An unnamed ${KIND_NAMES[item.kind] ?? item.kind}`;
}

/** What happened to a kept thing, and when: its row's second line. */
export function keptLine(item: AccountKeptCopy, now: number): string {
  return `Gone from your account ${whenWords(item.at, now)}, kept here`;
}

/** A kept thing once answered: removed here, or written back. */
export function keptAnsweredWords(item: AccountKeptCopy, removed: boolean): string {
  const name = keptName(item);
  return removed ? `${name} is removed here` : `${name} is back in your account`;
}

/** What the mark says of the things kept here and nothing else waiting. */
export function keptWords(kept: AccountKeptCopy[]): string {
  const one = kept.length === 1;
  return `${one ? "Something" : `${kept.length} things`} you have here ${one ? "is" : "are"} gone from your account. Remove ${one ? "it" : "them"} here too, or write ${one ? "it" : "them"} back.`;
}

/** One change in a few words, for the offer's line. */
function offerPhrase(item: AccountWaiting): string {
  const kind = KIND_NAMES[item.kind] ?? item.kind;
  switch (happened(item)) {
    case "new":
      return `a new ${kind}`;
    case "removed":
      return `a removed ${kind}`;
    case "on":
      if (item.kind === "hooks") return "hooks turned on";
      return item.changed.length === 1 ? "a plugin" : `${item.changed.length} plugins`;
    case "off":
      return "hooks turned off";
    case "changed": {
      const fields = fieldWords(item);
      const article = /^[aeiou]/.test(kind) ? "an" : "a";
      return fields === null ? `${article} ${kind}` : `${article} ${kind}'s ${fields}`;
    }
  }
}

/** The machine every change came from, or the other machines when they
    came from more than one or from one with no name. */
function sourceWords(waiting: AccountWaiting[]): string {
  const labels = new Set(waiting.map((item) => item.fromLabel));
  return labels.size === 1 && !labels.has(null) ? apart([...labels][0]!) : "your other machines";
}

/** What waits, in a few words: at most three changes, then how many more. */
function phrasesWords(waiting: AccountWaiting[]): string {
  const phrases = waiting.slice(0, 3).map(offerPhrase);
  if (waiting.length > 3) phrases.push(`${waiting.length - 3} more`);
  return capital(listWords(phrases));
}

/** The offer over the session: who wants what, and its line of fact. */
export function offerWords(waiting: AccountWaiting[]): { what: string; fact: string } {
  const source = sourceWords(waiting);
  const what =
    waiting.length === 1 ? `A change from ${source} waits for you` : `${waiting.length} changes from ${source} wait for you`;
  return {
    what,
    fact: `${phrasesWords(waiting)}. This machine keeps what it had until you say yes.`,
  };
}

/** What waits and where it came from, as the account's popover says it. */
export function waitingWords(waiting: AccountWaiting[]): string {
  const one = waiting.length === 1;
  return `${phrasesWords(waiting)}, from ${sourceWords(waiting)}. ${one ? "It is" : "They are"} not used here until you approve ${one ? "it" : "them"}.`;
}

/** The two answers a row offers: the yes, then keeping this machine's. */
export function answerWords(item: AccountWaiting): { use: string; keep: string } {
  if (item.kind === "hooks")
    return happened(item) === "on"
      ? { use: "Turn them on here", keep: "Leave them off" }
      : { use: "Turn them off here", keep: "Leave them on" };
  if (item.kind === "plugins")
    return item.changed.length === 1
      ? { use: "Turn it on here", keep: "Leave it off" }
      : { use: "Turn them on here", keep: "Leave them off" };
  if (happened(item) === "removed") return { use: "Remove it here", keep: "Keep mine" };
  return { use: "Use it here", keep: "Keep mine" };
}

/** A row once answered: its line, and a second line where one helps. A
    yes that laid nothing, since the change no longer waited, says so. */
export function answeredWords(
  item: AccountWaiting,
  used: boolean,
  applied = true,
): { line: string; sub: string | null } {
  const name = rowName(item);
  const where = whereWords(item);
  if (used && !applied)
    return { line: `${name} is not changed here`, sub: `The change from ${where} no longer waited, so nothing was used` };
  const fields = fieldWords(item);
  const plural = item.kind === "plugins" && item.changed.length !== 1;
  switch (happened(item)) {
    case "changed":
      return used
        ? { line: fields === null ? `${name} is as on ${where}` : `${name} uses ${where}'s ${fields}`, sub: null }
        : { line: `${name} stays as it was here`, sub: `${where} keeps its own` };
    case "new":
      return used ? { line: `${name} is here too`, sub: null } : { line: `${name} is not added here`, sub: `It stays on ${where}` };
    case "removed":
      return used ? { line: `${name} is removed here`, sub: null } : { line: `${name} stays here`, sub: `It is gone on ${where}` };
    case "on":
      if (item.kind === "hooks")
        return used ? { line: "Hooks are on here in every project", sub: null } : { line: "Hooks stay off here", sub: `${where} keeps them on` };
      return used
        ? { line: `${name} ${plural ? "are" : "is"} on here`, sub: null }
        : { line: `${name} ${plural ? "stay" : "stays"} off here`, sub: `${where} keeps ${plural ? "them" : "it"} on` };
    case "off":
      return used ? { line: "Hooks are off here", sub: null } : { line: "Hooks stay on here", sub: `${where} keeps them off` };
  }
}

/** Kept lines around each change, the rest left out as one gap. */
export function withContext(before: string, after: string, around = CONTEXT): ChangeLine[] {
  const lines = lineDiff(before, after);
  const near = lines.map(() => false);
  lines.forEach((line, at) => {
    if (line.kind === "ctx") return;
    for (let i = Math.max(0, at - around); i <= Math.min(lines.length - 1, at + around); i++) near[i] = true;
  });
  const out: ChangeLine[] = [];
  lines.forEach((line, at) => {
    if (near[at]) out.push({ kind: line.kind === "add" || line.kind === "del" ? line.kind : "ctx", text: line.text });
    else if (out[out.length - 1]?.kind !== "gap") out.push({ kind: "gap", text: "" });
  });
  return out;
}

/** A model as the app names it elsewhere: the agent's own list's name. */
function modelWords(value: unknown): string | null {
  if (value === null || typeof value !== "object") return null;
  const model = value as Item;
  const name = text(model.model);
  const harness = text(model.harness) ?? text(model.agent);
  if (name === null) return harness;
  return harness === null ? name : modelLabel(harness as HarnessId, name);
}

function modelsWords(value: unknown): string {
  const models = list(value).map(modelWords).filter((model): model is string => model !== null);
  return models.length === 0 ? "any model" : models.join(" or ");
}

/** A workflow as lines: what it starts on, then a line per step. */
export function workflowLines(item: Item | null): string[] {
  if (item === null) return [];
  const lines: string[] = [];
  const starts = modelWords(item.orchestrator);
  if (starts !== null) lines.push(`Starts on ${starts}`);
  list(item.steps).forEach((step, at) => {
    const name = text(step.name) ?? "Unnamed";
    if (step.kind === "review") {
      const back = text(step.backTo);
      const limit = typeof step.limit === "number" ? step.limit : null;
      const goes = back === null ? "" : `, back to ${back}${limit === null ? "" : ` at most ${limit} times`}`;
      lines.push(`${at + 1}. ${name}: review on ${modelsWords(step.models)}${goes}`);
    } else {
      const parallel = typeof step.parallel === "number" && step.parallel > 1 ? `, ${step.parallel} at once` : "";
      lines.push(`${at + 1}. ${name}: work on ${modelsWords(step.models)}${parallel}`);
    }
  });
  if (item.startOnly === false) lines.push("Delegates with the agent's own tools too");
  return lines;
}

/** A team as lines: its lead, who plans when a member does, who builds,
    then a line per member and a line per gate. */
export function teamLines(item: Item | null): string[] {
  if (item === null) return [];
  const lines: string[] = [];
  const lead = item.lead !== null && typeof item.lead === "object" ? (item.lead as Item) : null;
  if (lead !== null && (text(lead.agent) !== null || lead.models !== undefined)) {
    const models = list(lead.models);
    const agent = text(lead.agent) ?? "a plain session";
    lines.push(models.length === 0 ? `Lead: ${agent}` : `Lead: ${agent} on ${modelsWords(lead.models)}`);
  }
  const plan = text(item.plan);
  if (plan !== null) lines.push(`Plans: ${plan}`);
  const build = text(item.build);
  if (build !== null) lines.push(`Builds: ${build}`);
  else if (item.startOnly === false) lines.push("Builds: the lead");
  for (const member of list(item.members)) {
    const agent = text(member.agent) ?? "Unnamed";
    const models = list(member.models);
    lines.push(models.length === 0 ? `Member: ${agent}` : `Member: ${agent} on ${modelsWords(member.models)}`);
  }
  for (const gate of list(item.gates)) {
    const who = text(gate.who) ?? "Someone";
    const when = gate.when === "plan" ? "the plan" : "the change";
    const touches = Array.isArray(gate.touches) && gate.touches.length > 0 ? ` touching ${gate.touches.join(", ")}` : "";
    lines.push(`Gate: ${who} approves ${when}${touches}`);
  }
  return lines;
}

/** An agent's field, as the Agents tab says its value. */
function agentValue(field: string, value: unknown): string | null {
  if (value === undefined) return null;
  switch (field) {
    case "model":
      return modelWords(value) ?? "Session's model";
    case "effort":
      return text(value) ?? "Session's effort";
    case "readsOnly":
      return value === true ? "Reads only" : "Changes files";
    default:
      return text(value) ?? JSON.stringify(value);
  }
}

const AGENT_LABELS: Record<string, string> = { model: "Model", effort: "Effort", readsOnly: "Files", title: "Title" };

/** A thing's text, as the lines a row and a clash show of it. */
export function itemLines(kind: string, item: Item | null): string[] {
  if (item === null) return [];
  if (kind === "workflow") return workflowLines(item);
  if (kind === "team") return teamLines(item);
  if (kind === "style") return (text(item.css) ?? "").split("\n");
  if (kind === "agent") return (text(item.description) ?? "").split("\n");
  if (kind === "theme") return [text(item.label), text(item.shape)].filter((line): line is string => line !== null);
  return [];
}

/** What a row opens to. */
export function shown(item: AccountWaiting): ChangeShown {
  const none: ChangeShown = { lines: [], facts: [], plugins: [], note: null };
  if (item.kind === "plugins")
    return {
      ...none,
      plugins: item.changed.map((id) => {
        const entry = item.incoming?.[id];
        const location = entry !== null && typeof entry === "object" ? text((entry as Item).location) : null;
        return { id, location };
      }),
      note: "Plugins run code of their own on this machine.",
    };
  if (item.kind === "hooks")
    return {
      ...none,
      facts: [
        {
          label: "Hooks",
          here: item.here?.everywhere === true ? "On in every project" : "Off",
          incoming: item.incoming?.everywhere === true ? "On in every project" : "Off",
        },
      ],
      note: "Sessions tell Chord when they work, wait or ask.",
    };
  const before = itemLines(item.kind, item.here).join("\n");
  const after = itemLines(item.kind, item.incoming).join("\n");
  const lines = before === after ? [] : withContext(before, after);
  if (item.kind !== "agent") return { ...none, lines };
  const changing = happened(item) === "changed";
  const facts: ChangeFact[] = [];
  for (const field of ["title", ...AGENT_FACTS]) {
    if (changing && !item.changed.includes(field)) continue;
    if (!changing && field === "title") continue;
    facts.push({
      label: AGENT_LABELS[field],
      here: item.here === null ? null : agentValue(field, item.here[field] ?? null),
      incoming: item.incoming === null ? null : agentValue(field, item.incoming[field] ?? null),
    });
  }
  const same = changing ? AGENT_FACTS.filter((field) => !item.changed.includes(field)) : [];
  const note =
    same.length === 0
      ? null
      : `${capital(listWords(same.map((field) => FIELD_NAMES.agent[field])))} did not change`;
  return { lines, facts, plugins: [], note };
}

/** The single kinds a joining choice covers, as a sentence names them. */
export function singleWords(kinds: string[]): string {
  return listWords(kinds.map((kind) => SINGLE_NAMES[kind] ?? kind));
}

/** The name this machine's copy of a clash takes when both are kept, as
    the core renames it. */
export function bothName(clash: AccountClash, machine: string): string {
  return `${clash.name} (${machine})`;
}

/** A clash's copy as at most `most` lines, for the two sides shown
    together. The core reads a copy as these lines do, and approves the
    account's copy kept here only when they show every difference. */
export function clashLines(clash: AccountClash, side: "here" | "account", most = 6): string[] {
  const lines = itemLines(clash.kind, clash[side]);
  while (lines.length > 0 && lines[lines.length - 1].trim() === "") lines.pop();
  if (lines.length <= most) return lines;
  return [...lines.slice(0, most - 1), `and ${lines.length - most + 1} more lines`];
}

/** What the page of clashes says above them. */
export function clashLede(clashes: AccountClash[]): { title: string; line: string } {
  if (clashes.length === 1) {
    const clash = clashes[0];
    const kind = KIND_NAMES[clash.kind] ?? clash.kind;
    const article = /^[aeiou]/.test(kind) ? "an" : "a";
    return {
      title: "A name is used on both sides",
      line: `This machine and your account each have ${article} ${kind} called ${clash.name}, and they differ. Everything else from both sides is kept as it is.`,
    };
  }
  return {
    title: "Names are used on both sides",
    line: `This machine and your account each have ${clashes.length} things of the same name, and they differ. Everything else from both sides is kept as it is.`,
  };
}
