import type { PermissionDecision, PolicyRule } from "./coreTypes";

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

export function explanation({ rule, targets }: PermissionDecision) {
  if (rule === "gate") return "A team gate blocks publishing until it passes or is waived";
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
