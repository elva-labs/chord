import { afterEach, expect, it, vi } from "vitest";

const invoke = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {},
  invoke: (...args: unknown[]) => invoke(...args),
}));

afterEach(() => {
  delete (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
});

it("asks for a copy with the number the core gave this page", async () => {
  // Loaded afresh, since the shared setup loads it before the mock applies.
  vi.resetModules();
  (window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__ = {};
  const { core } = await import("$lib/core");
  const copy = { state: "none", why: "removed", reason: null };
  invoke.mockImplementation(async (command: string) => (command === "account_last_copy_page" ? 7 : copy));
  expect(await core().accountLastCopy("c-1", "t-tide", "/u/ada/chord")).toEqual(copy);
  expect(invoke.mock.calls).toEqual([
    ["account_last_copy_page"],
    ["account_last_copy", { id: "c-1", token: "t-tide", project: "/u/ada/chord", page: 7 }],
  ]);
});
