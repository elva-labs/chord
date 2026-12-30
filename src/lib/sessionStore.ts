/**
 * The window's side of the core-owned session store (`sessions.json`).
 *
 * Concurrency and retries use per-conversation compare-and-set versions with
 * separate versions for row state (membership, name, flags) and token identity
 * bindings, so renames and token writes never conflict.
 *
 * Each pending mutation's base version is captured at first send from the
 * newest version the window has observed for that conversation (never
 * predicted at enqueue time) and kept unchanged across retries. A later op on
 * the same conversation waits until the earlier one settles, then takes its
 * base from what was observed. Startup recovery ops take their initial base
 * from `chord.sessionStoreAcked`. Conflict responses and partial entries are
 * applied only when their version is at least the newest version already known
 * for that conversation.
 *
 * Until a host's one-time handover is acknowledged, its legacy seed stays
 * separate from the mirror and core events for that host are buffered without
 * overwriting legacy `localStorage` keys.
 */

import { windowStorage } from "$lib/windowStorage";
import { readSessionValue, writeSessionValue, resetSessionValues, mergeAckedDomains } from "$lib/sessionStorage";
import {
  core,
  type SessionStoreChange,
  type SessionStoreChanged,
  type SessionStoreConversationEntry,
  type SessionStoreData,
  type SessionStoreToken,
  type SessionStoreUpdateOutcome,
} from "$lib/core";
import { receiveContinuations, onContinuationWrite } from "$lib/continuationStore";
import { takeStoredForks } from "$lib/forkStore.svelte";
import { takeRunModes } from "$lib/sessionModes";
import { takeStoredReadsOnly } from "$lib/sessionLimits";
import { takeStoredGoals } from "$lib/goals.svelte";
import { hostOf, isFromSsh } from "$lib/remotePath";

const HANDED_OVER_KEY = "chord.sessionStoreHandedOver";
const SEED_KEY = "chord.sessionStoreSeed";
const ACKED_KEY = "chord.sessionStoreAcked";

const continuationUnsupported = new Set<string | null>();

const RETRY_BASE_MS = 1000;
const RETRY_MAX_MS = 15000;


export interface LegacyPresence {
  any: boolean;
  mine: boolean;
  names: boolean;
  tokens: boolean;
}

type ChangeDomain = "row" | "token";

interface PendingOp {
  target: string;
  change: SessionStoreChange;
  /** Conversation version captured on first send (or, for startup recovery ops,
      from `chord.sessionStoreAcked` or the saved handover seed), kept unchanged
      across retries. `null` until sent. */
  baseVersion: number | null;
  /** True for ops rebuilt at startup from an earlier window's saved seed or
      `chord.sessionStoreAcked`. */
  recovery: boolean;
  /** True once a write failure for this operation has been shown to the user. */
  surfacedError: boolean;
  /** True once the core refused it together with others: it is then sent by
      itself, so that only the one out of date is refused. */
  alone?: boolean;
}

interface HostStream {
  /** Pending operations in strict FIFO order.
      There is no durable offline queue: while a host is unreachable or a write
      fails, unsent mutations stay in memory here, are overlaid on the window's
      view, and are sent when the host connects again. If Chord quits before
      delivery, those unsent remote changes are lost; that is accepted. */
  pending: PendingOp[];
  activePump: Promise<void> | null;
  pumpAgain: boolean;
  connectAgain: boolean;
  retryTimer: ReturnType<typeof setTimeout> | null;
  retryDelayMs: number;
  retryTarget: string;
  /** True once an initialization failure has been surfaced during the current
      failure episode; resets to false once initialization succeeds. */
  initErrorSurfaced: boolean;
  /** Called once the host's store is loaded, before what is pending is sent. */
  loaded: (() => void)[];
}

export interface SessionStoreHooks {
  /** Reads the window's current combined session store state across all hosts. */
  current(): SessionStoreData;
  /** Applies the combined state and updates the mirror. `before`, when given,
      is the window snapshot taken synchronously for this reconciliation. */
  apply(next: SessionStoreData, before?: SessionStoreData): void;
  /** Past sessions identified by the desktop that ran them. */
  starts?(host: string | null, data: SessionStoreData): void;
  /** Optional lookup for conversations' hosts from open rows, history or
      lineage as they are now, made once for each pass over the store. */
  hostLookup?(): (id: string) => string | null;
  /** As `hostLookup`, but undefined for a conversation not known here. */
  ownerLookup?(): (id: string) => string | null | undefined;
  /** Optional lookup for a conversation's project path from open rows, history or lineage. */
  projectOfId?(id: string): string | null;
  /** Optional hook to flush coalesced mirror writes when waiting on persistence. */
  flushMirror?(): boolean | void;
  /** Optional hook notified once per failed write or init failure episode. */
  onError?(message: string, host: string | null): void;
}

export function emptySessionStore(): SessionStoreData {
  return {
    version: 1,
    mine: {},
    names: {},
    ownNames: [],
    placeholderNames: [],
    tokens: {},
  };
}

function cloneData(data: SessionStoreData): SessionStoreData {
  const cloned: SessionStoreData = {
    version: data.version ?? 1,
    mine: Object.fromEntries(
      Object.entries(data.mine).map(([project, ids]) => [project, [...ids]]),
    ),
    names: { ...data.names },
    ownNames: [...data.ownNames],
    placeholderNames: [...data.placeholderNames],
    tokens: Object.fromEntries(
      Object.entries(data.tokens).map(([id, kept]) => [
        id,
        kept.team === undefined
          ? { token: kept.token, project: kept.project }
          : { token: kept.token, project: kept.project, team: kept.team },
      ]),
    ),
  };
  if (data.quarantined !== undefined) cloned.quarantined = [...data.quarantined];
  if (data.revision !== undefined) cloned.revision = data.revision;
  if (data.versions !== undefined && Object.keys(data.versions).length > 0) {
    cloned.versions = { ...data.versions };
  }
  if (data.tokenVersions !== undefined && Object.keys(data.tokenVersions).length > 0) {
    cloned.tokenVersions = { ...data.tokenVersions };
  }
  if (data.tombstones !== undefined && Object.keys(data.tombstones).length > 0) {
    cloned.tombstones = Object.fromEntries(
      Object.entries(data.tombstones).map(([project, map]) => [project, { ...map }]),
    );
  }
  if (data.continuations !== undefined) cloned.continuations = Object.fromEntries(Object.entries(data.continuations).map(([id, entry]) => [id, { ...entry }]));
  return cloned;
}

/** Keeps `versions` and `tokenVersions` (for CAS downgrade recovery) while
    stripping `revision` and `tombstones` when persisting `chord.sessionStoreAcked`. */
function forBaseline(data: SessionStoreData): SessionStoreData {
  const copy = cloneData(data);
  delete copy.revision;
  delete copy.tombstones;
  return copy;
}

function domainOf(change: SessionStoreChange): ChangeDomain {
  return ["setToken", "removeTokens", "quarantine", "rebind"].includes(change.op) ? "token" : "row";
}

function targetIdOf(change: SessionStoreChange): string | null {
  switch (change.op) {
    case "continuation":
    case "adopt":
    case "disown":
    case "setName":
    case "setToken":
    case "quarantine":
    case "rebind":
      return change.id === "" ? null : change.id;
    case "removeTokens":
      return change.ids.length === 1 && change.ids[0] !== "" ? change.ids[0] : null;
  }
}

/** Purely applies one change to a copy of `data`. */
export function applySessionStoreChange(
  data: SessionStoreData,
  change: SessionStoreChange,
): SessionStoreData {
  return applyChangeInto(cloneData(data), change);
}

