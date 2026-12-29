import { expect, test } from "vitest";
import { Finding, holds, lookAgain, type PickedFolder } from "../../src/folders.svelte";
import { NewSession } from "../../src/newSession.svelte";
import type { Job, Place } from "../../src/projects.svelte";
import { fakePhone } from "./fakePhone";
import { STUDIO } from "../lists";

const dev: Place = { path: "/home/me/dev", label: "~/dev", count: 2, home: false };
const work: Place = { path: "/home/me/work", label: "~/work", count: 1, home: false };
const agents = [{ value: "claude-code", name: "Claude Code" }, { value: "codex", name: "Codex" }];
const notes: PickedFolder = {
  path: dev.path, label: dev.label, name: "field-notes", value: "/home/me/dev/field-notes", agents, signedOut: false,
  stamp: "s1", has: { "claude-code": ["CLAUDE.md"], codex: [] }, trusted: ["codex"], scope: {},
};
const job = (over: Partial<Job>): Job => ({
  id: "job", at: Date.now(), path: dev.path, name: notes.name, project: notes.value, url: null, state: "started", percent: 100,
  agent: "claude-code", text: "Sort", token: "tok", kind: null, agents, signedOut: false, ...over,
});
const save = async () => {};

function picked() {
  const form = new NewSession();
  form.machine = STUDIO;
  form.take(notes, []);
  form.text = "Sort";
  return form;
}
const ops = (fake: ReturnType<typeof fakePhone>, op: string) => fake.calls.map(call => call.params).filter(params => params.op === op);

test("a path is matched to its place on either kind of computer", () => {
  expect(holds("/dev", "a", "/dev/a")).toBe(true);
  expect(holds("C:\\dev", "a", "C:\\dev\\a")).toBe(true);
  expect(holds("/dev", "a", "/dev/b/a")).toBe(false);
  expect(holds("/dev", "a", "/device/a")).toBe(false);
  expect(holds("/dev", "2", "/dev2")).toBe(false);
  expect(holds("C:\\dev", "2", "C:\\dev2")).toBe(false);
  expect(holds("/", "a", "/a")).toBe(true);
  expect(holds("C:\\", "a", "C:\\a")).toBe(true);
});

test("the place on screen is read first and is asked for once", async () => {
  const fake = fakePhone();
  fake.answerCall("phone_project", ({ op, path }) => op === "choices" ? { places: [dev, work] }
    : path === dev.path ? { folders: [{ name: "a", kind: "git" }], cut: true } : { state: "error", kind: "noAccess" });
  const finding = new Finding(STUDIO);
  await Promise.all([finding.load(fake.phone), finding.load(fake.phone)]);
  expect(ops(fake, "folders").map(params => params.path)).toEqual([dev.path, work.path]);
  expect(finding.here).toMatchObject({ cut: true, folders: [{ name: "a" }] });
  expect(finding.shelves?.[1]).toMatchObject({ kind: "noAccess" });
  await finding.load(fake.phone);
  expect(ops(fake, "folders").map(params => params.path)).toEqual([dev.path, work.path, work.path]);
});

test("a place that has gone leads to one that is there", async () => {
  const fake = fakePhone();
  let places = [work, dev];
  fake.answerCall("phone_project", ({ op, path }) => {
    if (op === "choices") return { places };
    if (path === work.path) { places = [dev]; return { state: "error", kind: "gone" }; }
    return { folders: [{ name: "a", kind: "git" }], cut: false };
  });
  const finding = new Finding(STUDIO);
  await finding.load(fake.phone);
  await expect.poll(() => finding.here?.folders).toHaveLength(1);
  expect(finding.here?.place).toEqual(dev);
  expect(finding.missed).toMatchObject({ kind: "place", name: "~/work" });
});

for (const how of ["folder", "error"]) test(`the last tap wins over a slow ${how}`, async () => {
  const fake = fakePhone();
  const waiting = new Map<unknown, (answer: unknown) => void>();
  fake.answerCall("phone_project", ({ name }) => new Promise(resolve => waiting.set(name, resolve)));
  const finding = new Finding(STUDIO);
  const answer = (name: string) => how === "folder" || name === "b" ? { state: "folder", ...notes, name } : { state: "error", kind: "gone" };
  const first = finding.pick(fake.phone, dev, "a");
  const second = finding.pick(fake.phone, work, "b");
  // The same folder is not asked for twice at once.
  expect(await finding.pick(fake.phone, work, "b")).toBeUndefined();
  await expect.poll(() => waiting.size).toBe(2);
  waiting.get("a")!(answer("a"));
  expect(await first).toBeUndefined();
  expect(finding).toMatchObject({ picking: { name: "b" }, missed: undefined });
  waiting.get("b")!(answer("b"));
  expect(await second).toMatchObject({ name: "b", label: "~/work" });
  const third = finding.pick(fake.phone, dev, "a");
  finding.go(work.path);
  waiting.get("a")!(answer("a"));
  expect(await third).toBeUndefined();
  expect(finding).toMatchObject({ picking: undefined, missed: undefined });
});

test("a lost connection leaves the names that were read", async () => {
  const fake = fakePhone();
  fake.answerCall("phone_project", ({ op }) => op === "choices" ? { places: [dev] } : { folders: [{ name: "a", kind: "git" }], cut: false });
  const finding = new Finding(STUDIO);
  await finding.load(fake.phone);
  fake.answerCall("phone_project", () => { throw new Error("The connection closed."); });
  await finding.look(fake.phone, dev.path);
  expect(finding.here).toMatchObject({ folders: [{ name: "a" }], kind: "failed" });
});

