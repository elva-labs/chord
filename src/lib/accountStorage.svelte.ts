/**
 * Sessions storage in the Chord account: conversations and work snapshots
 * counted together against one storage limit.
 *
 * The core fetches usage, limits, retention and the stream list from the
 * account API; this store holds the latest read (falling back to the
 * overview's cached copy), computes the Free space preview and recent
 * evictions, and dispatches retention and eviction calls.
 */
import { chordAccount } from "$lib/chordAccount.svelte";
import { core, type AccountStorage, type StoredStream } from "$lib/core";

/** Default free-space limit when the server has not reported one (1 GiB). */
export const DEFAULT_STORAGE_LIMIT_BYTES = 1024 * 1024 * 1024;

/** Choices for "Free space now" in days, matching the mockup order. */
export type EvictAgeDays = 365 | 90 | 30;

export const EVICT_AGES: { days: EvictAgeDays; label: string; short: string }[] = [
  { days: 365, label: "Older than a year", short: "a year" },
  { days: 90, label: "Older than 3 months", short: "3 months" },
  { days: 30, label: "Older than a month", short: "a month" },
];

export const RETENTION_OPTIONS: { value: string; days: number | null; label: string }[] = [
  { value: "", days: null, label: "Until space runs out" },
  { value: "365", days: 365, label: "A year" },
  { value: "90", days: 90, label: "3 months" },
  { value: "30", days: 30, label: "A month" },
];

export const accountStorage = $state({
  /** Latest storage fetched directly, or null to read from overview. */
  loaded: null as AccountStorage | null,
  /** A fetch is in flight. */
  loading: false,
  /** A retention change or eviction is in flight. */
  busy: false,
  /** Why the last storage call failed. */
  error: null as string | null,
});

let loadingStreams = false;
let requestGen = 0;
let appliedGen = 0;
let appliedStreamsGen = 0;

export function resetStorage(): void {
  loadingStreams = false;
  requestGen = 0;
  appliedGen = 0;
  appliedStreamsGen = 0;
  accountStorage.loaded = null;
  accountStorage.loading = false;
  accountStorage.busy = false;
  accountStorage.error = null;
}

/** Current storage view: prefer overview once populated, otherwise latest direct load. */
export function currentStorage(): AccountStorage | null {
  if (!chordAccount.overview.signedIn) return null;
  return chordAccount.overview.storage ?? accountStorage.loaded;
}

/** Formats a byte count cleanly (`0 B`, `42 KB`, `1.2 MB`, `312 MB`, `1 GB`). */
export function formatBytes(bytes: number): string {
  const safe = Math.max(0, bytes);
  if (safe === 0) return "0 B";
  const KiB = 1024;
  const MiB = 1024 * KiB;
  const GiB = 1024 * MiB;
  if (safe < KiB) return `${Math.round(safe)} B`;
  if (safe < MiB) return `${Math.max(1, Math.round(safe / KiB))} KB`;
  if (safe < GiB) {
    const mb = safe / MiB;
    return mb < 10 ? `${mb.toFixed(1).replace(/\.0$/, "")} MB` : `${Math.round(mb)} MB`;
  }
  const gb = safe / GiB;
  return `${gb.toFixed(1).replace(/\.0$/, "")} GB`;
}

/** Closed-fold summary of the retention rule. */
export function retentionSummary(days: number | null): string {
  if (days === null) return "Oldest leave first";
  if (days === 365) return "Keep for a year";
  if (days === 90) return "Keep for 3 months";
  if (days === 30) return "Keep for a month";
  return `Keep for ${days} days`;
}

/** Whether the storage bar is at or over its limit. */
export function isStorageFull(storage: AccountStorage): boolean {
  return storage.limitBytes > 0 && storage.usedBytes >= storage.limitBytes;
}

