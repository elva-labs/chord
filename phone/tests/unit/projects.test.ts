import { expect, test } from "vitest";
import { NewSession } from "../../src/newSession.svelte";
import { repository, suggestions, type Job } from "../../src/projects.svelte";
import { fakePhone } from "./fakePhone";
import { LAB, machine, session, STUDIO } from "../lists";

const job: Job = {
  id: "job", name: "recipes", path: "/dev", project: "/dev/recipes", state: "cloning", url: "team/recipes",
  agents: [{ value: "codex", name: "Codex" }], signedOut: false, text: null, agent: null, token: null, kind: null, percent: 24,
};

test("a lost creation reply retries the sealed request without inspecting the now occupied target", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  form.machine = STUDIO;
  form.creation.begin(false);
  Object.assign(form.creation.editing!, { name: "recipes", path: "/dev" });
  let saved = "";
  fake.answerCall("phone_project", () => { throw new Error("offline"); });
  await expect(form.creation.make(fake.phone, STUDIO, async () => { saved = JSON.stringify(form.saved()); })).rejects.toThrow("offline");
  const restored = new NewSession();
  restored.restore(JSON.parse(saved));
  expect(restored.creation.active).toBe(true);
  fake.answerCall("phone_project", params => ({ ...job, id: params.id, url: null, state: "ready" }));
  const made = await restored.creation.make(fake.phone, STUDIO, async () => {});
  expect(fake.calls[0].params).toEqual({ op: "make", name: "recipes", path: "/dev", id: expect.any(String) });
  expect(fake.calls[1]).toEqual(fake.calls[0]);
  restored.resume(STUDIO, made!);
  restored.text = "Hello";
  await restored.start(fake.phone, async () => {});
  expect(fake.calls[2].params).toEqual({ op: "start", id: made!.id, text: "Hello", agent: "codex", trust: false });
});

test("only a confirmed clone start is replayed after its job disappears", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  form.creation.remember(STUDIO, job);
  form.resume(STUDIO, job);
  form.text = "Write recipes";
  await form.start(fake.phone, async () => {});
  expect(fake.calls).toHaveLength(0);
  fake.answerCall("phone_project", () => { throw new Error("lost"); });
  await form.start(fake.phone, async () => {}, true);
  const reopened = new NewSession();
  reopened.restore(JSON.parse(JSON.stringify(form.saved())));
  reopened.creation.follow(machine(STUDIO, "Studio", { projectJobs: [] }));
  fake.answerCall("phone_project", () => ({ ...job, state: "started", token: "session" }));
  expect((await reopened.start(fake.phone, async () => {}))?.token).toBe("session");
  expect(fake.calls[0].params).toEqual({ op: "start", id: job.id, text: form.text, agent: "codex", trust: true });
  expect(fake.calls[1]).toEqual(fake.calls[0]);
});

test("display addresses omit the SSH user and reject logins and local paths", () => {
  expect(repository("team/recipes")?.remote).toBe("github.com/team/recipes");
  expect(repository("git@host.example:team/recipes.git")?.remote).toBe("host.example/team/recipes");
  expect(repository("https://user:pass@host.example/repo")).toBeUndefined();
  expect(repository("/dev/recipes")).toBeUndefined();
});

test("repository suggestions use the latest copy and omit remotes already here", () => {
  const here = repository("team/website")!;
  const one = { ...repository("team/recipes")!, device: LAB, computer: "Lab" };
  const other = { ...one, device: STUDIO, computer: "Studio" };
  const notes = { ...one, ...repository("team/notes")! };
  expect(suggestions([here], [one, notes, { ...one, ...here }, other], [
    session("a", "One", { machine: LAB, projectName: "recipes", lastTurn: 10 }),
    session("b", "Two", { machine: LAB, projectName: "notes", lastTurn: 20 }),
    session("c", "Three", { machine: STUDIO, projectName: "recipes", lastTurn: 30 }),
  ])).toEqual([other, notes]);
});
