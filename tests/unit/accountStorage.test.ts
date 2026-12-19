import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SIGNED_OUT, type AccountStorage, type StoredStream } from "$lib/core";
import { adoptOverview, chordAccount, reset } from "$lib/chordAccount.svelte";
import {
  accountStorage,
  barWidths,
  currentStorage,
  evictOlderThan,
  evictedBeforeLabel,
  evictedThisWeek,
  formatBytes,
  freePreview,
  isStorageFull,
  loadStorage,
  resetStorage,
  retentionSummary,
  setRetention,
} from "$lib/accountStorage.svelte";

const DAY = 86_400;
const NOW_MS = Date.UTC(2026, 11, 6, 12, 0, 0);
const NOW_SEC = Math.floor(NOW_MS / 1000);
const MB = 1024 * 1024;
const GB = 1024 * MB;

const fake = {
  calls: [] as unknown[][],
  storage: null as AccountStorage | null,
  fail: null as string | null,
  onStorage: null as ((includeStreams: boolean) => Promise<AccountStorage>) | null,
};

vi.mock("$lib/core", async (original) => ({
  ...(await original<typeof import("$lib/core")>()),
  core: () => withLoginCore({
    // Continuing another machine's session: nothing waits, nothing is elsewhere.
    accountContinueChecks: async () => {
      throw new Error("That session is not on another machine");
    },
    accountContinue: async () => ({ outcome: "refused", lines: [] }),
    accountContinueCancel: async () => {},
    onAccountContinueProgress: async () => () => {},
    accountContinueClaim: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountContinueUndo: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountContinueForget: async () => {
      throw new Error("Nothing waits on that session's home");
    },
    accountTakeNewerWork: async () => {
      throw new Error("That session did not go on on another machine");
    },
    accountContinueWaiting: async () => [],
    accountStorage: async (includeStreams = false) => {
      if (fake.onStorage !== null) return fake.onStorage(includeStreams);
      if (fake.fail !== null) throw new Error(fake.fail);
      return (
        fake.storage ?? {
          usedBytes: 0,
          limitBytes: GB,
          retentionDays: null,
          streams: [],
        }
      );
    },
    accountStorageRetention: async (days: number | null) => {
      fake.calls.push(["retention", days]);
      if (fake.fail !== null) throw new Error(fake.fail);
      const next = { ...(fake.storage ?? { usedBytes: 0, limitBytes: GB, retentionDays: null, streams: [] }), retentionDays: days };
      fake.storage = next;
      return next;
    },
    accountStorageEvict: async (olderThan: number) => {
      fake.calls.push(["evict", olderThan]);
      if (fake.fail !== null) throw new Error(fake.fail);
      const current = fake.storage ?? { usedBytes: 0, limitBytes: GB, retentionDays: null, streams: [] };
      let usedBytes = 0;
      const streams = current.streams.map((s) => {
        if (s.removedAt === null && s.lastUpload < olderThan) return { ...s, bytes: 0, removedAt: NOW_SEC };
        if (s.removedAt === null) usedBytes += s.bytes;
        return s;
      });
      const next = { ...current, usedBytes, streams };
      fake.storage = next;
      return next;
    },
  }),
}));

function stream(fields: Partial<StoredStream> = {}): StoredStream {
  return {
    id: "s1",
    bytes: 10 * MB,
    lastUpload: NOW_SEC - 5 * DAY,
    removedAt: null,
    ...fields,
  };
}

function storage(fields: Partial<AccountStorage> = {}): AccountStorage {
  return {
    usedBytes: 312 * MB,
    limitBytes: GB,
    retentionDays: null,
    streams: [],
    ...fields,
  };
}

beforeEach(() => {
  reset();
  resetStorage();
  fake.calls = [];
  fake.storage = null;
  fake.fail = null;
  fake.onStorage = null;
});

