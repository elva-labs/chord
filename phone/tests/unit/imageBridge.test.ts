import { cleanup, render, screen, waitFor } from "@testing-library/svelte";
import ImageOf from "$lib/components/conversation/ImageOf.svelte";
import { invoke } from "@tauri-apps/api/core";
import { core } from "../../src/core";
import { setAccountGeneration } from "../../src/phone";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => []) }));
afterEach(() => {
  cleanup();
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  setAccountGeneration(null);
  vi.clearAllMocks();
});

test("history images use the account-scoped conversation bridge after a fresh start", async () => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { configurable: true, value: {} });
  setAccountGeneration(7);
  await core().historyImages({ agent: "claude-code", project: "computer", session: "token" }, ["message/0"]);
  expect(invoke).toHaveBeenCalledWith("conversation_call", { account: 7, machine: "computer", token: "token", method: "history_images", params: { refs: ["message/0"] } });
});

test("allWhole waiting on a locked phone resolves after unlock", async () => {
  const { followGate } = await import("../../src/gate.svelte");
  const { fakePhone } = await import("./fakePhone");
  const { allWhole } = await import("$lib/historyImages");
  const fake = fakePhone();
  const stop = followGate(fake.phone);
  Object.defineProperty(window, "__TAURI_INTERNALS__", { configurable: true, value: {} });
  setAccountGeneration(9);
  const found = { mediaType: "image/png", data: "cGhvdG8=" };
  vi.mocked(invoke).mockRejectedValueOnce({ message: "Chord is locked." }).mockResolvedValue([found]);
  try {
    await vi.waitFor(() => expect(fake.phone.gate).toHaveBeenCalled());
    render(ImageOf, { image: { mediaType: "image/png", data: "", ref: "m/0", from: { agent: "claude-code", project: "computer", session: "token" } }, alt: "Locked photo" });
    let completed = false;
    const pending = allWhole([{ mediaType: "image/png", data: "", ref: "m/0", from: { agent: "claude-code", project: "computer", session: "token" } }]).then(value => { completed = true; return value; });
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledOnce());
    expect(completed).toBe(false);
    expect(screen.getByTestId("image-reading")).toBeInTheDocument();
    fake.tell({ state: "open", ask: false });
    await expect(pending).resolves.toEqual([found]);
    await waitFor(() => expect(screen.getByAltText("Locked photo")).toHaveAttribute("src", `data:image/png;base64,${found.data}`));
  } finally { stop(); }
});
