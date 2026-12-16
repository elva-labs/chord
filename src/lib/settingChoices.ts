import type { Conversation } from "$lib/conversation.svelte";
import type { AgentSetting, AgentValues, HarnessId, Workflow } from "$lib/core";
import type { Agent } from "$lib/agents.svelte";
import { agentEffort, configure, linkOf } from "$lib/integrated.svelte";
import { asksFirst, choose as keepChoice, chooseOwn as keepOwnChoice } from "$lib/lastChosen.svelte";
import { harnessDescriptor } from "$lib/harness.svelte";
import { modeAbout, reviewed, standing } from "$lib/modeFit";
import { modelLabel } from "$lib/models";
import { byKey, cannotDirect } from "$lib/sessions.svelte";
import { switches } from "$lib/switches.svelte";
import { modelName, offeredModel } from "$lib/thread";
import { workflowGist, workflows } from "$lib/workflows.svelte";

/**
 * What an integrated session can be switched to, and the switch itself, for
 * every control that offers it: the composer's chips and the status bar's
 * model and effort. The choices are the agent's own, as it said when it was
 * ready and as each change of model told; a tick marks the one in use.
 */

export interface Choice {
  value: string;
  name: string;
  about: string | null;
  /** The one in use; absent where the menu lists actions, not choices. */
  on?: boolean;
  /** It cannot be chosen here: its line says why. */
  off?: boolean;
  /** It only reads: a lock stands at the end of its name. */
  lock?: boolean;
  /** A few words at the end of its name's line, ahead of the lock where
      there is one. */
  end?: string;
  /** An icon ahead of its name. */
  icon?: string;
  /** The icon is a warning, drawn in the warning's colour. */
  warns?: boolean;
  /** A rule is drawn above it, setting it apart from the choices before. */
  rule?: boolean;
  /** The part of the list it is in, which starts with this heading under a
      rule, after the choices that have none. */
  section?: string;
}

/** Claude Code's entry for its own default model. */
const DEFAULT_MODEL = "default";

/** The model the session runs on, as the agent offers it where it does. */
function inUse(conversation: Conversation): string | null {
  const current = conversation.settings.model;
  return offeredModel(conversation, current)?.value ?? current;
}

/** The models the agent offers. */
export function modelChoices(conversation: Conversation): Choice[] {
  const current = inUse(conversation);
  return (conversation.ready?.models ?? []).map((model) => ({
    value: model.value,
    name: model.name ?? model.value,
    about: model.description,
    on: model.value === current,
  }));
}

/** A mode as the chip and the menu name it: by the agent's own name for a
    mode it offers, and in plain words for one it runs in from its own
    settings, such as `bypassPermissions`, Bypass permissions. */
