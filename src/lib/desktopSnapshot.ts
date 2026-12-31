import type { SessionStoreData } from "$lib/core";

type Row = { arrivalClaim?: string; token?: string; id: string | null; project: string };
type Rows = { closed?: Record<string, string>; arrivals?: Record<string, string>; unstarted?: Row[]; open: Row[]; run?: string; savedAt?: number; partial?: boolean };
export type Snapshot = { rows: Rows; waiting: Record<string, unknown>; models?: unknown; limits?: Record<string, { readsOnly?: boolean; mode?: string; most?: string }>; starters?: Record<string, string>; links?: Record<string, boolean> };

export function installedWindow(dev: boolean, fake: boolean) {
  return !dev || fake;
}

/** Whether a page is the welcome or About, small windows of their own that
    can be open while the main window loads. */
export function smallWindow(pathname: string) {
  return /^\/(welcome|about)\b/.test(pathname);
}

/** An older release rewrites the open record without a timestamp. A run
    different from the one that stamped the mirror identifies that write. */
export function newerWindow(window: Rows | undefined, core: Rows | undefined, mirroredRun: string | null) {
  if (!window) return false;
  if (!core) return true;
  if (window.partial) return false;
  if (window.savedAt === undefined && window.run && mirroredRun && mirroredRun !== window.run)
    return true;
  return (window.savedAt ?? 0) > (core.savedAt ?? 0);
}

/** Keep work the window never got to restore. Only rows actually loaded
    by this window can subsequently be removed by closing them here. */
function tokens(rows: Rows) {
  return [...rows.open, ...(rows.unstarted ?? [])].flatMap(row =>
    row.token ? [JSON.stringify([row.project, row.token])] : []);
}

function identities(rows: Rows) {
  return [...rows.open.map(row => row.id), ...tokens(rows)];
}

function retain(previous: Snapshot, next: Snapshot, loaded: Set<string | null>): Snapshot {
  const known = new Set([...loaded, ...identities(next.rows)]);
  // A partial mirror from an older window has only the receipt.
  const present = new Set(tokens(next.rows));
  const closed = (row: Row) => {
    if (!row.token) return false;
    const claim = next.rows.closed?.[row.token] ?? next.rows.arrivals?.[row.token];
    return !!claim && claim === (row.arrivalClaim ?? previous.rows.arrivals?.[row.token]) &&
      !present.has(JSON.stringify([row.project, row.token]));
  };
  const unstarted = [...next.rows.unstarted ?? [], ...(previous.rows.unstarted ?? []).filter(row =>
    !closed(row) && !known.has(JSON.stringify([row.project, row.token])))];
  const absent = previous.rows.open.filter(row => !closed(row) && !known.has(row.id));
  const waiting = Object.entries(previous.waiting).filter(([id]) => !known.has(id));
  const models = new Map<string, unknown>();
  for (const list of [previous.models, next.models]) {
    if (Array.isArray(list)) for (const entry of list)
      if (Array.isArray(entry) && typeof entry[0] === "string") models.set(entry[0], entry);
  }
  return {
    rows: { ...next.rows, ...(previous.rows.arrivals ? { arrivals: { ...previous.rows.arrivals, ...next.rows.arrivals } } : {}), ...(unstarted.length ? { unstarted } : {}), open: [...next.rows.open, ...absent] },
    waiting: { ...Object.fromEntries(waiting), ...next.waiting },
    models: [...models.values()],
    starters: next.starters,
    links: next.links,
  };
}

export interface DesktopIO {
  read(): Promise<SessionStoreData>;
  write(snapshot: Snapshot): Promise<void>;
  mirror(snapshot: Snapshot): void;
  valid(value: unknown): value is Snapshot;
}

/** A single writer for the installed window. While the core is busy only
    the newest complete snapshot waits behind the one being written. */
export async function desktopWriter(io: DesktopIO, window: Snapshot | undefined, mirroredRun: string | null) {
  let data: SessionStoreData | undefined;
  try {
    data = await io.read();
  } catch {
    // The next save retries the read before replacing anything.
  }
  let disk = io.valid(data?.desktop) ? data.desktop : undefined;
  const preferWindow = newerWindow(window?.rows, disk?.rows, mirroredRun);
  let initial = preferWindow ? window : disk;
  if (window?.rows.partial && disk) initial = retain(disk, window, new Set());
  // Only rows restored while the disk was unavailable can need a close
  // carried across another restart. A new claim replaces the old one.
  const closes = new Map(Object.entries(initial?.rows.closed ?? {}));
  let claims = new Map<string, string>();
  function track(rows: Rows, writing: boolean) {
    const open = new Map<string, string>();
    for (const row of [...rows.open, ...(rows.unstarted ?? [])]) {
      if (!row.token) continue;
      const claim = rows.arrivals?.[row.token] ?? row.arrivalClaim ?? claims.get(row.token);
      if (claim) {
        if (writing) row.arrivalClaim = claim;
        open.set(row.token, claim);
      }
    }
    claims = open;
  }
  if (initial) track(initial.rows, false);
  if (!data) for (const [token, claim] of claims) closes.set(token, claim);
  const loaded = new Set(initial && identities(initial.rows));
  let stamp = Math.max(window?.rows.savedAt ?? 0, disk?.rows.savedAt ?? 0);
  let previous: string | undefined;
  let pending: Snapshot | undefined;
  let writing: Promise<void> | undefined;
  let recovery: Snapshot | undefined;

  function mirror(snapshot: Snapshot) {
    try {
      io.mirror(snapshot);
    } catch {
      // The independent core copy can still keep the rows and arrivals.
    }
  }

  async function drain() {
    let retry: Snapshot | undefined;
    while (pending) {
      const current = pending;
      pending = undefined;
      try {
        if (!data) {
          const found = await io.read();
          disk = io.valid(found.desktop) ? found.desktop : undefined;
          if (disk && !newerWindow(window?.rows, disk.rows, mirroredRun)) {
            recovery = disk;
            // Keep the identities already restored from the mirror.
          }
          data = found;
        }
        const complete = recovery ? retain(recovery, current, loaded) : current;
        if (complete.rows.partial) {
          delete complete.rows.partial;
          delete complete.rows.closed;
          complete.rows.savedAt = stamp = Math.max(stamp, disk?.rows.savedAt ?? 0) + 1;
          mirror(complete);
        }
        await io.write(complete);
      } catch {
        // Retry a transient failure once unless a newer save supersedes it.
        if (!pending && retry !== current) {
          retry = current;
          pending = current;
          continue;
        }
        previous = undefined;
        console.warn("Could not save open sessions");
      }
    }
    writing = undefined;
  }

  function save(snapshot: Snapshot) {
    const text = JSON.stringify(snapshot);
    if (text === previous) return writing;
    for (const id of tokens(snapshot.rows)) loaded.add(id);
    previous = text;
    const next: Snapshot = JSON.parse(text);
    next.rows.savedAt = stamp = Math.max(Date.now(), stamp + 1);
    track(next.rows, true);
    if (!data) {
      next.rows.partial = true;
      for (const [token, claim] of closes) {
        const receipt = next.rows.arrivals?.[token];
        if (receipt && receipt !== claim) closes.delete(token);
        else if (!claims.has(token)) (next.rows.closed ??= {})[token] = claim;
      }
    } else closes.clear();
    pending = next;
    mirror(recovery ? retain(recovery, next, loaded) : next);
    writing ??= Promise.resolve().then(drain);
    return writing;
  }
  return { initial, data, preferWindow, save };
}
