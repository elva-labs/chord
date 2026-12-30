import { afterEach, beforeEach, expect, it, vi } from "vitest";
import {
  UNREAD_RUN,
  digestOf,
  flushWindowStorage,
  joinRecords,
  onStorageTrouble,
  openWindowStorage,
  recordsUnread,
  resetWindowStorage,
  windowStorage,
  type WindowRecord,
  type WindowRecordsWrite,
} from "$lib/windowStorage";

/** The core's database, which outlasts the window, and where a write to it
    is stopped. */
function database() {
  const disk: Record<string, WindowRecord> = {};
  const writes: WindowRecordsWrite[] = [];
  const db = {
    disk,
    writes,
    /** `before`: the window is gone before the write. `after`: the write is
        made and its answer never comes. */
    stop: null as "before" | "after" | "refused" | null,
    /** How the reads to come go, the first first; any after them answer. */
    reads: [] as ("refused" | "hung")[],
    setAside: null as string | null,
    asked: 0,
    text: (key: string) => disk[key]?.text ?? null,
    keeper: {
      read: async () => {
        db.asked += 1;
        const how = db.reads.shift();
        if (how === "refused") throw new Error("the database is locked");
        if (how === "hung") return new Promise<never>(() => {});
        return { records: structuredClone(disk), setAside: db.setAside };
      },
      write: async (write: WindowRecordsWrite) => {
        if (db.stop === "refused") throw new Error("the disk is full");
        if (db.stop === "before") return new Promise<void>(() => {});
        writes.push(structuredClone(write));
        for (const [key, record] of Object.entries(write.records))
          disk[key] = { text: record.text, taken: record.taken ?? disk[key]?.taken };
        if (db.stop === "after") return new Promise<void>(() => {});
      },
    },
  };
  return db;
}

/** A start of the window, the one before gone where it stood. */
async function start(db: ReturnType<typeof database>) {
  resetWindowStorage();
  const opened = openWindowStorage(db.keeper);
  await vi.advanceTimersByTimeAsync(10_000);
  await opened;
}

const sizeOf = () => Object.keys(localStorage).reduce((sum, key) => sum + key.length + localStorage.getItem(key)!.length, 0);

/** Holds `localStorage` to `limit` characters, as WebKit does to 5 MiB. */
function limited(limit: number) {
  const set = Storage.prototype.setItem;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key: string, text: string) {
    const had = this.getItem(key);
    if (sizeOf() - (had === null ? 0 : key.length + had.length) + key.length + text.length > limit)
      throw new DOMException("The quota has been exceeded.", "QuotaExceededError");
    set.call(this, key, text);
  });
}

/** What `localStorage` holds beside the mark that the core has records. */
const left = () => Object.keys(localStorage).filter((key) => key !== "chord.recordsInUse");

const names = (count: number) =>
  JSON.stringify(Object.fromEntries(Array.from({ length: count }, (_, n) => [`id-${n}`, `Work item ${n}`])));

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(console, "warn").mockImplementation(() => {});
});
afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  resetWindowStorage();
});

it("keeps everything in localStorage until there is a core to keep it", () => {
  windowStorage.setItem("chord.names", "{}");
  expect(localStorage.getItem("chord.names")).toBe("{}");
  windowStorage.removeItem("chord.names");
  expect(windowStorage.getItem("chord.names")).toBeNull();
});

it("empties a full storage of what grows and keeps every value", async () => {
  const db = database();
  localStorage.setItem("chord.layout", '{"pane":1}');
  localStorage.setItem("chord.names", names(1500));
  localStorage.setItem("chord.unheard-of", "kept as well");
  const held = names(1500);
  limited(sizeOf() + 10);
  await start(db);
  expect(left()).toEqual(["chord.layout"]);
  expect(windowStorage.getItem("chord.names")).toBe(held);
  expect(db.text("chord.names")).toBe(held);
  expect(db.text("chord.unheard-of")).toBe("kept as well");
  const more = names(3000);
  windowStorage.setItem("chord.names", more);
  windowStorage.setItem("chord.layout", '{"pane":2}');
  await vi.runAllTimersAsync();
  await start(db);
  expect(windowStorage.getItem("chord.names")).toBe(more);
  expect(localStorage.getItem("chord.layout")).toBe('{"pane":2}');
});

it.each([true, false])("says that the records are gone only where there were some (%s)", async (had) => {
  const db = database();
  if (had) windowStorage.setItem("chord.names", names(3));
  await start(db);
  for (const key of Object.keys(db.disk)) delete db.disk[key];
  for (const told of [had ? [["gone", null]] : [], []]) {
    await start(db);
    const heard = vi.fn();
    onStorageTrouble(heard);
    expect(heard.mock.calls).toEqual(told);
    windowStorage.setItem("chord.names", names(1));
    await vi.runAllTimersAsync();
  }
});

