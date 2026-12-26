export interface SessionTree<T> {
  session: T;
  children: SessionTree<T>[];
  starter?: T;
  started: T[];
}
/** Break cyclic edges so every row remains reachable. */
export function sessionForest<T extends { token: string; starter?: string | null }>(sessions: T[], all = sessions): SessionTree<T>[] {
  // Counts include children pinned in Needs you or on another machine.
  const known = new Map(all.map(session => [session.token, session]));
  const nodes: SessionTree<T>[] = sessions.map(session => ({
    session, children: [], started: [], starter: known.get(session.starter ?? ""),
  }));
  const tokens = new Map(nodes.map((node) => [node.session.token, node]));
  for (const child of all) {
    if (child.starter && child.starter !== child.token) tokens.get(child.starter)?.started.push(child);
  }
  const parent = (node: SessionTree<T>) => tokens.get(node.session.starter ?? "");
  const cyclic = (node: SessionTree<T>) => {
    const seen = new Set<SessionTree<T>>();
    let at: SessionTree<T> | undefined = node;
    while (at) {
      if (seen.has(at)) return at === node;
      seen.add(at);
      at = parent(at);
    }
    return false;
  };
  return nodes.filter((node) => {
    const starter = parent(node);
    if (!starter || cyclic(node)) return true;
    starter.children.push(node);
    return false;
  });
}
