import { withLoginCore } from "../fakeLogins";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  SessionStoreChange,
  SessionStoreChanged,
  SessionStoreConversationEntry,
  SessionStoreData,
  SessionStoreUpdateOutcome,
  StoredSessionStore,
} from "$lib/core";
import { hostOf } from "$lib/remote.svelte";

interface MockStored extends SessionStoreData {
  revision: number;
  versions: Record<string, number>;
  tokenVersions?: Record<string, number>;
  tombstones: Record<string, Record<string, number>>;
}

const empty = (): MockStored => ({
  version: 1,
  revision: 0,
  mine: {},
  names: {},
  ownNames: [],
  placeholderNames: [],
  tokens: {},
  versions: {},
  tombstones: {},
});

const state = {
  byHost: new Map<string | null, MockStored>(),
  hostAlias: new Map<string, string | null>(),
  unreadable: new Set<string | null>(),
  unreachable: new Set<string | null>(),
  noCore: false,
  handOverFails: false,
  handOverFailAfterCommit: false,
  updateFails: false,
  updateFailAfterCommit: false,
  /** A core that ignores `guarded`, as one built before it was checked. */
  ignoresGuarded: false,
  handOvers: [] as { project: string; held: SessionStoreData }[],
  handOverAttempts: 0,
  updates: [] as {
    project: string;
    change: SessionStoreChange;
    baseVersion?: number;
    conflict: boolean;
  }[],
  inFlightUpdates: 0,
  maxConcurrentUpdates: 0,
  changedListeners: new Set<(event: SessionStoreChanged) => void>(),
  holdGet: false,
  releaseGet: null as (() => void) | null,
  holdHandOver: false,
  releaseHandOver: null as (() => void) | null,
  holdUpdate: false,
  releaseUpdate: null as (() => void) | null,
  rejectUpdate: null as ((err: Error) => void) | null,
  holdUpdateReply: false,
  releaseUpdateReply: null as (() => void) | null,
  /** Called with each update just before it is applied, to let a test act in between. */
  beforeUpdate: null as ((change: SessionStoreChange, baseVersion?: number) => void) | null,
};

function backingHost(host: string | null): string | null {
  if (host !== null && state.hostAlias.has(host)) return state.hostAlias.get(host)!;
  return host;
}

function stripHostPrefix(host: string | null, path: string): string {
  if (host === null) return path;
  const prefix = `${host}`;
  return path.startsWith(prefix) ? path.slice(prefix.length) : path;
}

function addHostPrefix(host: string | null, path: string): string {
  if (host === null) return path;
  return path.startsWith("chord://") ? path : `${host}${path}`;
}

function toRawData(host: string | null, data: SessionStoreData): SessionStoreData {
  if (host === null) return structuredClone(data);
  const mine: Record<string, string[]> = {};
  for (const [p, ids] of Object.entries(data.mine)) {
    mine[stripHostPrefix(host, p)] = [...ids];
  }
  const tokens: SessionStoreData["tokens"] = {};
  for (const [id, kept] of Object.entries(data.tokens)) {
    tokens[id] = { ...kept, project: stripHostPrefix(host, kept.project) };
  }
  return { ...structuredClone(data), mine, tokens };
}

function fromRawData(host: string | null, stored: MockStored): SessionStoreData {
  const copy = structuredClone(stored);
  if (host === null) return copy;
  const mine: Record<string, string[]> = {};
  for (const [p, ids] of Object.entries(copy.mine)) {
    mine[addHostPrefix(host, p)] = [...ids];
  }
  const tombstones: Record<string, Record<string, number>> = {};
  for (const [p, map] of Object.entries(copy.tombstones)) {
    tombstones[addHostPrefix(host, p)] = { ...map };
  }
  const tokens: SessionStoreData["tokens"] = {};
  for (const [id, kept] of Object.entries(copy.tokens)) {
    tokens[id] = { ...kept, project: addHostPrefix(host, kept.project) };
  }
  return { ...copy, mine, tombstones, tokens };
}

function toRawChange(host: string | null, change: SessionStoreChange): SessionStoreChange {
  if (host === null) return structuredClone(change);
  if (change.op === "adopt" || change.op === "disown" || change.op === "setToken" || change.op === "rebind") {
    return { ...change, project: stripHostPrefix(host, change.project) };
  }
  return structuredClone(change);
}

function targetIds(change: SessionStoreChange): string[] {
  return change.op === "removeTokens" ? change.ids : [change.id];
}

function entryOf(
  host: string | null,
  stored: MockStored,
  id: string,
): SessionStoreConversationEntry {
  const projects = Object.entries(stored.mine)
    .filter(([, ids]) => ids.includes(id))
    .map(([p]) => addHostPrefix(host, p));
  const tombstonedIn = Object.entries(stored.tombstones)
    .filter(([, ids]) => id in ids)
    .map(([p]) => addHostPrefix(host, p));
  const tok = stored.tokens[id];
  return {
    id,
    version: stored.versions[id] ?? 0,
    tokenVersion: stored.tokenVersions?.[id] ?? 0,
    quarantined: (stored.quarantined ?? []).includes(id),
    projects,
    tombstonedIn,
    ...(id in stored.names ? { name: stored.names[id] } : {}),
    own: stored.ownNames.includes(id),
    placeholder: stored.placeholderNames.includes(id),
    ...(tok === undefined ? {} : { token: { ...tok, project: addHostPrefix(host, tok.project) } }),
  };
}

function emitChanged(host: string | null, data: SessionStoreData) {
  const payload: SessionStoreChanged =
    host === null
      ? { data: structuredClone(data) }
      : { host, data: structuredClone(data) };
  for (const listener of state.changedListeners) listener(payload);
}

function applyOnHost(
  host: string | null,
  project: string,
  change: SessionStoreChange,
  baseVersion?: number,
): SessionStoreUpdateOutcome {
  const target = backingHost(host);
  const current = state.byHost.get(target);
  if (current === undefined) throw new Error("session store not initialized; hand over first");

  const targets = targetIds(change);
  const tokenVersionOf = (id: string) => current.tokenVersions?.[id] ?? 0;
  const staleToken =
    change.op === "setToken" &&
    baseVersion !== undefined &&
    tokenVersionOf(change.id) !== baseVersion;
  const conflicted =
    change.op === "setToken"
      ? (current.quarantined ?? []).includes(change.id) ||
        (current.tokens[change.id] !== undefined &&
          current.tokens[change.id].token !== change.token) ||
        (change.guarded === true && !state.ignoresGuarded && staleToken)
      : change.op === "quarantine" || change.op === "continuation" ? false
      : change.op === "rebind"
        ? !(current.quarantined ?? []).includes(change.id) ||
          baseVersion !== tokenVersionOf(change.id)
      : baseVersion !== undefined &&
        targets.some(
          (id) =>
            id !== "" &&
            (change.op === "removeTokens" ? tokenVersionOf(id) : (current.versions[id] ?? 0)) !==
              baseVersion,
        );
  if (conflicted) {
    state.updates.push({ project, change, baseVersion, conflict: true });
    const entries = targets.filter((id) => id !== "").map((id) => entryOf(host, current, id));
    return {
      conflict: true,
      revision: current.revision,
      entry: entries[0],
      ...(entries.length > 1 ? { entries } : {}),
    };
  }

  state.updates.push({ project, change, baseVersion, conflict: false });
  if (change.op === "setToken" && staleToken && current.tokens[change.id] !== undefined) {
    return { conflict: false, revision: current.revision, data: fromRawData(host, current) };
  }
  const rawChange = toRawChange(host, change);
  const next: MockStored = {
    ...structuredClone(current),
    versions: { ...current.versions },
    tokenVersions: { ...(current.tokenVersions ?? {}) },
    tombstones: Object.fromEntries(
      Object.entries(current.tombstones).map(([p, map]) => [p, { ...map }]),
    ),
  };
  const tokenVersions = next.tokenVersions!;

  let changed = false;
  if (rawChange.op === "continuation") {
    const entries = next.continuations ??= {};
    for (const [id, entry] of Object.entries({ ...rawChange.also, [rawChange.id]: { from: rawChange.from, back: rawChange.back, took: rawChange.took } })) {
      if (rawChange.legacy && entries[id] !== undefined) continue;
      if (JSON.stringify(entries[id]) !== JSON.stringify(entry)) {
        entries[id] = entry;
        changed = true;
      }
    }
  } else if (rawChange.op === "adopt") {
    let removedTomb = false;
    if (next.tombstones[rawChange.project]?.[rawChange.id] !== undefined) {
      delete next.tombstones[rawChange.project][rawChange.id];
      if (Object.keys(next.tombstones[rawChange.project]).length === 0) {
        delete next.tombstones[rawChange.project];
      }
      removedTomb = true;
    }
    const list = next.mine[rawChange.project] ?? [];
    const added = !list.includes(rawChange.id);
    if (added) next.mine[rawChange.project] = [...list, rawChange.id];
    if (added || removedTomb) {
      next.versions[rawChange.id] = (next.versions[rawChange.id] ?? 0) + 1;
      changed = true;
    }
  } else if (rawChange.op === "disown") {
    const lifted = (next.quarantined ?? []).filter((id) => id !== rawChange.id);
    if (next.tokens[rawChange.id] === undefined && lifted.length !== (next.quarantined ?? []).length) {
      next.quarantined = lifted;
      tokenVersions[rawChange.id] = (tokenVersions[rawChange.id] ?? 0) + 1;
      changed = true;
    }
    const list = next.mine[rawChange.project] ?? [];
    const filtered = list.filter((id) => id !== rawChange.id);
    const tombstoned = next.tombstones[rawChange.project]?.[rawChange.id] !== undefined;
    if (filtered.length !== list.length || !tombstoned) {
      if (filtered.length === 0) delete next.mine[rawChange.project];
      else next.mine[rawChange.project] = filtered;
      const ver = (next.versions[rawChange.id] ?? 0) + 1;
      next.versions[rawChange.id] = ver;
      next.tombstones[rawChange.project] = {
        ...(next.tombstones[rawChange.project] ?? {}),
        [rawChange.id]: ver,
      };
      changed = true;
    }
  } else {
    const beforeJson = JSON.stringify({
      mine: next.mine,
      names: next.names,
      ownNames: next.ownNames,
      placeholderNames: next.placeholderNames,
      tokens: next.tokens,
      quarantined: next.quarantined,
    });
    const applied = applySessionStoreChange(next, rawChange);
    const afterJson = JSON.stringify({
      mine: applied.mine,
      names: applied.names,
      ownNames: applied.ownNames,
      placeholderNames: applied.placeholderNames,
      tokens: applied.tokens,
      quarantined: applied.quarantined,
    });
    if (beforeJson !== afterJson) {
      next.mine = applied.mine;
      next.names = applied.names;
      next.ownNames = applied.ownNames;
      next.placeholderNames = applied.placeholderNames;
      next.tokens = applied.tokens;
      next.quarantined = applied.quarantined;
      const versions =
        ["setToken", "removeTokens", "quarantine", "rebind"].includes(rawChange.op) ? tokenVersions : next.versions;
      for (const id of targets) {
        if (id !== "") versions[id] = (versions[id] ?? 0) + 1;
      }
      changed = true;
    }
  }

  if (changed) {
    next.revision += 1;
    state.byHost.set(target, next);
  }
  return { conflict: false, revision: next.revision, data: fromRawData(host, next) };
}

