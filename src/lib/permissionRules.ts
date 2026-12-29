import type { CommandReview, PermissionDecision, PolicyRule } from "./coreTypes";

export const effect: Record<PolicyRule, string> = {
  read: "reads inside the project",
  write: "writes inside the project",
  delete: "deletes inside the project",
  move: "moves files inside the project",
  execute: "runs project code",
  publish: "publishes changes",
  push: "publishes commits",
  tests: "runs project tests",
  invalid: "invalid permission request",
  nativeMode: "attempted mode change",
  tooLong: "command too long",
  queueFull: "too many requests",
  network: "uses the network",
  sensitive: "accesses protected resources",
  outside: "accesses paths outside the project",
  unknown: "effects are uncertain",
  gate: "handing over is held",
  readOnly: "read-only mode",
};

/** A reviewer's model without the provider its id leads with. */
export function reviewerModel({ model }: CommandReview) {
  return model.slice(model.lastIndexOf("/") + 1) || model;
}

/** What was decided about a call, and by which rule or reviewer. */
export function decided({ outcome, rule, review }: PermissionDecision) {
  return `${outcome === "asked" ? "asked you" : outcome} · ${review ? reviewerModel(review) : effect[rule]}`;
}

/** What the decision rested on and what it took. `harness` names the
    reviewer's harness, where the window knows it. */
export function provenance({ review, elapsedMs }: PermissionDecision, harness: string | null = null) {
  if (!review) return `Rule · ${elapsedMs} ms · No model call`;
  const by = [harness ?? review.route, review.account ?? "Default", review.model];
  if (review.cached) return [...by, "Verdict from earlier this turn", "No model call"].join(" · ");
  return [...by, `${elapsedMs} ms`, tokens(review.usage)].join(" · ");
}

function tokens(usage: CommandReview["usage"]) {
  const { input, output, total } = usage ?? {};
  const said = [
    ...(input === undefined ? [] : [`${input} in`]),
    ...(output === undefined ? [] : [`${output} out`]),
  ];
  if (said.length > 0) return `${said.join(", ")} tokens`;
  return total === undefined ? "Usage not reported" : `${total} tokens`;
}

export function explanation({ rule, targets, review }: PermissionDecision) {
  if (review) return review.reason;
  if (rule === "gate") return "A team's approval blocks publishing until it is given or waived";
  if (rule === "readOnly") return "Plan blocks changes and commands that cannot be verified as read-only";
  if (rule === "invalid") return "Chord could not verify the input or the offered choices";
  if (rule === "nativeMode") return "The agent must stay in the required native mode";
  if (rule === "tooLong") return "The command is too long to show in full";
  if (rule === "queueFull") return "Too many permission requests are waiting for an answer";
  if (rule === "tests") return "Runs the project's test command";
  if (rule === "execute" && targets.length) return `Runs project code in ${targets.join(", ")}`;
  const verb = { read: "Reads", write: "Writes", delete: "Deletes", move: "Moves" };
  if (targets.length && (rule === "read" || rule === "write" || rule === "delete" || rule === "move"))
    return `${verb[rule]} ${targets.join(", ")} inside the project`;
  return `This request ${effect[rule]}`;
}