test("only an agent without trust in the folder is asked about", async () => {
  const fake = fakePhone();
  fake.answerCall("phone_project", params => job({ id: String(params.id) }));
  const form = picked();
  expect(await form.start(fake.phone, save)).toEqual({ needsTrust: notes.value });
  expect(fake.calls).toHaveLength(0);
  form.agent = "codex";
  expect(await form.start(fake.phone, save)).toMatchObject({ token: "tok", first: undefined });
  expect(ops(fake, "open")).toEqual([{ op: "open", id: expect.any(String), path: dev.path, name: notes.name, agent: "codex", text: "Sort", trust: false, stamp: "s1", seen: [] }]);
  expect(form.folder).toBeUndefined();
  expect(form.saved()).toBeUndefined();
});

test("a lost reply is asked for again unchanged after the app has closed", async () => {
  const fake = fakePhone();
  fake.answerCall("phone_project", () => { throw new Error("lost"); });
  const form = picked();
  await form.start(fake.phone, save, true);
  expect(form.uncertain).toBe(true);
  const again = new NewSession();
  again.restore(JSON.parse(JSON.stringify(form.saved())));
  fake.answerCall("phone_project", params => job({ id: String(params.id) }));
  expect(await again.start(fake.phone, save)).toMatchObject({ token: "tok" });
  expect(fake.calls[1].params).toEqual(fake.calls[0].params);
  expect(fake.calls[1].params.trust).toBe(true);
});

for (const how of ["refusal", "failed job"]) test(`a folder that is gone at the start keeps the message, ${how}`, async () => {
  const fake = fakePhone();
  fake.answerCall("phone_project", params => params.op === "remove" ? { state: "removed" }
    : how === "refusal" ? { state: "error", kind: "gone" } : job({ id: String(params.id), state: "failed", kind: "gone", token: null }));
  const form = picked();
  expect(await form.start(fake.phone, save, true)).toBeUndefined();
  expect(form).toMatchObject({ text: "Sort", project: "", agent: "", uncertain: false, folder: undefined });
  expect(form.lost).toBe("field-notes is no longer in ~/dev. Nothing was started. Choose another project.");
  expect(ops(fake, "remove")).toHaveLength(how === "refusal" ? 0 : 1);
  expect(form.creation).toMatchObject({ jobs: [], opened: [] });
});

for (const how of ["refusal", "failed job"]) test(`changed settings are shown and asked about again, ${how}`, async () => {
  const fake = fakePhone();
  const has = [".mcp.json", "CLAUDE.md"];
  fake.answerCall("phone_project", params => params.op === "remove" ? { state: "removed" }
    : how === "refusal" ? { state: "error", kind: "trustRequired", has } : job({ id: String(params.id), state: "failed", kind: "trustRequired", has, token: null }));
  const form = picked();
  expect(await form.start(fake.phone, save, true)).toEqual({ needsTrust: notes.value });
  expect(form.opens).toMatchObject({ changed: ["claude-code"], has: { "claude-code": has } });
  fake.answerCall("phone_project", params => job({ id: String(params.id) }));
  await form.start(fake.phone, save, true);
  const [first, second] = ops(fake, "open");
  expect(second).toMatchObject({ seen: has, trust: true });
  expect(second.id).not.toBe(first.id);
});

test("trust taken back over the same names is asked for without calling them changed", async () => {
  const fake = fakePhone();
  fake.answerCall("phone_project", () => ({ state: "error", kind: "trustRequired", has: ["CLAUDE.md"] }));
  const form = picked();
  form.folder = { ...notes, trusted: ["claude-code", "codex"] };
  expect(await form.start(fake.phone, save)).toEqual({ needsTrust: notes.value });
  expect(form.opens).toMatchObject({ changed: [], trusted: ["codex"] });
});

test("a start the computer still works on waits in the list", async () => {
  const fake = fakePhone();
  fake.answerCall("phone_project", params => job({ id: String(params.id), state: "starting", token: null }));
  const form = picked();
  expect(await form.start(fake.phone, save, true)).toEqual({ queued: true });
  expect(form.creation.jobs).toMatchObject([{ label: "~/dev", job: { state: "starting" } }]);
  expect(form.creation.opens(form.creation.jobs[0].job)).toBe(true);
});

test("a stopped start is looked at again before it is tried again", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  const failed = job({ state: "failed", kind: "startFailed", token: null, agent: "codex" });
  form.creation.opening(failed.id);
  form.creation.remember(STUDIO, failed, "~/dev");
  fake.answerCall("phone_project", params => params.op === "remove" ? { state: "removed" } : { state: "folder", ...notes, stamp: "s2" });
  const folder = await lookAgain(fake.phone, STUDIO, failed, "~/dev");
  expect(await form.takeStopped(fake.phone, form.creation.jobs[0], save, "retry")).toBe(true);
  form.reopen(failed, "~/dev", folder);
  expect(form).toMatchObject({ text: "Sort", agent: "codex", project: notes.value, folder: { stamp: "s2" } });
});

test("the open picker and the picked folder come back, but not on another computer", () => {
  const form = picked();
  form.find();
  Object.assign(form.finding!, { path: work.path, query: "ti" });
  const again = new NewSession();
  again.restore(JSON.parse(JSON.stringify(form.saved())));
  expect(again.finding).toMatchObject({ path: work.path, query: "ti", machine: STUDIO });
  expect(again.opens).toEqual(notes);
  again.pickMachine("another");
  expect(again).toMatchObject({ finding: undefined, folder: undefined, project: "" });
});