vi.mock("$lib/core", () => ({
  isHeld: () => false,
  core: () => withLoginCore({
    async sessionStoreGet(project: string): Promise<StoredSessionStore> {
      if (state.noCore) throw new Error("no core");
      const host = project === "" ? null : hostOf(project);
      if (state.unreachable.has(host)) throw new Error(`unreachable: ${host}`);
      const answer = (): StoredSessionStore => {
        const target = backingHost(host);
        if (state.unreadable.has(target)) {
          return { stored: true, unreadable: true, data: fromRawData(host, empty()) };
        }
        const found = state.byHost.get(target);
        if (found === undefined) return { stored: false, data: fromRawData(host, empty()) };
        return { stored: true, data: fromRawData(host, found) };
      };
      if (!state.holdGet) return answer();
      state.holdGet = false;
      return new Promise((resolve) => {
        state.releaseGet = () => resolve(answer());
      });
    },
    async sessionStoreHandOver(
      project: string,
      held: SessionStoreData,
    ): Promise<StoredSessionStore> {
      if (state.noCore) throw new Error("no core");
      state.handOverAttempts += 1;
      const host = project === "" ? null : hostOf(project);
      if (state.unreachable.has(host)) throw new Error(`unreachable: ${host}`);
      if (state.handOverFails) throw new Error("disk full");
      const run = (): StoredSessionStore => {
        state.handOvers.push({ project, held: structuredClone(held) });
        const target = backingHost(host);
        if (state.unreadable.has(target)) {
          return { stored: true, unreadable: true, data: fromRawData(host, empty()) };
        }
        const rawHeld = toRawData(host, held);
        const existing = state.byHost.get(target);
        let saved: MockStored;
        if (existing === undefined) {
          const versions: Record<string, number> = {};
          for (const ids of Object.values(rawHeld.mine)) for (const id of ids) versions[id] = 1;
          for (const id of Object.keys(rawHeld.names)) versions[id] = 1;
          for (const id of rawHeld.ownNames) versions[id] = 1;
          for (const id of rawHeld.placeholderNames) versions[id] = 1;
          const tokenVersions: Record<string, number> = {};
          for (const id of Object.keys(rawHeld.tokens)) tokenVersions[id] = 1;
          saved = { ...rawHeld, revision: 1, versions, tokenVersions, tombstones: {} };
          state.byHost.set(target, saved);
        } else {
          const merged = mergeHandOver(existing, rawHeld);
          const changed = JSON.stringify(merged) !== JSON.stringify(existing);
          saved = {
            ...merged,
            revision: changed ? existing.revision + 1 : existing.revision,
            versions: { ...(merged.versions ?? {}) },
            tokenVersions: { ...(merged.tokenVersions ?? {}) },
            tombstones: Object.fromEntries(
              Object.entries(existing.tombstones).map(([p, m]) => [p, { ...m }]),
            ),
          };
          if (changed) state.byHost.set(target, saved);
        }
        if (state.handOverFailAfterCommit) {
          state.handOverFailAfterCommit = false;
          throw new Error("reply lost after handover commit");
        }
        return { stored: true, data: fromRawData(host, saved) };
      };
      if (!state.holdHandOver) return run();
      state.holdHandOver = false;
      return new Promise((resolve, reject) => {
        state.releaseHandOver = () => {
          try {
            resolve(run());
          } catch (e) {
            reject(e);
          }
        };
      });
    },
    async sessionStoreUpdate(
      project: string,
      change: SessionStoreChange,
      baseVersion?: number,
    ): Promise<SessionStoreUpdateOutcome> {
      if (state.noCore) throw new Error("no core");
      const host = project === "" ? null : hostOf(project);
      if (state.unreachable.has(host)) throw new Error(`${host ?? "local"} is not connected`);
      state.beforeUpdate?.(change, baseVersion);
      if (state.updateFails) throw new Error("disk full");
      if (state.unreadable.has(backingHost(host))) throw new Error("unreadable");
      state.inFlightUpdates += 1;
      if (state.inFlightUpdates > state.maxConcurrentUpdates) {
        state.maxConcurrentUpdates = state.inFlightUpdates;
      }
      const finish = () => {
        state.inFlightUpdates -= 1;
      };
      if (state.holdUpdateReply) {
        state.holdUpdateReply = false;
        const computed = applyOnHost(host, project, change, baseVersion);
        return new Promise((resolve) => {
          state.releaseUpdateReply = () => {
            finish();
            resolve(computed);
          };
        });
      }
      if (!state.holdUpdate) {
        try {
          const outcome = applyOnHost(host, project, change, baseVersion);
          if (state.updateFailAfterCommit) {
            state.updateFailAfterCommit = false;
            throw new Error("reply lost after commit");
          }
          return outcome;
        } finally {
          finish();
        }
      }
      state.holdUpdate = false;
      return new Promise((resolve, reject) => {
        state.releaseUpdate = () => {
          try {
            const outcome = applyOnHost(host, project, change, baseVersion);
            finish();
            resolve(outcome);
          } catch (e) {
            finish();
            reject(e);
          }
        };
        state.rejectUpdate = (err: Error) => {
          finish();
          reject(err);
        };
      });
    },
    async onSessionStoreChanged(handler: (event: SessionStoreChanged) => void) {
      if (state.noCore) throw new Error("no core");
      state.changedListeners.add(handler);
      return () => {
        state.changedListeners.delete(handler);
      };
    },
  }),
}));

import { flash, resetFlash } from "$lib/flash.svelte";
import {
  applySessionStoreChange,
  ensureSessionStoreIfNeeded,
  lastSessionStoreError,
  mergeHandOver,
  sendSessionStoreChange,
} from "$lib/sessionStore";
import { resetGoingOn, lineageOf } from "$lib/goingOn.svelte";
import { nameKeptBy, resetSenders, senderOf, sentBy } from "$lib/senders.svelte";
import {
  adopt,
  conversationOfToken,
  create,
  disown,
  ensureSessionStore,
  flushSessionStore,
  followSessionStore,
  keepToken,
  loadRemembered,
  named,
  namedForNow,
  renamed,
  reset,
  sessionStoreDisconnected,
  sessions,
} from "$lib/sessions.svelte";

const LOCAL = "/repo/local";
const REMOTE = "chord://lab/srv/api";
const REMOTE_ALIAS = "chord://user-lab/srv/api";

beforeEach(() => {
  localStorage.clear();
  resetGoingOn();
  resetSenders();
  resetFlash();
  reset();
  state.byHost.clear();
  state.hostAlias.clear();
  state.unreadable.clear();
  state.unreachable.clear();
  state.noCore = false;
  state.handOverFails = false;
  state.handOverFailAfterCommit = false;
  state.updateFails = false;
  state.updateFailAfterCommit = false;
  state.ignoresGuarded = false;
  state.handOvers = [];
  state.handOverAttempts = 0;
  state.updates = [];
  state.inFlightUpdates = 0;
  state.maxConcurrentUpdates = 0;
  state.changedListeners.clear();
  state.holdGet = false;
  state.releaseGet = null;
  state.holdHandOver = false;
  state.releaseHandOver = null;
  state.holdUpdate = false;
  state.releaseUpdate = null;
  state.rejectUpdate = null;
  state.holdUpdateReply = false;
  state.releaseUpdateReply = null;
  state.beforeUpdate = null;
});

afterEach(() => {
  vi.useRealTimers();
});

