import type { Conversation } from "$lib/conversation.svelte";
import { offeredModel } from "$lib/thread";

/**
 * The models and efforts an integrated session can be switched to, as the
 * agent offered them when it was ready and as each change of model told,
 * with the one in use marked: for every control that offers them, on the
 * desktop and on a phone.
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

/** The model the session runs on, as the agent offers it where it does. */
export function inUse(conversation: Conversation): string | null {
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