for (const stop of ["before", "after", "refused"] as const)
  it(`loses nothing when the window goes with the first write stopped (${stop})`, async () => {
    const db = database();
    localStorage.setItem("chord.names", names(20));
    localStorage.setItem("chord.media", '[{"id":"a"}]');
    db.stop = stop;
    await start(db);
    // Nothing leaves before the core has said it is on disk.
    expect(localStorage.getItem("chord.names")).toBe(names(20));
    expect(windowStorage.getItem("chord.names")).toBe(names(20));
    db.stop = null;
    await start(db);
    expect(db.text("chord.names")).toBe(names(20));
    expect(db.text("chord.media")).toBe('[{"id":"a"}]');
    expect(left()).toEqual([]);
  });

it("does not take a value in twice when its removal never reached the disk", async () => {
  const db = database();
  localStorage.setItem("chord.names", '{"a":"first"}');
  await start(db);
  windowStorage.setItem("chord.names", '{"a":"renamed"}');
  await vi.runAllTimersAsync();
  localStorage.setItem("chord.names", '{"a":"first"}');
  await start(db);
  expect(windowStorage.getItem("chord.names")).toBe('{"a":"renamed"}');
  expect(left()).toEqual([]);
});

it("takes in what the version before wrote since", async () => {
  const db = database();
  localStorage.setItem("chord.started", '{"lead":[{"id":"a"},{"id":"b","left":"done"}]}');
  localStorage.setItem("chord.open", '{"open":[1,2]}');
  await start(db);
  localStorage.setItem("chord.started", '{"lead":[{"id":"c"},{"id":"b"}],"other":[{"id":"d"}]}');
  localStorage.setItem("chord.open", '{"open":[3]}');
  await start(db);
  expect(JSON.parse(windowStorage.getItem("chord.started")!)).toEqual({
    lead: [{ id: "a" }, { id: "c" }, { id: "b" }],
    other: [{ id: "d" }],
  });
  expect(windowStorage.getItem("chord.open")).toBe('{"open":[3]}');
  expect(left()).toEqual([]);
});

it("joins a record entry by entry and never mixes two versions of one", () => {
  expect(
    joinRecords("chord.tokens", '{"a":{"token":"1","team":"x"},"b":{"token":"2"}}', '{"a":{"token":"3"}}'),
  ).toBe('{"a":{"token":"3"},"b":{"token":"2"}}');
  expect(
    joinRecords("chord.sessionStoreAcked", '{"names":{"a":"1"},"mine":{"/p":["a"]}}', '{"names":{"b":"2"},"mine":{"/p":["b"]}}'),
  ).toBe('{"names":{"a":"1","b":"2"},"mine":{"/p":["a","b"]}}');
  expect(joinRecords("chord.models", '[["a",1],["b",1]]', '[["a",2]]')).toBe('[["b",1],["a",2]]');
});

it("reads the conversations' text size before the core has answered", async () => {
  const db = database();
  await start(db);
  windowStorage.setItem("chord.textSize", "150");
  await flushWindowStorage();
  expect(db.disk).not.toHaveProperty(["chord.textSize"]);
  resetWindowStorage();
  expect(windowStorage.getItem("chord.textSize")).toBe("150");
});

it("moves a small value to the core when localStorage refuses it", async () => {
  const db = database();
  localStorage.setItem("chord.layout", "old");
  await start(db);
  limited(sizeOf() + 5);
  const heard = vi.fn();
  onStorageTrouble(heard);
  windowStorage.setItem("chord.layout", "x".repeat(100));
  expect(windowStorage.getItem("chord.layout")).toBe("x".repeat(100));
  await vi.runAllTimersAsync();
  expect(localStorage.getItem("chord.layout")).toBeNull();
  await start(db);
  expect(windowStorage.getItem("chord.layout")).toBe("x".repeat(100));
  expect(heard).not.toHaveBeenCalled();
});

it("says a refused write once and tells its caller where there is no core", () => {
  limited(5);
  const heard = vi.fn();
  onStorageTrouble(heard);
  for (let n = 0; n < 2; n++) expect(() => windowStorage.setItem("chord.names", names(3))).toThrow();
  expect(heard.mock.calls).toEqual([["full", null]]);
});