/** Applies one change to `next` in place, for a caller that owns the copy. */
function applyChangeInto(next: SessionStoreData, change: SessionStoreChange): SessionStoreData {
  switch (change.op) {
    case "continuation": {
      const entries = next.continuations ??= {};
      for (const [id, entry] of Object.entries({ ...change.also, [change.id]: { from: change.from, back: change.back, took: change.took } }))
        if (!change.legacy || entries[id] === undefined) entries[id] = entry;
      return next;
    }
    case "adopt": {
      if (change.project === "" || change.id === "") return next;
      const list = next.mine[change.project] ?? [];
      if (!list.includes(change.id)) next.mine[change.project] = [...list, change.id];
      return next;
    }
    case "disown": {
      if (next.tokens[change.id] === undefined) {
        next.quarantined = (next.quarantined ?? []).filter((id) => id !== change.id);
      }
      const list = next.mine[change.project];
      if (list === undefined || !list.includes(change.id)) return next;
      const filtered = list.filter((id) => id !== change.id);
      if (filtered.length === 0) delete next.mine[change.project];
      else next.mine[change.project] = filtered;
      return next;
    }
    case "setName": {
      if (change.id === "") return next;
      next.names[change.id] = change.name;
      if (change.own !== undefined) {
        const has = next.ownNames.includes(change.id);
        if (change.own && !has) next.ownNames.push(change.id);
        else if (!change.own && has) {
          next.ownNames = next.ownNames.filter((id) => id !== change.id);
        }
      }
      if (change.placeholder !== undefined) {
        const has = next.placeholderNames.includes(change.id);
        if (change.placeholder && !has) next.placeholderNames.push(change.id);
        else if (!change.placeholder && has) {
          next.placeholderNames = next.placeholderNames.filter((id) => id !== change.id);
        }
      }
      return next;
    }
    case "quarantine": {
      if (change.id !== "" && !(next.quarantined ?? []).includes(change.id)) {
        next.quarantined = [...(next.quarantined ?? []), change.id];
      }
      return next;
    }
    case "rebind":
    case "setToken": {
      if (change.id === "" || change.token === "" || change.project === "") return next;
      if (change.op === "rebind") {
        next.quarantined = (next.quarantined ?? []).filter((id) => id !== change.id);
      }
      next.tokens[change.id] =
        change.team === undefined
          ? { token: change.token, project: change.project }
          : { token: change.token, project: change.project, team: change.team };
      return next;
    }
    case "removeTokens": {
      for (const id of change.ids) delete next.tokens[id];
      if (next.quarantined?.some((id) => change.ids.includes(id)) ?? true) {
        next.quarantined = (next.quarantined ?? []).filter((id) => !change.ids.includes(id));
      }
      return next;
    }
  }
}

/** Merges `incoming` into `base` using the core's per-conversation handover
    merge rule: row state and token state merge independently, never re-adding
    a tombstoned id and never overwriting a versioned entry (`> 0`). */
export function mergeHandOver(
  base: SessionStoreData,
  incoming: SessionStoreData,
): SessionStoreData {
  const next = cloneData(base);
  const existingVersions = { ...(next.versions ?? {}) };
  const existingTokenVersions = { ...(next.tokenVersions ?? {}) };
  const existingNames = new Set(Object.keys(next.names));
  const touchedRows = new Set<string>();
  const touchedTokens = new Set<string>();
  const isTombstoned = (project: string, id: string) =>
    next.tombstones?.[project]?.[id] !== undefined;

  for (const [project, ids] of Object.entries(incoming.mine)) {
    const list = next.mine[project] ?? [];
    for (const id of ids) {
      if (isTombstoned(project, id)) continue;
      if ((existingVersions[id] ?? 0) > 0) continue;
      if (!list.includes(id)) {
        list.push(id);
        touchedRows.add(id);
      }
    }
    if (list.length > 0) next.mine[project] = list;
  }
  for (const [id, name] of Object.entries(incoming.names)) {
    if ((existingVersions[id] ?? 0) > 0) continue;
    if (!(id in next.names)) {
      next.names[id] = name;
      touchedRows.add(id);
    }
  }
  for (const id of incoming.ownNames) {
    if ((existingVersions[id] ?? 0) > 0) continue;
    if (!existingNames.has(id) && !next.ownNames.includes(id)) {
      next.ownNames.push(id);
      touchedRows.add(id);
    }
  }
  for (const id of incoming.placeholderNames) {
    if ((existingVersions[id] ?? 0) > 0) continue;
    if (
      !existingNames.has(id) &&
      !next.ownNames.includes(id) &&
      !next.placeholderNames.includes(id)
    ) {
      next.placeholderNames.push(id);
      touchedRows.add(id);
    }
  }
  for (const [id, kept] of Object.entries(incoming.tokens)) {
    if ((existingTokenVersions[id] ?? 0) > 0) continue;
    if (!(id in next.tokens)) {
      next.tokens[id] =
        kept.team === undefined
          ? { token: kept.token, project: kept.project }
          : { token: kept.token, project: kept.project, team: kept.team };
      touchedTokens.add(id);
    }
  }
  if (touchedRows.size > 0) {
    const versions = { ...(next.versions ?? {}) };
    for (const id of touchedRows) {
      if ((versions[id] ?? 0) === 0) versions[id] = 1;
    }
    next.versions = versions;
  }
  if (touchedTokens.size > 0) {
    const tokenVersions = { ...(next.tokenVersions ?? {}) };
    for (const id of touchedTokens) {
      if ((tokenVersions[id] ?? 0) === 0) tokenVersions[id] = 1;
    }
    next.tokenVersions = tokenVersions;
  }
  return next;
}

function hostKey(host: string | null): string {
  return host === null ? "local" : `ssh:${host}`;
}

function idsForHostIn(data: SessionStoreData, host: string | null): Set<string> {
  const ids = new Set<string>();
  for (const [project, list] of Object.entries(data.mine)) {
    if (hostOf(project) === host) {
      for (const id of list) ids.add(id);
    }
  }
  for (const [id, kept] of Object.entries(data.tokens)) {
    if (hostOf(kept.project) === host) ids.add(id);
  }
  return ids;
}

/**
 * Extracts the slice of `all` belonging to `host` (`null` for this machine,
 * `chord://<machine id>` for another). Unattached legacy names whose conversation
 * id is not known to belong to a remote host stay with the local core so
 * nothing from legacy storage is dropped during handover.
 */
export function partitionForHost(
  all: SessionStoreData,
  host: string | null,
  knownHostOfId?: (id: string) => string | null,
): SessionStoreData {
  const mine: Record<string, string[]> = {};
  for (const [project, ids] of Object.entries(all.mine)) {
    if (hostOf(project) === host && ids.length > 0) {
      mine[project] = [...ids];
    }
  }

  const tokens: Record<string, SessionStoreToken> = {};
  for (const [id, kept] of Object.entries(all.tokens)) {
    if (hostOf(kept.project) === host) {
      tokens[id] =
        kept.team === undefined
          ? { token: kept.token, project: kept.project }
          : { token: kept.token, project: kept.project, team: kept.team };
    }
  }

  let includeId: (id: string) => boolean;
  if (host === null) {
    const localIds = idsForHostIn(all, null);
    const remoteOnly = new Set<string>();
    for (const [project, ids] of Object.entries(all.mine)) {
      if (hostOf(project) !== null) {
        for (const id of ids) {
          if (!localIds.has(id)) remoteOnly.add(id);
        }
      }
    }
    for (const [id, kept] of Object.entries(all.tokens)) {
      if (hostOf(kept.project) !== null && !localIds.has(id)) {
        remoteOnly.add(id);
      }
    }
    includeId = (id) => {
      if (localIds.has(id)) return true;
      if (remoteOnly.has(id)) return false;
      const extra = knownHostOfId?.(id) ?? null;
      return extra === null;
    };
  } else {
    const hostIds = idsForHostIn(all, host);
    includeId = (id) => hostIds.has(id) || knownHostOfId?.(id) === host;
  }

  const names: Record<string, string> = {};
  for (const [id, name] of Object.entries(all.names)) {
    if (includeId(id)) names[id] = name;
  }
  const ownNames = all.ownNames.filter(includeId);
  const placeholderNames = all.placeholderNames.filter(includeId);

  return {
    version: all.version ?? 1,
    mine,
    names,
    ownNames,
    placeholderNames,
    quarantined: (all.quarantined ?? []).filter(includeId),
    tokens,
  };
}

/**
 * Replaces `host`'s slice inside `current` with `incoming`, leaving every
 * other host's entries untouched.
 */
