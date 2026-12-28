import { expect, it } from "vitest";
import { projectSummary } from "$lib/projectSummary";

it("counts each session once and gives the most urgent state priority in any order", () => {
  const older = { asking: false, unread: false, working: false, recent: false, earlier: false };
  const rows = [
    { ...older, asking: true, unread: true, working: true },
    { ...older, unread: true, working: true },
    { ...older, working: true },
    { ...older, recent: true },
    older,
  ];
  expect(projectSummary(rows)).toEqual({ dot: "asking", waiting: 2, asking: 1, unread: 1, working: 1 });
  for (const [i, dot] of ["asking", "unread", "working", "recent", "stale"].entries()) {
    expect(projectSummary(rows.slice(i).reverse()).dot).toBe(dot);
  }
  expect(projectSummary([older])).toMatchObject({ waiting: 0, dot: "stale" });
});

it("has no colour at rest when every session is in Earlier", () => {
  const tucked = { asking: false, unread: false, working: false, recent: false, earlier: true };
  expect(projectSummary([]).dot).toBeNull();
  expect(projectSummary([tucked, { ...tucked, recent: true }]).dot).toBeNull();
  expect(projectSummary([{ ...tucked, recent: true }, { ...tucked, earlier: false }]).dot).toBe("stale");
  for (const dot of ["asking", "unread", "working"] as const) {
    expect(projectSummary([tucked, { ...tucked, [dot]: true }]).dot).toBe(dot);
  }
});
