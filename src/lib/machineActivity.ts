import type { MachineList } from "$lib/core";
import { needs } from "./machineGroups";

/** Only an online list describes current work. A request takes precedence
 * over the running turn that made it. */
export function activityLine(list: Pick<MachineList, "state" | "rows">): string {
  switch (list.state) {
    case "connecting": return "Connecting…";
    case "asleep": return "Asleep";
    case "offline": return "Offline";
    case "closed": return "Not open";
    case "update": return "Update Chord there";
    case "app_update": return "Update Chord here";
  }
  let working = 0;
  let waiting = 0;
  for (const row of list.rows) {
    if (needs(row)) waiting++;
    else if (row.running) working++;
  }
  const parts: string[] = [];
  if (working) parts.push(`${working} session${working === 1 ? "" : "s"} working`);
  if (waiting) parts.push(`${waiting} ${waiting === 1 ? "needs" : "need"} you`);
  return parts.join(", ") || "nothing running";
}
