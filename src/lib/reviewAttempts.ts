import { harnessLabel } from "$lib/harness.svelte";
import { modelLabel } from "$lib/models";
import { effortName } from "$lib/settingChoices";
import type { ReviewAttempt, RunGateState, RunState } from "$lib/core";

/** Attempts belonging to the current review, or to the verdict shown in its record. */
export function gateAttempts(run: RunState | null, gate: RunGateState): ReviewAttempt[] {
  const all = (run?.attempts ?? []).filter((a) => a.scope.gate === gate.gate.id || a.token === gate.verdict?.token);
  const verdict = all.find((a) => a.token === gate.verdict?.token && a.scope.on === gate.verdict?.on);
  const current = all.filter((a) => a.scope.plan !== null
    ? run?.plan?.version === a.scope.plan && run.plan.hash === a.scope.on
    : run?.places.some((p) => p.folder === a.scope.folder && "ok" in p.change && p.change.ok === a.scope.on));
  const last = current.at(-1) ?? verdict;
  const group = last === undefined ? [] : (run?.attempts ?? []).filter((a) => a.review === last.review);
  return group.some((a) => a.limitedAt != null || a.resetsAt !== null || a.reason !== null || a.state === "limited") ? group : [];
}

export function resetTime(seconds: number): string {
  const date = new Date(seconds * 1000);
  const now = new Date();
  return date.toLocaleString(undefined, { hour: "2-digit", minute: "2-digit", timeZoneName: "short", ...(date.toDateString() === now.toDateString() ? {} : { month: "short", day: "numeric" }), ...(date.getFullYear() === now.getFullYear() ? {} : { year: "numeric" }) });
}

export function attemptSignature(attempt: ReviewAttempt): string {
  const s = attempt.signature;
  return `${harnessLabel(s.harness)} · ${modelLabel(s.harness,s.model,s.account)}${s.effort ? ` · ${effortName(s.effort)}` : ""} · Account: ${s.account ?? "Default"}`;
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
  const previous = attempts.at(-2);
  const reason = previous ? `after ${modelLabel(previous.signature.harness, previous.signature.model)} usage limit` : (last.reason ?? "after a usage limit");
  if (last.choice > 0 || last.reason) return `${last.state === "completed" ? "Reviewed" : "Reviewing"} · ${modelLabel(last.signature.harness,last.signature.model,last.signature.account)} · ${reason}`;
  return null;
}

export function attemptState(attempt: ReviewAttempt): string {
  return ({active:"Working",limited:"At limit",superseded:"At limit",completed:"Verdict recorded",held:"Waiting for an allowed start"} as Record<string,string>)[attempt.state] ?? attempt.state;
}

export function continuedAfter(attempts: ReviewAttempt[]): string | null {
  const previous = attempts.find((a) => a.limitedAt != null || a.state === "superseded" || a.state === "limited");
  return previous ? `Continued after ${harnessLabel(previous.signature.harness)} · ${modelLabel(previous.signature.harness, previous.signature.model)} reached its usage limit.` : null;
}
