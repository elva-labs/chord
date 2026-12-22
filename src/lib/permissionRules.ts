import type { PermissionDecision, PolicyRule } from "./coreTypes";

export const effect: Record<PolicyRule, string> = {
  read: "reads inside the project",
  write: "writes inside the project",
  delete: "deletes inside the project",
  move: "moves files inside the project",
  execute: "runs project code",
  publish: "publishes changes",
  network: "uses the network",
  sensitive: "accesses protected resources",
  outside: "accesses paths outside the project",
  unknown: "effects are uncertain",
  gate: "handing over is held",
  readOnly: "read-only mode",
};

export function explanation({ rule, targets }: PermissionDecision) {
  if (rule === "gate") return "A team gate blocks publishing until it passes or is waived";
  if (rule === "readOnly") return "Chord could not verify that this request only reads files";
  const verb = { read: "Reads", write: "Writes", delete: "Deletes", move: "Moves" };
  if (targets.length && (rule === "read" || rule === "write" || rule === "delete" || rule === "move"))
    return `${verb[rule]} ${targets.join(", ")} inside the project`;
  return `This request ${effect[rule]}`;
}