describe("core-backed session store", () => {
  it("takes a phone choice over the older window mode and narrows an unordered choice", async () => {
    const { keepMode, modeOf, resetModes } = await import("$lib/sessionModes");
    resetModes();
    localStorage.setItem("chord.sessionStoreHandedOver", '["local"]');
    keepMode("older", "plan", true);
    keepMode("unknown", "bypassPermissions", true);
    const data = { ...empty(), revision: 1, mine: { [LOCAL]: ["older", "unknown"] }, runModes: {
      older: { harness: "claude-code", mode: "acceptEdits", window: "plan", most: null },
      unknown: { harness: "claude-code", mode: "plan", window: null, most: null },
    } };
    state.byHost.set(null, data);
    loadRemembered();
    const stop = await followSessionStore();
    try {
      await flushSessionStore();
      expect(modeOf("older")).toBe("acceptEdits");
      expect(modeOf("unknown")).toBe("plan");
      keepMode("older", "plan", true);
      emitChanged(null, { ...data, revision: 2 });
      expect(modeOf("older")).toBe("plan");
    } finally {
      stop();
      resetModes();
    }
  });

  it("takes modes from another machine only for its own conversations", async () => {
    const { keepMode, modeOf, resetModes } = await import("$lib/sessionModes");
    const { keepRun, resetModels } = await import("$lib/sessionModels");
    resetModes();
    localStorage.setItem("chord.sessionStoreHandedOver", JSON.stringify(["local", "ssh:chord://lab"]));
    keepMode("mine", "plan", true);
    keepMode("claimed", "plan", true);
    for (const id of ["narrowed", "unlisted", "misnamed", "unseen"]) keepMode(id, "bypassPermissions", true);
    keepMode("off-scale", "someMode", true);
    for (const id of ["claimed", "narrowed", "unlisted", "misnamed", "off-scale"]) keepRun(id, "claude-code", "opus", null, REMOTE);
    const here = { ...empty(), revision: 1, mine: { [LOCAL]: ["mine"] } };
    state.byHost.set(null, here);
    loadRemembered();
    const stop = await followSessionStore();
    try {
      await flushSessionStore();
      const run = { harness: "claude-code" as const, mode: "bypassPermissions", window: "plan", most: null };
      state.byHost.set("chord://lab", { ...empty(), revision: 1, mine: { "/srv/api": ["theirs", "mine", "claimed", "narrowed", "unlisted", "misnamed", "unseen", "off-scale"] },
        runModes: { mine: run, unheard: run, theirs: run, claimed: run, narrowed: { ...run, mode: "plan" },
          unlisted: { ...run, mode: "madeUp", window: "bypassPermissions" }, misnamed: { ...run, harness: "codex", mode: "read-only" },
          unseen: { ...run, mode: "plan" }, "off-scale": { ...run, window: "someMode" } } });
      await ensureSessionStore(REMOTE);
      await flushSessionStore();
      expect(modeOf("mine")).toBe("plan");
      expect(modeOf("unheard")).toBeNull();
      expect(modeOf("theirs")).toBe("bypassPermissions");
      // It may only narrow what is kept here already.
      expect(modeOf("claimed")).toBe("plan");
      expect(modeOf("narrowed")).toBe("plan");
      for (const id of ["unlisted", "misnamed"]) expect(modeOf(id)).toBe("bypassPermissions");
      // A run on its default model leaves no record of its harness.
      expect(modeOf("unseen")).toBe("plan");
      expect(modeOf("off-scale")).toBe("someMode");
    } finally {
      stop();
      resetModes();
      resetModels();
    }
  });

  // What a store says of thousands of conversations is matched to their
  // projects by reading each past session a fixed number of times, however
  // many conversations it names.
  it("reads each past session a fixed number of times for one change of the store", async () => {
    let reads = 0;
    class Past {
      modified = 100;
      size = 1;
      agent = "claude-code" as const;
      account = null;
      title = null;
      constructor(readonly name: string) {}
      get id() {
        reads++;
        return this.name;
      }
    }
    async function readsOf(count: number) {
      reset();
      const ids = Array.from({ length: count }, (_, n) => `past-${n}`);
      const data = { ...empty(), revision: 1, names: Object.fromEntries(ids.map((id) => [id, `Work ${id}`])) };
      state.byHost.set(null, data);
      loadRemembered();
      const stop = await followSessionStore();
      await flushSessionStore();
      sessions.history[LOCAL] = ids.map((id) => new Past(id));
      reads = 0;
      emitChanged(null, { ...data, revision: 2, names: { ...data.names, "past-0": "Renamed" } });
      await flushSessionStore();
      expect(sessions.names["past-0"]).toBe("Renamed");
      stop();
      return reads / count;
    }
    const few = await readsOf(50);
    expect(few).toBeGreaterThan(0);
    expect(await readsOf(400)).toBeLessThanOrEqual(few + 1);
  });

  it("batches history expiry separately from other token removals", async () => {
    state.byHost.set(null, empty());
    loadRemembered();
    const stop = await followSessionStore();
    state.holdUpdate = true;
    void sendSessionStoreChange(LOCAL, { op: "adopt", project: LOCAL, id: "busy" });
    await vi.waitFor(() => expect(state.releaseUpdate).not.toBeNull());
    for (const id of ["gone", "workflow", "deleted"]) {
      void sendSessionStoreChange(LOCAL, { op: "removeTokens", ids: [id], expired: id !== "workflow" });
    }
    state.releaseUpdate!();
    await flushSessionStore();
    expect(state.updates.map(u => u.change).filter(c => c.op === "removeTokens")).toEqual([
      { op: "removeTokens", ids: ["gone", "deleted"], expired: true },
      { op: "removeTokens", ids: ["workflow"], expired: false },
    ]);
    stop();
  });

  it("keeps continuation changes through the queue and restores them without a legacy window record", async () => {
    state.byHost.set(null, { ...empty(), mine: { [LOCAL]: ["old", "new"] }, continuations: {} });
    loadRemembered();
    const stop = await followSessionStore();
    await sendSessionStoreChange(LOCAL, { op: "continuation", id: "new", from: "old", back: null, took: "old" });
    await flushSessionStore();
    expect(state.byHost.get(null)?.continuations?.new.from).toBe("old");
    expect(lineageOf("new")).toEqual(["old", "new"]);
    stop();
    reset();
    localStorage.removeItem("chord.wentOn");
    loadRemembered();
    const again = await followSessionStore();
    expect(lineageOf("new")).toEqual(["old", "new"]);
    again();
  });

  it("falls back when an older daemon preserves lineage fields but rejects their op", async () => {
    loadRemembered();
    const stop = await followSessionStore();
    let attempts = 0;
    state.beforeUpdate = (change) => {
      if (change.op === "continuation") { attempts++; throw new Error("unknown variant `continuation`, expected `adopt`"); }
    };
    const change = { op: "continuation", id: "new", from: "old", back: null, took: null } as const;
    await sendSessionStoreChange(LOCAL, change);
    await sendSessionStoreChange(LOCAL, change);
    await sendSessionStoreChange(LOCAL, { op: "adopt", project: LOCAL, id: "unrelated" });
    await flushSessionStore();
    expect(attempts).toBe(1);
    expect(lastSessionStoreError()).toBeNull();
    expect(state.byHost.get(null)?.mine[LOCAL]).toContain("unrelated");
    stop();
  });

  it("R4-M1: lost reply then newer writer then retry conflicts silently, and handover retry after archive never resurrects", async () => {
    // Part 1: Handover commits on core, reply lost, another writer archives s1, restart retries handover.
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s1"] }));
    state.handOverFailAfterCommit = true;
    loadRemembered();
    const stop1 = await followSessionStore();
    await flushSessionStore();
    stop1();

    expect(state.byHost.get(null)?.mine[LOCAL]).toEqual(["s1"]);
    expect(localStorage.getItem("chord.sessionStoreHandedOver")).toBeNull();

    // Another writer archives s1 (version 1 -> 2, tombstone recorded).
    applyOnHost(null, "", { op: "disown", project: LOCAL, id: "s1" }, 1);
    expect(state.byHost.get(null)?.mine[LOCAL]).toBeUndefined();
    expect(state.byHost.get(null)?.tombstones[LOCAL]?.["s1"]).toBe(2);

    // Restart and retry handover without any receipt: tombstoned s1 stays archived.
    reset();
    loadRemembered();
    const stop2 = await followSessionStore();
    await flushSessionStore();
    expect(state.byHost.get(null)?.mine[LOCAL]).toBeUndefined();

    // Part 2: Remote update commits (v1 -> v2), reply lost, writer B updates (v2 -> v3),
    // live window retries its stale v1 op -> core conflicts, window adopts B silently (no toast).
    state.byHost.set("chord://lab", {
      version: 1,
      revision: 1,
      mine: { "/srv/api": ["r1"] },
      names: { r1: "Original" },
      ownNames: [],
      placeholderNames: [],
      tokens: {},
      versions: { r1: 1 },
      tombstones: {},
    });
    localStorage.setItem("chord.sessionStoreHandedOver", JSON.stringify(["local", "ssh:chord://lab"]));
    await ensureSessionStore(REMOTE);
    await flushSessionStore();

    state.updateFailAfterCommit = true;
    await sendSessionStoreChange(REMOTE, {
      op: "setName",
      id: "r1",
      name: "From A",
      own: true,
    });
    expect(state.byHost.get("chord://lab")?.names["r1"]).toBe("From A");
    expect(state.byHost.get("chord://lab")?.versions["r1"]).toBe(2);

    // Writer B overwrites r1 on lab (v2 -> v3).
    applyOnHost("chord://lab", REMOTE, { op: "setName", id: "r1", name: "From B", own: true }, 2);
    expect(state.byHost.get("chord://lab")?.versions["r1"]).toBe(3);

    // Clear previous network-error toast and trigger retry via reconnect:
    // retry carries baseVersion 1, conflicts against 3, adopts "From B" with NO toast.
    resetFlash();
    sessionStoreDisconnected("chord://lab");
    await ensureSessionStore(REMOTE);
    await flushSessionStore();

    expect(state.byHost.get("chord://lab")?.names["r1"]).toBe("From B");
    expect(sessions.names["r1"]).toBe("From B");
    expect(flash.text).toBeNull();
    stop2();
  });

  it("R4-M2: committed remote edit with lost reply then reload and newer writer conflicts on recovery without reverting", async () => {
    state.byHost.set("chord://lab", {
      version: 1,
      revision: 1,
      mine: { "/srv/api": ["r1"] },
      names: { r1: "Original" },
      ownNames: [],
      placeholderNames: [],
      tokens: {},
      versions: { r1: 1 },
      tombstones: {},
    });
    localStorage.setItem("chord.sessionStoreHandedOver", JSON.stringify(["local", "ssh:chord://lab"]));

    loadRemembered();
    await ensureSessionStore(REMOTE);
    await flushSessionStore();

    // Window 1 renames r1 to "From A" (baseVersion 1); core commits (v2), reply is lost.
    const row = create(REMOTE, "r1", "claude-code", null, null, null, null, null, "integrated");
    await flushSessionStore();
    const verBeforeRename = state.byHost.get("chord://lab")!.versions["r1"];
    state.updateFailAfterCommit = true;
    renamed(row.key, "From A");
    await flushSessionStore();
    expect(state.byHost.get("chord://lab")?.names["r1"]).toBe("From A");
    expect(state.byHost.get("chord://lab")?.versions["r1"]).toBe(verBeforeRename + 1);

    // Window 1 closes. Writer B commits "From B" (bumping version again).
    reset();
    applyOnHost(
      "chord://lab",
      REMOTE,
      { op: "setName", id: "r1", name: "From B", own: true },
      verBeforeRename + 1,
    );
    expect(state.byHost.get("chord://lab")?.names["r1"]).toBe("From B");

    // Window 2 reloads: recovery op is based on baseline version, conflicts against B, drops silently.
    resetFlash();
    loadRemembered();
    await ensureSessionStore(REMOTE);
    await flushSessionStore();

    expect(state.byHost.get("chord://lab")?.names["r1"]).toBe("From B");
    expect(sessions.names["r1"]).toBe("From B");
    expect(flash.text).toBeNull();
  });

  it("R4-M3: baseline guard protects only the pending conversation so unrelated acknowledged rows are never resurrected after archive and restart", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s"] }));
    loadRemembered();
    const stop1 = await followSessionStore();
    await flushSessionStore();

    // Window has a failed/unacked adopt("pending").
    state.updateFails = true;
    adopt(LOCAL, "pending");
    await flushSessionStore();
    expect(state.byHost.get(null)?.mine[LOCAL]).toEqual(["s"]);

    // Another window adopts "learned" and emits its event.
    const learnedEvent = applyOnHost(null, "", { op: "adopt", project: LOCAL, id: "learned" }, 0);
    emitChanged(null, learnedEvent.data!);
    await flushSessionStore();

    // Visible & mirror have ["s", "learned", "pending"]; baseline MUST include "learned" (and NOT "pending").
    expect(sessions.mine[LOCAL]).toEqual(["s", "learned", "pending"]);
    const acked = JSON.parse(localStorage.getItem("chord.sessionStoreAcked")!);
    expect(acked.mine[LOCAL]).toEqual(["s", "learned"]);
    expect(acked.versions["learned"]).toBe(1);
    stop1();

    // First window closes; another writer archives "learned" (v1 -> v2, tombstoned).
    reset();
    applyOnHost(null, "", { op: "disown", project: LOCAL, id: "learned" }, 1);
    expect(state.byHost.get(null)?.mine[LOCAL]).toEqual(["s"]);

    // Restart with disk recovered: "pending" recovers, while archived "learned" is NOT resurrected.
    state.updateFails = false;
    loadRemembered();
    const stop2 = await followSessionStore();
    await flushSessionStore();

    expect(state.byHost.get(null)?.mine[LOCAL]).toEqual(["s", "pending"]);
    expect(sessions.mine[LOCAL]).toEqual(["s", "pending"]);
    stop2();
  });

  it("R4-S1: reconnect ensure requested during an old failing send loads and drains after the old send settles with no concurrent sends", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [REMOTE]: ["r1"] }));
    loadRemembered();
    await ensureSessionStore(REMOTE);
    await flushSessionStore();

    // Start an update on the old connection and hold it in flight.
    state.holdUpdate = true;
    adopt(REMOTE, "r-queued");
    await vi.waitFor(() => expect(state.rejectUpdate).not.toBeNull());

    // Connection drops and a new connection immediately calls ensureSessionStore while old send is still pending.
    sessionStoreDisconnected("chord://lab");
    const reconnect = ensureSessionStore(REMOTE);

    // Old send now rejects on the dead connection.
    state.rejectUpdate!(new Error("old connection closed"));
    await reconnect;
    await flushSessionStore();

    // Fresh load ran after old send settled, pending op was delivered, and never two sends at once.
    expect(state.maxConcurrentUpdates).toBe(1);
    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual(["r1", "r-queued"]);
    expect(sessions.mine[REMOTE]).toEqual(["r1", "r-queued"]);
  });

  it("R4-S2: failed local handover surfaces once per episode and retries automatically on next local mutation and backoff", async () => {
    vi.useFakeTimers();
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["legacy-1"] }));
    state.handOverFails = true;

    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    // Initial failure surfaced once via sayError and scheduled backoff.
    expect(flash.text).toContain("disk full");
    expect(state.handOverAttempts).toBe(1);

    // Next local mutation retries handover immediately (still failing) without repeating toast or sending updates.
    resetFlash();
    adopt(LOCAL, "local-1");
    await flushSessionStore();
    expect(state.handOverAttempts).toBe(2);
    expect(state.updates).toHaveLength(0);
    expect(flash.text).toBeNull();

    // Disk recovers; another local mutation automatically retries handover AND drains both local edits without explicit ensure.
    state.handOverFails = false;
    adopt(LOCAL, "local-2");
    await flushSessionStore();

    expect(state.handOvers).toHaveLength(1);
    expect(state.byHost.get(null)?.mine[LOCAL]).toEqual(["legacy-1", "local-1", "local-2"]);
    expect(lastSessionStoreError()).toBeNull();

    // Also verify backoff retries local init without any user mutation.
    stop();
    reset();
    resetFlash();
    localStorage.clear();
    state.byHost.clear();
    state.handOvers = [];
    state.handOverAttempts = 0;
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["backoff-1"] }));
    state.handOverFails = true;

    loadRemembered();
    const stop2 = await followSessionStore();
    await flushSessionStore();
    expect(flash.text).toContain("disk full");
    resetFlash();

    state.handOverFails = false;
    await vi.advanceTimersByTimeAsync(1100);
    await flushSessionStore();
    expect(state.byHost.get(null)?.mine[LOCAL]).toEqual(["backoff-1"]);
    expect(flash.text).toBeNull();
    stop2();
  });

  it("caps backoff at 15s, surfaces error once across repeated retries, and cancels timers on disconnect/reset/success", async () => {
    vi.useFakeTimers();
    localStorage.setItem("chord.mine", JSON.stringify({ [REMOTE]: ["r1"] }));
    loadRemembered();
    await ensureSessionStore(REMOTE);
    await flushSessionStore();

    state.updateFails = true;
    const errorNotifications: string[] = [];
    const origSet = vi.spyOn(globalThis, "setTimeout");
    adopt(REMOTE, "r-cap");
    await flushSessionStore();
    if (flash.text) errorNotifications.push(flash.text);
    resetFlash();

    // Advance through 1s, 2s, 4s, 8s, 15s, 15s and check retry delays + zero repeated toasts.
    const expectedDelays = [1000, 2000, 4000, 8000, 15000, 15000];
    for (const ms of expectedDelays) {
      await vi.advanceTimersByTimeAsync(ms);
      if (flash.text) errorNotifications.push(flash.text);
    }
    expect(errorNotifications).toHaveLength(1);
    const retryDelays = origSet.mock.calls
      .map(([, delay]) => delay)
      .filter(
        (d): d is number =>
          typeof d === "number" && d >= 1000 && d <= 15000 && d % 1000 === 0,
      );
    expect(retryDelays.slice(0, 6)).toEqual(expectedDelays);
    origSet.mockRestore();

    // Disconnect cancels backoff timers.
    sessionStoreDisconnected("chord://lab");
    state.updateFails = false;
    await vi.advanceTimersByTimeAsync(30000);
    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual(["r1"]);

    // Reconnect delivers the pending op and clears any timer.
    await ensureSessionStore(REMOTE);
    await flushSessionStore();
    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual(["r1", "r-cap"]);
  });

  it("R3-M1: startup recovery op is never overtaken by an ordinary mutation before or after failure", async () => {
    state.byHost.set("chord://lab", {
      version: 1,
      revision: 1,
      mine: { "/srv/api": ["r1"] },
      names: { r1: "Remote" },
      ownNames: [],
      placeholderNames: [],
      tokens: {},
      versions: { r1: 1 },
      tombstones: {},
    });
    localStorage.setItem("chord.sessionStoreHandedOver", JSON.stringify(["local", "ssh:chord://lab"]));
    localStorage.setItem(
      "chord.sessionStoreAcked",
      JSON.stringify({
        version: 1,
        mine: { [REMOTE]: ["r1"] },
        names: { r1: "Remote" },
        ownNames: [],
        placeholderNames: [],
        tokens: {},
        versions: { r1: 1 },
      }),
    );
    localStorage.setItem("chord.mine", JSON.stringify({ [REMOTE]: ["r1"] }));
    localStorage.setItem("chord.names", JSON.stringify({ r1: "Remote" }));
    localStorage.setItem(
      "chord.tokens",
      JSON.stringify({ r1: { token: "tok-downgrade", project: REMOTE } }),
    );

    loadRemembered();
    adopt(REMOTE, "r2");
    await flushSessionStore();
    expect(state.updates).toHaveLength(0);

    await ensureSessionStore(REMOTE);
    await flushSessionStore();

    expect(state.updates.map((u) => [u.change.op, u.baseVersion])).toEqual([
      ["setToken", 0],
      ["adopt", 0],
    ]);
    expect(state.byHost.get("chord://lab")?.tokens["r1"]?.token).toBe("tok-downgrade");
    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual(["r1", "r2"]);

    state.updateFails = true;
    adopt(REMOTE, "r3");
    await flushSessionStore();
    adopt(REMOTE, "r4");
    await flushSessionStore();
    expect(state.updates).toHaveLength(2);

    state.updateFails = false;
    await ensureSessionStoreIfNeeded(REMOTE);
    await flushSessionStore();
    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual(["r1", "r2", "r3", "r4"]);
  });

  /** A store with many tokens, of which the window let go of some that the
      core was never told about before the quit. */
  function manyGone(tokens: number, gone: number, names = 0) {
    const all = Object.fromEntries(
      Array.from({ length: tokens }, (_, i) => [`s${i}`, { token: `tok-${i}`, project: LOCAL }]),
    );
    const named = Object.fromEntries(Array.from({ length: names }, (_, i) => [`s${i}`, `Session ${i}`]));
    const versions = Object.fromEntries(Object.keys(all).map((id) => [id, 1]));
    const stored = { ...empty(), revision: 1, names: named, tokens: all, tokenVersions: versions };
    state.byHost.set(null, stored);
    localStorage.setItem("chord.sessionStoreHandedOver", JSON.stringify(["local"]));
    localStorage.setItem("chord.sessionStoreAcked", JSON.stringify(stored));
    localStorage.setItem("chord.names", JSON.stringify(named));
    localStorage.setItem(
      "chord.tokens",
      JSON.stringify(Object.fromEntries(Object.entries(all).slice(gone))),
    );
  }

  it("a start does not wait for what is pending to be sent", async () => {
    manyGone(3, 2);
    state.holdUpdate = true;
    loadRemembered();
    const stop = await followSessionStore();
    expect(state.byHost.get(null)?.tokens["s0"]).toBeDefined();
    expect(sessions.tokens["s0"]).toBeUndefined();
    await vi.waitFor(() => expect(state.releaseUpdate).not.toBeNull());
    state.releaseUpdate!();
    await flushSessionStore();
    expect(Object.keys(state.byHost.get(null)!.tokens)).toEqual(["s2"]);
    stop();
  });

  it("sends the removals of many tokens together, with few writes", async () => {
    manyGone(2000, 1000, 3000);
    const writes = vi.spyOn(Storage.prototype, "setItem");
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();
    expect(state.updates.length).toBe(1);
    expect(Object.keys(state.byHost.get(null)!.tokens)).toHaveLength(1000);
    expect(
      writes.mock.calls.filter(([key]) => key === "chord.sessionStoreAcked").length,
    ).toBeLessThanOrEqual(4);
    writes.mockRestore();
    stop();
  });

  it("a removal out of date holds back none of those sent with it", async () => {
    manyGone(4, 3);
    state.beforeUpdate = () => {
      state.beforeUpdate = null;
      const held = state.byHost.get(null)!;
      state.byHost.set(null, {
        ...held,
        tokens: { ...held.tokens, s1: { token: "newer", project: LOCAL } },
        tokenVersions: { ...held.tokenVersions, s1: 2 },
      });
    };
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();
    expect(state.byHost.get(null)!.tokens).toMatchObject({ s1: { token: "newer" } });
    expect(Object.keys(state.byHost.get(null)!.tokens).sort()).toEqual(["s1", "s3"]);
    expect(sessions.tokens["s1"]?.token).toBe("newer");
    stop();
  });

  it("R3-M4: two routes to one sessions.json merge distinct legacy slices and apply updates independently", async () => {
    state.hostAlias.set("chord://user-lab", "chord://lab");

    localStorage.setItem(
      "chord.mine",
      JSON.stringify({
        [REMOTE]: ["from-lab"],
        [REMOTE_ALIAS]: ["from-user-lab"],
      }),
    );
    localStorage.setItem(
      "chord.tokens",
      JSON.stringify({
        "from-lab": { token: "tok-lab", project: REMOTE },
        "from-user-lab": { token: "tok-user-lab", project: REMOTE_ALIAS },
      }),
    );

    loadRemembered();
    await ensureSessionStore(REMOTE);
    await ensureSessionStore(REMOTE_ALIAS);
    await flushSessionStore();

    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual(["from-lab", "from-user-lab"]);
    expect(state.byHost.get("chord://lab")?.tokens["from-lab"]?.token).toBe("tok-lab");
    expect(state.byHost.get("chord://lab")?.tokens["from-user-lab"]?.token).toBe("tok-user-lab");

    adopt(REMOTE_ALIAS, "alias-1");
    adopt(REMOTE_ALIAS, "alias-2");
    await flushSessionStore();
    adopt(REMOTE, "lab-1");
    await flushSessionStore();

    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual([
      "from-lab",
      "from-user-lab",
      "alias-1",
      "alias-2",
      "lab-1",
    ]);
  });

  it("M2: an event after failed initial handover never destroys the unhanded legacy snapshot across restart", async () => {
    state.byHost.set(null, {
      version: 1,
      revision: 1,
      mine: { [LOCAL]: ["other-1"] },
      names: { "other-1": "Other" },
      ownNames: [],
      placeholderNames: [],
      tokens: {},
      versions: { "other-1": 1 },
      tombstones: {},
    });

    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["legacy-only"] }));
    localStorage.setItem("chord.names", JSON.stringify({ "legacy-only": "Legacy kept" }));
    localStorage.setItem(
      "chord.tokens",
      JSON.stringify({ "legacy-only": { token: "tok-legacy-only", project: LOCAL } }),
    );

    state.handOverFails = true;
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    const otherSnapshot: MockStored = {
      version: 1,
      revision: 2,
      mine: { [LOCAL]: ["other-1", "other-2"] },
      names: { "other-1": "Other", "other-2": "Other 2" },
      ownNames: [],
      placeholderNames: [],
      tokens: {},
      versions: { "other-1": 1, "other-2": 1 },
      tombstones: {},
    };
    state.byHost.set(null, otherSnapshot);
    emitChanged(null, fromRawData(null, otherSnapshot));
    await flushSessionStore();

    expect(sessions.mine[LOCAL]).toEqual(["legacy-only"]);
    expect(sessions.tokens["legacy-only"]?.token).toBe("tok-legacy-only");
    expect(JSON.parse(localStorage.getItem("chord.mine")!)[LOCAL]).toEqual(["legacy-only"]);
    stop();

    reset();
    state.handOverFails = false;
    loadRemembered();
    const stop2 = await followSessionStore();
    await flushSessionStore();
    stop2();

    expect(state.byHost.get(null)?.mine[LOCAL]).toEqual(["other-1", "other-2", "legacy-only"]);
    expect(state.byHost.get(null)?.names["legacy-only"]).toBe("Legacy kept");
    expect(state.byHost.get(null)?.tokens["legacy-only"]?.token).toBe("tok-legacy-only");
  });

  it("M5: downgrade diff runs before startup inheritNames writes anything, and inherited names go to core as their own ops", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["parent-1", "to-archive"] }));
    localStorage.setItem("chord.names", JSON.stringify({ "parent-1": "Parent title" }));
    localStorage.setItem("chord.ownNames", JSON.stringify(["parent-1"]));
    loadRemembered();
    let stop = await followSessionStore();
    await flushSessionStore();
    stop();
    expect(state.handOvers).toHaveLength(1);

    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["parent-1", "added-on-old"] }));
    localStorage.setItem("chord.names", JSON.stringify({ "parent-1": "Parent title" }));
    localStorage.setItem(
      "chord.tokens",
      JSON.stringify({ "added-on-old": { token: "tok-old", project: LOCAL } }),
    );
    localStorage.setItem("chord.wentOn", JSON.stringify({ "child-1": "parent-1" }));

    reset();
    resetGoingOn();
    loadRemembered();
    stop = await followSessionStore();
    await flushSessionStore();
    stop();

    const stored = state.byHost.get(null)!;
    expect(stored.mine[LOCAL]).toEqual(["parent-1", "added-on-old"]);
    expect(stored.tokens["added-on-old"]?.token).toBe("tok-old");
    expect(stored.names["child-1"]).toBe("Parent title");
    expect(stored.ownNames).toContain("child-1");
    expect(
      state.updates.some(
        (u) =>
          u.change.op === "setName" &&
          u.change.id === "child-1" &&
          u.change.name === "Parent title",
      ),
    ).toBe(true);
  });

  it("S1: keeps a newer event arriving before an older update reply instead of dropping or reverting it", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s1"] }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    // Pre-apply S1 (rev 2) and hold its reply in flight while Writer B writes S2 (rev 3).
    state.holdUpdateReply = true;
    adopt(LOCAL, "from-a");
    await vi.waitFor(() => expect(state.releaseUpdateReply).not.toBeNull());

    const s2 = applyOnHost(null, "", { op: "adopt", project: LOCAL, id: "from-b" }, 0);
    expect(s2.revision).toBe(3);
    emitChanged(null, s2.data!);
    expect(sessions.mine[LOCAL]).toEqual(["s1", "from-a", "from-b"]);

    // Older S1 reply (revision 2, lacking "from-b") now resolves and must be ignored.
    state.releaseUpdateReply!();
    await flushSessionStore();

    expect(sessions.mine[LOCAL]).toEqual(["s1", "from-a", "from-b"]);
    expect(JSON.parse(localStorage.getItem("chord.mine")!)[LOCAL]).toEqual([
      "s1",
      "from-a",
      "from-b",
    ]);
    stop();
  });

  it("N1: selects the most recent conversation in lineage for a shared token independent of map order", () => {
    localStorage.setItem("chord.wentOn", JSON.stringify({ "conv-a": "conv-z" }));
    resetGoingOn();
    nameKeptBy((id) => sessions.names[id] ?? null);

    sessions.names = { "conv-z": "Older name", "conv-a": "Newer name" };
    sessions.tokens = {
      "conv-z": { token: "tok-shared", project: LOCAL },
      "conv-a": { token: "tok-shared", project: LOCAL },
    };
    sentBy("msg-1", "tok-shared");
    expect(conversationOfToken("tok-shared")).toBe("conv-a");
    expect(senderOf({ id: "msg-1" })?.name).toBe("Newer name");

    sessions.tokens = {
      "conv-a": { token: "tok-shared", project: LOCAL },
      "conv-z": { token: "tok-shared", project: LOCAL },
    };
    expect(conversationOfToken("tok-shared")).toBe("conv-a");
    expect(senderOf({ id: "msg-1" })?.name).toBe("Newer name");
    nameKeptBy(null);
  });

  it("N2: coalesces mirror writes on rename without synchronously rewriting unrelated keys", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s1"] }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    const row = create(LOCAL, "s1", "claude-code", null, null, null, null, null, "integrated");
    await flushSessionStore();

    const setSpy = vi.spyOn(Storage.prototype, "setItem");
    for (let i = 1; i <= 10; i += 1) {
      renamed(row.key, `Title ${i}`);
    }
    expect(setSpy).not.toHaveBeenCalled();

    await Promise.resolve();
    const writtenKeys = setSpy.mock.calls.map(([key]) => key);
    expect(writtenKeys.filter((k) => k === "chord.names")).toHaveLength(1);
    expect(writtenKeys).not.toContain("chord.mine");
    expect(writtenKeys).not.toContain("chord.tokens");
    setSpy.mockRestore();

    await flushSessionStore();
    expect(state.byHost.get(null)?.names["s1"]).toBe("Title 10");
    stop();
  });

  it("keeps offline remote edits in memory and delivers them on reconnect", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [REMOTE]: ["r1"] }));
    loadRemembered();
    const stop = await followSessionStore();
    await ensureSessionStore(REMOTE);
    await flushSessionStore();
    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual(["r1"]);

    sessionStoreDisconnected("chord://lab");
    state.unreachable.add("chord://lab");
    adopt(REMOTE, "r2");
    disown(REMOTE, "r1");
    await flushSessionStore();

    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual(["r1"]);
    expect(sessions.mine[REMOTE]).toEqual(["r2"]);

    state.unreachable.delete("chord://lab");
    await ensureSessionStore(REMOTE);
    await flushSessionStore();

    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual(["r2"]);
    expect(sessions.mine[REMOTE]).toEqual(["r2"]);
    expect(localStorage.getItem("chord.sessionStoreOutbox")).toBeNull();
    stop();
  });

  it("handles a write racing an in-flight handover for a host with no file yet", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["legacy-1"] }));
    localStorage.setItem("chord.names", JSON.stringify({ "legacy-1": "Kept" }));
    state.holdHandOver = true;

    loadRemembered();
    const following = followSessionStore();

    adopt(LOCAL, "racing-1");
    expect(sessions.mine[LOCAL]).toEqual(["legacy-1", "racing-1"]);

    await vi.waitFor(() => expect(state.releaseHandOver).not.toBeNull());
    state.releaseHandOver!();
    const stop = await following;
    await flushSessionStore();

    expect(state.byHost.get(null)?.mine[LOCAL]).toEqual(["legacy-1", "racing-1"]);
    expect(state.byHost.get(null)?.names["legacy-1"]).toBe("Kept");
    expect(sessions.mine[LOCAL]).toEqual(["legacy-1", "racing-1"]);
    stop();
  });

  it("falls back to localStorage when the core is absent or unreadable", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["kept-1"] }));
    localStorage.setItem("chord.names", JSON.stringify({ "kept-1": "Safe" }));
    localStorage.setItem(
      "chord.tokens",
      JSON.stringify({ "kept-1": { token: "tok-safe", project: LOCAL } }),
    );

    state.noCore = true;
    loadRemembered();
    let stop = await followSessionStore();
    stop();
    expect(sessions.mine[LOCAL]).toEqual(["kept-1"]);
    expect(sessions.names["kept-1"]).toBe("Safe");

    reset();
    state.noCore = false;
    state.unreadable.add(null);
    loadRemembered();
    stop = await followSessionStore();
    stop();
    expect(sessions.mine[LOCAL]).toEqual(["kept-1"]);
    expect(sessions.names["kept-1"]).toBe("Safe");
    expect(localStorage.getItem("chord.sessionStoreHandedOver")).toBeNull();
  });

  it("persists names, tokens, and queues behind an in-flight read when file exists", async () => {
    localStorage.setItem("chord.sessionStoreHandedOver", JSON.stringify(["local"]));
    state.byHost.set(null, {
      version: 1,
      revision: 1,
      mine: { [LOCAL]: ["existing"] },
      names: { existing: "From disk" },
      ownNames: [],
      placeholderNames: [],
      tokens: {},
      versions: { existing: 1 },
      tombstones: {},
    });
    state.holdGet = true;

    loadRemembered();
    const following = followSessionStore();

    adopt(LOCAL, "fresh");
    expect(sessions.mine[LOCAL]).toEqual(["fresh"]);

    await vi.waitFor(() => expect(state.releaseGet).not.toBeNull());
    state.releaseGet!();
    const stop = await following;
    await flushSessionStore();

    expect(sessions.mine[LOCAL]).toEqual(["existing", "fresh"]);
    expect(sessions.names["existing"]).toBe("From disk");

    const row = create(LOCAL, null, "claude-code", null, null, null, null, null, "integrated");
    row.id = "fresh";
    keepToken(row);
    namedForNow(row.key, "Draft line");
    named(row.key, "Final title");
    renamed(row.key, "My title");
    await flushSessionStore();

    const stored = state.byHost.get(null)!;
    expect(stored.names["fresh"]).toBe("My title");
    expect(stored.ownNames).toContain("fresh");
    expect(stored.placeholderNames).not.toContain("fresh");
    expect(stored.tokens["fresh"]).toEqual({ token: row.token, project: LOCAL });
    stop();
  });

  it("partitions handover and updates per host and never leaks remote lineage names locally", async () => {
    localStorage.setItem(
      "chord.mine",
      JSON.stringify({ [LOCAL]: ["loc-1"], [REMOTE]: ["rem-1"] }),
    );
    localStorage.setItem(
      "chord.names",
      JSON.stringify({ "loc-1": "Local task", "rem-1": "Remote task" }),
    );
    localStorage.setItem("chord.ownNames", JSON.stringify(["rem-1"]));
    localStorage.setItem(
      "chord.tokens",
      JSON.stringify({
        "loc-1": { token: "tok-loc", project: LOCAL },
        "rem-1": { token: "tok-rem", project: REMOTE },
      }),
    );
    localStorage.setItem("chord.wentOn", JSON.stringify({ "rem-child": "rem-1" }));

    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    expect(state.byHost.get(null)).toMatchObject({
      mine: { [LOCAL]: ["loc-1"] },
      names: { "loc-1": "Local task" },
      ownNames: [],
      tokens: { "loc-1": { token: "tok-loc", project: LOCAL } },
    });
    expect(state.byHost.has("chord://lab")).toBe(false);

    await ensureSessionStore(REMOTE);
    await flushSessionStore();
    expect(state.byHost.get("chord://lab")?.mine["/srv/api"]).toEqual(["rem-1"]);
    expect(state.byHost.get("chord://lab")?.names["rem-1"]).toBe("Remote task");
    expect(state.byHost.get("chord://lab")?.names["rem-child"]).toBe("Remote task");
    expect(state.byHost.get(null)?.names["rem-child"]).toBeUndefined();
    stop();
  });

  it("hands nothing to a machine kept from ssh, and keeps what is stored of it", async () => {
    const KEPT = "ssh://ada@lab/srv/api";
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s1"], [KEPT]: ["old"] }));
    localStorage.setItem("chord.names", JSON.stringify({ s1: "Here" }));
    localStorage.setItem("chord.tokens", JSON.stringify({ old: { token: "tok-old", project: KEPT } }));

    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    expect(state.byHost.get(null)?.mine).toEqual({ [LOCAL]: ["s1"] });
    expect([...state.byHost.keys()].filter((host) => host?.startsWith("ssh://"))).toEqual([]);
    expect(JSON.parse(localStorage.getItem("chord.mine") ?? "{}")[KEPT]).toEqual(["old"]);
    stop();
  });

  it("R5-M1: a later op on a conversation waits for the earlier one and takes its base when sent", async () => {
    state.byHost.set("chord://lab", {
      version: 1,
      revision: 1,
      mine: { "/srv/api": ["r1"] },
      names: { r1: "Original" },
      ownNames: [],
      placeholderNames: [],
      tokens: {},
      versions: { r1: 1 },
      tombstones: {},
    });
    localStorage.setItem("chord.sessionStoreHandedOver", JSON.stringify(["local", "ssh:chord://lab"]));
    loadRemembered();
    const stop = await followSessionStore();
    await ensureSessionStore(REMOTE);
    await flushSessionStore();

    const sent: [string, number | undefined][] = [];
    state.beforeUpdate = (change, base) =>
      sent.push([change.op === "setName" ? change.name : change.op, base]);

    // A1 is in flight when A2 is made: A2 is not sent and has no base yet.
    state.holdUpdate = true;
    void sendSessionStoreChange(REMOTE, { op: "setName", id: "r1", name: "A1", own: true });
    await vi.waitFor(() => expect(state.releaseUpdate).not.toBeNull());
    void sendSessionStoreChange(REMOTE, { op: "setName", id: "r1", name: "A2", own: true });
    expect(sent).toEqual([["A1", 1]]);

    // B commits first, so A1 conflicts; A2 is then sent with the version observed from that conflict.
    applyOnHost("chord://lab", REMOTE, { op: "setName", id: "r1", name: "B", own: true }, 1);
    state.releaseUpdate!();
    await flushSessionStore();

    expect(sent).toEqual([
      ["A1", 1],
      ["A2", 2],
    ]);
    expect(
      state.updates
        .filter((u) => u.change.op === "setName" && u.change.name.startsWith("A"))
        .map((u) => [u.baseVersion, u.conflict]),
    ).toEqual([
      [1, true],
      [2, false],
    ]);
    expect(state.maxConcurrentUpdates).toBe(1);
    expect(state.byHost.get("chord://lab")?.names["r1"]).toBe("A2");
    expect(sessions.names["r1"]).toBe("A2");

    // A failed head superseded by an event before its retry: the next op still takes its base at send.
    sent.length = 0;
    state.updateFails = true;
    void sendSessionStoreChange(REMOTE, { op: "setName", id: "r1", name: "A3", own: true });
    await flushSessionStore();
    void sendSessionStoreChange(REMOTE, { op: "setName", id: "r1", name: "A4", own: true });
    await flushSessionStore();
    // A4's send retries the head A3 with its unchanged base; A4 is not sent behind it.
    expect(sent).toEqual([
      ["A3", 3],
      ["A3", 3],
    ]);

    const c = applyOnHost("chord://lab", REMOTE, { op: "setName", id: "r1", name: "C", own: true }, 3);
    emitChanged("chord://lab", c.data!);
    state.updateFails = false;
    await ensureSessionStoreIfNeeded(REMOTE);
    await flushSessionStore();

    expect(sent).toEqual([
      ["A3", 3],
      ["A3", 3],
      ["A4", 4],
    ]);
    expect(state.byHost.get("chord://lab")?.names["r1"]).toBe("A4");
    stop();
  });

  it("R5-M2: an older conflict entry arriving after a newer event changes neither the view nor the baseline", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s1"] }));
    localStorage.setItem("chord.names", JSON.stringify({ s1: "Start" }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();
    expect(state.byHost.get(null)?.versions["s1"]).toBe(1);

    // B commits v2 unseen; A's rename is sent on v1, conflicts, and its reply is held.
    applyOnHost(null, "", { op: "setName", id: "s1", name: "B", own: true }, 1);
    state.holdUpdateReply = true;
    void sendSessionStoreChange(LOCAL, { op: "setName", id: "s1", name: "A", own: true });
    await vi.waitFor(() => expect(state.releaseUpdateReply).not.toBeNull());

    // C commits v3 and its event arrives first.
    const c = applyOnHost(null, "", { op: "setName", id: "s1", name: "C", own: true }, 2);
    emitChanged(null, c.data!);
    expect(sessions.names["s1"]).toBe("C");

    state.releaseUpdateReply!();
    await flushSessionStore();

    expect(state.updates.find((u) => u.change.op === "setName" && u.change.name === "A")?.conflict).toBe(
      true,
    );
    expect(sessions.names["s1"]).toBe("C");
    expect(JSON.parse(localStorage.getItem("chord.names")!)["s1"]).toBe("C");
    const acked = JSON.parse(localStorage.getItem("chord.sessionStoreAcked")!);
    expect(acked.names["s1"]).toBe("C");
    expect(acked.versions["s1"]).toBe(3);

    // The next edit is based on v3 and applies.
    void sendSessionStoreChange(LOCAL, { op: "setName", id: "s1", name: "D", own: true });
    await flushSessionStore();
    expect(state.updates.at(-1)).toMatchObject({ baseVersion: 3, conflict: false });
    expect(state.byHost.get(null)?.names["s1"]).toBe("D");
    stop();
  });

  it("R5-M3: an edit made during handover takes its base from the handover reply", async () => {
    // An existing file without versions that this window's handover merges into.
    state.byHost.set(null, {
      version: 1,
      revision: 7,
      mine: {},
      names: { s: "Core" },
      ownNames: [],
      placeholderNames: [],
      tokens: {},
      versions: {},
      tombstones: {},
    });
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s"] }));
    localStorage.setItem("chord.tokens", JSON.stringify({ s: { token: "tok-s", project: LOCAL } }));
    state.holdHandOver = true;

    loadRemembered();
    const following = followSessionStore();
    void sendSessionStoreChange(LOCAL, { op: "setName", id: "s", name: "Mine", own: true });
    await vi.waitFor(() => expect(state.releaseHandOver).not.toBeNull());
    state.releaseHandOver!();
    const stop = await following;
    await flushSessionStore();

    // The merge moved s to row v1 and token v1; the rename is based on v1 and applies.
    expect(state.updates.map((u) => [u.change.op, u.baseVersion, u.conflict])).toEqual([
      ["setName", 1, false],
    ]);
    expect(state.byHost.get(null)?.names["s"]).toBe("Mine");
    expect(state.byHost.get(null)?.versions["s"]).toBe(2);
    expect(state.byHost.get(null)?.tokens["s"]?.token).toBe("tok-s");
    stop();

    // A store that already holds s at v1: the handover leaves it alone, and an edit made
    // before it is sent on the observed v1 as the user's latest action.
    reset();
    localStorage.clear();
    state.byHost.set(null, {
      version: 1,
      revision: 1,
      mine: { [LOCAL]: ["s"] },
      names: { s: "B" },
      ownNames: [],
      placeholderNames: [],
      tokens: {},
      versions: { s: 1 },
      tombstones: {},
    });
    state.updates = [];
    state.releaseHandOver = null;
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s"] }));
    localStorage.setItem("chord.names", JSON.stringify({ s: "Stale" }));
    state.holdHandOver = true;
    loadRemembered();
    const following2 = followSessionStore();
    void sendSessionStoreChange(LOCAL, { op: "setName", id: "s", name: "Latest", own: true });
    await vi.waitFor(() => expect(state.releaseHandOver).not.toBeNull());
    state.releaseHandOver!();
    const stop2 = await following2;
    await flushSessionStore();

    expect(state.updates.map((u) => [u.change.op, u.baseVersion, u.conflict])).toEqual([
      ["setName", 1, false],
    ]);
    expect(state.byHost.get(null)?.names["s"]).toBe("Latest");
    stop2();
  });

  it("R5-M4: a token write never conflicts with a rename, and a different kept token is taken for future resumes", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s", "t"] }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    // Another window renames s unseen (row v2); this window then keeps its running token for s.
    applyOnHost(null, "", { op: "setName", id: "s", name: "Other window", own: true }, 1);
    const row = create(LOCAL, null, "claude-code", null, null, null, null, null, "integrated");
    row.id = "s";
    keepToken(row);
    await flushSessionStore();

    expect(state.updates.at(-1)).toMatchObject({ conflict: false });
    expect(state.byHost.get(null)?.tokens["s"]?.token).toBe(row.token);
    expect(state.byHost.get(null)?.names["s"]).toBe("Other window");
    expect(sessions.tokens["s"]?.token).toBe(row.token);

    // Another window already bound t to its own token: this window takes it and leaves its row alone.
    applyOnHost(null, "", { op: "setToken", id: "t", token: "tok-other", project: LOCAL }, 0);
    const second = create(LOCAL, null, "claude-code", null, null, null, null, null, "integrated");
    const running = second.token;
    second.id = "t";
    keepToken(second);
    await flushSessionStore();

    expect(state.updates.at(-1)).toMatchObject({ conflict: true });
    expect(state.byHost.get(null)?.tokens["t"]?.token).toBe("tok-other");
    expect(sessions.tokens["t"]?.token).toBe("tok-other");
    expect(second.token).toBe(running);
    expect(sessions.all.find((r) => r.key === second.key)?.token).toBe(running);
    expect(flash.text).toBeNull();
    stop();
  });

  it("R6-M1: a startup token recovery never restores a binding a newer writer removed", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s"] }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    // The window keeps T for s: the core commits it at token v1 but the reply is lost.
    const row = create(LOCAL, null, "claude-code", null, null, null, null, null, "integrated");
    row.id = "s";
    state.updateFailAfterCommit = true;
    keepToken(row);
    await flushSessionStore();
    expect(state.byHost.get(null)?.tokens["s"]?.token).toBe(row.token);
    stop();
    reset();

    // Another installation removes the binding on purpose (token v2).
    applyOnHost(null, "", { op: "removeTokens", ids: ["s"] }, 1);
    state.updates = [];
    resetFlash();

    // On restart the recovery based on v0 is retired and the removal stands.
    loadRemembered();
    const stop2 = await followSessionStore();
    await flushSessionStore();

    expect(state.byHost.get(null)?.tokens["s"]).toBeUndefined();
    expect(state.byHost.get(null)?.tokenVersions?.["s"]).toBe(2);
    expect(sessions.tokens["s"]).toBeUndefined();
    expect(state.updates.filter((u) => u.change.op === "setToken")).toEqual([]);
    expect(flash.text).toBeNull();
    stop2();
  });

  it("R7-S2: edits rebuilt from an earlier window's seed replay only at the seed's version", async () => {
    // An earlier window saved a seed with s and no token, then kept "old" for s
    // in its mirror; its handover never completed. The core has since removed
    // a binding for s (token v2).
    const seed = { ...empty(), mine: { [LOCAL]: ["s"] } };
    const prior = () => {
      localStorage.setItem("chord.sessionStoreSeed", JSON.stringify({ local: seed }));
      localStorage.setItem("chord.mine", JSON.stringify(seed.mine));
      localStorage.setItem("chord.names", JSON.stringify({ s: "Renamed" }));
      localStorage.setItem("chord.tokens", JSON.stringify({ s: { token: "old", project: LOCAL } }));
    };
    prior();
    state.byHost.set(null, { ...empty(), revision: 2, tokenVersions: { s: 2 } });
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();
    expect(state.byHost.get(null)?.tokens.s).toBeUndefined();
    expect(state.byHost.get(null)?.tokenVersions?.s).toBe(2);
    expect(sessions.tokens.s).toBeUndefined();
    expect(state.updates.filter((u) => u.change.op === "setToken")).toEqual([]);
    stop();

    // With no core store yet, the same edits apply on top of the handed-over seed.
    reset();
    localStorage.clear();
    prior();
    state.byHost.delete(null);
    state.updates = [];
    loadRemembered();
    const stop2 = await followSessionStore();
    await flushSessionStore();
    expect(state.updates.find((u) => u.change.op === "setToken")).toMatchObject({
      baseVersion: 0,
      change: { guarded: true },
      conflict: false,
    });
    expect(state.updates.find((u) => u.change.op === "setName")).toMatchObject({
      baseVersion: 1,
      conflict: false,
    });
    expect(state.byHost.get(null)?.tokens.s?.token).toBe("old");
    expect(state.byHost.get(null)?.names.s).toBe("Renamed");
    stop2();
  });

  it("R7-N1: a stale startup recovery is retired before sending, even to a core ignoring guarded", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s"] }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    const row = create(LOCAL, null, "claude-code", null, null, null, null, null, "integrated");
    row.id = "s";
    state.updateFailAfterCommit = true;
    keepToken(row);
    await flushSessionStore();
    stop();
    reset();

    // The binding was committed at token v1 with its reply lost, so the window
    // replays it from v0; another installation then removes it at v1 (now v2).
    applyOnHost(null, "", { op: "removeTokens", ids: ["s"] }, 1);
    state.updates = [];
    state.ignoresGuarded = true;
    loadRemembered();
    const stop2 = await followSessionStore();
    await flushSessionStore();

    expect(state.updates.filter((u) => u.change.op === "setToken")).toEqual([]);
    expect(state.byHost.get(null)?.tokens["s"]).toBeUndefined();
    expect(sessions.tokens["s"]).toBeUndefined();
    stop2();
  });

  it("R6-S1: retrying a same-token binding on a stale version keeps newer team metadata", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s"] }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    // A binds T with no team: committed at token v1, reply lost.
    const row = create(LOCAL, null, "claude-code", null, null, null, null, null, "integrated");
    row.id = "s";
    state.updateFailAfterCommit = true;
    keepToken(row);
    await flushSessionStore();

    // B makes T lead a team (token v2), unseen by A.
    const teamB = { op: "setToken", id: "s", token: row.token, project: LOCAL, team: "team-b" } as const;
    applyOnHost(null, "", teamB, 1);

    // A's next send retries the original payload on its unchanged base.
    sendSessionStoreChange(LOCAL, { op: "adopt", project: LOCAL, id: "other" });
    await flushSessionStore();

    const retry = state.updates.filter((u) => u.change.op === "setToken").at(-1);
    expect(retry).toMatchObject({ baseVersion: 0, conflict: false });
    expect(state.byHost.get(null)?.tokens["s"]).toMatchObject({ token: row.token, team: "team-b" });
    expect(state.byHost.get(null)?.tokenVersions?.["s"]).toBe(2);
    expect(sessions.tokens["s"]).toMatchObject({ token: row.token, team: "team-b" });
    stop();
  });

  it("R7-S1: persisted quarantine resolves to a reusable token across resumes and reload", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["s", "u"] }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();

    const live = (id: string) => {
      const made = create(LOCAL, null, "codex", null, null, null, null, null, "integrated");
      const row = sessions.all.find((r) => r.key === made.key) ?? made;
      row.id = id;
      return row;
    };

    // s: the first row's token is kept, then a second live row is found for s.
    const first = live("s");
    keepToken(first);
    await flushSessionStore();
    expect(state.byHost.get(null)?.tokens["s"]?.token).toBe(first.token);
    const second = live("s");
    keepToken(second);
    await flushSessionStore();

    expect(state.updates.at(-1)).toMatchObject({
      change: { op: "quarantine", id: "s" },
      baseVersion: 1,
      conflict: false,
    });
    expect(state.byHost.get(null)?.quarantined).toContain("s");

    // Once the second row stops, the first row's token is still not kept for s.
    second.status = "exited";
    const sent = state.updates.length;
    keepToken(first);
    await flushSessionStore();
    expect(state.updates.length).toBe(sent);

    first.status = "exited";
    const resumed = create(LOCAL, "s", "codex");
    expect([first.token, second.token]).not.toContain(resumed.token);

    // A concurrent metadata change cannot prevent u from being quarantined.
    const third = live("u");
    keepToken(third);
    await flushSessionStore();
    const teamX = { op: "setToken", id: "u", token: third.token, project: LOCAL, team: "x" } as const;
    applyOnHost(null, "", teamX, 1);
    const fourth = live("u");
    keepToken(fourth);
    await flushSessionStore();

    expect(state.byHost.get(null)?.tokens["u"]?.team).toBe("x");
    expect(state.updates.at(-1)).toMatchObject({
      change: { op: "quarantine", id: "u" },
      conflict: false,
    });
    expect(state.byHost.get(null)?.quarantined).toContain("u");
    expect(state.byHost.get(null)?.tokens["u"]?.token).toBe(third.token);
    third.status = "exited";
    fourth.status = "exited";
    // Reload with every ambiguous row closed: persisted quarantine still isolates.
    stop();
    reset();
    loadRemembered();
    const stop2 = await followSessionStore();
    expect(sessions.quarantined).toContain("u");
    const resumedU = create(LOCAL, "u", "codex");
    expect([third.token, fourth.token]).not.toContain(resumedU.token);
    resumedU.id = "u";
    keepToken(resumedU);
    await flushSessionStore();
    expect(state.byHost.get(null)?.tokens["u"]?.token).toBe(resumedU.token);
    expect(state.byHost.get(null)?.quarantined).not.toContain("u");
    resumedU.status = "exited";
    const again = create(LOCAL, "u", "codex");
    expect(again.token).toBe(resumedU.token);
    stop2();
    reset();
    loadRemembered();
    const stop3 = await followSessionStore();
    expect(sessions.quarantined).not.toContain("u");
    expect(create(LOCAL, "u", "codex").token).toBe(resumedU.token);
    stop3();
    expect(flash.text).toBeNull();
  });
  /** Two live rows found for `id`, so it is quarantined in the core with the
      first row's token still kept; both rows then stop. */
  async function quarantinedId(id: string) {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: [id] }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();
    const live = () => {
      const made = create(LOCAL, null, "codex", null, null, null, null, null, "integrated");
      const row = sessions.all.find((r) => r.key === made.key) ?? made;
      row.id = id;
      return row;
    };
    const one = live();
    keepToken(one);
    await flushSessionStore();
    const two = live();
    keepToken(two);
    await flushSessionStore();
    expect(state.byHost.get(null)?.quarantined).toContain(id);
    expect(state.byHost.get(null)?.tokens[id]?.token).toBe(one.token);
    one.status = "exited";
    two.status = "exited";
    return { stop, tokens: [one.token, two.token] };
  }

  it("R7-S1: a reload keeps an unresolved quarantine for a resume made before the core is read", async () => {
    const { stop, tokens } = await quarantinedId("q");
    stop();
    reset();
    expect(JSON.parse(localStorage.getItem("chord.quarantined") ?? "[]")).toContain("q");

    state.holdGet = true;
    loadRemembered();
    expect(sessions.quarantined).toContain("q");
    const following = followSessionStore();
    await vi.waitFor(() => expect(state.releaseGet).not.toBeNull());
    const back = create(LOCAL, "q", "codex");
    expect(tokens).not.toContain(back.token);
    state.releaseGet?.();
    const stop2 = await following;
    await flushSessionStore();

    expect(state.updates.at(-1)).toMatchObject({ change: { op: "rebind", id: "q" }, conflict: false });
    expect(state.byHost.get(null)?.tokens.q?.token).toBe(back.token);
    expect(state.byHost.get(null)?.quarantined ?? []).not.toContain("q");
    expect(sessions.quarantined).not.toContain("q");
    expect(JSON.parse(localStorage.getItem("chord.quarantined") ?? "[]")).not.toContain("q");
    stop2();
  });

  it("R7-S1: a rebind refused on a stale base leaves the quarantine, and the next resume rebinds", async () => {
    const { stop, tokens } = await quarantinedId("q");
    // Something else moves the token version on before the rebind lands.
    state.beforeUpdate = (change) => {
      if (change.op !== "rebind") return;
      state.beforeUpdate = null;
      const stored = state.byHost.get(null)!;
      stored.tokenVersions = { ...stored.tokenVersions, q: (stored.tokenVersions?.q ?? 0) + 1 };
    };
    const back = create(LOCAL, "q", "codex");
    await flushSessionStore();
    expect(state.updates.at(-1)).toMatchObject({ change: { op: "rebind" }, conflict: true });
    expect(state.byHost.get(null)?.tokens.q?.token).toBe(tokens[0]);
    expect(sessions.quarantined).toContain("q");

    const sent = state.updates.length;
    back.id = "q";
    keepToken(back);
    await flushSessionStore();
    expect(state.updates.length).toBe(sent);

    back.status = "exited";
    const again = create(LOCAL, "q", "codex");
    expect([...tokens, back.token]).not.toContain(again.token);
    await flushSessionStore();
    expect(state.updates.at(-1)).toMatchObject({ change: { op: "rebind" }, conflict: false });
    expect(state.byHost.get(null)?.tokens.q?.token).toBe(again.token);
    stop();
  });

  it("R7-S1: a rebind beaten by another window's leaves this run's token unsaved, and the other wins", async () => {
    const { stop, tokens } = await quarantinedId("q");
    state.beforeUpdate = (change, base) => {
      if (change.op !== "rebind") return;
      state.beforeUpdate = null;
      applyOnHost(null, "", { op: "rebind", id: "q", token: "theirs", project: LOCAL }, base);
    };
    const back = create(LOCAL, "q", "codex");
    expect(tokens).not.toContain(back.token);
    await flushSessionStore();
    expect(state.updates.at(-1)).toMatchObject({ change: { op: "rebind" }, conflict: true });
    expect(state.byHost.get(null)?.tokens.q?.token).toBe("theirs");
    expect(state.byHost.get(null)?.quarantined ?? []).not.toContain("q");
    expect(sessions.tokens.q?.token).toBe("theirs");

    // keepToken cannot save this run's token over the other binding.
    back.id = "q";
    keepToken(back);
    await flushSessionStore();
    expect(state.byHost.get(null)?.tokens.q?.token).toBe("theirs");
    back.status = "exited";
    expect(create(LOCAL, "q", "codex").token).toBe("theirs");
    stop();
  });
});

