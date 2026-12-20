import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, waitFor } from "@testing-library/svelte";
import SentImages from "$lib/components/conversation/SentImages.svelte";
import { allWhole, readsWaiting, whole, withImagesOf } from "$lib/historyImages";
import type { Core, HistoryOf, IntegratedImage } from "$lib/core";

afterEach(() => {
  cleanup();
  delete window.__CHORD_CORE__;
});

const of: HistoryOf = { agent: "claude-code", project: "/p", session: "s-1" };
const other: HistoryOf = { ...of, session: "s-2" };

/** A core whose history `s-1` holds `u-1/0` and `u-1/1`, answering each
    read once `release` is called, and counting the reads. */
function aCore() {
  const reads: string[][] = [];
  const held: (() => void)[] = [];
  const historyImages = vi.fn(async (asked: HistoryOf, refs: string[]) => {
    reads.push(refs);
    await new Promise<void>((resolve) => held.push(resolve));
    if (asked.session !== "s-1") throw new Error("no such session");
    return refs.map((ref) =>
      ref === "u-1/0" ? { mediaType: "image/png", data: "AAAA" } : ref === "u-1/1" ? { mediaType: "image/png", data: "BBBB" } : null,
    );
  });
  window.__CHORD_CORE__ = { historyImages } as unknown as Core;
  const release = async () => {
    await vi.waitFor(() => expect(held.length).toBeGreaterThan(0));
    for (const go of held.splice(0)) go();
  };
  return { reads, release };
}

const apart = (ref: string, from: HistoryOf = of): IntegratedImage => ({ mediaType: "image/png", data: "", ref, from });

describe("the images of a history read with its images apart", () => {
  it("are read from it together, a history once at a time, and nothing is held once read", async () => {
    const { reads, release } = aCore();
    const first = whole(apart("u-1/0"));
    const second = whole(apart("u-1/1"));
    const again = whole(apart("u-1/0"));
    await vi.waitFor(() => expect(reads).toHaveLength(1));
    // Asked while the first read runs: they wait for the next one.
    const later = whole(apart("u-1/1"));
    await Promise.resolve();
    expect(reads).toEqual([["u-1/0", "u-1/1"]]);
    await release();
    expect(await first).toEqual({ mediaType: "image/png", data: "AAAA" });
    expect(await second).toEqual({ mediaType: "image/png", data: "BBBB" });
    expect(await again).toEqual({ mediaType: "image/png", data: "AAAA" });
    await release();
    expect(await later).toEqual({ mediaType: "image/png", data: "BBBB" });
    expect(reads).toEqual([["u-1/0", "u-1/1"], ["u-1/1"]]);
    expect(readsWaiting()).toBe(0);
  });

  it("fail where the history no longer holds one or cannot be read, and let go of the asks all the same", async () => {
    const { release } = aCore();
    const gone = whole(apart("u-9/0"));
    const unread = whole(apart("u-1/0", other));
    await release();
    await expect(gone).rejects.toThrow("no longer holds");
    await expect(unread).rejects.toThrow("no such session");
    expect(readsWaiting()).toBe(0);
  });

  it("go as they are where they came whole, as from a core that sends them inside", async () => {
    const { reads } = aCore();
    const inside = { mediaType: "image/png", data: "CCCC" };
    expect(await allWhole([inside])).toEqual([inside]);
    expect(reads).toEqual([]);
  });

  it("are told the history they came from, and only those that came apart", () => {
    const inside = { mediaType: "image/png", data: "CCCC" };
    const item = {
      at: 1,
      event: {
        type: "message" as const,
        message: "u-1",
        state: "sent" as const,
        error: null,
        text: "look",
        images: [{ mediaType: "image/png", data: "", ref: "u-1/0" }, inside],
      },
    };
    const read = withImagesOf(item, of);
    expect(read.event.type === "message" && read.event.images).toEqual([{ mediaType: "image/png", data: "", ref: "u-1/0", from: of }, inside]);
    const whole = { ...item, event: { ...item.event, images: [inside] } };
    expect(withImagesOf(whole, of)).toBe(whole);
  });

  it("stand as frames until read, are drawn and opened once read, and say so where they cannot be", async () => {
    const { release } = aCore();
    const onOpen = vi.fn();
    const { getAllByTestId, queryAllByTestId, getByTestId } = render(SentImages, {
      images: [apart("u-1/1"), apart("u-9/0")],
      onOpen,
    });
    expect(getAllByTestId("image-reading")).toHaveLength(2);
    const [thumb] = getAllByTestId("sent-image");
    expect((thumb as HTMLButtonElement).disabled).toBe(true);
    await release();
    await waitFor(() => expect(queryAllByTestId("image-reading")).toHaveLength(0));
    expect(thumb.querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,BBBB");
    expect(getByTestId("image-unread").getAttribute("aria-label")).toBe("The conversation no longer holds this image.");
    await fireEvent.click(thumb);
    expect(onOpen).toHaveBeenCalledWith({ src: "data:image/png;base64,BBBB", caption: "Sent image 1 of 2" });
  });
});
