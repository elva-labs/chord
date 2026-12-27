import { expect, test } from "vitest";
import { NewSession } from "../../src/newSession.svelte";
import { repository, suggestions, type Job } from "../../src/projects.svelte";
import { demoPhone } from "../../src/demo/phone";
import { fakePhone } from "./fakePhone";
import { LAB, machine, session, STUDIO } from "../lists";

const job: Job = {
  at: Date.now() - 180000, id: "job", name: "recipes", path: "/dev", project: "/dev/recipes", state: "cloning", url: "team/recipes",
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

test("the computer supplies job time and a recorded folder appears only once", () => {
  const form = new NewSession();
  const ready: Job = { ...job, state: "ready", percent: 100, at: 1234567890000 };
  form.creation.remember(STUDIO, job);
  form.creation.follow(machine(STUDIO, "Studio", { projectJobs: [ready] }));
  form.resume(STUDIO, ready);
  form.projects = [{ name: job.name, value: job.project, agents: job.agents }];
  expect(form.creation.jobs[0].at).toBe(ready.at);
  expect(form.available.map(p => p.value)).toEqual([job.project]);
  expect(form.job?.id).toBe(job.id);
});

test("only an installed folder with a confirmed message can retry a start", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  const failed: Job = { ...job, state: "failed", percent: 100, kind: "interrupted", agent: "codex", text: "Hello" };
  const row = { job: failed, machine: STUDIO, at: failed.at };
  form.creation.remember(STUDIO, failed);
  await form.creation.retryStart(fake.phone, { ...row, job: { ...failed, percent: 0 } });
  expect(fake.calls).toHaveLength(0);
  fake.answerCall("phone_project", () => ({ ...failed, state: "started", token: "session", text: null }));
  await form.creation.retryStart(fake.phone, row);
  expect(fake.calls.map(c => c.params)).toEqual([{ op: "start", id: job.id, agent: "codex", text: "Hello", trust: true }]);
  expect(form.creation.jobs).toEqual([]);
});

test("the demo accepts a repeated key and limits distinct active clones", async () => {
  const demo = demoPhone();
  const ask = (params: Record<string, unknown>) => demo.conversationCall(STUDIO, "", "phone_project", params);
  try {
    const key = { op: "trustKey", path: "~/dev", url: "git@forge.example:team/recipes", host: "forge.example", port: 22, fingerprint: "SHA256:ExampleOnly" };
    expect(await ask(key)).toEqual({ state: "trusted" });
    expect(await ask(key)).toEqual({ state: "trusted" });
    const clone = (id: string) => ask({ op: "clone", id, path: key.path, name: id, url: key.url });
    for (const id of ["one", "two", "three", "one"]) expect(await clone(id)).toMatchObject({ id, state: "cloning", at: expect.any(Number) });
    expect(await clone("four")).toEqual({ state: "error", kind: "tooMany" });
    await ask({ op: "cancel", id: "two" });
    expect(await clone("four")).toMatchObject({ state: "cloning" });
  } finally {
    demo.dispose();
  }
});

test("a start reply only clears the draft it sent", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  form.creation.remember(STUDIO, job);
  form.resume(STUDIO, job);
  form.text = "First";
  fake.answerCall("phone_project", () => {
    form.text = "Later";
    return { ...job, state: "started", token: "first" };
  });
  await form.start(fake.phone, async () => {}, true);
  expect(form.text).toBe("Later");
});

test("a sealed dismissal without a reply keeps the message until taken", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  const stopped: Job = { ...job, state: "failed", text: "First" };
  form.creation.remember(STUDIO, stopped);
  let saved = "";
  fake.answerCall("phone_project", () => { throw new Error("offline"); });
  await expect(form.takeStopped(fake.phone, form.creation.jobs[0], async () => {
    saved = JSON.stringify(form.saved());
  })).rejects.toThrow("offline");
  expect(form.text).toBe("");
  const restored = new NewSession();
  restored.restore(JSON.parse(saved));
  restored.creation.follow(machine(STUDIO, "attic-server", { projectJobs: [] }));
  expect(restored.creation.jobs[0].job.text).toBe("First");
  fake.answerCall("phone_project", () => ({ state: "error", kind: "unknownJob" }));
  await restored.takeStopped(fake.phone, restored.creation.jobs[0], async () => {});
  expect(restored.creation.jobs).toEqual([]);
  expect(restored.text).toBe("First");
});

test("the demo retires an unused job when its project starts elsewhere", async () => {
  const demo = demoPhone();
  try {
    const ask = (params: Record<string, unknown>) => demo.conversationCall(STUDIO, "", "phone_project", params);
    await ask({ op: "make", id: "made", path: "~/dev", name: "recipes" });
    const first = { agent: "claude-code", project: "recipes", text: "Hello" };
    await demo.conversationCall(STUDIO, "", "phone_start", { ...first, id: "elsewhere" });
    expect(await ask({ op: "start", ...first, id: "made", trust: false })).toEqual({ state: "error", kind: "unknownJob" });
    expect(await demo.conversationCall(STUDIO, "", "phone_projects", {})).toContainEqual(expect.objectContaining({ value: "recipes" }));
  } finally {
    demo.dispose();
  }
});