export function mergeHostInto(
  current: SessionStoreData,
  host: string | null,
  incoming: SessionStoreData,
  prevHostIds: Set<string>,
  allHostIds: Map<string | null, Set<string>>,
  knownHostOfId?: (id: string) => string | null,
): { next: SessionStoreData; nextHostIds: Set<string> } {
  const mine: Record<string, string[]> = {};
  for (const [project, ids] of Object.entries(current.mine)) {
    if (hostOf(project) !== host) mine[project] = [...ids];
  }
  for (const [project, ids] of Object.entries(incoming.mine)) {
    if (hostOf(project) === host && ids.length > 0) mine[project] = [...ids];
  }

  const tokens: Record<string, SessionStoreToken> = {};
  for (const [id, kept] of Object.entries(current.tokens)) {
    if (hostOf(kept.project) !== host) tokens[id] = { ...kept };
  }
  for (const [id, kept] of Object.entries(incoming.tokens)) {
    if (hostOf(kept.project) === host) {
      tokens[id] =
        kept.team === undefined
          ? { token: kept.token, project: kept.project }
          : { token: kept.token, project: kept.project, team: kept.team };
    }
  }

  const otherRemoteIds = new Set<string>();
  for (const [otherHost, ids] of allHostIds) {
    if (otherHost !== null && otherHost !== host) {
      for (const id of ids) otherRemoteIds.add(id);
    }
  }
  for (const [project, ids] of Object.entries(current.mine)) {
    const owner = hostOf(project);
    if (owner !== null && owner !== host) {
      for (const id of ids) otherRemoteIds.add(id);
    }
  }
  for (const [id, kept] of Object.entries(current.tokens)) {
    const owner = hostOf(kept.project);
    if (owner !== null && owner !== host) otherRemoteIds.add(id);
  }

  const prevIds = new Set(prevHostIds);
  for (const id of idsForHostIn(current, host)) prevIds.add(id);

  const belongsToHost = (id: string) => {
    if (host === null) {
      if (otherRemoteIds.has(id)) return false;
      const extra = knownHostOfId?.(id) ?? null;
      return extra === null;
    }
    return prevIds.has(id) || knownHostOfId?.(id) === host;
  };

  const names: Record<string, string> = {};
  for (const [id, name] of Object.entries(current.names)) {
    if (!belongsToHost(id)) names[id] = name;
  }
  for (const [id, name] of Object.entries(incoming.names)) {
    names[id] = name;
  }

  const ownSet = new Set<string>();
  for (const id of current.ownNames) {
    if (!belongsToHost(id)) ownSet.add(id);
  }
  for (const id of incoming.ownNames) ownSet.add(id);

  const placeholderSet = new Set<string>();
  for (const id of current.placeholderNames) {
    if (!belongsToHost(id)) placeholderSet.add(id);
  }
  for (const id of incoming.placeholderNames) placeholderSet.add(id);

  const versions: Record<string, number> = {};
  for (const [id, ver] of Object.entries(current.versions ?? {})) {
    if (!belongsToHost(id) && ver > 0) versions[id] = ver;
  }
  for (const [id, ver] of Object.entries(incoming.versions ?? {})) {
    if (ver > 0) versions[id] = ver;
  }

  const tokenVersions: Record<string, number> = {};
  for (const [id, ver] of Object.entries(current.tokenVersions ?? {})) {
    if (!belongsToHost(id) && ver > 0) tokenVersions[id] = ver;
  }
  for (const [id, ver] of Object.entries(incoming.tokenVersions ?? {})) {
    if (ver > 0) tokenVersions[id] = ver;
  }

  const nextHostIds = new Set<string>();
  for (const id of idsForHostIn(incoming, host)) nextHostIds.add(id);
  for (const id of Object.keys(incoming.names)) nextHostIds.add(id);
  for (const id of incoming.ownNames) nextHostIds.add(id);
  for (const id of incoming.placeholderNames) nextHostIds.add(id);
  for (const id of Object.keys(incoming.versions ?? {})) nextHostIds.add(id);
  for (const id of Object.keys(incoming.tokenVersions ?? {})) nextHostIds.add(id);
  for (const id of incoming.quarantined ?? []) nextHostIds.add(id);

  const next: SessionStoreData = {
    version: incoming.version ?? current.version ?? 1,
    mine,
    names,
    ownNames: [...ownSet],
    placeholderNames: [...placeholderSet],
    quarantined: [
      ...(current.quarantined ?? []).filter((id) => !belongsToHost(id)),
      ...(incoming.quarantined ?? []),
    ],
    tokens,
  };
  if (Object.keys(versions).length > 0) next.versions = versions;
  if (Object.keys(tokenVersions).length > 0) next.tokenVersions = tokenVersions;

  return { next, nextHostIds };
}

/** Applies the row and/or token parts of a single authoritative
    `ConversationEntry` into `current` for `host`, only for the domains whose
    versions are at least the newest already known. */
function applyEntryInto(
  current: SessionStoreData,
  host: string | null,
  entry: SessionStoreConversationEntry,
  applyRow: boolean,
  applyToken: boolean,
): SessionStoreData {
  const next = cloneData(current);

  if (applyRow) {
    const projectSet = new Set(entry.projects);
    for (const [project, ids] of Object.entries(next.mine)) {
      if (hostOf(project) !== host) continue;
      if (ids.includes(entry.id) && !projectSet.has(project)) {
        const filtered = ids.filter((id) => id !== entry.id);
        if (filtered.length === 0) delete next.mine[project];
        else next.mine[project] = filtered;
      }
    }
    for (const project of entry.projects) {
      if (hostOf(project) !== host) continue;
      const list = next.mine[project] ?? [];
      if (!list.includes(entry.id)) next.mine[project] = [...list, entry.id];
    }

    if (entry.name === undefined) delete next.names[entry.id];
    else next.names[entry.id] = entry.name;

    const setFlag = (list: string[], id: string, on: boolean) =>
      on ? (list.includes(id) ? list : [...list, id]) : list.filter((x) => x !== id);
    next.ownNames = setFlag(next.ownNames, entry.id, entry.own);
    next.placeholderNames = setFlag(next.placeholderNames, entry.id, entry.placeholder);

    if (entry.version > 0) {
      next.versions = { ...(next.versions ?? {}), [entry.id]: entry.version };
    }
  }

  if (applyToken) {
    next.quarantined = (next.quarantined ?? []).filter((id) => id !== entry.id);
    if (entry.quarantined) next.quarantined.push(entry.id);
    const tokenVer = entry.tokenVersion ?? 0;
    if (entry.token === undefined) {
      if (next.tokens[entry.id] !== undefined && hostOf(next.tokens[entry.id].project) === host) {
        delete next.tokens[entry.id];
      }
    } else if (hostOf(entry.token.project) === host) {
      next.tokens[entry.id] =
        entry.token.team === undefined
          ? { token: entry.token.token, project: entry.token.project }
          : { token: entry.token.token, project: entry.token.project, team: entry.token.team };
    }
    if (tokenVer > 0) {
      next.tokenVersions = { ...(next.tokenVersions ?? {}), [entry.id]: tokenVer };
    }
  }

  return next;
}

/** Keeps the previous baseline value only for the exact conversation and fields
    touched by each unacknowledged operation, keeping row and token versions
    independent. */
function preserveUnackedBaselineKeys(
  prev: SessionStoreData,
  next: SessionStoreData,
  unacked: PendingOp[],
): SessionStoreData {
  if (unacked.length === 0) return next;
  const preserved = cloneData(next);
  const preserveRowVersion = (id: string) => {
    const before = prev.versions?.[id];
    if (before === undefined) {
      if (preserved.versions !== undefined) delete preserved.versions[id];
    } else {
      (preserved.versions ??= {})[id] = before;
    }
  };
  const preserveTokenVersion = (id: string) => {
    const before = prev.tokenVersions?.[id];
    if (before === undefined) {
      if (preserved.tokenVersions !== undefined) delete preserved.tokenVersions[id];
    } else {
      (preserved.tokenVersions ??= {})[id] = before;
    }
  };
  const restoreFlag = (list: string[], id: string, had: boolean): string[] => {
    const has = list.includes(id);
    if (had && !has) return [...list, id];
    if (!had && has) return list.filter((item) => item !== id);
    return list;
  };

  for (const { change } of unacked) {
    switch (change.op) {
      case "adopt":
      case "disown": {
        const had = (prev.mine[change.project] ?? []).includes(change.id);
        const list = [...(preserved.mine[change.project] ?? [])];
        const has = list.includes(change.id);
        if (had && !has) {
          list.push(change.id);
          preserved.mine[change.project] = list;
        } else if (!had && has) {
          const filtered = list.filter((id) => id !== change.id);
          if (filtered.length === 0) delete preserved.mine[change.project];
          else preserved.mine[change.project] = filtered;
        }
        preserveRowVersion(change.id);
        break;
      }
      case "setName": {
        const before = prev.names[change.id];
        if (before === undefined) delete preserved.names[change.id];
        else preserved.names[change.id] = before;
        if (change.own !== undefined) {
          preserved.ownNames = restoreFlag(
            preserved.ownNames,
            change.id,
            prev.ownNames.includes(change.id),
          );
        }
        if (change.placeholder !== undefined) {
          preserved.placeholderNames = restoreFlag(
            preserved.placeholderNames,
            change.id,
            prev.placeholderNames.includes(change.id),
          );
        }
        preserveRowVersion(change.id);
        break;
      }
      case "quarantine":
      case "rebind":
      case "setToken": {
        const before = prev.tokens[change.id];
        if (before === undefined) delete preserved.tokens[change.id];
        else preserved.tokens[change.id] = { ...before };
        preserved.quarantined = restoreFlag(
          preserved.quarantined ?? [], change.id, (prev.quarantined ?? []).includes(change.id),
        );
        preserveTokenVersion(change.id);
        break;
      }
      case "removeTokens": {
        for (const id of change.ids) {
          const before = prev.tokens[id];
          if (before === undefined) delete preserved.tokens[id];
          else preserved.tokens[id] = { ...before };
          preserveTokenVersion(id);
        }
        break;
      }
    }
  }
  return preserved;
}

