import { NO_INSETS, readInsets } from "../../src/phone";

describe("readInsets", () => {
  it("reads the four sides the bridge reports, and the keyboard", () => {
    expect(readInsets('{"top":24,"right":0,"bottom":48,"left":0}')).toEqual({ top: 24, right: 0, bottom: 48, left: 0, keyboard: 0 });
    expect(readInsets('{"top":24,"right":0,"bottom":48,"left":0,"keyboard":310}')).toMatchObject({ bottom: 48, keyboard: 310 });
  });

  it("takes anything that is not a side as no inset", () => {
    expect(readInsets('{"top":"24","bottom":-3,"left":null,"keyboard":"up"}')).toEqual({ ...NO_INSETS, keyboard: 0 });
    expect(readInsets("not json")).toEqual(NO_INSETS);
    expect(readInsets(undefined)).toEqual(NO_INSETS);
  });
});

it("binds delayed conversation calls to their original Rust account generation", async () => {
  const { accountPhone, phone, setAccountGeneration } = await import("../../src/phone");
  Object.defineProperty(window, "__TAURI_INTERNALS__", { configurable: true, value: {} });
  try {
    setAccountGeneration(1);
    const fromA = accountPhone(phone());
    setAccountGeneration(2);
    await expect(fromA.conversationCall("same-machine", "same-session", "integrated_send")).rejects.toMatchObject({ message: expect.stringContaining("account changed") });
    for (const method of ["integrated_interrupt", "sessions_held_read", "sessions_held_unread"] as const)
      await expect(fromA.sessionAction("same-machine", "same-session", method, { run: "old-run" })).rejects.toMatchObject({ message: expect.stringContaining("account changed") });
    await expect(fromA.conversationFollow("same-machine", "same-session")).rejects.toMatchObject({ message: expect.stringContaining("account changed") });
  } finally {
    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
    setAccountGeneration(null);
  }
});
