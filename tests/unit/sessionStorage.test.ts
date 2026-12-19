import { beforeEach, expect, it, vi } from "vitest";
import { readSessionValue, writeSessionValue, resetSessionValues, mergeAckedDomains } from "$lib/sessionStorage";
beforeEach(() => { localStorage.clear(); resetSessionValues(); });
it("skips duplicate text and preserves another window's unchanged domains on repeated writes", () => {
  localStorage.setItem("chord.names", '{"a":"first","b":"before"}');
  readSessionValue("chord.names");
  localStorage.setItem("chord.names", '{"a":"first","b":"other window"}');
  writeSessionValue("chord.names", { a: "mine", b: "before" });
  expect(JSON.parse(localStorage.getItem("chord.names")!)).toEqual({ a: "mine", b: "other window" });
  const spy = vi.spyOn(Storage.prototype, "setItem");
  writeSessionValue("chord.names", { a: "mine", b: "before" });
  expect(spy).not.toHaveBeenCalled();
  spy.mockRestore();
  writeSessionValue("chord.names", { a: "mine again", b: "before" });
  expect(JSON.parse(localStorage.getItem("chord.names")!).b).toBe("other window");
});
it("keeps row and token contents with their own CAS versions across writers", () => {
  const before = { version: 1, mine: { '/p': ['a'] }, names: { a: 'old' }, ownNames: [], placeholderNames: [], tokens: {}, versions: { a: 1 } };
  const ours = { ...before, mine: {}, versions: { a: 2 } };
  const theirs = { ...before, names: { a: 'newer' }, versions: { a: 3 }, tokens: { a: { token: 'new', project: '/p' } }, tokenVersions: { a: 1 } };
  const merged: any = mergeAckedDomains(before, ours, theirs);
  expect(merged.mine).toEqual({});
  expect(merged.names.a).toBe('old');
  expect(merged.versions.a).toBe(2);
  expect(merged.tokens.a.token).toBe('new');
  expect(merged.tokenVersions.a).toBe(1);
});

it("retains known sessions after another window clears a whole key", () => {
  localStorage.setItem("chord.names", '{"kept":"name"}');
  readSessionValue("chord.names");
  localStorage.removeItem("chord.names");
  writeSessionValue("chord.names", { kept: "name" });
  expect(JSON.parse(localStorage.getItem("chord.names")!)).toEqual({ kept: "name" });
});

it("merges concurrent first writes to a missing value", () => {
  readSessionValue("chord.mine");
  localStorage.setItem("chord.mine", JSON.stringify({ "/p": ["other"] }));
  writeSessionValue("chord.mine", { "/p": ["mine"] });
  expect(JSON.parse(localStorage.getItem("chord.mine")!)["/p"]).toEqual(["mine", "other"]);
});