/** Streams removed within the last 7 days, for the limit-reached strip. */
export function evictedThisWeek(storage: AccountStorage, nowMs: number): StoredStream[] {
  const weekAgoSec = Math.floor(nowMs / 1000) - 7 * 86_400;
  return storage.streams.filter((stream) => stream.removedAt !== null && stream.removedAt >= weekAgoSec);
}

/** Preview of what "Free space now" would remove for `ageDays`. */
export function freePreview(
  storage: AccountStorage,
  ageDays: EvictAgeDays,
  nowMs: number,
): { count: number; bytes: number; cutoffSec: number } {
  const cutoffSec = Math.floor(nowMs / 1000) - ageDays * 86_400;
  let count = 0;
  let bytes = 0;
  for (const stream of storage.streams) {
    if (stream.removedAt === null && stream.lastUpload < cutoffSec) {
      count += 1;
      bytes += stream.bytes;
    }
  }
  return { count, bytes, cutoffSec };
}

/** Percentage widths for the meter bar, splitting kept and leaving portions. */
export function barWidths(
  usedBytes: number,
  limitBytes: number,
  leavingBytes: number,
): { keptPct: number; leavingPct: number } {
  const limit = limitBytes > 0 ? limitBytes : DEFAULT_STORAGE_LIMIT_BYTES;
  const clampedUsed = Math.min(Math.max(0, usedBytes), limit);
  const clampedLeaving = Math.min(Math.max(0, leavingBytes), clampedUsed);
  const keptPct = ((clampedUsed - clampedLeaving) / limit) * 100;
  const leavingPct = (clampedLeaving / limit) * 100;
  return { keptPct, leavingPct };
}

/** Date of the newest stream among `evicted`, as "3 July". */
export function evictedBeforeLabel(evicted: StoredStream[]): string | null {
  if (evicted.length === 0) return null;
  const newestUpload = Math.max(...evicted.map((stream) => stream.lastUpload));
  if (newestUpload <= 0) return null;
  return new Date(newestUpload * 1000).toLocaleDateString([], { day: "numeric", month: "long" });
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export async function loadStorage(includeStreams = false): Promise<void> {
  const fn = core().accountStorage;
  if (fn === undefined) return;
  if (accountStorage.loading && (!includeStreams || loadingStreams)) return;
  const gen = ++requestGen;
  accountStorage.loading = true;
  if (includeStreams) loadingStreams = true;
  try {
    const view = await fn(includeStreams);
    if (gen < appliedGen || (!includeStreams && (loadingStreams || appliedStreamsGen > gen))) return;
    appliedGen = gen;
    if (includeStreams) appliedStreamsGen = gen;
    accountStorage.loaded = view;
    if (chordAccount.overview.signedIn) {
      chordAccount.overview = { ...chordAccount.overview, storage: view };
    }
    accountStorage.error = null;
  } catch (error) {
    if (gen < appliedGen) return;
    accountStorage.error = errorText(error);
  } finally {
    if (includeStreams) loadingStreams = false;
    if (!loadingStreams && gen >= requestGen) accountStorage.loading = false;
  }
}

export async function setRetention(days: number | null): Promise<void> {
  const fn = core().accountStorageRetention;
  if (fn === undefined || accountStorage.busy) return;
  accountStorage.busy = true;
  accountStorage.error = null;
  try {
    const view = await fn(days);
    accountStorage.loaded = view;
    chordAccount.overview = { ...chordAccount.overview, storage: view };
  } catch (error) {
    accountStorage.error = errorText(error);
  } finally {
    accountStorage.busy = false;
  }
}

export async function evictOlderThan(cutoffSec: number): Promise<boolean> {
  const fn = core().accountStorageEvict;
  if (fn === undefined || accountStorage.busy) return false;
  accountStorage.busy = true;
  accountStorage.error = null;
  try {
    const view = await fn(cutoffSec);
    accountStorage.loaded = view;
    chordAccount.overview = { ...chordAccount.overview, storage: view };
    return true;
  } catch (error) {
    accountStorage.error = errorText(error);
    return false;
  } finally {
    accountStorage.busy = false;
  }
}