describe("answer checkpoints", () => {
  it.each([0, 1, 2, 3, 4, 5, 6, 7])("recovers after storage stops at write %i", async (cut) => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["kept"] }));
    localStorage.setItem("chord.tokens", JSON.stringify({ kept: { token: "old-token", project: LOCAL } }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();
    const original = Storage.prototype.setItem;
    let writes = 0;
    const spy = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
      if (writes++ >= cut) throw new Error("page stopped");
      original.call(this, key, value);
    });
    applyOnHost(null, "", { op: "adopt", project: LOCAL, id: "learned" });
    applyOnHost(null, "", { op: "setName", id: "learned", name: "learned name", own: true, placeholder: false });
    applyOnHost(null, "", { op: "setToken", id: "learned", token: "learned-token", project: LOCAL });
    applyOnHost(null, "", { op: "quarantine", id: "learned" });
    emitChanged(null, state.byHost.get(null)!);
    document.dispatchEvent(new Event("visibilitychange"));
    window.dispatchEvent(new Event("pagehide"));
    spy.mockRestore();
    const checkpoint = JSON.parse(localStorage.getItem("chord.sessionStoreAcked")!);
    if (checkpoint.names.learned !== undefined) {
      expect(JSON.parse(localStorage.getItem("chord.mine")!)[LOCAL]).toContain("learned");
      expect(JSON.parse(localStorage.getItem("chord.tokens")!).learned.token).toBe("learned-token");
      expect(JSON.parse(localStorage.getItem("chord.ownNames")!)).toContain("learned");
    }
    stop();
    reset();
    // A newer change while the window is gone must never be undone by replay.
    applyOnHost(null, "", { op: "setName", id: "learned", name: "newer name", own: true });
    for (let start = 0; start < 3; start++) {
      state.updates = [];
      loadRemembered();
      const unlisten = await followSessionStore();
      await flushSessionStore();
      expect(sessions.mine[LOCAL]).toEqual(expect.arrayContaining(["kept", "learned"]));
      expect(sessions.names.learned).toBe("newer name");
      expect(sessions.tokens.learned?.token).toBe("learned-token");
      expect(state.updates.every(u => !["disown", "removeTokens"].includes(u.change.op))).toBe(true);
      expect(state.updates.length).toBeLessThanOrEqual(start === 0 ? 4 : 0);
      expect(state.updates.every(u => targetIds(u.change).every(id => id === "learned"))).toBe(true);
      expect(state.byHost.get(null)?.names.learned).toBe("newer name");
      unlisten();
      reset();
    }
  });

  it.each(["pagehide", "beforeunload", "hidden"])("flushes on %s", async event => {
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();
    vi.useFakeTimers();
    applyOnHost(null, "", { op: "setName", id: "a", name: "last answer" });
    emitChanged(null, state.byHost.get(null)!);
    if (event === "hidden") {
      vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
      document.dispatchEvent(new Event("visibilitychange"));
    } else window.dispatchEvent(new Event(event));
    expect(JSON.parse(localStorage.getItem("chord.names")!).a).toBe("last answer");
    expect(JSON.parse(localStorage.getItem("chord.sessionStoreAcked")!).names.a).toBe("last answer");
    stop();
  });

  it("does not mix another window's newer CAS version with an older answer", async () => {
    localStorage.setItem("chord.mine", JSON.stringify({ [LOCAL]: ["a"] }));
    localStorage.setItem("chord.names", JSON.stringify({ a: "original" }));
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();
    applyOnHost(null, "", { op: "setName", id: "a", name: "delayed answer" });
    const delayed = structuredClone(state.byHost.get(null)!);
    applyOnHost(null, "", { op: "setName", id: "a", name: "other window" });
    const other = state.byHost.get(null)!;
    localStorage.setItem("chord.names", JSON.stringify(other.names));
    localStorage.setItem("chord.sessionStoreAcked", JSON.stringify(other));
    emitChanged(null, delayed);
    await flushSessionStore();
    const saved = JSON.parse(localStorage.getItem("chord.sessionStoreAcked")!);
    expect(saved.names.a).toBe("delayed answer");
    expect(saved.versions.a).toBe(delayed.versions.a);
    stop(); reset(); state.updates = [];
    loadRemembered();
    const stopAgain = await followSessionStore();
    await flushSessionStore();
    expect(sessions.names.a).toBe("other window");
    expect(state.updates).toEqual([]);
    stopAgain();
  });

  it("bounds a long burst and flushes once at its end, without serializing unchanged mirrors", async () => {
    loadRemembered();
    const stop = await followSessionStore();
    await flushSessionStore();
    vi.useFakeTimers();
    const spy = vi.spyOn(Storage.prototype, "setItem");
    const json = vi.spyOn(JSON, "stringify");
    for (let i = 1; i <= 20; i++) {
      const data = structuredClone(state.byHost.get(null)!);
      data.revision = i;
      state.byHost.get(null)!.revision = i;
      emitChanged(null, data);
    }
    expect(spy).not.toHaveBeenCalled();
    expect(json).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(250);
    expect(spy).not.toHaveBeenCalled();
    applyOnHost(null, "", { op: "setName", id: "a", name: "first" });
    emitChanged(null, state.byHost.get(null)!);
    await vi.advanceTimersByTimeAsync(200);
    applyOnHost(null, "", { op: "setName", id: "a", name: "within interval" });
    emitChanged(null, state.byHost.get(null)!);
    await vi.advanceTimersByTimeAsync(50);
    expect(spy.mock.calls.filter(([key]) => key === "chord.sessionStoreAcked")).toHaveLength(1);
    applyOnHost(null, "", { op: "setName", id: "a", name: "second" });
    emitChanged(null, state.byHost.get(null)!);
    await flushSessionStore();
    expect(spy.mock.calls.filter(([key]) => key === "chord.sessionStoreAcked")).toHaveLength(2);
    spy.mockRestore(); json.mockRestore(); stop();
  });
});

