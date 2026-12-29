import { windowStorage } from "$lib/windowStorage";
import type { SessionStoreData } from "$lib/core";

/** Whole-value storage shared with older windows. The previous window view
 * stays separate from a merged write so later answers preserve the same
 * external edits even when the core has not sent them to this window yet. */
const previousView = new Map<string, string | null>();

export function readSessionValue(key: string): string | null {
  const text = windowStorage.getItem(key);
  previousView.set(key, text);
  return text;
}

export function sameValue(a: unknown, b: unknown): boolean {
  if (a === b) return true;
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return false;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const left = Object.keys(a), right = Object.keys(b);
  return left.length === right.length && left.every((key, i) => key === right[i] &&
    sameValue((a as Record<string, unknown>)[key], (b as Record<string, unknown>)[key]));
}

/** Keeps another window's changes in domains this window left alone. */
function mergeUnchangedDomains(before: unknown, ours: unknown, theirs: unknown): unknown {
  if (sameValue(before, ours)) return theirs;
  if (Array.isArray(ours) && Array.isArray(theirs)) {
    const prior = Array.isArray(before) ? before : [];
    return [...new Set([
      ...ours.filter(x => !prior.includes(x) || theirs.includes(x)),
      ...theirs.filter(x => !prior.includes(x)),
    ])];
  }
  if (ours && theirs && typeof ours === "object" && typeof theirs === "object") {
    const b = (before ?? {}) as Record<string, unknown>;
    const o = ours as Record<string, unknown>, t = theirs as Record<string, unknown>;
    const result: Record<string, unknown> = {};
    for (const key of new Set([...Object.keys(o), ...Object.keys(t)])) {
      const value = mergeUnchangedDomains(b[key], o[key], t[key]);
      if (value !== undefined) result[key] = value;
    }
    return result;
  }
  return ours;
}

export function writeSessionValue(key: string, value: unknown, merge = mergeUnchangedDomains): void {
  // Read at the write boundary: a storage event may still be queued.
  const latest = windowStorage.getItem(key);
  const before = previousView.get(key);
  const intended = JSON.stringify(value);
  let next = value;
  if (before !== undefined && latest !== null && before !== latest) {
    try {
      next = merge(JSON.parse(before ?? "null"), value, JSON.parse(latest ?? "null"));
    } catch {
      // An unreadable external value cannot be merged.
    }
  }
  const text = next === value ? intended : JSON.stringify(next);
  if (text !== latest) windowStorage.setItem(key, text);
  previousView.set(key, intended);
}

export function resetSessionValues() { previousView.clear(); }

/** Keep each CAS version beside the complete domain it describes. Combining
 * a newer version from another window with older contents could make a
 * recovery operation undo that window's newer core change. */
export function mergeAckedDomains(before: unknown, ours: unknown, theirs: unknown): unknown {
  const domains = (value: unknown) => {
    const data = value as SessionStoreData | null;
    const rows: Record<string, {
      projects: string[];
      name?: string;
      own: boolean;
      placeholder: boolean;
      version: number;
    }> = {};
    const tokens: Record<string, {
      token?: SessionStoreData["tokens"][string];
      quarantined: boolean;
      version: number;
    }> = {};
    if (!data)
      return { rows, tokens };
    const projects = new Map<string, string[]>();
    for (const [project, ids] of Object.entries(data.mine)) {
      for (const id of ids)
        projects.set(id, [...(projects.get(id) ?? []), project]);
    }
    const own = new Set(data.ownNames), placeholders = new Set(data.placeholderNames);
    for (const id of new Set([...projects.keys(), ...Object.keys(data.names), ...own, ...placeholders, ...Object.keys(data.versions ?? {})])) {
      rows[id] = { projects: projects.get(id) ?? [], ...(data.names[id] === undefined ? {} : { name: data.names[id] }),
        own: own.has(id), placeholder: placeholders.has(id), version: data.versions?.[id] ?? 0 };
    }
    const quarantined = new Set(data.quarantined ?? []);
    for (const id of new Set([...Object.keys(data.tokens), ...quarantined, ...Object.keys(data.tokenVersions ?? {})])) {
      tokens[id] = { ...(data.tokens[id] === undefined ? {} : { token: data.tokens[id] }),
        quarantined: quarantined.has(id), version: data.tokenVersions?.[id] ?? 0 };
    }
    return { rows, tokens };
  };
  const b = domains(before), o = domains(ours), t = domains(theirs);
  const result: SessionStoreData = { version: 1, mine: {}, names: {}, ownNames: [], placeholderNames: [], tokens: {}, quarantined: [] };
  for (const id of new Set([...Object.keys(o.rows), ...Object.keys(t.rows)])) {
    const row = sameValue(b.rows[id], o.rows[id]) ? t.rows[id] : o.rows[id];
    if (!row) continue;
    for (const project of row.projects)
      (result.mine[project] ??= []).push(id);
    if (row.name !== undefined) result.names[id] = row.name;
    if (row.own) result.ownNames.push(id);
    if (row.placeholder) result.placeholderNames.push(id);
    if (row.version)
      (result.versions ??= {})[id] = row.version;
  }
  for (const id of new Set([...Object.keys(o.tokens), ...Object.keys(t.tokens)])) {
    const token = sameValue(b.tokens[id], o.tokens[id]) ? t.tokens[id] : o.tokens[id];
    if (!token) continue;
    if (token.token) result.tokens[id] = token.token;
    if (token.quarantined) result.quarantined!.push(id);
    if (token.version)
      (result.tokenVersions ??= {})[id] = token.version;
  }
  return result;
}

/** Token identity is one domain, including its project and team. */
export function mergeTokenDomains(before: unknown, ours: unknown, theirs: unknown): unknown {
  const b = (before ?? {}) as Record<string, unknown>;
  const o = (ours ?? {}) as Record<string, unknown>;
  const t = (theirs ?? {}) as Record<string, unknown>;
  const result: Record<string, unknown> = {};
  for (const id of new Set([...Object.keys(o), ...Object.keys(t)])) {
    const token = sameValue(b[id], o[id]) ? t[id] : o[id];
    if (token !== undefined) result[id] = token;
  }
  return result;
}
