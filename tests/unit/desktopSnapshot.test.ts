import { describe, expect, it, vi } from "vitest";
import { desktopWriter, type DesktopIO, type Snapshot } from "$lib/desktopSnapshot";

function snapshot(run: string, savedAt?: number): Snapshot {
  return {
    rows: { run, savedAt, open: [{ id: run, project: "/p" }] },
    waiting: { [run]: { unread: true } },
    models: [[run, "claude-code", "opus", null]],
  };
}

function storage() {
  const desktop = snapshot("installed", 20);
  const read = vi.fn(async () => ({
    desktop, version: 1, mine: {}, names: {}, tokens: {}, ownNames: [], placeholderNames: [],
  }));
  const write = vi.fn(async (_next: Snapshot) => {});
  const mirror = vi.fn((_next: Snapshot) => {});
  const valid = (value: unknown): value is Snapshot => value != null;
  return { read, write, mirror, valid } satisfies DesktopIO;
}

describe("desktop recovery", () => {
  it("uses the newer complete copy and recognizes an intervening downgrade", async () => {
    const io = storage();
    expect((await desktopWriter(io, snapshot("lost", 10), "lost")).initial?.rows.run).toBe("installed");
    expect((await desktopWriter(io, snapshot("latest", 30), "latest")).initial?.rows.run).toBe("latest");
    expect((await desktopWriter(io, snapshot("older-release"), "installed")).initial?.rows.run).toBe("older-release");
  });

  it("preserves unloaded rows and their marks after a failed read, even when the window starts empty", async () => {
    const io = storage();
    io.read.mockRejectedValueOnce(new Error("unreadable"));
    const writer = await desktopWriter(io, undefined, null);
    await writer.save({ rows: { open: [] }, waiting: {} });
    expect(io.write.mock.calls[0][0].rows.open.map(row => row.id)).toEqual(["installed"]);
    await writer.save(snapshot("new"));
    const saved = io.write.mock.calls[1][0];
    expect(saved.rows.open.map(row => row.id)).toEqual(["new", "installed"]);
    expect(Object.keys(saved.waiting).sort()).toEqual(["installed", "new"]);
    expect(saved.models).toHaveLength(2);
  });

  it("merges unstarted rows by project and token and keeps a closed row closed", async () => {
    const io = storage();
    const data = await io.read();
    const one = { id: null, project: "/p", token: "same" };
    const other = { ...one, project: "/q" };
    Object.assign(data.desktop.rows, { unstarted: [one, other] });
    io.read.mockRejectedValueOnce(new Error("busy"));
    const writer = await desktopWriter(io, undefined, null);
    await writer.save({ rows: { open: [], unstarted: [one] }, waiting: {} });
    expect(io.write.mock.calls[0][0].rows.unstarted).toEqual([one, other]);
    await writer.save({ rows: { open: [] }, waiting: {} });
    expect(io.write.mock.calls[1][0].rows.unstarted).toEqual([other]);
  });

  it("keeps a closed arrival out of a partial mirror and the next disk write", async () => {
    const io = storage();
    const disk = (await io.read()).desktop;
    const arrived = { id: "conv", project: "/p", token: "session" };
    disk.rows.open.push(arrived);
    disk.rows.arrivals = { session: "claim" };
    const closed: Snapshot = { rows: { open: [], partial: true, arrivals: { session: "claim" }, savedAt: 30 }, waiting: {} };
    const restored = await desktopWriter(io, closed, null);
    expect(restored.initial?.rows.open.map(row => row.id)).toEqual(["installed"]);
    io.read.mockRejectedValueOnce(new Error("busy"));
    const retry = await desktopWriter(io, closed, null);
    await retry.save(closed);
    expect(io.write.mock.calls[0][0].rows.open.map(row => row.id)).toEqual(["installed"]);
  });

  it("keeps a close after Undo and its receipt expire, only for the original claim", async () => {
    const io = storage();
    const disk = (await io.read()).desktop;
    const arrived = { id: "conv", project: "/p", token: "session" };
    disk.rows.open.push(arrived);
    disk.rows.arrivals = { session: "first" };
    io.read.mockRejectedValue(new Error("offline"));
    const writer = await desktopWriter(io, disk, null);
    await writer.save({ rows: { open: [arrived] }, waiting: {} });
    const restart = await desktopWriter(io, io.mirror.mock.calls.at(-1)![0], null);
    await restart.save({ rows: { open: [] }, waiting: {} });
    const partial = io.mirror.mock.calls.at(-1)![0];
    io.read.mockResolvedValue({ ...(await storage().read()), desktop: disk });
    const recovered = await desktopWriter(io, partial, null);
    expect(recovered.initial?.rows.open.map(row => row.id)).toEqual(["installed"]);
    await recovered.save({ rows: { open: [] }, waiting: {} });
    expect(io.write.mock.calls.at(-1)![0].rows).not.toHaveProperty("closed");
    disk.rows.arrivals = { session: "second" };
    expect((await desktopWriter(io, partial, null)).initial?.rows.open).toContainEqual(arrived);
  });

  it("recovers a failed write from the same stamped window copy", async () => {
    const io = storage();
    io.write.mockRejectedValueOnce(new Error("unavailable"));
    const writer = await desktopWriter(io, undefined, null);
    await writer.save(snapshot("new"));
    const saved = io.mirror.mock.calls[0][0];
    expect(saved).toEqual(io.write.mock.calls[0][0]);
    expect((await desktopWriter(io, saved, "new")).initial?.rows.run).toBe("new");
  });

  it("keeps a closed arrival on disk when the mirror fails and the first write is busy", async () => {
    const io = storage();
    io.mirror.mockImplementation(() => { throw new Error("storage full"); });
    io.write.mockRejectedValueOnce(new Error("busy"));
    const writer = await desktopWriter(io, undefined, null);
    await writer.save({ rows: { open: [], arrivals: { session: "claim" } }, waiting: {} });
    expect(io.write).toHaveBeenCalledTimes(2);
    expect(io.write.mock.calls[1][0].rows).toMatchObject({ open: [], arrivals: { session: "claim" } });
  });

  it("writes just the latest change behind a slow write", async () => {
    const io = storage();
    let finish!: () => void;
    io.write.mockImplementationOnce(() => new Promise<void>(resolve => { finish = resolve; }));
    const writer = await desktopWriter(io, undefined, null);
    const done = writer.save(snapshot("one"));
    await Promise.resolve();
    writer.save(snapshot("two"));
    writer.save(snapshot("three"));
    finish();
    await done;
    expect(io.write.mock.calls.map(([copy]) => copy.rows.run)).toEqual(["one", "three"]);
  });
});
