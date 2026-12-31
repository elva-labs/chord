import { afterEach, expect, it, vi } from "vitest";
import SettingsAsk from "$lib/components/SettingsAsk.svelte";
import { flushSync, mount, unmount } from "svelte";
import { byKey, create, reset as resetSessions, sessions } from "$lib/sessions.svelte";
import { linkFor, resetIntegrated } from "$lib/integrated.svelte";
import { shareQuestions } from "$lib/shareQuestions.svelte";
import { questions, type Published } from "$lib/desktopQuestions.svelte";
import { heldRowOf, takeQuestions } from "$lib/sessionsHeld.svelte";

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

it("keeps a focused settings answer armed until the host changes the mark", async () => {
  const row = ownRemoteRun();
  const report = (lastLine: string, mark: string) => {
    takeQuestions(row, { ...heldRowOf(row), lastLine, desktopQuestions: [settingsQuestion(row.token, mark)] });
    flushSync();
  };
  report("one", "m1");
  const component = mount(SettingsAsk, { target: document.body });
  try {
    flushSync();
    const button = () => document.querySelector<HTMLElement>("[data-testid=settings-allow]")!;
    const first = button();
    await vi.waitFor(() => expect(first.hasAttribute("aria-disabled")).toBe(false));
    first.focus();
    report("two", "m1");
    expect(button()).toBe(first);
    expect(document.activeElement).toBe(first);
    expect(first.hasAttribute("aria-disabled")).toBe(false);
    report("three", "m2");
    expect(button()).not.toBe(first);
    expect(button().getAttribute("aria-disabled")).toBe("true");
  } finally { await unmount(component); }
});
