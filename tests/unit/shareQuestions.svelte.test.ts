import { afterEach, expect, it, vi } from "vitest";
import { flushSync } from "svelte";
import { byKey, create, reset as resetSessions, sessions } from "$lib/sessions.svelte";
import { linkFor, resetIntegrated } from "$lib/integrated.svelte";
import { shareQuestions } from "$lib/shareQuestions.svelte";
import { questions, type Published } from "$lib/desktopQuestions.svelte";
import { heldRowOf } from "$lib/sessionsHeld.svelte";

const B = "chord://box/srv/api";

afterEach(() => {
  resetSessions();
  resetIntegrated();
  delete (window as unknown as { __CHORD_CORE__?: unknown }).__CHORD_CORE__;
});

function ownRemoteRun() {
  const row = create(B, "c1", "claude-code", null, null, null, null, undefined, "integrated");
  row.status = "running";
  linkFor(row.key).handle = "chord://box#int-1";
  sessions.active = row.key;
  return byKey(row.key)!;
}

function settingsQuestion(session: string, mark = "m1"): Published {
  return {
    request: "conduct-1", call: "desktop-1", session, project: "/srv/api", from: "/srv/api", kind: "settings",
    title: "", line: "", fact: "", prompt: "", worktree: false, account: null, harness: "claude-code", mark,
    choices: [{ choice: "allow", label: "Allow", remembers: null, message: false }],
    card: { settings: { caller: "Claude", reason: null, changes: [], theme: null, ground: null, css: null, harness: null } },
  };
}

it.each([true, false])("fetches a pending card after reload with following=%s", async following => {
  const row = ownRemoteRun();
  row.following = following;
  const held = { ...heldRowOf(row), desktopQuestions: [settingsQuestion(row.token)] };
  Object.assign(window, { __CHORD_CORE__: {
    sessionsHeld: async () => ({ rows: [held] }),
  } });
  const end = $effect.root(() => shareQuestions());
  try {
    flushSync();
    await vi.waitFor(() => expect(questions(row)).toHaveLength(1));
  } finally { end(); }
});
