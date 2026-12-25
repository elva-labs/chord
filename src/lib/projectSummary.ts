/** One session as drawn under a project, excluding pinned rows and Done. */
export interface ProjectActivity {
  asking: boolean;
  unread: boolean;
  working: boolean;
  recent: boolean;
}

export type ProjectDot = "asking" | "unread" | "working" | "recent" | "stale";

export function projectSummary(rows: Iterable<ProjectActivity>) {
  let asking = 0, unread = 0, working = 0;
  let recent = false;
  for (const row of rows) {
    if (row.asking) asking++;
    else if (row.unread) unread++;
    else if (row.working) working++;
    else if (row.recent) recent = true;
  }
  const dot: ProjectDot = asking ? "asking" : unread ? "unread" : working ? "working" : recent ? "recent" : "stale";
  return { dot, waiting: asking + unread, asking, unread, working };
}
