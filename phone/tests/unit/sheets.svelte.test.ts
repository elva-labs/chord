import { flushSync } from "svelte";
import { back, push, resetRoute } from "../../src/route.svelte";
import { closeUnder, forgetPlace, lockPlace, ownSheet, placeOf, screenUsed, type Place, type Sheet } from "../../src/place.svelte";

const opened = {
  menu: true, clone: "job", steps: true, rowMenu: "row", machines: true, rename: "", confirming: true,
  choice: "On", places: true, trusting: "job", sheet: "confirm", run: ["run"] as string[],
  command: { offer: "o1", block: "b1", command: "npm ci", folder: "/work/shop" },
} as const satisfies Partial<Record<Sheet, unknown>>;
const fresh = Object.keys(opened) as Sheet[];

afterEach(() => {
  lockPlace(false);
  forgetPlace();
  resetRoute();
});

const show = (page: Place, sheet: Sheet, standing?: () => boolean | null) => {
  const leave = $effect.root(() => ownSheet(page, sheet, standing));
  flushSync();
  return leave;
};
const open = (page: Place, sheet: Sheet) => Object.assign(page, { [sheet]: opened[sheet] });
const settled = async () => { await Promise.resolve(); flushSync(); };

describe.each(fresh)("%s", sheet => {
  it("goes with the control that shows it", async () => {
    const page = placeOf();
    const closed = page[sheet];
    open(page, sheet);
    const leave = show(page, sheet);
    screenUsed();
    expect(page[sheet]).toBe(opened[sheet]);
    leave();
    await settled();
    expect(page[sheet]).toBe(closed);
  });

  it("stays through a lock until the screen is used without it", async () => {
    const page = placeOf();
    const closed = page[sheet];
    open(page, sheet);
    const leave = show(page, sheet);
    lockPlace(true);
    leave();
    await settled();
    expect(page[sheet]).toBe(opened[sheet]);
    lockPlace(false);
    const again = show(page, sheet);
    screenUsed();
    expect(page[sheet]).toBe(opened[sheet]);
    lockPlace(true);
    again();
    lockPlace(false);
    screenUsed();
    expect(page[sheet]).toBe(closed);
  });

  it("is forgotten where something else has its place after a lock", () => {
    const page = placeOf();
    const closed = page[sheet];
    open(page, sheet);
    let here = $state<boolean | null>(null);
    const leave = show(page, sheet, () => here);
    expect(page[sheet]).toBe(opened[sheet]);
    here = false;
    flushSync();
    expect(page[sheet]).toBe(closed);
    leave();
  });

  it("does not wait under another screen", () => {
    const page = placeOf();
    const closed = page[sheet];
    open(page, sheet);
    push({ screen: "session", machine: "desk", token: "walk" });
    closeUnder();
    expect(page[sheet]).toBe(closed);
    back();
  });
});

it("a sheet that moves on to the next one stays, and takes its choice along when it goes", async () => {
  const page = placeOf();
  page.sheet = "mode";
  const leave = show(page, "sheet");
  page.pending = "auto";
  page.sheet = "confirm";
  flushSync();
  await settled();
  expect(page.sheet).toBe("confirm");
  leave();
  await settled();
  expect(page.sheet).toBeNull();
  expect(page.pending).toBeNull();
});