function readHandedOver(): Set<string> {
  const set = new Set<string>();
  try {
    const raw = windowStorage.getItem(HANDED_OVER_KEY);
    if (raw === null) return set;
    const parsed: unknown = JSON.parse(raw);
    if (Array.isArray(parsed)) {
      for (const item of parsed) {
        if (typeof item === "string" && item !== "") set.add(item);
      }
    }
  } catch {
    // Treat corrupt marker as not yet handed over so nothing is lost.
  }
  return set;
}

function markHandedOverPersisted(key: string): Set<string> {
  const merged = readHandedOver();
  merged.add(key);
  try {
    windowStorage.setItem(HANDED_OVER_KEY, JSON.stringify([...merged]));
  } catch {
    // Non-fatal.
  }
  return merged;
}

function parseVersionMap(raw: unknown): Record<string, number> | undefined {
  if (typeof raw !== "object" || raw === null) return undefined;
  const out: Record<string, number> = {};
  for (const [id, ver] of Object.entries(raw)) {
    if (typeof ver === "number" && ver > 0) out[id] = ver;
  }
  return Object.keys(out).length > 0 ? out : undefined;
}

function parseDataObject(raw: unknown): SessionStoreData | null {
  if (typeof raw !== "object" || raw === null) return null;
  const obj = raw as Record<string, unknown>;
  const data: SessionStoreData = {
    version: typeof obj.version === "number" ? obj.version : 1,
    mine:
      typeof obj.mine === "object" && obj.mine !== null
        ? (obj.mine as Record<string, string[]>)
        : {},
    names:
      typeof obj.names === "object" && obj.names !== null
        ? (obj.names as Record<string, string>)
        : {},
    ownNames: Array.isArray(obj.ownNames)
      ? obj.ownNames.filter((x): x is string => typeof x === "string")
      : [],
    placeholderNames: Array.isArray(obj.placeholderNames)
      ? obj.placeholderNames.filter((x): x is string => typeof x === "string")
      : [],
    tokens:
      typeof obj.tokens === "object" && obj.tokens !== null
        ? (obj.tokens as Record<string, SessionStoreToken>)
        : {},
  };
  if (typeof obj.revision === "number") data.revision = obj.revision;
  const versions = parseVersionMap(obj.versions);
  if (versions !== undefined) data.versions = versions;
  const tokenVersions = parseVersionMap(obj.tokenVersions);
  if (tokenVersions !== undefined) data.tokenVersions = tokenVersions;
  return data;
}

function readSeeds(): Record<string, SessionStoreData> {
  const out: Record<string, SessionStoreData> = {};
  try {
    const raw = windowStorage.getItem(SEED_KEY);
    if (raw === null) return out;
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) return out;
    for (const [key, item] of Object.entries(parsed)) {
      if (typeof item !== "object" || item === null) continue;
      const candidate = "data" in item ? (item as Record<string, unknown>).data : item;
      const parsedData = parseDataObject(candidate);
      if (parsedData !== null) out[key] = parsedData;
    }
  } catch {
    // Corrupt seed ignored; legacy keys still serve as fallback.
  }
  return out;
}

function putSeedIfAbsent(key: string, entry: SessionStoreData): SessionStoreData {
  const latest = readSeeds();
  if (latest[key] !== undefined) return latest[key];
  latest[key] = entry;
  try {
    windowStorage.setItem(SEED_KEY, JSON.stringify(latest));
  } catch {
    // Non-fatal: in-memory seed still covers this session.
  }
  return entry;
}

function clearSeed(key: string) {
  const latest = readSeeds();
  if (!(key in latest)) return;
  delete latest[key];
  try {
    if (Object.keys(latest).length === 0) windowStorage.removeItem(SEED_KEY);
    else windowStorage.setItem(SEED_KEY, JSON.stringify(latest));
  } catch {
    // Non-fatal.
  }
}

function readAcked(): SessionStoreData | null {
  try {
    const raw = readSessionValue(ACKED_KEY);
    if (raw === null) return null;
    return parseDataObject(JSON.parse(raw));
  } catch {
    return null;
  }
}

function projectForDiffId(
  id: string,
  mirror: SessionStoreData,
  acked: SessionStoreData,
): string {
  const fromMirrorTok = mirror.tokens[id]?.project;
  if (fromMirrorTok !== undefined) return fromMirrorTok;
  const fromAckedTok = acked.tokens[id]?.project;
  if (fromAckedTok !== undefined) return fromAckedTok;
  for (const [project, ids] of Object.entries(mirror.mine)) {
    if (ids.includes(id)) return project;
  }
  for (const [project, ids] of Object.entries(acked.mine)) {
    if (ids.includes(id)) return project;
  }
  return hooks?.projectOfId?.(id) ?? "";
}

/** Computes changes made to legacy `localStorage` between our last
    acknowledged baseline (`acked`) and this startup (`mirror`), for hosts in
    `coveredHosts`. Each emitted change targets a single conversation id. */
function diffDowngradeEdits(
  acked: SessionStoreData,
  mirror: SessionStoreData,
  presence: LegacyPresence,
  coveredHosts: Set<string>,
): { project: string; change: SessionStoreChange }[] {
  const ops: { project: string; change: SessionStoreChange }[] = [];
  const covers = (project: string) => coveredHosts.has(hostKey(hostOf(project)));

  if (presence.mine) {
    const projects = new Set([...Object.keys(acked.mine), ...Object.keys(mirror.mine)]);
    for (const project of projects) {
      if (!covers(project)) continue;
      const before = acked.mine[project] ?? [];
      const after = mirror.mine[project] ?? [];
      const beforeSet = new Set(before);
      const afterSet = new Set(after);
      for (const id of after) {
        if (!beforeSet.has(id)) ops.push({ project, change: { op: "adopt", project, id } });
      }
      for (const id of before) {
        if (!afterSet.has(id)) ops.push({ project, change: { op: "disown", project, id } });
      }
    }
  }

  if (presence.names) {
    const beforeOwn = new Set(acked.ownNames);
    const afterOwn = new Set(mirror.ownNames);
    const beforePh = new Set(acked.placeholderNames);
    const afterPh = new Set(mirror.placeholderNames);
    for (const [id, name] of Object.entries(mirror.names)) {
      const ownNow = afterOwn.has(id);
      const phNow = afterPh.has(id);
      if (
        acked.names[id] !== name ||
        beforeOwn.has(id) !== ownNow ||
        beforePh.has(id) !== phNow
      ) {
        const project = projectForDiffId(id, mirror, acked);
        if (!covers(project)) continue;
        ops.push({
          project,
          change: { op: "setName", id, name, own: ownNow, placeholder: phNow },
        });
      }
    }
  }

  if (presence.tokens) {
    for (const [id, kept] of Object.entries(mirror.tokens)) {
      if (!covers(kept.project)) continue;
      const prev = acked.tokens[id];
      if (
        prev === undefined ||
        prev.token !== kept.token ||
        prev.project !== kept.project ||
        prev.team !== kept.team
      ) {
        ops.push({
          project: kept.project,
          change: {
            op: "setToken",
            id,
            token: kept.token,
            project: kept.project,
            ...(kept.team === undefined ? {} : { team: kept.team }),
          },
        });
      }
    }
    for (const [id, prev] of Object.entries(acked.tokens)) {
      if (!(id in mirror.tokens) && covers(prev.project)) {
        ops.push({ project: prev.project, change: { op: "removeTokens", ids: [id] } });
      }
    }
  }

  return ops;
}

let hooks: SessionStoreHooks | null = null;
let fallbackSnapshot: SessionStoreData = emptySessionStore();
let handedOver = new Set<string>();
let seedCache: Record<string, SessionStoreData> = {};
let ackedBaseline: SessionStoreData | null = null;
let ackedDirty = false;
let ackedTimer: ReturnType<typeof setTimeout> | null = null;
let lastError: string | null = null;
let detachedCore = false;