it("tries again when the core cannot write, and says so once", async () => {
  const db = database();
  await start(db);
  const heard = vi.fn();
  onStorageTrouble(heard);
  db.stop = "refused";
  windowStorage.setItem("chord.names", '{"a":"1"}');
  await vi.advanceTimersByTimeAsync(5000);
  windowStorage.setItem("chord.names", '{"a":"2"}');
  await vi.advanceTimersByTimeAsync(20_000);
  expect(heard.mock.calls).toEqual([["unsaved", null]]);
  db.stop = null;
  await vi.advanceTimersByTimeAsync(15_000);
  expect(db.text("chord.names")).toBe('{"a":"2"}');
});

const refused = ["refused", "refused", "refused"] as const;

it.each([["refused"], ["hung"], ["refused", "hung"]] as const)("asks again when a read fails (%s, %s)", async (...reads) => {
  const db = database();
  localStorage.setItem("chord.names", '{"a":"1"}');
  await start(db);
  db.reads = [...reads];
  await start(db);
  expect(windowStorage.getItem("chord.names")).toBe('{"a":"1"}');
  expect(recordsUnread()).toBe(false);
  expect(localStorage.getItem(UNREAD_RUN)).toBeNull();
});

it.each(["refused", "hung"] as const)("starts within ten seconds, says so and marks the run when every read is %s", async (how) => {
  const db = database();
  db.reads = Array(10).fill(how);
  const opened = vi.fn();
  void openWindowStorage(db.keeper).then(opened);
  await vi.advanceTimersByTimeAsync(10_000);
  expect(opened).toHaveBeenCalled();
  expect(db.asked).toBe(3);
  expect(recordsUnread()).toBe(true);
  expect(localStorage.getItem(UNREAD_RUN)).toBe("1");
  const heard = vi.fn();
  onStorageTrouble(heard);
  expect(heard.mock.calls).toEqual([["unread", null]]);
});

it("joins what a run that could not read them wrote, and replaces no record with it", async () => {
  const db = database();
  const latest = ["askDrafts", "folds", "later", "moveLines", "sent", "waiting"].map((key) => `chord.${key}`);
  for (const key of latest) localStorage.setItem(key, '{"a":"good"}');
  localStorage.setItem("chord.open", '{"open":[{"id":"x","at":1}],"active":"x"}');
  localStorage.setItem("chord.remoteShells", '[{"id":"x","at":1}]');
  localStorage.setItem("chord.started", '{"lead":[{"id":"a","name":"good"}]}');
  await start(db);
  db.reads = [...refused];
  await start(db);
  for (const key of latest) {
    expect(windowStorage.getItem(key)).toBeNull();
    windowStorage.setItem(key, '{"a":"begun from none","b":"new"}');
  }
  windowStorage.setItem("chord.open", '{"open":[{"id":"x","at":2},{"id":"y"}],"active":"y"}');
  windowStorage.setItem("chord.remoteShells", "[]");
  windowStorage.setItem("chord.started", '{"lead":[{"id":"a"},{"id":"b"}]}');
  await start(db);
  for (const key of latest) expect(JSON.parse(windowStorage.getItem(key)!)).toEqual({ a: "good", b: "new" });
  expect(JSON.parse(windowStorage.getItem("chord.open")!)).toEqual({ open: [{ id: "x", at: 1 }, { id: "y" }], active: "x" });
  expect(windowStorage.getItem("chord.remoteShells")).toBe('[{"id":"x","at":1}]');
  expect(JSON.parse(windowStorage.getItem("chord.started")!)).toEqual({ lead: [{ id: "a", name: "good" }, { id: "b" }] });
  // Taken in, the mark is gone, and the version before is newer again.
  expect(left()).toEqual([]);
  localStorage.setItem("chord.waiting", '{"c":"later"}');
  await start(db);
  expect(windowStorage.getItem("chord.waiting")).toBe('{"c":"later"}');
});

it("keeps the mark until what the run wrote is on disk", async () => {
  const db = database();
  localStorage.setItem("chord.waiting", '{"a":"good"}');
  await start(db);
  db.reads = [...refused];
  await start(db);
  windowStorage.setItem("chord.waiting", "{}");
  db.stop = "before";
  await start(db);
  expect(localStorage.getItem(UNREAD_RUN)).toBe("1");
  db.stop = null;
  await start(db);
  expect(db.text("chord.waiting")).toBe('{"a":"good"}');
  expect(left()).toEqual([]);
});

it("does not let a small choice made in such a run replace one the core keeps", async () => {
  const db = database();
  db.disk["chord.layout"] = { text: "kept by the core" };
  db.reads = [...refused];
  await start(db);
  windowStorage.setItem("chord.layout", "made since");
  await start(db);
  expect(windowStorage.getItem("chord.layout")).toBe("kept by the core");
});

