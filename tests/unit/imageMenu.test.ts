import { withLoginCore } from "../fakeLogins";
import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: unknown[][] = [];
let chosen: string | null = null;
let failing: string | null = null;

vi.mock("$lib/core", () => ({
  core: () => withLoginCore({
    async pickSavePath(name: string) {
      calls.push(["pick", name]);
      return chosen;
    },
    async copyFile(from: string, to: string) {
      if (failing !== null) throw new Error(failing);
      calls.push(["copy", from, to]);
    },
    async copyText(text: string) {
      calls.push(["text", text]);
    },
    async revealPath(path: string) {
      calls.push(["reveal", path]);
    },
  }),
}));

import { flash } from "$lib/flash.svelte";
import {
  closeImageMenu,
  folderNameOf,
  imageMenu,
  onThisMachine,
  openImageMenu,
  resetImageMenu,
  revealImage,
  saveImage,
} from "$lib/imageMenu.svelte";

beforeEach(() => {
  calls.length = 0;
  chosen = null;
  failing = null;
  flash.text = null;
  resetImageMenu();
});

describe("the image menu", () => {
  it("opens where the pointer was and closes", () => {
    openImageMenu("/p/a.png", "data:x", 10, 20);
    expect(imageMenu.open).toEqual({ path: "/p/a.png", url: "data:x", x: 10, y: 20 });
    closeImageMenu();
    expect(imageMenu.open).toBeNull();
  });

  it("saves under the chosen name and says which folder", async () => {
    chosen = "/Users/ada/Downloads/shot.png";
    openImageMenu("/p/a.png", "data:x", 0, 0);
    await saveImage("/p/a.png");
    expect(calls).toEqual([
      ["pick", "a.png"],
      ["copy", "/p/a.png", chosen],
    ]);
    expect(flash.text).toBe("Saved shot.png to Downloads");
    expect(imageMenu.open).toBeNull();
  });

  it("does nothing when the dialog is cancelled", async () => {
    await saveImage("/p/a.png");
    expect(calls).toEqual([["pick", "a.png"]]);
    expect(flash.text).toBeNull();
  });

  it("says why a save failed", async () => {
    chosen = "C:\\Users\\ada\\Downloads\\a.png";
    failing = "disk full";
    await saveImage("C:\\p\\a.png");
    expect(flash.text).toBe("Could not save the image: disk full");
  });

  it("names the folder of a path with either separator", () => {
    expect(folderNameOf("/a/Downloads/x.png")).toBe("Downloads");
    expect(folderNameOf("C:\\a\\Pictures\\x.png")).toBe("Pictures");
    expect(folderNameOf("/x.png")).toBe("the root");
  });

  it("shows a file here but not one on another machine", async () => {
    expect(onThisMachine("/p/a.png")).toBe(true);
    expect(onThisMachine("chord://host/p/a.png")).toBe(false);
    await revealImage("chord://host/p/a.png");
    expect(calls).toEqual([]);
    await revealImage("/p/a.png");
    expect(calls).toEqual([["reveal", "/p/a.png"]]);
  });
});
