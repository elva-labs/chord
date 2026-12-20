import { invoke } from "@tauri-apps/api/core";
import { core } from "../../src/core";
import { setAccountGeneration } from "../../src/phone";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => []) }));
afterEach(() => {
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