describe("storage formatting and calculations", () => {
  it("formats byte counts concisely across units", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(-5)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(42 * 1024)).toBe("42 KB");
    expect(formatBytes(Math.round(1.4 * MB))).toBe("1.4 MB");
    expect(formatBytes(312 * MB)).toBe("312 MB");
    expect(formatBytes(GB)).toBe("1 GB");
    expect(formatBytes(Math.round(1.5 * GB))).toBe("1.5 GB");
  });

  it("summarises the retention rule for the closed fold", () => {
    expect(retentionSummary(null)).toBe("Oldest leave first");
    expect(retentionSummary(365)).toBe("Keep for a year");
    expect(retentionSummary(90)).toBe("Keep for 3 months");
    expect(retentionSummary(30)).toBe("Keep for a month");
    expect(retentionSummary(14)).toBe("Keep for 14 days");
  });

  it("detects full storage and recent evictions within 7 days", () => {
    expect(isStorageFull(storage({ usedBytes: GB - 1, limitBytes: GB }))).toBe(false);
    expect(isStorageFull(storage({ usedBytes: GB, limitBytes: GB }))).toBe(true);
    expect(isStorageFull(storage({ usedBytes: 0, limitBytes: 0 }))).toBe(false);

    const view = storage({
      streams: [
        stream({ id: "recent", bytes: 0, lastUpload: NOW_SEC - 60 * DAY, removedAt: NOW_SEC - 2 * DAY }),
        stream({ id: "old", bytes: 0, lastUpload: NOW_SEC - 90 * DAY, removedAt: NOW_SEC - 10 * DAY }),
        stream({ id: "live", bytes: 50 * MB, lastUpload: NOW_SEC - 1 * DAY, removedAt: null }),
      ],
    });
    const evicted = evictedThisWeek(view, NOW_MS);
    expect(evicted.map((s) => s.id)).toEqual(["recent"]);
    expect(evictedBeforeLabel(evicted)).toBeTruthy();
    expect(evictedBeforeLabel([])).toBeNull();
  });

  it("computes the Free space now preview and meter bar widths", () => {
    const view = storage({
      usedBytes: 260 * MB,
      limitBytes: GB,
      streams: [
        stream({ id: "fresh", bytes: 100 * MB, lastUpload: NOW_SEC - 10 * DAY }),
        stream({ id: "old-40", bytes: 80 * MB, lastUpload: NOW_SEC - 40 * DAY }),
        stream({ id: "old-120", bytes: 80 * MB, lastUpload: NOW_SEC - 120 * DAY }),
        stream({ id: "already-gone", bytes: 0, lastUpload: NOW_SEC - 200 * DAY, removedAt: NOW_SEC - DAY }),
      ],
    });

    const thirty = freePreview(view, 30, NOW_MS);
    expect(thirty.count).toBe(2);
    expect(thirty.bytes).toBe(160 * MB);
    expect(thirty.cutoffSec).toBe(NOW_SEC - 30 * DAY);

    const ninety = freePreview(view, 90, NOW_MS);
    expect(ninety.count).toBe(1);
    expect(ninety.bytes).toBe(80 * MB);

    const year = freePreview(view, 365, NOW_MS);
    expect(year.count).toBe(0);
    expect(year.bytes).toBe(0);

    const widths = barWidths(512 * MB, GB, 256 * MB);
    expect(widths.keptPct).toBeCloseTo(25);
    expect(widths.leavingPct).toBeCloseTo(25);
  });
});

describe("storage actions", () => {
  it("loads storage, changes retention, and evicts streams older than the cutoff", async () => {
    adoptOverview({ ...SIGNED_OUT, seq: 1, signedIn: true, keys: "held", storage: null });
    fake.storage = storage({
      usedBytes: 200 * MB,
      streams: [
        stream({ id: "old", bytes: 150 * MB, lastUpload: NOW_SEC - 45 * DAY }),
        stream({ id: "new", bytes: 50 * MB, lastUpload: NOW_SEC - 2 * DAY }),
      ],
    });

    await loadStorage();
    expect(currentStorage()?.usedBytes).toBe(200 * MB);

    await setRetention(90);
    expect(fake.calls).toEqual([["retention", 90]]);
    expect(chordAccount.overview.storage?.retentionDays).toBe(90);

    const cutoff = NOW_SEC - 30 * DAY;
    const ok = await evictOlderThan(cutoff);
    expect(ok).toBe(true);
    expect(fake.calls).toEqual([
      ["retention", 90],
      ["evict", cutoff],
    ]);
    expect(chordAccount.overview.storage?.usedBytes).toBe(50 * MB);
    expect(accountStorage.error).toBeNull();
  });

  it("surfaces errors when storage calls fail", async () => {
    adoptOverview({ ...SIGNED_OUT, seq: 1, signedIn: true, keys: "held", storage: null });
    fake.fail = "offline";
    await loadStorage();
    expect(accountStorage.error).toBe("offline");
    const ok = await evictOlderThan(NOW_SEC - 30 * DAY);
    expect(ok).toBe(false);
    expect(accountStorage.error).toBe("offline");
  });

  it("ignores a slow summary response that lands after a newer streams response", async () => {
    adoptOverview({ ...SIGNED_OUT, seq: 1, signedIn: true, keys: "held", storage: null });
    let resolveSummary!: (view: AccountStorage) => void;
    const streamsView = storage({
      usedBytes: 120 * MB,
      streams: [stream({ id: "s-1", bytes: 120 * MB, lastUpload: NOW_SEC - 40 * DAY })],
    });
    fake.onStorage = (includeStreams) => {
      if (!includeStreams) {
        return new Promise<AccountStorage>((resolve) => {
          resolveSummary = resolve;
        });
      }
      return Promise.resolve(streamsView);
    };

    const summaryPromise = loadStorage(false);
    const streamsPromise = loadStorage(true);
    await streamsPromise;
    expect(currentStorage()?.streams).toHaveLength(1);

    resolveSummary(storage({ usedBytes: 120 * MB, streams: [] }));
    await summaryPromise;
    expect(currentStorage()?.streams).toHaveLength(1);
    expect(accountStorage.loading).toBe(false);
  });
});