// After Cancel confirms a stop, all three actions share this handoff.
// Job text | draft       | attempt          | Remove / Cancel       | Try again
// no       | empty       | none or cleared  | normal picker         | open fresh clone
// no       | own         | none or live     | keep typed text       | carry it to fresh clone
// no       | unrelated   | none or live     | leave alone           | clone in background
// yes      | empty       | none or cleared  | take job text         | carry it to fresh clone
// yes      | own copy    | live, same job   | take once             | carry once
// yes      | other text  | none or live     | keep on stopped job   | keep on stopped job
// Cancel opens New session only when returning text. Remove stays in the list.
const handoffs = [
  ["empty", "none"], ["empty", "cleared"], ["own", "none"], ["own", "live"],
  ["unrelated", "none"], ["unrelated", "live"],
] as const;
for (const action of ["remove", "cancel", "retry"] as const) for (const message of [false, true]) {
  for (const [draft, attempt] of handoffs) test(`stopped ${action}, message ${message}, ${draft} draft, ${attempt} attempt`, async () => {
    const fake = fakePhone();
    const form = new NewSession();
    const own = draft === "own";
    const text = draft === "empty" ? "" : own && attempt === "live" ? "Saved" : "Typed";
    const stopped: Job = { ...job, state: action === "cancel" ? "cancelled" : "failed", text: message ? "Saved" : null };
    const machine = own ? STUDIO : LAB;
    const project = own ? job.project : "/shop";
    form.restore({ machine, project, agent: "codex", text, attempt: attempt === "none" ? undefined : {
      id: own ? job.id : "ordinary", machine, project, agent: "codex", at: Date.now(),
      text: text || "Cleared", job: own ? job : undefined,
    } });
    form.creation.remember(STUDIO, stopped);
    fake.answerCall("phone_project", params => params.op === "clone" ? { ...job, id: params.id } : { state: "removed" });
    const result = form.takeStopped(fake.phone, form.creation.jobs[0], async () => {}, action);
    if (message && text && !(own && attempt === "live")) {
      await expect(result).rejects.toThrow("Finish or clear");
      expect(fake.calls).toHaveLength(0);
      expect(form.creation.jobs[0].job.text).toBe("Saved");
      expect(form.text).toBe(text);
      return;
    }
    const open = await result;
    expect(form.text).toBe(message ? "Saved" : text);
    expect(form.creation.jobs.some(r => r.job.id === job.id)).toBe(false);
    if (draft === "unrelated") {
      expect([form.machine, form.project, form.uncertain]).toEqual([LAB, project, attempt === "live"]);
      expect(open).toBe(false);
      expect(fake.calls.some(c => c.params.op === "clone")).toBe(action === "retry");
    } else {
      expect(form.uncertain).toBe(false);
      expect(open).toBe(action === "retry" || (action === "cancel" && !!form.text));
      if (own || message) expect(form.project).toBe("");
    }
  });
}

test("a job start cannot replay in the last day of the computer's retention window", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  const old = { ...job, at: Date.now() - 29.5 * 86400_000 };
  form.creation.remember(STUDIO, old);
  form.resume(STUDIO, old);
  form.text = "Hello";
  fake.answerCall("phone_project", () => { throw new Error("offline"); });
  await form.start(fake.phone, async () => {}, true);
  await form.start(fake.phone, async () => {});
  expect(form.error).toContain("too old");
  expect(fake.calls).toHaveLength(1);
});

test("a clone retry finishing after its editor closes is tracked without resuming", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  form.pickMachine(STUDIO);
  form.creation.begin(true);
  Object.assign(form.creation.editing!, { name: job.name, path: job.path });
  fake.answerCall("phone_project", () => {
    form.resume(STUDIO, { ...job, id: "another", project: "/dev/other" });
    return job;
  });
  const result = await form.creation.make(fake.phone, STUDIO, async () => {}, job.url!);
  expect(result).toBeUndefined();
  expect(form.creation.jobs[0].job.id).toBe(job.id);
});

test("the same words on another project are not the stopped job's draft", async () => {
  const fake = fakePhone();
  const form = new NewSession();
  const text = "Hello";
  form.restore({ machine: STUDIO, project: "/shop", agent: "codex", text, attempt: {
    machine: STUDIO, project: job.project, agent: "codex", id: job.id, at: Date.now(), text, job,
  } });
  form.creation.remember(STUDIO, { ...job, state: "failed", text });
  fake.answerCall("phone_project", () => ({ state: "removed" }));
  await expect(form.takeStopped(fake.phone, form.creation.jobs[0], async () => {})).rejects.toThrow("Finish or clear");
  expect(fake.calls).toHaveLength(0);
  expect(form.project).toBe("/shop");
});
