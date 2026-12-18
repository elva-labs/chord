import type { ReviewAttempt, RunGateState, RunState } from "$lib/core";

/** Attempts belonging to the current review, or to the verdict shown in its record. */
export function gateAttempts(run: RunState | null, gate: RunGateState): ReviewAttempt[] {
  const all = (run?.attempts ?? []).filter((a) => a.scope.gate === gate.gate.id);
  const verdict = all.find((a) => a.token === gate.verdict?.token);
  const current = all.filter((a) => a.scope.plan !== null
    ? run?.plan?.version === a.scope.plan && run.plan.hash === a.scope.on
    : run?.places.some((p) => p.folder === a.scope.folder && "ok" in p.change && p.change.ok === a.scope.on));
  const last = current.at(-1) ?? verdict;
  return last === undefined ? [] : all.filter((a) => a.review === last.review);
}

export function resetTime(seconds: number): string {
  return new Date(seconds * 1000).toLocaleString(undefined, { hour: "2-digit", minute: "2-digit", timeZoneName: "short" });
}

export function attemptSignature(attempt: ReviewAttempt): string {
  const s = attempt.signature;
  return `${s.harness} · ${s.model}${s.effort ? ` · ${s.effort}` : ""} · Account: ${s.account ?? "Default"}`;
}

export function reviewLine(attempts: ReviewAttempt[]): string | null {
  const last = attempts.at(-1);
  if (!last) return null;
  if (last.state === "held") return "Pending · Waiting for an allowed start";
  if (last.state === "limited") {
    const latest = new Map<number, ReviewAttempt>();
    for (const attempt of attempts) latest.set(attempt.choice, attempt);
    const resets = [...latest.values()].flatMap((a) => a.resetsAt === null ? [] : [a.resetsAt]);
    const reset = resets.length ? ` · Earliest reset ${resetTime(Math.min(...resets))}` : " · Reset time unknown";
    const count = (last.launch?.choices?.length ?? 0) + 1;
    return `Pending · ${latest.size >= count ? "All choices at limit" : "No choice can run yet"}${reset}`;
  }
  if (last.choice > 0 || last.reason) return `${last.state === "completed" ? "Reviewed" : "Reviewing"} · ${last.signature.model} · ${last.reason ?? "after a usage limit"}`;
  return null;
}
