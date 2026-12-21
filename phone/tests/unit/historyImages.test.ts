import { cleanup, render, screen, waitFor } from "@testing-library/svelte";
import ImageOf from "$lib/components/conversation/ImageOf.svelte";
import { HISTORY_IMAGE_POLICY } from "$lib/historyImages";
import { following, resetSessions } from "../../src/sessions.svelte";
import { STUDIO, machine, session } from "../lists";

const image = { mediaType: "image/png", data: "", ref: "photo/0", from: { agent: "claude-code", project: STUDIO, session: "one" } };
const found = { mediaType: "image/png", data: "cGhvdG8=" };
function connected(held: boolean) {
  following.list = { inAccount: true, relay: { state: "connected" }, machines: [machine(STUDIO, "Studio", { follows: held ? "held" : "synced" })], sessions: [session("one", "First")] };
}
function show() {
  return render(ImageOf, {
    props: { image, alt: "Photo" },
    context: new Map([[HISTORY_IMAGE_POLICY, { unavailable: () => following.list?.machines[0].follows === "held" ? null : "Image not kept on this phone. Opens when Studio is back." }]]),
  });
}
afterEach(() => { cleanup(); resetSessions(); delete window.__CHORD_PHONE_CORE__; });

test("an image absent from the phone is fetched when its computer returns", async () => {
  const historyImages = vi.fn(async () => [found]);
  window.__CHORD_PHONE_CORE__ = { historyImages, async openUrl() {}, async copyText() {} };
  connected(false);
  show();
  expect(await screen.findByTestId("image-away")).toHaveTextContent("not kept on this phone");
  expect(historyImages).not.toHaveBeenCalled();
  connected(true);
  await waitFor(() => expect(screen.getByAltText("Photo")).toHaveAttribute("src", `data:image/png;base64,${found.data}`));
  expect(historyImages).toHaveBeenCalledWith(image.from, ["photo/0"]);
});

test("a reply from an old connection cannot replace the returning computer's image", async () => {
  let finish!: (value: typeof found[]) => void;
  const historyImages = vi.fn().mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; })).mockResolvedValue([found]);
  window.__CHORD_PHONE_CORE__ = { historyImages, async openUrl() {}, async copyText() {} };
  connected(true);
  show();
  await waitFor(() => expect(historyImages).toHaveBeenCalledOnce());
  connected(false);
  await screen.findByTestId("image-away");
  finish([{ mediaType: "image/jpeg", data: "b2xk" }]);
  connected(true);
  await waitFor(() => expect(screen.getByAltText("Photo")).toHaveAttribute("src", `data:image/png;base64,${found.data}`));
});

test("a permanent miss stops retrying", async () => {
  vi.useFakeTimers();
  try {
    const historyImages = vi.fn(async () => [null]);
    window.__CHORD_PHONE_CORE__ = { historyImages, async openUrl() {}, async copyText() {} };
    connected(true);
    show();
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByTestId("image-unread")).toHaveTextContent("Image unavailable.")
    expect(screen.getByTestId("image-unread")).toHaveAttribute("aria-label", "Image unavailable.");
    await vi.advanceTimersByTimeAsync(180_000);
    expect(historyImages).toHaveBeenCalledOnce();
  } finally { cleanup(); vi.useRealTimers(); }
});

test("a transient failure stays visible throughout a retry", async () => {
  vi.useFakeTimers();
  try {
    let finish!: (value: typeof found[]) => void;
    const historyImages = vi.fn().mockRejectedValueOnce(new Error("Disconnected")).mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    window.__CHORD_PHONE_CORE__ = { historyImages, async openUrl() {}, async copyText() {} };
    connected(true); show();
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByTestId("image-unread")).toBeInTheDocument();
    await vi.advanceTimersByTimeAsync(1000);
    expect(screen.getByTestId("image-unread")).toBeInTheDocument();
    finish([found]);
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.getByAltText("Photo")).toBeInTheDocument();
  } finally { cleanup(); vi.useRealTimers(); }
});