const readyHosts = new Set<string | null>();
type StoreReady = (host: string | null) => void;
const readyListeners = new Set<StoreReady>();
const coreRevision = new Map<string | null, number>();
const coreRowVersions = new Map<string | null, Map<string, number>>();
const coreTokenVersions = new Map<string | null, Map<string, number>>();
const bufferedEvents = new Map<string | null, SessionStoreData>();
const streams = new Map<string | null, HostStream>();
const hostIds = new Map<string | null, Set<string>>();
let generation = 0;

function streamFor(host: string | null): HostStream {
  let stream = streams.get(host);
  if (stream === undefined) {
    stream = {
      pending: [],
      activePump: null,
      pumpAgain: false,
      connectAgain: false,
      retryTimer: null,
      retryDelayMs: RETRY_BASE_MS,
      retryTarget: host === null ? "" : `${host}/`,
      initErrorSurfaced: false,
      loaded: [],
    };
    streams.set(host, stream);
  }
  return stream;
}

function rowVersionMap(host: string | null): Map<string, number> {
  let map = coreRowVersions.get(host);
  if (map === undefined) {
    map = new Map<string, number>();
    coreRowVersions.set(host, map);
  }
  return map;
}

function tokenVersionMap(host: string | null): Map<string, number> {
  let map = coreTokenVersions.get(host);
  if (map === undefined) {
    map = new Map<string, number>();
    coreTokenVersions.set(host, map);
  }
  return map;
}

/** The newest version observed from `host` for the conversation and domain
    `change` targets. Operations are sent only once the host's store has been
    loaded, so a conversation missing from the map is at version 0 there. */
function knownVersionForChange(host: string | null, change: SessionStoreChange): number {
  const id = targetIdOf(change);
  if (id === null) return 0;
  const map = domainOf(change) === "token" ? coreTokenVersions : coreRowVersions;
  return map.get(host)?.get(id) ?? 0;
}

/** Forgets every version observed from `host`, for a store that was created
    afresh and so counts its versions from the start again. */
function forgetHostVersions(host: string | null) {
  coreRevision.delete(host);
  coreRowVersions.delete(host);
  coreTokenVersions.delete(host);
}

function incomingVersionForChange(data: SessionStoreData, change: SessionStoreChange): number {
  const id = targetIdOf(change);
  if (id === null) return 0;
  return domainOf(change) === "token"
    ? (data.tokenVersions?.[id] ?? 0)
    : (data.versions?.[id] ?? 0);
}

function enqueueStreamOp(
  host: string | null,
  target: string,
  change: SessionStoreChange,
  baseVersion: number | null,
  recovery: boolean,
): PendingOp {
  const stream = streamFor(host);
  const item: PendingOp = {
    target,
    change,
    baseVersion,
    recovery,
    surfacedError: false,
  };
  stream.pending.push(item);
  return item;
}

function clearRetryTimer(stream: HostStream) {
  if (stream.retryTimer !== null) {
    clearTimeout(stream.retryTimer);
    stream.retryTimer = null;
  }
}

function scheduleRetry(host: string | null, stream: HostStream, target: string, gen: number) {
  clearRetryTimer(stream);
  stream.retryTarget = target;
  const delay = stream.retryDelayMs;
  stream.retryDelayMs = Math.min(RETRY_MAX_MS, stream.retryDelayMs * 2);
  stream.retryTimer = setTimeout(() => {
    stream.retryTimer = null;
    if (gen !== generation) return;
    if (host !== null && (!readyHosts.has(host) || stream.pending.length === 0)) return;
    if (host === null && readyHosts.has(null) && stream.pending.length === 0) return;
    void pumpStream(host, stream.retryTarget, host === null);
  }, delay);
}

function handleLocalInitFailure(stream: HostStream, message: string, gen: number) {
  lastError = message;
  if (!stream.initErrorSurfaced) {
    stream.initErrorSurfaced = true;
    hooks?.onError?.(message, null);
  }
  scheduleRetry(null, stream, "", gen);
}

function isHandedOver(host: string | null): boolean {
  const key = hostKey(host);
  if (handedOver.has(key)) return true;
  const fresh = readHandedOver();
  if (fresh.has(key)) {
    handedOver = fresh;
    return true;
  }
  return false;
}

function flushAckedBaseline() {
  if (ackedTimer !== null) clearTimeout(ackedTimer);
  ackedTimer = null;
  if (!ackedDirty || ackedBaseline === null) return;
  // The mirror must reach storage before the baseline. A crash or failed
  // mirror write leaves an older CAS baseline, never a false removal intent.
  if (hooks?.flushMirror?.() === false) return;
  try {
    writeSessionValue(ACKED_KEY, ackedBaseline, mergeAckedDomains);
    ackedDirty = false;
  } catch {
    // Keep the checkpoint pending when storage is full or unavailable.
  }
}

function scheduleAckedBaselineWrite() {
  ackedDirty = true;
  // A fixed deadline bounds a continuous burst; later answers do not reset it.
  if (ackedTimer === null) ackedTimer = setTimeout(flushAckedBaseline, 250);
}

if (typeof window !== "undefined") {
  window.addEventListener("pagehide", flushAckedBaseline);
  window.addEventListener("beforeunload", flushAckedBaseline);
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "hidden") flushAckedBaseline();
  });
}

function recordHostAcked(
  host: string | null,
  acknowledged: SessionStoreData,
  unacked: PendingOp[],
  hostOfId?: (id: string) => string | null,
) {
  const base = ackedBaseline ?? readAcked() ?? emptySessionStore();
  const prev = hostIds.get(host) ?? new Set<string>();
  const { next } = mergeHostInto(
    base,
    host,
    forBaseline(acknowledged),
    prev,
    hostIds,
    hostOfId,
  );
  ackedBaseline = preserveUnackedBaselineKeys(base, next, unacked);
  scheduleAckedBaselineWrite();
}

export function configureSessionStore(next: SessionStoreHooks) {
  hooks = next;
}

/** The last error returned by a session store write or local init, or null
    once a later write or init succeeds. */
export function lastSessionStoreError(): string | null {
  return lastError;
}

/** Captures the legacy handover seed for any unhanded-over host and queues
    downgrade/recovery edits first in each host's ordered stream BEFORE
    anything at startup writes the mirror or baseline. */
export function seedFallback(mirror: SessionStoreData, presence: LegacyPresence) {
  handedOver = readHandedOver();
  const seeds = readSeeds();
  const prevAcked = readAcked();

  const hosts = new Set<string | null>([null]);
  for (const project of Object.keys(mirror.mine)) hosts.add(hostOf(project));
  for (const kept of Object.values(mirror.tokens)) hosts.add(hostOf(kept.project));

  for (const host of hosts) {
    // A machine kept from ssh has no core to hand anything to.
    if (host !== null && isFromSsh(host)) continue;
    const key = hostKey(host);
    if (handedOver.has(key)) continue;
    const slice = partitionForHost(mirror, host, hooks?.hostLookup?.());
    const existing = seeds[key];
    if (existing === undefined) {
      seeds[key] = putSeedIfAbsent(key, slice);
    } else {
      // A seed already saved was captured by an earlier window, so what the
      // mirror holds beyond it is that window's unsent intent: replayed as
      // recovery against the version the seed's state takes at handover.
      const seededKeys = new Set<string>();
      const extraEdits = diffDowngradeEdits(
        existing,
        slice,
        { any: true, mine: true, names: true, tokens: true },
        new Set([key]),
      );
      for (const { project, change } of extraEdits) {
        const id = targetIdOf(change);
        const domain = domainOf(change);
        const dedupKey = id === null ? null : `${domain}:${id}`;
        let base: number | null = null;
        if (dedupKey !== null && !seededKeys.has(dedupKey)) {
          seededKeys.add(dedupKey);
          base = seedVersionOf(existing, domain, id!);
        }
        const replay: SessionStoreChange =
          change.op === "setToken" ? { ...change, guarded: true } : change;
        enqueueStreamOp(host, host === null ? "" : project, replay, base, true);
      }
    }
  }
  seedCache = seeds;

  if (prevAcked !== null) {
    ackedBaseline = cloneData(prevAcked);
    if (presence.any) {
      const edits = diffDowngradeEdits(prevAcked, mirror, presence, handedOver);
      const seededKeys = new Set<string>();
      for (const { project, change } of edits) {
        const host = hostOf(project);
        if (host !== null && isFromSsh(host)) continue;
        const id = targetIdOf(change);
        const domain = domainOf(change);
        const dedupKey = id === null ? null : `${hostKey(host)}:${domain}:${id}`;
        let base: number | null = null;
        if (dedupKey !== null && !seededKeys.has(dedupKey)) {
          seededKeys.add(dedupKey);
          base =
            domain === "token"
              ? (prevAcked.tokenVersions?.[id!] ?? 0)
              : (prevAcked.versions?.[id!] ?? 0);
        }
        const replay: SessionStoreChange =
          change.op === "setToken" ? { ...change, guarded: true } : change;
        enqueueStreamOp(host, host === null ? "" : project, replay, base, true);
      }
    }
  } else {
    ackedBaseline = null;
  }

  fallbackSnapshot = cloneData(mirror);
}

