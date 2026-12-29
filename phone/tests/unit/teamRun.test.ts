import { askedLine, flowOf, lineOf, moment, waiveLeaves, waitWords } from "../../src/teamRun";
import { approval, detail, gate, REV, run, SEC2, teamRows, TEST, waitingRun, waits } from "../approvals";
import { NOW } from "../lists";

const line = (over: Parameters<typeof run>[0], live = true) => { const of = run(over); return lineOf(of, of.waiting, live).text; };
const words = (of = run(), members = {}, gates: Parameters<typeof detail>[1] = {}, live = true) =>
  flowOf({ run: of, waiting: of.waiting, gates: detail(of, gates).gates, sessions: teamRows(of, members), live }, { hasPlanText: true, builder: "dev" })
    .map(({ name, sub, standing, mark }) => [name, sub, standing, mark]);

beforeEach(() => void vi.useFakeTimers({ now: NOW }));
afterEach(() => void vi.useRealTimers());

it("says the step, and the count only while something is in review", () => {
  expect(line({})).toBe("In review · 1 of 3");
  expect(line({ step: "planGates", when: "plan", passed: 0, of: 1 })).toBe("Plan in review · 0 of 1");
  expect(line({ step: "plan" })).toBe("Planning");
  expect(line({ step: "build", hasChange: false })).toBe("Building");
  expect(line({ step: "build", round: 2 })).toBe("Making changes");
  expect(line({ step: "handOver" })).toBe("Handing over");
  expect(line({ step: "done", handedOver: { line: "Opened #12", at: 1 } })).toBe("Handed over");
  expect(line({ step: "done" })).toBe("Done");
});

it("says how far it is when no one is at work or the computer is away", () => {
  expect(line({ step: null, passed: 2 })).toBe("2 of 3 approvals");
  expect(line({ passed: 2 }, false)).toBe("2 of 3 approvals");
  expect(line({ step: null, passed: 1, of: 1 })).toBe("1 of 1 approval");
  expect(line({ step: null, of: 0, passed: 0 })).toBe("Ship with checks");
});

it("says that it waits for the user, away too, and who in the spoken line", () => {
  const of = waitingRun();
  expect(lineOf(of, of.waiting, false)).toEqual({ text: "Waits for you", spoken: "Reviewer waits for you", yours: true });
  expect(waitWords([waits(), waits(TEST, "Tester")])).toEqual({ who: "2 approvals", rest: " wait for you" });
  expect(lineOf(of, [], true).text).toBe("2 of 3 approvals");
});

it("says what a member does in its own conversation", () => {
  expect(line({ agent: "Reviewer", words: "reading the change" })).toBe("Reading the change");
  expect(line({ agent: "Reviewer", words: "reading the change" }, false)).toBe("Reviewer");
  expect(line({ agent: "Reviewer", words: null })).toBe("Reviewer");
});

it("lists the run from its plan to its hand-over", () => {
  expect(words(run(), { tester: { running: true }, reviewer: { running: true } }, { [REV]: { asks: 1, verdict: { token: "reviewer", approved: false, at: 1, findings: "Fix it", followUps: "" } } })).toEqual([
    ["Plan", "Lead", null, "done"],
    ["Security reviewer", null, "Approved", "done"],
    ["Build", "Developer", null, "done"],
    ["Security reviewer", null, "Approved", "done"],
    ["Tester", null, "Reading", "now"],
    ["Reviewer", "round 2 of 3", "Reading", "now"],
    ["Hand over", null, null, "todo"],
  ]);
});

it("says who asked, what is out of date and what was allowed", () => {
  const of = run({ step: "build", round: 2, approvals: [approval(SEC2, "Security reviewer", "change", "outOfDate"), approval(TEST, "Tester", "change", "kept"), approval(REV, "Reviewer", "change", "waiting")] });
  const no = { token: "reviewer", approved: false, at: 1, findings: "Fix it", followUps: "" };
  const rows = words(of, {}, { [REV]: { asks: 1, verdict: no } });
  expect(rows[1]).toEqual(["Build", "Developer", "Making changes", "now"]);
  expect(rows.slice(2, 5).map((row) => row[2])).toEqual(["Out of date", "Approved, kept", "Asked for changes"]);
  expect(words(run(), { reviewer: { running: true } }, { [REV]: { asks: 3, allowed: 1, verdict: no } })[5]).toEqual(["Reviewer", "round 4", "Reading", "now"]);
});

it("marks no one at work while the computer is away", () => {
  const rows = words(run(), { reviewer: { running: true } }, {}, false);
  expect(rows.every((row) => row[3] !== "now")).toBe(true);
});

it("says how often it asked, and what was allowed", () => {
  const summary = approval(REV, "Reviewer", "change", "waiting");
  const verdict = { token: "reviewer", approved: false, at: Math.floor(NOW / 1000) - 240, findings: "", followUps: "" };
  expect(askedLine(gate(summary, { asks: 3, atLimit: true, verdict }), false)).toMatch(/^Asked for changes 3 of 3 times\. Last at .*:$/);
  expect(askedLine(gate(summary, { asks: 3, allowed: 1, verdict }), true)).toMatch(/^Reading the change again\. You allowed round 4\. Asked for changes 3 of 3 times\./);
  expect(askedLine(gate(summary), false)).toBe("Has not answered on the change yet.");
});

it("promises no more than what is left", () => {
  const of = waitingRun();
  expect(waiveLeaves(of, REV, "change")).toBe("The change goes on without it.");
  expect(waiveLeaves(run(), REV, "change")).toBe("The change then waits only for the Tester.");
  expect(waiveLeaves(of, 1, "plan")).toBe("The plan goes on without it.");
});

it("names the day of a time that is not today", () => {
  expect(moment(NOW / 1000)).toMatch(/^\d/);
  expect(moment(NOW / 1000 - 86_400)).toMatch(/Dec 17|17 Dec/);
});
