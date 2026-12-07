import type { HarnessId } from "$lib/core";
import { HARNESSES, capsOf, isHarness, heardHarnesses, harnessDescriptor } from "$lib/harness.svelte";
import { catalogName, catalogsOf } from "$lib/modelCatalog.svelte";

/**
 * The models a workflow can name, per agent.
 *
 * Claude Code takes the aliases its command line takes, which follow the
 * newest model of each family. Codex takes the name that means whatever
 * Codex runs by default, then the models Codex lists at run time, named as
 * its list names them. A model's name belongs to one agent, so an option
 * is an agent and a name together.
 */

export interface ModelOption {
  agent: HarnessId;
  /** What is stored and given to the agent. */
  model: string;
  /** What is shown. */
  label: string;
}

/** The name a harness's own default model goes by: a harness that runs
    only its default model, as Codex here, is given this name for it, and
    a session on it named so names no model. */
export const HARNESS_DEFAULT = "default";

/** The names an agent always takes, most capable first: none for a
    harness the window lists no models of. */
export function modelsOf(agent: HarnessId): ModelOption[] {
  return (harnessDescriptor(agent)?.models ?? []).map(({ id, label }) => ({ agent, model: id, label }));
}

/** What a picker offers for an agent: the names it always takes, then the
    models it listed for any account heard, each once, in its list's order
    and by its list's names. Claude Code's are the names alone. */
export function offeredModels(agent: HarnessId): ModelOption[] {
  const always = modelsOf(agent);
  const listed = catalogsOf(agent)
    .filter((listed) => !always.some((option) => option.model === listed.value))
    .map((listed) => ({ agent, model: listed.value, label: catalogName(agent, listed.value) ?? listed.value }));
  return [...always, ...listed];
}

/** The model a terminal start gives the harness's command line. The
    harness's own default goes as no model where the harness runs only that
    one, or where the window holds no names it always takes, since a model
    it lists at run time goes by the list's name and its command line would
    take `default` for a model it does not have. A harness whose names the
    window holds is given it, as Claude Code takes default for its
    recommended model. */
export function commandModel(agent: HarnessId, model: string | null): string | null {
  if (model !== HARNESS_DEFAULT) return model;
  return capsOf(agent).defaultModelOnly || modelsOf(agent).length === 0 ? null : model;
}

/** The model a workflow's orchestrator starts on when nothing says
    otherwise: the first heard harness's tier 0. */
export function mostCapable(): ModelOption {
  return modelAtTier(0);
}

/** What a model is called where its name is shown: as the list here
    names it, else as the agent's own list names it for the account on the
    machine `host`, null for this one, else as it is written. */
export function modelLabel(
  agent: HarnessId,
  model: string,
  account: string | null = null,
  host: string | null = null,
): string {
  return (
    modelsOf(agent).find((option) => option.model === model)?.label ??
    catalogName(agent, model, account, host) ??
    model
  );
}

export function sameModel(
  a: { agent: HarnessId; model: string },
  b: { agent: HarnessId; model: string },
): boolean {
  return a.agent === b.agent && a.model === b.model;
}

/** The agents a model can be chosen from: the installed ones, then any a
    workflow already uses so its choice can be shown. When none is found,
    every one described, so a workflow can still be edited. */
export function offeredHarnesses(installed: HarnessId[], inUse: HarnessId[]): HarnessId[] {
  const wanted = installed.length === 0 ? HARNESSES : installed;
  return HARNESSES.filter((agent) => wanted.includes(agent) || inUse.includes(agent));
}

/** A model as one string, for a control that holds a single value. */
export function modelKey(model: { agent: HarnessId; model: string }): string {
  return `${model.agent}:${model.model}`;
}

export function modelFromKey(key: string): { agent: HarnessId; model: string } | null {
  const at = key.indexOf(":");
  if (at < 0) return null;
  const agent = key.slice(0, at);
  if (!isHarness(agent)) return null;
  return { agent, model: key.slice(at + 1) };
}

/** A preset's model on the first heard harness, using its capability tiers.
    Before descriptions load, or if loading fails, the empty harness marks an
    unavailable preset. Workflows cannot start until a heard harness is known. */
export function modelAtTier(tier: number): ModelOption {
  const agent = heardHarnesses()[0] ?? "";
  const models = harnessDescriptor(agent)?.models ?? [];
  const model = models.find((model) => model.tier === tier) ?? models[0];
  return { agent, model: model?.id ?? HARNESS_DEFAULT, label: model?.label ?? agent };
}

/** A reported model's tier, or null when its family is not described. */
export function modelTier(agent: HarnessId, model: string): number | null {
  const description = harnessDescriptor(agent);
  let family = model.toLowerCase();
  const prefix = description?.modelPrefix ?? "";
  if (prefix !== "" && family.startsWith(prefix)) family = family.slice(prefix.length);
  family = family.replace(/\[.*\]$/, "").split("-")[0];
  return description?.models.find((entry) => entry.id === family)?.tier ?? null;
}