/** The version a conversation's row or token has in the core once `seed` is
    handed over to an empty store: 1 where the seed holds it, else 0. A core
    that already moved past it has a newer state that a replay must not undo.
    A core that already held the id at version 1 from another client takes
    the replay too, which the rule that unsent edits may be lost allows. */
function seedVersionOf(seed: SessionStoreData, domain: ChangeDomain, id: string): number {
  if (domain === "token") return id in seed.tokens ? 1 : 0;
  const inRow =
    Object.values(seed.mine).some((ids) => ids.includes(id)) ||
    id in seed.names ||
    seed.ownNames.includes(id) ||
    seed.placeholderNames.includes(id);
  return inRow ? 1 : 0;
}

function getOrCreateSeed(host: string | null): SessionStoreData {
  const key = hostKey(host);
  const cached = seedCache[key] ?? readSeeds()[key];
  if (cached !== undefined) {
    seedCache[key] = cached;
    return cached;
  }
  const fresh = partitionForHost(fallbackSnapshot, host, hooks?.hostLookup?.());
  const saved = putSeedIfAbsent(key, fresh);
  seedCache[key] = saved;
  return saved;
}

/** Filters out stale already-sent/recovery ops superseded by a newer version
    in `incoming`, leaving unsent live user ops (`baseVersion === null`) intact.
    A live `setToken` is never stale: the core accepts it whenever no other
    token is kept, whatever its base. Nor is a live `quarantine`, which applies
    at any base. A recovery `setToken` is a replay of an
    earlier write and is stale like any other recovery op, so a newer binding
    or removal in the core stands. With `recoveryOnly`, only recovery ops are
    checked and every other op is kept. */
function unackedPendingFor(
  host: string | null,
  incoming: SessionStoreData,
  recoveryOnly = false,
): PendingOp[] {
  const stream = streams.get(host);
  if (stream === undefined || stream.pending.length === 0) return [];
  const staleRecovery = new Set<string>();
  const kept: PendingOp[] = [];
  for (const item of stream.pending) {
    const id = targetIdOf(item.change);
    const domain = domainOf(item.change);
    const key = id === null ? null : `${domain}:${id}`;
    if (item.recovery && key !== null && staleRecovery.has(key)) continue;
    if (recoveryOnly && !item.recovery) {
      kept.push(item);
      continue;
    }
    const neverStale = item.change.op === "continuation" || item.change.op === "setToken" || item.change.op === "quarantine";
    if (item.baseVersion !== null && (item.recovery || !neverStale)) {
      const currentVer = incomingVersionForChange(incoming, item.change);
      if (currentVer > item.baseVersion) {
        if (item.recovery && key !== null) staleRecovery.add(key);
        continue;
      }
    }
    kept.push(item);
  }
  return kept;
}

/** Protects any conversation whose row or token version already learned from a
    newer partial conflict entry is ahead of `incoming`. */
function guardNewerPartialVersions(
  host: string | null,
  incoming: SessionStoreData,
  current: SessionStoreData,
): SessionStoreData {
  const knownRows = coreRowVersions.get(host);
  const knownTokens = coreTokenVersions.get(host);
  let guarded = incoming;
  let copied = false;
  const ensureCopy = () => {
    if (!copied) {
      guarded = cloneData(incoming);
      copied = true;
    }
  };

  if (knownRows !== undefined) {
    for (const [id, knownVer] of knownRows) {
      const incVer = incoming.versions?.[id] ?? 0;
      if (knownVer <= incVer) continue;
      ensureCopy();
      // Preserve our newer row fields for `id` from `current`.
      for (const [project, ids] of Object.entries(guarded.mine)) {
        if (hostOf(project) !== host) continue;
        if (ids.includes(id) && !(current.mine[project] ?? []).includes(id)) {
          const filtered = ids.filter((x) => x !== id);
          if (filtered.length === 0) delete guarded.mine[project];
          else guarded.mine[project] = filtered;
        }
      }
      for (const [project, ids] of Object.entries(current.mine)) {
        if (hostOf(project) !== host || !ids.includes(id)) continue;
        const list = guarded.mine[project] ?? [];
        if (!list.includes(id)) guarded.mine[project] = [...list, id];
      }
      if (id in current.names) guarded.names[id] = current.names[id];
      else delete guarded.names[id];
      const syncFlag = (list: string[], had: boolean) =>
        had ? (list.includes(id) ? list : [...list, id]) : list.filter((x) => x !== id);
      guarded.ownNames = syncFlag(guarded.ownNames, current.ownNames.includes(id));
      guarded.placeholderNames = syncFlag(
        guarded.placeholderNames,
        current.placeholderNames.includes(id),
      );
      guarded.versions = { ...(guarded.versions ?? {}), [id]: knownVer };
    }
  }

  if (knownTokens !== undefined) {
    for (const [id, knownVer] of knownTokens) {
      const incVer = incoming.tokenVersions?.[id] ?? 0;
      if (knownVer <= incVer) continue;
      ensureCopy();
      const kept = current.tokens[id];
      if (kept !== undefined && hostOf(kept.project) === host) {
        guarded.tokens[id] =
          kept.team === undefined
            ? { token: kept.token, project: kept.project }
            : { token: kept.token, project: kept.project, team: kept.team };
      } else {
        delete guarded.tokens[id];
      }
      guarded.quarantined = (guarded.quarantined ?? []).filter((item) => item !== id);
      if ((current.quarantined ?? []).includes(id)) guarded.quarantined.push(id);
      guarded.tokenVersions = { ...(guarded.tokenVersions ?? {}), [id]: knownVer };
    }
  }

  return guarded;
}

function recordHostVersions(host: string | null, data: SessionStoreData) {
  const rows = rowVersionMap(host);
  for (const [id, ver] of Object.entries(data.versions ?? {})) {
    if (ver > (rows.get(id) ?? 0)) rows.set(id, ver);
  }
  const tokens = tokenVersionMap(host);
  for (const [id, ver] of Object.entries(data.tokenVersions ?? {})) {
    if (ver > (tokens.get(id) ?? 0)) tokens.set(id, ver);
  }
}

function adoptHost(
  host: string | null,
  effective: SessionStoreData,
  acknowledged: SessionStoreData,
  unacked: PendingOp[],
) {
  if (hooks === null) return;
  const prev = hostIds.get(host) ?? new Set<string>();
  const before = hooks.current();
  const hostOfId = hooks.hostLookup?.();
  const { next, nextHostIds } = mergeHostInto(
    before,
    host,
    effective,
    prev,
    hostIds,
    hostOfId,
  );
  recordHostAcked(host, acknowledged, unacked, hostOfId);
  hostIds.set(host, nextHostIds);
  hooks.apply(next, before);
}

const lastRunModes = new Map<string | null, SessionStoreData["runModes"]>();

/** The modes a machine tells of its own conversations. What is known here
    of whose a conversation is goes before what the machine says, so none
    can widen a session of another. */
function ownRunModes(host: string | null, incoming: SessionStoreData): SessionStoreData["runModes"] {
  const runs = Object.entries(incoming.runModes ?? {});
  if (runs.length === 0) return incoming.runModes;
  const ownerOf = hooks?.ownerLookup?.();
  const claimed = idsForHostIn(incoming, host);
  return Object.fromEntries(runs.filter(([id]) => {
    const owner = ownerOf?.(id);
    return owner === undefined ? host === null || claimed.has(id) : owner === host;
  }));
}

