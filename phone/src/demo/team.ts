import type { ApprovalSummary, ListedSession, PhoneApproval, PhoneApprovals, TeamRunSummary } from "../phone";
import { session, text, tool } from "./sample";

export const LEAD = "share";
export const REVIEWER = "share-review";
/** What each member of the team is, by its session. */
const members: Record<string, string> = { "share-build": "Developer", "share-security": "Security reviewer", "share-test": "Tester", [REVIEWER]: "Reviewer" };
const GATE = 4, ROUNDS = 3, REASON_MOST = 500;

export const roundTold = "I allowed Reviewer another round on the change.";
export const waiverTold = "I waived the Reviewer's approval. No new round is needed.";
export const readAgain = "Read the change again. A link is now checked on every visit, and there is a test for one that was turned off.";
export const approves = "Approved. A link stops working as soon as sharing is turned off, and the new test covers it.";
export const approvedReply = "The Reviewer approved the change in round 4, so every approval is in. The change is handed over: people can share a recipe by link, and turn the link off again.";
export const waivedReply = "The change is handed over without the Reviewer's approval, as you decided. Your reason is kept with the run.";

/** A team's run at the point where one approval is the user's to settle. */
export function sampleTeam() {
  const now = Math.floor(Date.now() / 1000);
  const ago = (minutes: number) => now - minutes * 60;
  const findings = "1. A link keeps working after sharing is turned off, for up to an hour. Check it on every visit.\n2. There is no test for a link that was turned off. Add one.";

  const sessions = [
    session(LEAD, "Share a recipe by link", 9, "Let people share a recipe with a link.", 38, [
      text("team", "I'll plan it, have the plan approved, then give it to the Developer."),
      text("built", "The change is built. The Security reviewer and the Tester have approved it."),
      text("limit", "The Reviewer has asked for changes three times, so its approval is yours to settle. The change is not handed over until you do."),
    ]),
    session("share-build", "Build the links", 12, "Build the plan for sharing a recipe by link.", 30, [
      ...tool("share-links", "links.ts", true), ...tool("share-page", "shared.ts", true),
      text("share-built", "Every recipe has a link that can be turned on and off. The page it opens needs no account."),
    ]),
    session("share-security", "Check the links", 11, "Check the plan and the change for sharing by link.", 34, [
      text("share-safe", "Approved. The links cannot be guessed, and the page shows nothing but the recipe."),
    ]),
    session("share-test", "Test the links", 10, "Test the change for sharing by link.", 20, [
      ...tool("share-tests", "npm test"), text("share-tested", "Approved. All 48 tests pass, 6 of them new."),
    ]),
    session(REVIEWER, "Review the links", 9, "Read the change for sharing by link.", 18, [
      ...tool("share-diff", "git diff"), text("share-asked", "I ask for changes:\n\n" + findings),
    ]),
  ];
  for (const { row } of sessions) if (row.token !== LEAD) row.starter = LEAD;

  const passed = (id: number, who: string, when: "plan" | "change", token: string, minutes: number, words: string): PhoneApproval => ({
    id, who, when, standing: "approved", asks: 0, rounds: ROUNDS, allowed: 0, atLimit: false, allowedAt: null, folders: [], kept: null, waiver: null,
    seen: "sample-" + id, verdict: { token, approved: true, at: ago(minutes), findings: words, followUps: "" },
  });
  const review: PhoneApproval = {
    ...passed(GATE, "Reviewer", "change", REVIEWER, 9, findings), standing: "waiting", asks: ROUNDS, atLimit: true,
    verdict: { token: REVIEWER, approved: false, at: ago(9), findings, followUps: "" },
  };
  const gates = [
    passed(1, "Security reviewer", "plan", "share-security", 32, "The links cannot be guessed, and one can be turned off."),
    passed(2, "Security reviewer", "change", "share-security", 11, "The page shows nothing but the recipe."),
    passed(3, "Tester", "change", "share-test", 10, "All 48 tests pass, 6 of them new."),
    review,
  ];
  let handedOver: PhoneApprovals["handedOver"] = null;
  let revision = 1;

  const summaryOf = ({ id, who, when, standing }: PhoneApproval): ApprovalSummary => ({ id, who, when, standing });

  function run(agent: string | null): TeamRunSummary {
    const change = gates.filter(({ when }) => when === "change");
    const reads = review.standing === "waiting" && !review.atLimit;
    return {
      team: "Ship with checks", planner: null, builder: "Developer", hasPlan: true, hasChange: true, handedOver,
      approvals: gates.map(summaryOf), lead: LEAD, agent, words: agent === "Reviewer" && reads ? "reading the change" : null,
      step: reads ? "changeGates" : handedOver ? "done" : null, when: "change",
      passed: change.filter(({ standing }) => standing !== "waiting").length, of: change.length, round: review.asks + 1,
      waiting: review.atLimit ? [{ id: GATE, who: review.who, when: review.when, asks: review.asks, rounds: ROUNDS, allowed: review.allowed }] : [],
      revision: String(revision), at: now,
    };
  }

  /** Takes an answer to what waits, as the phone was shown it. */
  function answered(params: Record<string, unknown>) {
    if (params.gate !== GATE || params.seen !== review.seen || !review.atLimit) throw new Error("That approval or the work has changed. Read the run again.");
    review.atLimit = false;
    review.seen += "+";
    revision += 1;
  }

  return {
    sessions,
    /** What the list says of a session of the team; nothing of any other. */
    row(token: string): Partial<ListedSession> {
      if (token !== LEAD && !(token in members)) return {};
      const teamRun = run(members[token] ?? null);
      const waits = token === LEAD && review.atLimit;
      return { teamRun, ...waits ? { waits: "permission", waitsFor: "Reviewer waits for you" } : {} };
    },
    has: (token: string) => token === LEAD || token in members,
    detail: (): PhoneApprovals => structuredClone({
      lead: LEAD, team: "Ship with checks", planner: null, builder: "Developer", reasonMost: REASON_MOST,
      members: Object.entries(members).map(([token, agent]) => ({ token, agent })),
      plan: { version: 1, at: ago(35), text: "1. Give every shared recipe a link that cannot be guessed.\n2. Show the recipe to anyone with the link, without an account.\n3. Let the owner turn the link off." },
      gates, handedOver,
    }),
    allow(params: Record<string, unknown>) {
      answered(params);
      review.allowed += 1;
      review.allowedAt = Math.floor(Date.now() / 1000);
    },
    waive(params: Record<string, unknown>) {
      const reason = String(params.reason ?? "").trim();
      if (!reason || [...reason].length > REASON_MOST) throw new Error("Say why in up to 500 characters.");
      answered(params);
      review.standing = "waived";
      review.waiver = { reason, at: Math.floor(Date.now() / 1000), by: { user: true, phone: true } };
    },
    /** The Reviewer has read the round it was allowed. */
    approve() {
      review.standing = "approved";
      review.verdict = { token: REVIEWER, approved: true, at: Math.floor(Date.now() / 1000), findings: approves, followUps: "" };
      revision += 1;
    },
    handOver() {
      handedOver = { line: "People can share a recipe by link, and turn the link off again.", at: Math.floor(Date.now() / 1000) };
      revision += 1;
    },
  };
}
