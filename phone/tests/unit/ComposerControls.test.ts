import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { Conversation } from "$lib/conversation.svelte";
import Composer from "../../src/components/Composer.svelte";
import { READY } from "../conversations";

beforeEach(() => { vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} }); });
afterEach(cleanup);
function open(running = true, controlsAvailable = true) {
  const conversation = new Conversation();
  conversation.apply({ ...READY, modes: [{ value: "default", name: "Ask first", description: "Asks before changes" }, { value: "bypassPermissions", name: "Bypass permissions", description: "Acts without asking" }], commands: [{ name: "review", description: "Review changes", hint: null, skill: false, builtin: true, source: null }] });
  conversation.settings = { model: "opus", effort: "high", mode: "default" };
  const onConfigure = vi.fn();
  const onCompact = vi.fn();
  const onSend = vi.fn();
  render(Composer, { conversation, agent: "Claude", running, controlsAvailable, compactAvailable: controlsAvailable, text: "Keep my draft", onConfigure, onCompact, onSend });
  return { onConfigure, onCompact, onSend };
}
test("ellipsis opens controls while the paperclip stays in the composer", async () => {
  open();
  expect(screen.getByTestId("composer-controls")).toHaveTextContent("···");
  await fireEvent.click(screen.getByTestId("composer-controls"));
  const sheet = screen.getByRole("dialog");
  expect(sheet).not.toHaveTextContent("Attach images");
  expect(sheet).not.toHaveTextContent("More actions");
  expect(screen.getByTestId("attach")).toBeInTheDocument();
});
test("permission changes are confirmed before configuration", async () => {
  const { onConfigure } = open();
  await fireEvent.click(screen.getByTestId("mode-pill"));
  await fireEvent.click(screen.getByRole("button", { name: /Bypass permissions.*Acts/ }));
  expect(onConfigure).not.toHaveBeenCalled();
  await fireEvent.click(screen.getByRole("button", { name: "Use Bypass permissions" }));
  expect(onConfigure).toHaveBeenCalledWith({ mode: "bypassPermissions" });
  expect(screen.getByTestId("composer-field")).toHaveValue("Keep my draft");
});
test("command search inserts without sending or losing the draft", async () => {
  const { onSend } = open();
  await fireEvent.click(screen.getByTestId("composer-controls"));
  await fireEvent.click(screen.getByRole("button", { name: "Commands and skills" }));
  await fireEvent.input(screen.getByRole("searchbox"), { target: { value: "absent" } });
  expect(screen.getByText(/No command or skill matches/)).toBeInTheDocument();
  await fireEvent.input(screen.getByRole("searchbox"), { target: { value: "review" } });
  await fireEvent.click(screen.getByRole("button", { name: /\/review/ }));
  expect(screen.getByTestId("composer-field")).toHaveValue("/review Keep my draft");
  expect(onSend).not.toHaveBeenCalled();
});
test("compact preserves the draft", async () => {
  const { onCompact } = open();
  await fireEvent.click(screen.getByTestId("composer-controls"));
  await fireEvent.click(screen.getByRole("button", { name: "Compact" }));
  await fireEvent.click(screen.getByRole("button", { name: "Compact conversation" }));
  expect(onCompact).toHaveBeenCalledOnce();
  expect(screen.getByTestId("composer-field")).toHaveValue("Keep my draft");
});
test("a stopped process shows last settings and disables changes", async () => {
  open(false);
  await fireEvent.click(screen.getByTestId("composer-controls"));
  expect(screen.getByText(/These are its last settings/)).toBeInTheDocument();
  expect(screen.getByTestId("model-pill")).toBeDisabled();
  expect(screen.getByTestId("effort-pill")).toBeDisabled();
});
test("a machine without composer support disables compact and mode changes", async () => {
  open(true, false);
  await fireEvent.click(screen.getByTestId("mode-pill"));
  expect(screen.getByRole("button", { name: /Bypass permissions.*Acts/ })).toBeDisabled();
});
