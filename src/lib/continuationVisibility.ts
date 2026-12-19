/** Readable successors stand for ancestors, while actual cycles stay visible. */
export function hiddenAncestors(
  links: ReadonlyMap<string, string | readonly string[]>,
  visible: ReadonlySet<string>,
  protectedIds: ReadonlySet<string> = new Set(),
  anchors: ReadonlySet<string> = visible,
): Set<string> {
  const parents = (id: string): readonly string[] => {
    const value = links.get(id);
    return (typeof value === "string" ? [value] : value ?? []).filter(parent => visible.has(parent));
  };
  const indices = new Map<string, number>(), low = new Map<string, number>();
  const members: string[] = [], active = new Set<string>(), cycles = new Set<string>();
  for (const root of visible) {
    if (indices.has(root)) continue;
    const frames = [{ id: root, parents: parents(root), at: 0 }];
    while (frames.length) {
      const frame = frames[frames.length - 1];
      if (!indices.has(frame.id)) {
        indices.set(frame.id, indices.size);
        low.set(frame.id, indices.get(frame.id)!);
        members.push(frame.id);
        active.add(frame.id);
      }
      if (frame.at < frame.parents.length) {
        const parent = frame.parents[frame.at++];
        if (!indices.has(parent)) frames.push({ id: parent, parents: parents(parent), at: 0 });
        else if (active.has(parent)) low.set(frame.id, Math.min(low.get(frame.id)!, indices.get(parent)!));
        continue;
      }
      frames.pop();
      if (low.get(frame.id) === indices.get(frame.id)) {
        const group: string[] = [];
        let member: string;
        do { member = members.pop()!; active.delete(member); group.push(member); } while (member !== frame.id);
        if (group.length > 1 || frame.parents.includes(frame.id)) for (const id of group) cycles.add(id);
      }
      const caller = frames[frames.length - 1];
      if (caller) low.set(caller.id, Math.min(low.get(caller.id)!, low.get(frame.id)!));
    }
  }
  const hidden = new Set<string>(), queue = [...anchors], seen = new Set(queue);
  for (let i = 0; i < queue.length; i++) for (const parent of parents(queue[i])) {
    if (!cycles.has(parent) && !protectedIds.has(parent)) hidden.add(parent);
    if (!seen.has(parent)) { seen.add(parent); queue.push(parent); }
  }
  return hidden;
}
