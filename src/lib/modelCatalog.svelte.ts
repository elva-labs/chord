import { core, type HarnessId } from "$lib/core";
import { capsOf } from "$lib/harness.svelte";
import { accountOf, dirFor } from "$lib/accounts.svelte";

/**
 * The models an agent offers each account, as the agent lists them at run
 * time, and what each is called.
 *
 * Codex names a model by an id, such as `gpt-6.2-sol`, and its list says
 * how it reads, GPT-6.2-Sol. Every place that shows a Codex model names it
 * from here, as the composer does: a session's row and its tooltip, the
 * card of a session another started, the settings, the status bar, the
 * start tool's reply and the Agents tab's model pickers. A model no list names is
 * shown by its id. Claude Code's models are named as they always were, so
 * nothing is kept of its list.
 *
 * A list is heard when a session is ready, when a window catches up with a
 * running session, and from a read of Codex's own, asked for where the
 * account's list is wanted before a session of it has run, such as by the
 * Agents tab. The last one heard for each account on each machine
 * is kept while the window is open, as the models each account offers
 * are: a project on another machine is named from the Codex there.
 */

export interface CatalogModel {
  value: string;
  name: string | null;
  /** The model an alias stands for, where the agent says. */
  resolved?: string;
  /** The efforts it takes, from the least to the most, where the agent
      lists them; none for a model that takes no effort. */
  efforts?: readonly string[];
}

const catalogs = $state<{ byKey: Record<string, CatalogModel[]>; resolved: Record<string, Record<string, string>> }>({
  byKey: {},
  resolved: {},
});
/** The accounts whose list is being read, or was read, by this window. */
const asking = new Set<string>();

/** A list's key: the agent, the machine (null for this one) and the
    account. */
function keyOf(agent: HarnessId, host: string | null, account: string | null): string {
  return `${agent}\n${host ?? ""}\n${account ?? ""}`;
}

/** The agent on the machine `host`, null for this one, listed the models
    it offers the account. */
export function heardCatalog(
  agent: HarnessId,
  host: string | null,
  account: string | null,
  models: readonly CatalogModel[],
) {
  const resolved = Object.fromEntries(
    models.flatMap((model) => (model.resolved ? [[model.value, model.resolved]] : [])),
  );
  if (Object.keys(resolved).length > 0) catalogs.resolved[keyOf(agent, host, account)] = resolved;
  if (!capsOf(agent).listsModels || models.length === 0) return;
  catalogs.byKey[keyOf(agent, host, account)] = models.map(({ value, name, efforts }) => ({
    value,
    name,
    ...(efforts === undefined ? {} : { efforts: [...efforts] }),
  }));
}

/** The model an alias the agent offered the account on the machine stands
    for, as `claude-fable-5-2` is what `fable` is, or null where the agent
    has not said. */
export function resolvedModel(
  agent: HarnessId,
  model: string,
  account: string | null = null,
  host: string | null = null,
): string | null {
  return catalogs.resolved[keyOf(agent, host, account)]?.[model] ?? null;
}

/** The models the agent on the machine last listed for the account, or
    null where none has been heard. */
export function catalogOf(agent: HarnessId, host: string | null, account: string | null): CatalogModel[] | null {
  return catalogs.byKey[keyOf(agent, host, account)] ?? null;
}

/** Every model the agent listed for any account, each once, in the order
    first heard. */
export function catalogsOf(agent: HarnessId): CatalogModel[] {
  const all: CatalogModel[] = [];
  for (const [key, models] of Object.entries(catalogs.byKey)) {
    if (!key.startsWith(`${agent}\n`)) continue;
    for (const model of models) if (!all.some((known) => known.value === model.value)) all.push(model);
  }
  return all;
}

/** The efforts a model of the agent takes, as the first list heard that
    names it with efforts says, for an agent whose models go by their
    list's names. Null where no list has said. */
export function catalogEfforts(agent: HarnessId, model: string): string[] | null {
  if (!capsOf(agent).listsModels) return null;
  for (const [key, models] of Object.entries(catalogs.byKey)) {
    if (!key.startsWith(`${agent}\n`)) continue;
    const efforts = models.find((known) => known.value === model)?.efforts;
    if (efforts !== undefined) return [...efforts];
  }
  return null;
}

/** What a model of the agent is called where it is shown, for an agent
    whose models go by their list's names: as the account's list on the
    machine names it, else as any list does, else as it is written. A note
    the name carries in brackets is left off, as the composer leaves it.
    Null for an agent whose models do not, which each place names as it
    always has. */
export function catalogName(
  agent: HarnessId,
  model: string,
  account: string | null = null,
  host: string | null = null,
): string | null {
  if (!capsOf(agent).listsModels) return null;
  const named = (list: CatalogModel[] | null) => {
    const name = list?.find((known) => known.value === model)?.name ?? null;
    const bare = name?.replace(/\s*\(.*\)\s*$/, "").trim() ?? "";
    return bare === "" ? null : bare;
  };
  return named(catalogOf(agent, host, account)) ?? named(catalogsOf(agent)) ?? model;
}

/** Reads the models Codex offers the account the project runs under, on
    the project's machine, where no list of them has been heard. Each
    account's list on each machine is read once while the window is open;
    one that could not be read, or was read empty, is read again when it
    is next asked for. `host` is the project's machine, null for this
    one. */
export async function askCodexCatalog(project: string, host: string | null) {
  const account = accountOf(project);
  const key = keyOf("codex", host, account);
  if (catalogs.byKey[key] !== undefined || asking.has(key)) return;
  asking.add(key);
  try {
    const listed = await core().codexModels(project, dirFor(account, "codex"));
    heardCatalog("codex", host, account, listed.models);
    if (listed.models.length === 0) asking.delete(key);
  } catch {
    // Codex is not on the machine, or would not say; the ids stand.
    asking.delete(key);
  }
}

/** Test seam. */
export function resetCatalogs() {
  catalogs.byKey = {};
  catalogs.resolved = {};
  asking.clear();
}
