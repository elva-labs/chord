const mount = vi.hoisted(() => vi.fn());
vi.mock("svelte", async (original) => ({ ...await original<typeof import("svelte")>(), mount }));
vi.mock("../../src/App.svelte", () => ({ default: {} }));
vi.mock("../../src/platform", () => ({ stampPlatform: vi.fn(), followKeys: vi.fn() }));

afterEach(() => { delete window.ChordSystem; });

test("a replacement page clears the previous conversation before mounting", async () => {
  const directView = vi.fn();
  window.ChordSystem = { directView, insets: () => "{}", bars: () => {} };
  await import("../../src/main");
  expect(directView).toHaveBeenCalledWith("");
  expect(directView).toHaveBeenCalledBefore(mount);
});
