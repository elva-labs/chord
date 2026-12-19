/** A readable successor can stand for its ancestors. Cycles stay visible. */
export function hiddenAncestors(links: ReadonlyMap<string, string>, visible: ReadonlySet<string>, protectedIds: ReadonlySet<string> = new Set()): Set<string> {
  const parent = (id: string) => { const from = links.get(id); return from !== undefined && visible.has(from) ? from : undefined; };
  const valid = new Map<string, boolean>();
  for (const root of visible) {
    const path = new Set<string>();
    let at: string | undefined = root;
    while (at !== undefined && !valid.has(at) && !path.has(at)) {
      path.add(at);
      at = parent(at);
    }
    const acyclic = at === undefined || valid.get(at) === true;
    for (const id of path) valid.set(id, acyclic);
  }
  const hidden = new Set<string>();
  const queue = [...visible].filter((id) => valid.get(id));
  const seen = new Set(queue);
  for (let i = 0; i < queue.length; i++) {
    const from = parent(queue[i]);
    if (from === undefined) continue;
    if (!protectedIds.has(from)) hidden.add(from);
    if (!seen.has(from)) { seen.add(from); queue.push(from); }
  }
  return hidden;
}
