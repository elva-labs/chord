import { beforeEach, expect, it, vi } from "vitest";
import type { CloneCheck, CloneJob, Core } from "$lib/core";
import { withLoginCore } from "../fakeLogins";
import { cancelClone, clones, diagnostic, dismissClone, receiveClone, refreshClones, startClone } from "$lib/cloneJobs.svelte";
import {
  checkClone, clone, cloneFinished, closeRemote, inspectTarget, loadClone, openNewProject,
  pickClone, pickFirst, queryClone, retryClone, submitClone, remote, setupClone, usePlace,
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
const start = vi.fn<Core["cloneStart"]>();
const jobs = vi.fn<Core["cloneJobs"]>();
const cancel = vi.fn<Core["cloneCancel"]>();
vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    cloneCheck: check, cloneTrust: trust, cloneParse: parse, cloneTarget: target,
    clonePublicKey: key, cloneMakeKey: make, cloneJobs: jobs, cloneStart: start, cloneCancel: cancel,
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
  jobs.mockResolvedValue([]);
  start.mockResolvedValueOnce(running);
  await startClone("/", "sample", url, running.path, running.remote);
  await receiveClone({ ...running, percent: 2 });
  expect(clones.rows[0].job.percent).toBe(42);
  await receiveClone({ ...running, state: "failed" });
  cancel.mockResolvedValueOnce(running);
  await cancelClone(running);
  expect(clones.rows[0].job.state).toBe("failed");
  dismissClone(running.id);
  start.mockResolvedValueOnce({ ...running, id: "done" });
  await startClone("/", "sample", url, running.path, running.remote);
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
  const picking = pickFirst();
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

it("review ignores foreign events and snapshots", async () => {
  const other: CloneJob = { id: "foreign", path: "/other", project: "/other", remote: address.remote, state: "running", percent: 2, message: null };
  await receiveClone(other);
  expect.soft(clones.rows).toHaveLength(0);
  jobs.mockResolvedValueOnce([{ ...other, state: "complete" }, { ...other, id: "foreign2", state: "failed" }]);
  await refreshClones("");
  expect.soft(workspace.open).toHaveLength(0);
  expect.soft(clones.rows).toHaveLength(0);
});

it("review retries a userless SSH alias on its original port", async () => {
  const ssh = "ssh://work:2222/team/sample";
  const remote = "work:2222/team/sample";
  parse.mockResolvedValueOnce({ ...address, ssh, remote });
  await queryClone(ssh);
  check.mockResolvedValue({ state: "readable", url: ssh });
  const job: CloneJob = { id: "alias", path: "/home/user/sample", project: "/home/user/sample", remote, state: "failed", percent: 0, message: "Failed" };
  jobs.mockResolvedValue([]);
  start.mockResolvedValue(job);
  await pickClone();
  await submitClone();
  parse.mockResolvedValueOnce({ ...address, ssh, remote });
  await retryClone(job);
  dismissClone(job.id);
  expect(parse).toHaveBeenLastCalledWith("", ssh);
  expect(check).toHaveBeenLastCalledWith("", ssh, "/home/user");
});

it("recovers a lost reply only for a new job at the requested destination and remote", async () => {
  const local: CloneJob = { id: "local", path: "/sample", project: "/sample", remote: address.remote, state: "running", percent: 3, message: null };
  const old = { ...local, id: "old" };
  jobs.mockResolvedValueOnce([old]).mockResolvedValueOnce([old, { ...local, id: "other", remote: "forge.test/other" }, local]);
  start.mockRejectedValueOnce(new Error("Lost connection"));
  await startClone("/", "sample", url, local.path, local.remote);
  expect(clones.rows.map(row => row.job.id)).toEqual(["local"]);
  dismissClone(local.id);
});
it("review rejects embedded credentials before parsing and strips GitHub page suffixes", async () => {
  for (const text of ["git clone https://user:example@forge.test/a/b", "ftp://user:example@host/x", "text https://token@host/x"]) {
    parse.mockClear();
    await queryClone(text);
    expect.soft(parse).not.toHaveBeenCalled();
    expect.soft(clone.query).toBe("");
  }
  for (const suffix of ["#readme", "?tab=readme-ov-file"]) {
    await queryClone("git clone " + url + suffix);
    expect.soft(clone.query).toBe(url);
  }
});

it.each([
  "git@github.com:team/sample.git", "git@host:team/repo", "build-bot@host:team/repo.git",
  "ssh://git@host:2222/team/repo", "ssh://build.bot@host/team/repo",
])("accepts SSH user names in %s with or without a clone command", async text => {
  for (const prefix of ["", "git clone "]) {
    parse.mockClear();
    await queryClone(prefix + text);
    expect(clone.query).toBe(text);
    expect(parse).toHaveBeenCalledWith("", text);
  }
});

it.each([
  "x:y@host:team/repo", "ssh://x:y@host:2222/team/repo", "ftp://x:y@host/team/repo",
  "http://x@host/team/repo", "https://x@host:443/team/repo", "https://x:y@host/team/repo",
  "ssh://x%3Ay@host/team/repo", "git@host:team/repo x:y@host", "git@host:team/repo#x:y@host",
])("blocks credentials anywhere before parsing %s", async text => {
  for (const prefix of ["", "git clone ", "some text "]) {
    parse.mockClear();
    await queryClone(prefix + text);
    expect(clone.query).toBe("");
    expect(parse).not.toHaveBeenCalled();
  }
});

it.each([
  ["git@github.com:team/sample.git", "github.com/team/sample", "git@github.com:team/sample"],
  ["ssh://bot@work:2222/team/sample", "bot@work:2222/team/sample", "ssh://bot@work:2222/team/sample"],
  ["bot@work:team/sample", "bot@work/~/team/sample", "ssh://bot@work/~/team/sample"],
])("retries %s over SSH from the normalized remote", async (ssh, remote, retry) => {
  const job: CloneJob = { id: "ssh", path: "/home/user/sample", project: "/home/user/sample", remote, state: "failed", percent: 0, message: "Failed" };
  jobs.mockResolvedValue([]);
  start.mockResolvedValueOnce(job);
  await startClone("/home/user", "sample", ssh, job.path, remote);
  parse.mockResolvedValueOnce({ ...address, remote, ssh: retry });
  await retryClone(job);
  dismissClone(job.id);
  expect(parse).toHaveBeenLastCalledWith("", retry.startsWith("ssh://") ? retry : "https://" + remote);
  expect(check).toHaveBeenLastCalledWith("", retry, "/home/user");
});