function acceptCoreSnapshot(host: string | null, rawIncoming: SessionStoreData): boolean {
  const incomingRev = rawIncoming.revision;
  const currentRev = coreRevision.get(host);
  if (incomingRev !== undefined && currentRev !== undefined && incomingRev < currentRev) {
    return false;
  }
  if (incomingRev !== undefined) {
    coreRevision.set(host, incomingRev);
  }
  takeStoredGoals(host, rawIncoming.goals, rawIncoming.goalChecks);
  takeStoredForks(host, rawIncoming.forks);
  takeStoredReadsOnly(host, rawIncoming.readsOnly);
  const runModes = ownRunModes(host, rawIncoming);
  takeRunModes(runModes, lastRunModes.get(host), host !== null);
  lastRunModes.set(host, runModes);
  hooks?.starts?.(host, rawIncoming);

  const baseForGuard = ackedBaseline ?? hooks?.current() ?? emptySessionStore();
  const incoming = guardNewerPartialVersions(host, rawIncoming, baseForGuard);
  recordHostVersions(host, incoming);

  // Drop stale already-sent/recovery ops when idle.
  const stream = streams.get(host);
  if (stream !== undefined && stream.activePump === null && stream.pending.length > 0) {
    stream.pending = unackedPendingFor(host, incoming);
    if (stream.pending.length === 0) {
      clearRetryTimer(stream);
      stream.retryDelayMs = RETRY_BASE_MS;
    }
  }

  const unacked = unackedPendingFor(host, incoming);
  const effective = unacked.length === 0 ? incoming : cloneData(incoming);
  for (const item of unacked) applyChangeInto(effective, item.change);
  receiveContinuations(host, continuationUnsupported.has(host) ? { ...effective, continuations: undefined } : effective);
  adoptHost(host, effective, incoming, unacked);
  return true;
}

/** Adopts the core's authoritative entry(s) on a CAS conflict, applying each
    domain (row or token) ONLY when its version is at least the newest version
    already known for that conversation — everywhere, including the baseline.
    Never shows a toast. */
function applyConflictOutcome(
  host: string | null,
  head: PendingOp,
  outcome: SessionStoreUpdateOutcome,
) {
  const entries: SessionStoreConversationEntry[] =
    outcome.entries !== undefined && outcome.entries.length > 0
      ? outcome.entries
      : outcome.entry !== undefined
        ? [outcome.entry]
        : [];
  if (entries.length === 0) return;

  // If a recovery op conflicted, drop any remaining startup recovery ops for
  // the same conversation and domain (ordinary live user ops stay and take
  // their base at send time from the newly observed version).
  const stream = streams.get(host);
  if (head.recovery && stream !== undefined) {
    const headId = targetIdOf(head.change);
    const headDomain = domainOf(head.change);
    if (headId !== null) {
      stream.pending = stream.pending.filter(
        (item) =>
          !(item.recovery && targetIdOf(item.change) === headId && domainOf(item.change) === headDomain),
      );
    }
  }

  const rows = rowVersionMap(host);
  const tokens = tokenVersionMap(host);
  const accepted: {
    entry: SessionStoreConversationEntry;
    applyRow: boolean;
    applyToken: boolean;
  }[] = [];

  for (const entry of entries) {
    const knownRow = rows.get(entry.id) ?? 0;
    const knownTok = tokens.get(entry.id) ?? 0;
    const entryTokVer = entry.tokenVersion ?? 0;
    const applyRow = entry.version >= knownRow;
    const applyToken = entryTokVer >= knownTok;
    if (!applyRow && !applyToken) continue;
    if (applyRow && entry.version > knownRow) rows.set(entry.id, entry.version);
    if (applyToken && entryTokVer > knownTok) tokens.set(entry.id, entryTokVer);
    accepted.push({ entry, applyRow, applyToken });
  }
  if (accepted.length === 0) return;

  const remaining = stream?.pending ?? [];

  const baseAcked = ackedBaseline ?? readAcked() ?? emptySessionStore();
  let nextAcked = baseAcked;
  for (const { entry, applyRow, applyToken } of accepted) {
    nextAcked = applyEntryInto(nextAcked, host, entry, applyRow, applyToken);
  }
  ackedBaseline = preserveUnackedBaselineKeys(baseAcked, nextAcked, remaining);
  scheduleAckedBaselineWrite();

  if (hooks === null) return;
  const before = hooks.current();
  let nextView = before;
  for (const { entry, applyRow, applyToken } of accepted) {
    nextView = applyEntryInto(nextView, host, entry, applyRow, applyToken);
  }
  nextView = cloneData(nextView);
  const touchedIds = new Set(accepted.map(({ entry }) => entry.id));
  for (const item of remaining) {
    const id = targetIdOf(item.change);
    if (id === null || touchedIds.has(id)) {
      applyChangeInto(nextView, item.change);
    }
  }
  hooks.apply(nextView, before);
}

function bufferEvent(host: string | null, incoming: SessionStoreData) {
  const existing = bufferedEvents.get(host);
  if (
    existing !== undefined &&
    existing.revision !== undefined &&
    incoming.revision !== undefined &&
    incoming.revision < existing.revision
  ) {
    return;
  }
  bufferedEvents.set(host, { ...cloneData(incoming), runModes: incoming.runModes, desktop: incoming.desktop, usageStarters: incoming.usageStarters, usageOwners: incoming.usageOwners });
}

function reconcileBuffered(host: string | null, primary: SessionStoreData): SessionStoreData {
  const buffered = bufferedEvents.get(host);
  bufferedEvents.delete(host);
  if (
    buffered !== undefined &&
    buffered.revision !== undefined &&
    primary.revision !== undefined &&
    buffered.revision > primary.revision
  ) {
    return buffered;
  }
  return primary;
}

/** The pending operations the next request carries, the first one leading.
    Removals of different conversations' tokens do not depend on one another,
    so those at the front that share a target and a base version go together.
    Everything else goes by itself. */
function nextBatch(host: string | null, pending: PendingOp[]): PendingOp[] {
  const head = pending[0];
  head.baseVersion ??= knownVersionForChange(host, head.change);
  if (head.change.op !== "removeTokens" || head.alone) return [head];
  const batch = [head];
  const ids = new Set(head.change.ids);
  for (const item of pending.slice(1)) {
    if (item.change.op !== "removeTokens") break;
    const fits =
      item.change.expired === head.change.expired &&
      !item.alone &&
      item.target === head.target &&
      item.change.ids.every((id) => !ids.has(id)) &&
      (item.baseVersion ?? knownVersionForChange(host, item.change)) === head.baseVersion;
    // One left behind holds its conversations: a later removal of the same
    // one never goes before it.
    for (const id of item.change.ids) ids.add(id);
    if (!fits) continue;
    item.baseVersion = head.baseVersion;
    batch.push(item);
  }
  return batch;
}