it.runIf(Boolean(process.env.SESSION_STORE_BENCH))("synthetic answer benchmark", async () => {
  const n = Number(process.env.SESSION_STORE_BENCH);
  const data = empty();
  data.mine[LOCAL] = [];
  data.tokenVersions = {};
  for (let i = 0; i < n; i++) {
    const id = `session-${String(i).padStart(6, "0")}-aaaaaaaa-bbbb-cccc-dddddddddddd`;
    data.mine[LOCAL].push(id);
    data.names[id] = `Synthetic session title number ${i}`;
    data.tokens[id] = { token: `synthetic-token-${i}`, project: LOCAL };
    data.versions[id] = 1;
    data.tokenVersions[id] = 1;
  }
  state.byHost.set(null, data);
  localStorage.setItem("chord.sessionStoreHandedOver", '["local"]');
  localStorage.setItem("chord.mine", JSON.stringify(data.mine));
  localStorage.setItem("chord.names", JSON.stringify(data.names));
  localStorage.setItem("chord.tokens", JSON.stringify(data.tokens));
  localStorage.setItem("chord.sessionStoreAcked", JSON.stringify(data));
  loadRemembered();
  const stop = await followSessionStore();
  await flushSessionStore();
  let writes = 0, characters = 0;
  const original = Storage.prototype.setItem;
  const spy = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    writes++; characters += value.length;
    original.call(this, key, value);
  });
  const start = process.cpuUsage();
  for (let i = 0; i < 1000; i++) {
    data.revision++;
    data.names[data.mine[LOCAL][i]] = `Answer ${i}`;
    data.versions[data.mine[LOCAL][i]]++;
    emitChanged(null, data);
    await Promise.resolve();
  }
  await flushSessionStore();
  const elapsed = process.cpuUsage(start);
  process.stdout.write(JSON.stringify({ sessions: n, answers: 1000, writes, characters, cpuMs: (elapsed.user + elapsed.system) / 1000 }) + "\n");
  spy.mockRestore(); stop();
}, 1200000);
