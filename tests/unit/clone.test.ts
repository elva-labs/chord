import { beforeEach, expect, it, vi } from "vitest";
import type { CloneCheck, CloneJob, Core } from "$lib/core";
import { withLoginCore } from "../fakeLogins";
import { cancelClone, clones, diagnostic, dismissClone, receiveClone, refreshClones } from "$lib/cloneJobs.svelte";
import {
  checkClone, clone, cloneFinished, closeRemote, inspectTarget, loadClone, openNewProject,
  pickClone, queryClone, remote, setupClone, usePlace,
} from "$lib/remote.svelte";
import { reset, workspace } from "$lib/workspace.svelte";

const url = "https://github.com/team/sample";
const address = { host: "github.com", path: "team/sample", remote: "github.com/team/sample", ssh: "", https: url, first: null };
const check = vi.fn<Core["cloneCheck"]>();
const trust = vi.fn<Core["cloneTrust"]>();
const parse = vi.fn(async () => address);
const target = vi.fn<Core["cloneTarget"]>();
const key = vi.fn<Core["clonePublicKey"]>();
const make = vi.fn<Core["cloneMakeKey"]>();
const jobs = vi.fn<Core["cloneJobs"]>();
const cancel = vi.fn<Core["cloneCancel"]>();
vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    cloneCheck: check, cloneTrust: trust, cloneParse: parse, cloneTarget: target,
    clonePublicKey: key, cloneMakeKey: make, cloneJobs: jobs, cloneCancel: cancel,
    projectInfo: async (path: string) => ({ path, name: "sample", isGit: true, repository: path }),
  }),
}));

const unknown = { state: "unknownKey", host: "github.com", port: 22, fingerprint: "example", url, published: true } as const;

beforeEach(async () => {
  vi.clearAllMocks();
  reset();
  openNewProject();
  remote.choice = "clone";
  check.mockResolvedValue({ state: "readable", url });
  target.mockResolvedValue("absent");
  await loadClone();
  await queryClone("team/sample");
});

it("checks again under the new parent and ignores the earlier result", async () => {
  let answer!: (result: CloneCheck) => void;
  check.mockReturnValueOnce(new Promise(resolve => answer = resolve)).mockResolvedValueOnce(unknown);
  const old = pickClone();
  expect(check).toHaveBeenCalledWith("", "team/sample", "/home/user");
  usePlace("/work");
  await vi.waitFor(() => expect(clone.answer).toEqual(unknown));
  answer({ state: "unreachable" });
  await old;
  expect(clone.answer).toEqual(unknown);
  await checkClone(true);
  expect(trust).toHaveBeenCalledWith("", unknown, "/work");
  expect(check).toHaveBeenLastCalledWith("", "team/sample", "/work");
  expect(target).toHaveBeenCalledWith("/work", "sample", url);
});

it("does not accept an obsolete name check or submit a reserved folder", async () => {
  await pickClone();
  let resolve!: (target: "same") => void;
  target.mockReturnValueOnce(new Promise(done => resolve = done));
  const old = inspectTarget("first");
  await inspectTarget("second");
  resolve("same");
  await old;
  expect(clone.target).toBe("absent");
  await inspectTarget(".GIT");
  expect(clone.target).toBeNull();
  expect(clone.targetError).toBeTruthy();
});

it("keeps credentials out of the field, the relay and diagnostics", async () => {
  parse.mockClear();
  for (const raw of ["https://example@forge.test/a/b", "https://user:example@forge.test/a/b", "ssh://user:example@forge.test/a/b"]) {
    await queryClone(raw);
    expect(clone.query).toBe("");
    expect(diagnostic("fatal: " + raw)).not.toContain("example");
  }
  expect(parse).not.toHaveBeenCalled();
});

it("cannot trust mismatches or generate over unusable keys", async () => {
  check.mockResolvedValueOnce({ ...unknown, published: false });
  await pickClone();
  await checkClone(true);
  expect(trust).not.toHaveBeenCalled();
  key.mockResolvedValueOnce({ state: "locked", publicKey: null }).mockResolvedValueOnce({ state: "permissions", path: "/key" });
  for (const state of ["locked", "permissions"]) {
    await setupClone();
    expect(clone.key).toMatchObject({ state });
    await setupClone(true);
  }
  expect(make).not.toHaveBeenCalled();
});

it("keeps terminal states over late start, progress and cancel replies", async () => {
  const running: CloneJob = { id: "running", path: "/sample", project: "/sample/lib", remote: address.remote, state: "running", percent: 42, message: null };
  await receiveClone(running);
  await receiveClone({ ...running, percent: 2 });
  expect(clones.rows[0].job.percent).toBe(42);
  await receiveClone({ ...running, state: "failed" });
  cancel.mockResolvedValueOnce(running);
  await cancelClone(running);
  expect(clones.rows[0].job.state).toBe("failed");
  dismissClone(running.id);
  jobs.mockResolvedValueOnce([running, { ...running, id: "done", state: "complete" }]);
  closeRemote();
  await refreshClones("");
  await vi.waitFor(() => expect(workspace.open[0]?.path).toBe("/sample/lib"));
  await receiveClone({ ...running, id: "done" });
  expect(clones.rows).toHaveLength(0);
  cloneFinished(running);
  expect(workspace.active).toBeNull();
});

it("waits for the parse already in flight and ignores a pick after closing", async () => {
  let answer!: (result: typeof address) => void;
  parse.mockClear().mockReturnValueOnce(new Promise(resolve => answer = resolve));
  const typing = queryClone("team/sample");
  const picking = pickClone();
  closeRemote();
  answer(address);
  await Promise.all([typing, picking]);
  expect(parse).toHaveBeenCalledTimes(1);
  expect(check).not.toHaveBeenCalled();
  expect(clone.pick).toBeNull();
});

it("keeps a second copy available after a stale refusal or folder answer", async () => {
  let answer!: (result: "same") => void;
  check.mockResolvedValueOnce({ state: "refused", message: "Denied" });
  target.mockReturnValueOnce(new Promise(resolve => answer = resolve));
  const old = pickClone();
  await vi.waitFor(() => expect(target).toHaveBeenCalledTimes(1));
  usePlace("/another");
  await vi.waitFor(() => expect(clone.target).toBe("absent"));
  answer("same");
  await old;
  expect(clone.answer).toEqual({ state: "readable", url });
  expect(clone.target).toBe("absent");
});