function pumpStream(
  host: string | null,
  target: string,
  allowConnect: boolean,
  beforeGet?: Promise<unknown>,
): Promise<void> {
  const stream = streamFor(host);
  clearRetryTimer(stream);

  if (stream.activePump !== null) {
    stream.pumpAgain = true;
    if (allowConnect) stream.connectAgain = true;
    return stream.activePump;
  }

  const gen = generation;
  const run = (async () => {
    let connect = allowConnect;
    let wait = beforeGet;
    do {
      stream.pumpAgain = false;
      stream.connectAgain = false;

      if (wait !== undefined) {
        await wait;
        wait = undefined;
        if (gen !== generation) return;
      }

      if (!readyHosts.has(host)) {
        if (!connect) return;
        const key = hostKey(host);
        try {
          if (!isHandedOver(host)) {
            const seed = getOrCreateSeed(host);
            const handed = await core().sessionStoreHandOver(target, seed);
            if (gen !== generation) return;
            if (handed.unreadable || !handed.stored) {
              if (host === null && handed.unreadable && !detachedCore) {
                handleLocalInitFailure(stream, "session store is unreadable", gen);
              }
              return;
            }
            handedOver = markHandedOverPersisted(key);
            clearSeed(key);
            delete seedCache[key];
            readyHosts.add(host);
            stream.initErrorSurfaced = false;
            stream.retryDelayMs = RETRY_BASE_MS;
            lastError = null;
            acceptCoreSnapshot(host, reconcileBuffered(host, handed.data));
          } else {
            const found = await core().sessionStoreGet(target);
            if (gen !== generation) return;
            if (found.unreadable) {
              if (host === null && !detachedCore) {
                handleLocalInitFailure(stream, "session store is unreadable", gen);
              }
              return;
            }
            if (!found.stored) {
              const held = partitionForHost(
                hooks?.current() ?? fallbackSnapshot,
                host,
                hooks?.hostLookup?.(),
              );
              const handed = await core().sessionStoreHandOver(target, held);
              if (gen !== generation) return;
              if (handed.unreadable || !handed.stored) {
                if (host === null && handed.unreadable && !detachedCore) {
                  handleLocalInitFailure(stream, "session store is unreadable", gen);
                }
                return;
              }
              forgetHostVersions(host);
              readyHosts.add(host);
              stream.initErrorSurfaced = false;
              stream.retryDelayMs = RETRY_BASE_MS;
              lastError = null;
              acceptCoreSnapshot(host, reconcileBuffered(host, handed.data));
            } else {
              readyHosts.add(host);
              stream.initErrorSurfaced = false;
              stream.retryDelayMs = RETRY_BASE_MS;
              lastError = null;
              acceptCoreSnapshot(host, reconcileBuffered(host, found.data));
            }
          }
        } catch (err) {
          if (gen !== generation) return;
          readyHosts.delete(host);
          if (stream.connectAgain) {
            connect = true;
            continue;
          }
          if (host === null && !detachedCore) {
            const message = err instanceof Error ? err.message : String(err);
            handleLocalInitFailure(stream, message, gen);
          }
          return;
        }
        for (const listener of readyListeners) listener(host);
      }

      // Recovery ops whose saved base the newest observed version has passed
      // are retired here, before any is sent. This covers the initial load,
      // when a snapshot only filters them from the view. A recovery that goes
      // stale between this check and its send is refused only by the core's
      // own base check; the connection's version check refuses a core of a
      // different release, not another build of the same one.
      const observed = emptySessionStore();
      observed.versions = Object.fromEntries(rowVersionMap(host));
      observed.tokenVersions = Object.fromEntries(tokenVersionMap(host));
      stream.pending = unackedPendingFor(host, observed, true);

      for (const heard of stream.loaded.splice(0)) heard();

      // Drain strictly in order, one request at a time. Each op takes its base
      // version on first send from the newest observed version and keeps it
      // unchanged across retries.
      let failed = false;
      while (stream.pending.length > 0) {
        if (gen !== generation) return;
        const head = stream.pending[0];
        const batch = nextBatch(host, stream.pending);
        const base = head.baseVersion ?? undefined;
        const change: SessionStoreChange =
          batch.length === 1
            ? head.change
            : {
                op: "removeTokens",
                ...(head.change.op === "removeTokens" && head.change.expired ? { expired: true } : {}),
                ids: batch.flatMap((item) =>
                  item.change.op === "removeTokens" ? item.change.ids : [],
                ),
              };
        try {
          const outcome = await core().sessionStoreUpdate(
            head.target,
            change,
            base,
          );
          if (gen !== generation) return;
          // One of them is out of date and none was applied.
          if (outcome.conflict && batch.length > 1) {
            for (const item of batch) item.alone = true;
            continue;
          }
          const sent = new Set(batch);
          stream.pending = stream.pending.filter((item) => !sent.has(item));
          lastError = null;
          stream.retryDelayMs = RETRY_BASE_MS;
          if (outcome.conflict) {
            applyConflictOutcome(host, head, outcome);
          } else if (outcome.data !== undefined) {
            acceptCoreSnapshot(host, outcome.data);
          }
        } catch (err) {
          if (gen !== generation) return;
          if (stream.connectAgain) {
            break;
          }
          const message = err instanceof Error ? err.message : String(err);
          if (change.op === "continuation" && /unknown (?:variant|method)|method .*not found|unsupported.*continuation/i.test(message)) {
            continuationUnsupported.add(host);
            stream.pending = stream.pending.filter((item) => item.change.op !== "continuation");
            continue;
          }
          lastError = message;
          if (host === null || readyHosts.has(host)) {
            if (!head.surfacedError) {
              head.surfacedError = true;
              hooks?.onError?.(message, host);
            }
            scheduleRetry(host, stream, head.target, gen);
          }
          failed = true;
          break;
        }
      }
      if (failed) return;

      connect = stream.connectAgain;
    } while (stream.pumpAgain && gen === generation);
  })();

  stream.activePump = run;
  void run.finally(() => {
    if (stream.activePump === run) stream.activePump = null;
    if (gen === generation && ![...streams.values()].some(s => s.activePump !== null)) flushAckedBaseline();
  });
  return run;
}

/** Settles once the store of the core owning `project` is loaded, or could
    not be. What is pending in its stream is sent as well, and not waited for. */
export function ensureSessionStore(project: string): Promise<void> {
  const host = hostOf(project);
  return loadSessionStore(host, host === null ? "" : project);
}

/** Connects a host's store and settles once it is loaded, or could not be.
    What is pending is sent afterwards, and nothing at a start waits for it. */
function loadSessionStore(
  host: string | null,
  target: string,
  beforeGet?: Promise<unknown>,
): Promise<void> {
  if (readyHosts.has(host)) {
    void pumpStream(host, target, true, beforeGet);
    return Promise.resolve();
  }
  const loaded = new Promise<void>((resolve) => streamFor(host).loaded.push(resolve));
  return Promise.race([loaded, pumpStream(host, target, true, beforeGet)]);
}

/** Re-syncs a host when it becomes reachable again if it is not yet ready or
    still has pending operations to send. */
export function ensureSessionStoreIfNeeded(project: string): Promise<void> {
  const host = hostOf(project);
  const hasPending = (streams.get(host)?.pending.length ?? 0) > 0;
  if (readyHosts.has(host) && !hasPending) {
    return Promise.resolve();
  }
  return pumpStream(host, host === null ? "" : project, true);
}

/** Marks a remote host as disconnected so backoff timers stop and the next
    reconnect reloads its store before retrying any in-memory pending stream. */
export function sessionStoreDisconnected(host: string) {
  continuationUnsupported.delete(host);
  readyHosts.delete(host);
  coreRevision.delete(host);
  const stream = streams.get(host);
  if (stream !== undefined) {
    clearRetryTimer(stream);
    stream.retryDelayMs = RETRY_BASE_MS;
  }
}

/** Subscribes to session store updates from the core and loads/hands over the
    local machine's store. Each machine reports readiness after its first
    snapshot has supplied the window with its session bindings. */
export async function followSessionStore(onReady?: StoreReady): Promise<() => void> {
  const gen = generation;
  if (onReady) {
    readyListeners.add(onReady);
    for (const host of readyHosts) onReady(host);
  }
  let stop = () => {};
  const subscribed = Promise.resolve()
    .then(() =>
      core().onSessionStoreChanged((event: SessionStoreChanged) => {
        if (gen !== generation) return;
        const host = event.host ?? null;
        if (!isHandedOver(host)) {
          bufferEvent(host, event.data);
          return;
        }
        acceptCoreSnapshot(host, event.data);
      }),
    )
    .then(
      (unlisten) => {
        if (gen === generation) detachedCore = false;
        stop = unlisten;
      },
      () => {
        // Detached core: stay on localStorage fallback.
        if (gen === generation) detachedCore = true;
      },
    );
  await loadSessionStore(null, "", subscribed);
  return () => {
    if (onReady) readyListeners.delete(onReady);
    stop();
  };
}

/** Appends one mutation to its destination host's strictly ordered list; its
    base version is captured on first send from the newest observed version.
    For the local host, retries a failed initialization immediately; for remote
    hosts, waits until connected. */
export function sendSessionStoreChange(
  project: string,
  change: SessionStoreChange,
): Promise<void> {
  const host = hostOf(project);
  if (change.op === "continuation" && continuationUnsupported.has(host)) return Promise.resolve();
  if (host !== null && isFromSsh(host)) return Promise.resolve();
  const target = host === null ? "" : project;
  enqueueStreamOp(host, target, change, null, false);
  if (!readyHosts.has(host)) {
    const stream = streamFor(host);
    if (host === null && !detachedCore) {
      return pumpStream(null, "", true);
    }
    if (stream.activePump !== null) {
      stream.pumpAgain = true;
      return stream.activePump;
    }
    return Promise.resolve();
  }
  return pumpStream(host, target, false);
}

/** Waits for all in-flight session store requests and flushes coalesced
    mirror/baseline writes. */
export async function flushSessionStore(): Promise<void> {
  while (true) {
    const active = [...streams.values()]
      .map((stream) => stream.activePump)
      .filter((pump): pump is Promise<void> => pump !== null);
    if (active.length === 0) break;
    await Promise.all(active);
  }
  hooks?.flushMirror?.();
  flushAckedBaseline();
}

/** Test seam: resets in-memory state (leaving `localStorage` intact so tests
    can simulate restarts). */
export function resetSessionStore() {
  generation += 1;
  for (const stream of streams.values()) clearRetryTimer(stream);
  continuationUnsupported.clear();
  fallbackSnapshot = emptySessionStore();
  handedOver = new Set<string>();
  seedCache = {};
  ackedBaseline = null;
  ackedDirty = false;
  if (ackedTimer !== null) clearTimeout(ackedTimer);
  ackedTimer = null;
  resetSessionValues();
  lastError = null;
  detachedCore = false;
  readyHosts.clear();
  readyListeners.clear();
  coreRevision.clear();
  lastRunModes.clear();
  coreRowVersions.clear();
  coreTokenVersions.clear();
  bufferedEvents.clear();
  streams.clear();
  hostIds.clear();
}

onContinuationWrite((project, change) => { void sendSessionStoreChange(project, change); });