it("writes no record in a run that could not be marked", async () => {
  const db = database();
  db.disk["chord.waiting"] = { text: '{"a":"good"}' };
  localStorage.setItem("chord.layout", "x".repeat(50));
  limited(sizeOf());
  db.reads = [...refused];
  await start(db);
  expect(localStorage.getItem(UNREAD_RUN)).toBeNull();
  expect(() => windowStorage.setItem("chord.waiting", "")).toThrow();
  vi.restoreAllMocks();
  expect(() => windowStorage.setItem("chord.waiting", "{}")).toThrow();
  await start(db);
  expect(windowStorage.getItem("chord.waiting")).toBe('{"a":"good"}');
});

it("tells once of a damaged file that was set aside", async () => {
  const db = database();
  db.setAside = "window.damaged-1.db";
  await start(db);
  const heard = vi.fn();
  onStorageTrouble(heard);
  expect(heard.mock.calls).toEqual([["damaged", "window.damaged-1.db"]]);
  expect(recordsUnread()).toBe(false);
});

it("lets a text that does not parse give way to one that does", () => {
  for (const key of ["chord.names", "chord.waiting"])
    for (const keptStands of [false, true]) {
      expect(joinRecords(key, "{cut off", '{"a":"1"}', keptStands)).toBe('{"a":"1"}');
      expect(joinRecords(key, '{"a":"1"}', "{cut off", keptStands)).toBe('{"a":"1"}');
    }
});

it("leaves a text another window wrote while the one before it was taken in", async () => {
  const db = database();
  localStorage.setItem("chord.names", '{"a":"1"}');
  const write = db.keeper.write;
  db.keeper.write = async (sent) => {
    await write(sent);
    localStorage.setItem("chord.names", '{"b":"2"}');
    db.keeper.write = write;
  };
  await start(db);
  expect(localStorage.getItem("chord.names")).toBe('{"b":"2"}');
  await start(db);
  expect(windowStorage.getItem("chord.names")).toBe('{"a":"1","b":"2"}');
  expect(left()).toEqual([]);
});

it("holds the start up for ten seconds at most when the first write is not answered", async () => {
  const db = database();
  localStorage.setItem("chord.names", '{"a":"1"}');
  db.stop = "after";
  const opened = vi.fn();
  void openWindowStorage(db.keeper).then(opened);
  await vi.advanceTimersByTimeAsync(9_900);
  expect(opened).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(200);
  expect(opened).toHaveBeenCalled();
});

it("writes what changed together in one write, and one write at a time", async () => {
  const db = database();
  await start(db);
  windowStorage.setItem("chord.names", "1");
  windowStorage.setItem("chord.sessionStoreAcked", "1");
  await Promise.resolve();
  windowStorage.setItem("chord.names", "2");
  windowStorage.setItem("chord.sessionStoreAcked", "2");
  await flushing();
  expect(db.writes.map(({ records }) => Object.keys(records).sort())).toEqual([
    ["chord.names", "chord.sessionStoreAcked"],
    ["chord.names", "chord.sessionStoreAcked"],
  ]);
  expect(db.writes[1].turn).toBeGreaterThan(db.writes[0].turn);
});

it("sends the last change as the page goes, though a write is under way", async () => {
  const db = database();
  await start(db);
  db.stop = "after";
  windowStorage.setItem("chord.names", "1");
  await vi.advanceTimersByTimeAsync(1);
  windowStorage.setItem("chord.names", "2");
  await vi.advanceTimersByTimeAsync(1);
  expect(db.text("chord.names")).toBe("1");
  window.dispatchEvent(new Event("pagehide"));
  await vi.advanceTimersByTimeAsync(1);
  expect(db.text("chord.names")).toBe("2");
});

it("takes a key away for good and lists the keys under a prefix", async () => {
  const db = database();
  localStorage.setItem("chord.stopEmpty.a", "1");
  await start(db);
  windowStorage.setItem("chord.stopEmpty.b", "1");
  windowStorage.removeItem("chord.stopEmpty.a");
  expect(windowStorage.keys("chord.stopEmpty.")).toEqual(["chord.stopEmpty.b"]);
  await flushing();
  await start(db);
  expect(windowStorage.getItem("chord.stopEmpty.a")).toBeNull();
});

it("tells texts apart that differ in one character", () => {
  const digests = ["", "a", "b", "ab", "ba", "é", names(50), names(51)].map(digestOf);
  expect(new Set(digests).size).toBe(digests.length);
});

async function flushing() {
  const done = flushWindowStorage();
  await vi.advanceTimersByTimeAsync(10);
  await done;
}
