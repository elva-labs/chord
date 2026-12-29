import type { ApprovalSummary, ListedSession, PhoneApproval, PhoneApprovals, SessionsList, TeamRunSummary, WaitingApproval } from "../src/phone";
import type { IntegratedEventBody } from "../src/core";
import { relaySnapshot, said } from "./conversations";
import type { FakeConversation } from "./e2e/fake";
import { machine, NOW, session, STUDIO } from "./lists";

/** A team's run, as the approved mockup draws it: a plan with one
    approval and a change with three. */
export const SEC = 1, SEC2 = 2, TEST = 3, REV = 4;
const seconds = (minutesAgo: number) => Math.floor(NOW / 1000) - minutesAgo * 60;

export const FINDINGS = "1. A device that is offline when the password changes keeps its old token for up to an hour. Check the revoked list on every request.\n2. The test signs out one device. Add one with two.";
export const PLAN = "1. Keep a list of revoked tokens beside the sessions.\n2. On a password change, revoke every token but the one in use.\n3. Test with one device, with two, and with one that is offline.";

export const approval = (id: number, who: string, when: "plan" | "change", standing: ApprovalSummary["standing"]): ApprovalSummary => ({ id, who, when, standing });

export function run(over: Partial<TeamRunSummary> = {}): TeamRunSummary {
  return {
    team: "Ship with checks", planner: null, builder: "Developer", hasPlan: true, hasChange: true, handedOver: null,
    approvals: [approval(SEC, "Security reviewer", "plan", "approved"), approval(SEC2, "Security reviewer", "change", "approved"), approval(TEST, "Tester", "change", "waiting"), approval(REV, "Reviewer", "change", "waiting")],
    lead: "lead", agent: null, step: "changeGates", words: null, when: "change", passed: 1, of: 3, round: 1,
    waiting: [], revision: "r1", at: seconds(4), ...over,
  };
}

export const waits = (id = REV, who = "Reviewer", over: Partial<WaitingApproval> = {}): WaitingApproval => ({ id, who, when: "change", asks: 3, rounds: 3, allowed: 0, ...over });

/** The run once the Reviewer's approval waits for the user. */
export const waitingRun = (over: Partial<TeamRunSummary> = {}) => run({
  approvals: [approval(SEC, "Security reviewer", "plan", "approved"), approval(SEC2, "Security reviewer", "change", "approved"), approval(TEST, "Tester", "change", "approved"), approval(REV, "Reviewer", "change", "waiting")],
  step: null, passed: 2, round: 3, waiting: [waits()], revision: "w1", ...over,
});

export function gate(summary: ApprovalSummary, over: Partial<PhoneApproval> = {}): PhoneApproval {
  const passed = summary.standing === "approved";
  return {
    ...summary, asks: 0, rounds: 3, allowed: 0, atLimit: false, allowedAt: null, folders: [], kept: null, waiver: null, seen: `seen-${summary.id}`,
    verdict: passed ? { token: summary.who === "Tester" ? "tester" : "security", approved: true, at: seconds(8), findings: summary.who === "Tester" ? "All 214 tests pass, 6 of them new." : "Revoking on the server is right.", followUps: "" } : null,
    ...over,
  };
}

/** What the computer answers a read of `of` with. */
export function detail(of: TeamRunSummary, gates: Partial<Record<number, Partial<PhoneApproval>>> = {}): PhoneApprovals {
  return {
    lead: "lead", team: of.team, planner: of.planner, builder: of.builder, reasonMost: 500,
    members: [{ token: "dev", agent: "Developer" }, { token: "security", agent: "Security reviewer" }, { token: "tester", agent: "Tester" }, { token: "reviewer", agent: "Reviewer" }],
    plan: of.hasPlan ? { version: 1, text: PLAN, at: seconds(29) } : null,
    gates: of.approvals.map((summary) => {
      const wait = of.waiting.find(({ id }) => id === summary.id);
      return gate(summary, { ...(wait ? { ...wait, atLimit: true, verdict: { token: "reviewer", approved: false, at: seconds(4), findings: FINDINGS, followUps: "" } } : {}), ...gates[summary.id] });
    }),
    handedOver: of.handedOver,
  };
}

/** The lead and its members, each with the run. `members` says what each
    member does. */
export function teamRows(of: TeamRunSummary, members: Record<string, { running?: boolean; words?: string | null }> = {}, lead: Partial<ListedSession> = {}): ListedSession[] {
  const shop = { project: "/Users/me/work/shop", projectName: "shop" };
  const wait = of.waiting.length === 0 ? null : of.waiting.length === 1 ? `${of.waiting[0].who} waits for you` : `${of.waiting.length} approvals wait for you`;
  const member = (token: string, agent: string, title: string) => session(token, title, {
    ...shop, starter: "lead", running: members[token]?.running ?? false, teamRun: { ...of, agent, words: members[token]?.words ?? null },
  });
  return [
    session("lead", "End other sessions on a password change", { ...shop, lastTurn: NOW - 4 * 60_000, waits: wait ? "permission" : null, waitsFor: wait, teamRun: of, ...lead }),
    member("dev", "Developer", "Build the sign-out"),
    member("security", "Security reviewer", "Check the plan"),
    member("tester", "Tester", "Test the sign-out"),
    member("reviewer", "Reviewer", "Review the sign-out"),
  ];
}

export function teamList(of: TeamRunSummary, members?: Parameters<typeof teamRows>[1], lead?: Partial<ListedSession>): SessionsList {
  return { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "studio", { phoneApprovals: true })], sessions: teamRows(of, members, lead) };
}

/** The lead's conversation, with its turn over unless `turn`. */
export function teamConversation(of: TeamRunSummary, over: Partial<FakeConversation> = {}, { turn = false, steps = false } = {}): FakeConversation {
  const text = (block: string, words: string): IntegratedEventBody => ({ type: "text", block, parent: null, text: words, done: true });
  const events: IntegratedEventBody[] = [
    said("m1", "Sign people out of the other devices when they change their password."),
    { type: "turnStarted", messages: ["m1"] },
    text("b1", "I'll plan it, have the plan approved, then give it to the Developer."),
    ...(steps ? [{ type: "plan", call: null, parent: null, text: null, steps: [{ text: "Plan the change", status: "done" }, { text: "Have the change approved", status: "active" }] } as IntegratedEventBody] : []),
    text("b2", "The Reviewer has asked for changes three times, so its approval is yours to settle. The change is not handed over until you do."),
    ...(turn ? [] : [{ type: "turnEnded", outcome: "done", error: null, totalCostUsd: null, durationMs: 60_000, usage: null } as IntegratedEventBody]),
  ];
  return {
    snapshot: { ...relaySnapshot(turn), instance: "host" }, approvals: detail(of),
    history: { cut: false, items: events.map((event, n) => ({ at: NOW - 30 * 60_000 + n * 60_000, event, ...(event.type === "turnStarted" ? { model: "opus" } : {}) })) },
    ...over,
  };
}
