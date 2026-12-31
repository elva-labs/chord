import { untrack } from "svelte";
import { answerConduct, conductor } from "$lib/conductor.svelte";
import { allowChange, declineChange, settingsAsk } from "$lib/settingsTools.svelte";
import { refreshQuestions } from "$lib/sessionsHeld.svelte";
import { activeSession, byToken, close, firstStartProblem, sessions } from "$lib/sessions.svelte";
import { linkOf, trust } from "$lib/integrated.svelte";
import { hostOf } from "$lib/remotePath";
import { publish } from "$lib/desktopQuestions.svelte";

/** The window can still be waiting for approval after the tool call
    returns. Withdraw the showing with the card, even on cancellation. */
export function shareQuestions() {
  // A restored attachment can already have a pending card before this
  // window begins hearing changes.
  $effect(() => {
    const row = activeSession();
    if (row && hostOf(row.project) && !row.questionRow)
      untrack(() => refreshQuestions(row));
  });
  $effect(() => {
    const ask = settingsAsk.asking;
    const row = ask && untrack(() => byToken(ask.request.session));
    if (!ask || !row) return;
    return untrack(() => {
      const { request: _, ...settings } = ask;
      return publish(ask, row, { settings }, allow => {
        if (settingsAsk.asking === ask) (allow ? allowChange : declineChange)();
      });
    });
  });
  $effect(() => {
    const ask = conductor.asking;
    const row = ask && untrack(() => byToken(ask.request.session));
    const place = ask?.trust;
    if (!row || !ask || !place?.target) return;
    return untrack(() => publish(ask, row, { trust: place }, allow => answerConduct(ask, allow ? "once" : "no"), ask));
  });
  const gates = new Map<object, () => void>();
  $effect(() => {
    const seen = new Set<object>();
    for (const row of sessions.all) {
      if (hostOf(row.project) || row.status !== "failed" || firstStartProblem(row)) continue;
      const link = linkOf(row.key);
      const folder = link?.trustPlace;
      if (!link?.untrusted || !folder?.target) continue;
      seen.add(folder);
      if (gates.has(folder)) continue;
      const stop = untrack(() => publish(folder, row, { folder }, allow => {
        if (linkOf(row.key)?.trustPlace !== folder || !link.untrusted) return;
        if (allow) void trust(row.key);
        else close(row.key);
      }));
      if (stop) gates.set(folder, stop);
    }
    for (const [folder, stop] of gates) if (!seen.has(folder)) {
      stop();
      gates.delete(folder);
    }
  });
  $effect(() => () => gates.forEach(stop => stop()));
}