export function modeName(conversation: Conversation, mode: string): string {
  const offered = conversation.ready?.modes.find((known) => known.value === mode);
  if (offered !== undefined) return offered.name;
  const words = mode
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .replace(/[-_]+/g, " ")
    .toLowerCase();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** Where a harness's mode that asks for nothing stands. */
const UNGUARDED = 5;

/** The icon that says how far a mode goes: a lock where it changes
    nothing, a warning where it runs anything unasked, and a shield where it
    asks or keeps to some bound. A mode the harness does not describe, such
    as a Codex approval policy and sandbox, goes by its sandbox. */
export function modeIcon(harness: HarnessId, mode: string): "lock" | "shield" | "warn" {
  const at = standing(harness, mode);
  if (at === UNGUARDED || (at === null && /\bdanger-full-access$/.test(mode))) return "warn";
  return at === 0 || /\bread-only$/.test(mode) ? "lock" : "shield";
}

/** The word or two the chip has for a mode whose own name is long. */
const SHORT_MODES: Record<string, string> = {
  acceptEdits: "Edits",
  "accept-edits": "Edits",
  bypassPermissions: "Bypass",
  "untrusted, workspace-write": "Ask first",
};

/** A mode as the chip says it; the menu and the chip's title have its
    whole name. */
export function modeWord(conversation: Conversation, mode: string): string {
  return SHORT_MODES[mode] ?? modeName(conversation, mode);
}

/** The modes the agent offers, from the one that may do least to the one
    that may do most, each with its icon. One the session runs in from the
    agent's own configuration, which the agent does not offer and which is
    not to be come back to once left, is at its place among them, or first
    where nothing says how far it goes. */
export function modeChoices(conversation: Conversation, harness: HarnessId): Choice[] {
  const modes = conversation.ready?.modes ?? [];
  const mode = conversation.settings.mode;
  const listed = modes.map((known) => ({
    value: known.value,
    name: known.name,
    about: known.description,
    on: known.value === mode,
  }));
  if (mode !== null && !modes.some((known) => known.value === mode)) {
    const does = modeAbout(harness, mode);
    listed.unshift({
      value: mode,
      name: modeName(conversation, mode),
      about: `${does === null ? "" : `${does}. `}From the agent's own settings. Once another is chosen, it comes back only in a new session.`,
      on: true,
    });
  }
  return listed
    .map((choice) => {
      const icon = modeIcon(harness, choice.value);
      return { ...choice, icon, ...(icon === "warn" ? { warns: true } : {}) };
    })
    .sort((one, other) => (standing(harness, one.value) ?? -1) - (standing(harness, other.value) ?? -1));
}

/** The mode the session works in while it reads only, where its harness
    holds it to that by a mode of its own, else null. */
export function readsOnlyMode(harness: HarnessId): string | null {
  const hold = harnessDescriptor(harness)?.readsOnly;
  return hold?.by === "mode" ? hold.mode : null;
}

/** The mode the chip names beside Reads only: the one the session works
    in meanwhile, or null where that is the one that asks first, which the
    row leaves out. */
export function readsOnlyWord(conversation: Conversation, harness: HarnessId, mode: string): string | null {
  const runs = readsOnlyMode(harness) ?? mode;
  return asksFirst(harness, runs) ? null : modeWord(conversation, runs);
}

/** The switch at the foot of the mode menu: what reading only does in the
    mode the session is in. `warns` where the mode lets more through than
    reading only says, and `off` where it would not hold at all. */
export interface ReadsOnlySwitch {
  about: string;
  warns: boolean;
  off: boolean;
}

/** Where a mode that asks before each edit stands at most. */
const ASKS_EDITS = 1;

export function readsOnlySwitch(
  conversation: Conversation,
  harness: HarnessId,
  mode: string,
  on: boolean,
): ReadsOnlySwitch {
  const by = harnessDescriptor(harness)?.readsOnly?.by ?? "edits";
  const name = modeName(conversation, mode);
  const says = (about: string, warns = false, off = false) => ({ about, warns, off });
  const held = readsOnlyMode(harness);
  if (held !== null) {
    const product = harnessDescriptor(harness)?.name ?? harness;
    const runs = modeName(conversation, held);
    if (!on) return says(`${product} works in ${runs} while this is on, and changes nothing.`);
    return says(`${product} works in ${runs} while it reads only.${held === mode ? "" : ` ${name} comes back when it ends.`}`);
  }
  if (by === "asks" && (standing(harness, mode) ?? Infinity) > ASKS_EDITS)
    return on
      ? says(`${name} edits files without asking, so reads only does not hold in it: only what the agent is told does.`, true)
      : says(`${name} edits files without asking, so reads only would not hold in it.`, false, true);
  if (!on) return says("Refuses file edits and tells the agent to change nothing, whichever mode it is in.");
  const unguarded = modeIcon(harness, mode) === "warn";
  if (by === "sandbox") {
    if (unguarded) return says(`The sandbox is read only, and ${name} asks for nothing: a command that needs more fails.`, true);
    const approver = reviewed(harness, mode) ? `you, not ${harnessDescriptor(harness)?.name ?? "its"}'s reviewer` : "you";
    return says(
      `Edits are refused and the sandbox is read only. Approvals come to ${approver}, and a command that needs the network asks.`,
    );
  }
  if (unguarded)
    return says(
      `Edits are refused, but ${modeWord(conversation, mode)} runs every command unasked: only what the agent is told keeps them from changing files.`,
      true,
    );
  return says(`File edits are refused and the agent is told to change nothing. Commands go by ${name}.`);
}

/** What an effort is called, and a line on what it does where the agent
    says nothing of it, for the efforts the agents name. Any other is shown
    as it is written. */
const EFFORTS: Record<string, { name: string; about: string }> = {
  minimal: { name: "Minimal", about: "Hardly any thinking" },
  low: { name: "Low", about: "Quick, little thinking" },
  medium: { name: "Medium", about: "Balanced" },
  high: { name: "High", about: "Thorough" },
  xhigh: { name: "Extra high", about: "More thorough still" },
  max: { name: "Max", about: "Slowest, for the hardest problems" },
  ultra: { name: "Ultra", about: "Hands parts of the task to subagents" },
};

/** An effort as it is shown in a menu: `High`. */
export function effortName(effort: string): string {
  return EFFORTS[effort]?.name ?? effort;
}

/** The efforts the model the session runs on takes, each said in the
    agent's words where it has some for it. */
export function effortChoices(conversation: Conversation): Choice[] {
  const effort = conversation.settings.effort;
  const words = offeredModel(conversation, conversation.settings.model)?.effortDescriptions ?? {};
  return conversation.efforts.map((value) => ({
    value,
    name: effortName(value),
    about: words[value] ?? EFFORTS[value]?.about ?? null,
    on: value === effort,
  }));
}

/** The effort the session runs at, or null where there is none: before the
    agent has said, or where it offers the model in use with no efforts to
    take. Where nothing says which efforts the model takes, the effort is
    the one the agent last named. */
export function effortInUse(conversation: Conversation): string | null {
  const effort = conversation.settings.effort;
  if (effort === null || conversation.efforts.length > 0) return effort;
  const offered = offeredModel(conversation, conversation.settings.model);
  return offered !== null && offered.efforts.length === 0 ? null : effort;
}

/** The model the session runs on as it is named, or null before the agent
    has said: as the agent names it where it offers it, else by the
    workbench's own name for it, Opus for `opus`. */
export function modelInUse(conversation: Conversation, agent: HarnessId): string | null {
  const model = conversation.settings.model;
  return model === null ? null : modelShown(conversation, model, agent);
}

/** A model as the agent names it where it offers it, else by the
    workbench's own name for it. */
function modelShown(conversation: Conversation, model: string, agent: HarnessId): string {
  return (offeredModel(conversation, model) === null ? null : modelName(conversation, model)) ?? modelLabel(agent, model);
}

/** What `agent` sets a session on `harness` to, as its fold in the thread
    says it: "Runs on Opus · High · Reads only", each part where it sets
    one; empty where it sets none. */
export function agentSettings(conversation: Conversation, agent: Agent, harness: HarnessId): string {
  const parts: string[] = [];
  if (agent.model !== null && agent.model.harness === harness)
    parts.push(`Runs on ${modelShown(conversation, agent.model.model, harness)}`);
  const effort = agentEffort(conversation, agent, harness);
  if (effort !== null) parts.push(effortName(effort));
  if (agent.readsOnly) parts.push("Reads only");
  return parts.join(" · ");
}

/** Switches the session to a model, an effort or a mode, unless it is on it
    already. Once the agent has taken it, it is what the next new session
    of the agent starts on; Claude Code's default model starts the next one
    on its default again. A session under a Codex profile keeps only its
    mode so, as its model and effort are the profile's. */
export function choose(
  key: string,
  conversation: Conversation,
  setting: "model" | "mode" | "effort",
  value: string,
) {
  const session = byKey(key);
  const agent = session?.agent;
  const keep = () => {
    if (agent === undefined || linkOf(key)?.configureError != null) return;
    if (setting !== "mode" && (session?.profile ?? null) !== null) return;
    // Kept only once the agent runs on it. The agent's default model keeps
    // none, which needs no proof.
    if (setting === "model") {
      if (value !== DEFAULT_MODEL && inUse(conversation) !== value && conversation.settings.model !== value) return;
    } else if (conversation.settings[setting] !== value) return;
    keepChoice(agent, setting, value);
  };
  if (setting === "model") {
    if (value !== inUse(conversation) && value !== conversation.settings.model)
      void configure(key, { model: value }).then(keep);
    else keep();
  } else if (value !== conversation.settings[setting]) void configure(key, { [setting]: value }).then(keep);
  else keep();
}

/** The choices of one of the agent's own settings, such as Codex's speed:
    the one it is set to ticked, its default marked. */
export function ownChoices(setting: AgentSetting): Choice[] {
  return setting.choices.map((choice) => ({
    value: choice.value,
    name: choice.name,
    about: choice.description,
    on: choice.value === setting.value,
    ...(choice.value === setting.default ? { end: "Default" } : {}),
  }));
}

/** The name of the choice one of the agent's own settings is set to. */
export function ownValueName(setting: AgentSetting): string {
  return setting.choices.find((choice) => choice.value === setting.value)?.name ?? setting.value;
}

/** Each of the agent's own settings kept for its new sessions, in a few
    words, for where no session tells their names: Codex's speed, summary
    and web search, in that order. A value the window has no words for is
    said as it is kept. */
export function ownWords(values: AgentValues): string[] {
  const WORDS: Record<string, Record<string, string>> = {
    speed: { default: "Standard speed", priority: "Fast" },
    summary: { auto: "Auto summary", concise: "Concise summary", detailed: "Detailed summary", none: "No summary" },
    search: { disabled: "No web search", cached: "Cached search", indexed: "Indexed search", live: "Live search" },
  };
  const order = Object.keys(WORDS);
  return Object.entries(values)
    .sort(([a], [b]) => (order.indexOf(a) + 1 || order.length + 1) - (order.indexOf(b) + 1 || order.length + 1))
    .map(([key, value]) => WORDS[key]?.[value] ?? `${key} ${value}`);
}

/** Sets one of the agent's own settings, such as Codex's speed. Once the
    agent has taken it, new sessions of the agent start on it, but for a
    session under a Codex profile, whose file says such settings. */
export function chooseOwn(key: string, setting: AgentSetting, value: string) {
  const session = byKey(key);
  const keep = () => {
    if (session === null || linkOf(key)?.configureError != null || session.profile !== null) return;
    keepOwnChoice(session.agent, setting.key, value, setting.unchosen);
  };
  if (value !== setting.value) void configure(key, { agent: { [setting.key]: value } }).then(keep);
  else keep();
}

/** The workflows a new conversation can follow, after none: the agent
    alone. Each says in a line who directs, works and reviews, or why it
    cannot direct a conversation here. The one the session follows is
    ticked, and kept in the list though the settings have dropped it. While
    agents and teams are on, it is the only workflow listed. */
export function workflowChoices(agent: HarnessId, name: string, following: Workflow | null): Choice[] {
  const list = switches.agents ? [] : workflows.list;
  const all =
    following !== null && !list.some((known) => known.name === following.name) ? [following, ...list] : list;
  return [
    {
      value: "",
      name: "No workflow",
      about: `${name} works alone, on the model you pick`,
      on: following === null,
    },
    ...all.map((workflow) => {
      const why = workflow.orchestrator.agent === agent ? null : cannotDirect(workflow);
      return {
        value: workflow.name,
        name: workflow.name,
        about: why ?? workflowGist(workflow),
        on: workflow.name === following?.name,
        ...(why === null ? {} : { off: true }),
      };
    }),
  ];
}

/** The model a session under a workflow runs on, as the composer and the
    status bar both name it: the one its run says it is on, once the run
    has said, and the workflow's orchestrator's until then. Each is named
    as the agent names it where it offers it, else by the workflow's own
    name for it. */
export function heldModel(conversation: Conversation, workflow: Workflow): string {
  const { agent, model } = workflow.orchestrator;
  const said = conversation.sessionId === null ? null : conversation.settings.model;
  const named = said ?? model;
  return modelShown(conversation, named, agent);
}
