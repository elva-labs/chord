import { core } from "$lib/core";
import { CHORD, hostOf } from "$lib/remotePath";
import { SvelteMap } from "svelte/reactivity";

type Request = { token: string; id: string | null };
export const shownRequest = new SvelteMap<string, Request>();
export type View = { project: string; token: string; finished: boolean; request: Request | null };

let refresh: ((host: string | null, token: string) => void) | null = null;

/** A held row can arrive before or after the turn or dock changes. */
export function changedWait(host: string | null, token: string) {
  refresh?.(host, token);
}

/** Serialize opens and closes, including a change of view during a
    round trip. A stale snapshot can never mark a newer view seen. */
export function reporter() {
  let opened: View | null = null;
  let latest: View | null = null;
  let busy = false;
  let revision = 0;
  let present: boolean | null = null;
  let inputPending = false;

  async function close() {
    const old = opened;
    opened = null;
    if (old) await core().sessionsHeldOpen(old.project, old.token, false).catch(() => {});
  }

  async function check(view: View | null, version: number) {
    present = view && await core().notificationPresent(view.project).catch(() => null);
    if (version !== revision) return;
    const report = present || (view && hostOf(view.project) !== null);
    if (opened && (!report || opened.project !== view?.project || opened.token !== view.token)) {
      await close();
    }
    if (!report || !view || version !== revision) return;
    const { project, token, finished, request } = view;
    opened = view;
    const snapshot = await core().sessionsHeldOpen(project, token, true);
    if (!present || !snapshot || version !== revision) return;
    const turn = finished ? snapshot.turn : null;
    const requests = snapshot.requests
      .filter(([owner, id]) => request?.token === owner && (request.id === null || request.id === id))
      .map(([, id]) => id);
    if (turn === null && !requests.length) return;
    present = await core().notificationPresent(project).catch(() => null);
    if (version !== revision) return;
    if (!present) return hostOf(project) === null ? close() : undefined;
    await core().sessionsHeldSeen(project, token, turn, requests);
  }

  async function update(view: View | null) {
    latest = view;
    revision++;
    if (busy) return;
    busy = true;
    let version: number;
    do {
      inputPending = false;
      version = revision;
      try {
        await check(latest, version);
      } catch {
        // A dropped connection or an older host leaves no seen mark.
      }
    } while (version !== revision || (inputPending && present === false));
    busy = false;
  }
  function input() {
    if (!latest) return;
    if (busy) inputPending = true;
    else if (present === false) void update(latest);
  }

  return { update, input };
}

export function followPresence(view: () => View | null) {
  const reports = reporter();
  let visible = $state(!document.hidden);
  const visibility = () => { visible = !document.hidden; };
  const input = (event: Event) => { if (event.isTrusted) reports.input(); };
  const events = ["keydown", "pointerdown", "pointermove", "wheel"];
  const current = $derived(visible ? view() : null);
  $effect(() => { void reports.update(current); });
  $effect(() => {
    refresh = (host, token) => {
      if (current?.token === token && hostOf(current.project) === host) void reports.update(current);
    };
    const timer = setInterval(() => { if (current) void reports.update(current); }, 10_000);
    document.addEventListener("visibilitychange", visibility);
    for (const name of events) window.addEventListener(name, input, true);
    return () => {
      refresh = null;
      clearInterval(timer);
      document.removeEventListener("visibilitychange", visibility);
      for (const name of events) window.removeEventListener(name, input, true);
      void reports.update(null);
    };
  });
}

/** A window reports all its visible panes. Focus may be in a browser tab
    or another window. Reading and notification reports are separate. */
export function followScreen(view: () => (string | null)[]) {
  return $effect.root(() => {
    let visible = $state(!document.hidden);
    const change = () => { visible = !document.hidden; };
    document.addEventListener("visibilitychange", change);
    $effect(() => {
      const ids = visible ? view().filter((id): id is string => !!id?.startsWith(CHORD)) : [];
      void core().relayScreen(ids).catch(() => {});
    });
    return () => {
      document.removeEventListener("visibilitychange", change);
      void core().relayScreen([]).catch(() => {});
    };
  });
}
