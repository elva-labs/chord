import { expect, it } from "vitest";
import { hiddenAncestors } from "$lib/continuationVisibility";
it("keeps missing successors and cycles visible", () => {
 expect(hiddenAncestors(new Map([["new", "old"]]), new Set(["old"]))).toEqual(new Set());
 expect(hiddenAncestors(new Map([["new", "old"], ["old", "new"]]), new Set(["old", "new"]))).toEqual(new Set());
});
it("every generated conversation remains visible or reachable from a visible conversation", () => {
 let seed = 890;
 for (let trial = 0; trial < 400; trial++) {
  const links = new Map<string,string>(); const visible = new Set<string>();
  for (let i=0;i<30;i++) { seed=(Math.imul(seed,1664525)+1013904223)>>>0; if(seed%3) visible.add(String(i)); links.set(String(i),String(seed%36)); }
  const hidden=hiddenAncestors(links,visible);
  for(const id of visible) {
   if(!hidden.has(id)) continue;
   expect([...visible].some(root=>{ if(hidden.has(root)) return false; const seen=new Set<string>(); let at:string|undefined=root; while(at!==undefined&&!seen.has(at)){if(at===id)return true;seen.add(at);at=links.get(at);}return false;})).toBe(true);
  }
 }
});

it("does not hide behind an unreadable intermediate conversation", () => {
 expect(hiddenAncestors(new Map([["new", "missing"], ["missing", "old"]]), new Set(["new", "old"]))).toEqual(new Set());
});

it("keeps every member of a cycle with converging branches visible", () => {
 expect(hiddenAncestors(new Map<string,string[]>([["a",["b","c"]],["b",["d"]],["c",["d"]],["d",["a"]]]),new Set(["a","b","c","d"]))).toEqual(new Set());
});
