/** One session as drawn under a project, excluding pinned rows and Done. */
export interface ProjectActivity {
  asking: boolean;
  unread: boolean;
  working: boolean;
  recent: boolean;
  /** Whether the row, or the one it hangs under, stands in Earlier. */
  earlier: boolean;
}

export type ProjectDot = "asking" | "unread" | "working" | "recent" | "stale";

/** What a project's one dot says. Rows in Earlier count while they ask, are
    unread or work, and leave a project at rest with no dot colour. */
export function projectSummary(rows: Iterable<ProjectActivity>) {
  let asking = 0, unread = 0, working = 0;
  let recent = false, stale = false;
  for (const row of rows) {
    if (row.asking) asking++;
    else if (row.unread) unread++;
    else if (row.working) working++;
    else if (row.earlier) continue;
    else if (row.recent) recent = true;
    else stale = true;
  }
  const dot: ProjectDot | null = asking ? "asking" : unread ? "unread" : working ? "working" : recent ? "recent" : stale ? "stale" : null;
  return { dot, waiting: asking + unread, asking, unread, working };
}
