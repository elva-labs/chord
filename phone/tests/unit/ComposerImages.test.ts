import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { readyImage } from "../../src/images";
import { Conversation } from "$lib/conversation.svelte";
import { Attachments } from "../../src/attachments.svelte";
import Composer from "../../src/components/Composer.svelte";

vi.mock("../../src/images", () => ({ readyImage: vi.fn() }));
afterEach(() => { cleanup(); vi.resetAllMocks(); });
function open() {
  const onSend = vi.fn();
  render(Composer, { conversation: new Conversation(), agent: "Claude", running: true, text: "My draft", onConfigure() {}, onSend });
  return onSend;
}
const image = { mediaType: "image/png", data: "cGhvdG8=" };
async function pick() {
  await fireEvent.change(screen.getByTestId("attach-input"), { target: { files: [new File(["photo"], "photo.png", { type: "image/png" })] } });
}

test.each([null, new Error("provider unavailable")])("a failed first attachment is visible and cannot silently send the draft (%s)", async (failure) => {
  const send = open();
  if (failure === null) vi.mocked(readyImage).mockResolvedValueOnce(null);
  else vi.mocked(readyImage).mockRejectedValueOnce(failure);
  await pick();
  expect(await screen.findByRole("alert")).toHaveTextContent(/could not attach/i);
  expect(screen.getByTestId("send")).toBeDisabled();
  expect(screen.getByTestId("composer-field")).toHaveValue("My draft");
  vi.mocked(readyImage).mockResolvedValueOnce(image);
  await pick();
  await waitFor(() => expect(screen.getByAltText("Attached image 1")).toBeInTheDocument());
  expect(screen.queryByRole("alert")).toBeNull();
  await fireEvent.click(screen.getByTestId("send"));
  expect(send).toHaveBeenCalledWith("My draft", [image]);
});

test("the first pick blocks sending until its bytes are ready", async () => {
  let finish!: (value: typeof image) => void;
  vi.mocked(readyImage).mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  const send = open();
  await pick();
  expect(screen.getByTestId("send")).toBeDisabled();
  finish(image);
  await waitFor(() => expect(screen.getByTestId("send")).toBeEnabled());
  await fireEvent.click(screen.getByTestId("send"));
  expect(send).toHaveBeenCalledWith("My draft", [image]);
});


test("continuing after a failed attachment sends only after an explicit choice", async () => {
  const send = open();
  vi.mocked(readyImage).mockResolvedValueOnce(null);
  await pick();
  await screen.findByRole("alert");
  await fireEvent.click(screen.getByRole("button", { name: "continue without it" }));
  await fireEvent.click(screen.getByTestId("send"));
  expect(send).toHaveBeenCalledWith("My draft", []);
});


test("a picker read survives the composer being remounted", async () => {
  const attachments = new Attachments();
  let finish!: (value: typeof image) => void;
  vi.mocked(readyImage).mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  const props = { conversation: new Conversation(), agent: "Claude", running: true, attachments, text: "My draft", onConfigure() {}, onSend() {} };
  const first = render(Composer, props);
  await pick();
  first.unmount();
  render(Composer, props);
  expect(screen.getByTestId("send")).toBeDisabled();
  finish(image);
  await waitFor(() => expect(screen.getByAltText("Attached image 1")).toBeInTheDocument());
  expect(screen.getByTestId("send")).toBeEnabled();
});

test("clearing the account discards a late picker read", async () => {
  const attachments = new Attachments();
  let finish!: (value: typeof image) => void;
  vi.mocked(readyImage).mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  const reading = attachments.pick([new Blob(["photo"])]);
  attachments.clear();
  finish(image);
  await reading;
  expect(attachments.images).toEqual([]);
  expect(attachments.reading).toBe(0);
  expect(attachments.failed).toBe(false);
});

test("account clearing stops the remaining files even if the current read fails", async () => {
  const attachments = new Attachments();
  let fail!: (error: Error) => void;
  vi.mocked(readyImage).mockImplementationOnce(() => new Promise((_resolve, reject) => { fail = reject; }));
  const reading = attachments.pick([new Blob(["first"]), new Blob(["second"])]);
  attachments.clear();
  fail(new Error("Read interrupted"));
  await reading;
  expect(readyImage).toHaveBeenCalledOnce();
  expect(attachments.reading).toBe(0);
  expect(attachments.failed).toBe(false);
});

test("an empty picker result is visible and logged", async () => {
  const log = vi.spyOn(console, "warn").mockImplementation(() => {});
  try {
    open();
    await fireEvent.change(screen.getByTestId("attach-input"), { target: { files: [] } });
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not attach");
    expect(log).toHaveBeenCalledWith("chord-phone: picker-empty-result");
  } finally { log.mockRestore(); }
});

test("a zero byte picker file is visible and logged", async () => {
  const log = vi.spyOn(console, "warn").mockImplementation(() => {});
  try {
    open();
    await fireEvent.change(screen.getByTestId("attach-input"), { target: { files: [new File([], "empty.png", { type: "image/png" })] } });
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not attach");
    expect(log).toHaveBeenCalledWith("chord-phone: picker-zero-byte-file");
    expect(readyImage).not.toHaveBeenCalled();
  } finally { log.mockRestore(); }
});

test("returning from a picker without change only logs a diagnostic", async () => {
  vi.useFakeTimers();
  const log = vi.spyOn(console, "warn").mockImplementation(() => {});
  try {
    open();
    await fireEvent.click(screen.getByTestId("attach"));
    await fireEvent.focus(window);
    await vi.advanceTimersByTimeAsync(1000);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByTestId("send")).toBeEnabled();
    expect(log).toHaveBeenCalledWith("chord-phone: picker-no-result-on-return");
  } finally { cleanup(); log.mockRestore(); vi.useRealTimers(); }
});


test("cancelling the picker clears its pending flag without blocking sending", async () => {
  const attachments = new Attachments();
  render(Composer, { conversation: new Conversation(), agent: "Claude", running: true, attachments, text: "My draft", onConfigure() {}, onSend() {} });
  await fireEvent.click(screen.getByTestId("attach"));
  expect(attachments.awaitingPicker).toBe(true);
  await fireEvent(screen.getByTestId("attach-input"), new Event("cancel"));
  expect(attachments.awaitingPicker).toBe(false);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByTestId("send")).toBeEnabled();
});

test("a late change after the foreground diagnostic attaches without an error flash", async () => {
  vi.useFakeTimers();
  const log = vi.spyOn(console, "warn").mockImplementation(() => {});
  try {
    open();
    const alerts: Node[] = [];
    const observer = new MutationObserver(records => {
      for (const record of records) for (const node of record.addedNodes)
        if (node instanceof Element && (node.matches('[role="alert"]') || node.querySelector('[role="alert"]'))) alerts.push(node);
    });
    observer.observe(document.body, { childList: true, subtree: true });
    try {
      await fireEvent.click(screen.getByTestId("attach"));
      await fireEvent.focus(window);
      await vi.advanceTimersByTimeAsync(1000);
      expect(screen.queryByRole("alert")).toBeNull();
      vi.mocked(readyImage).mockResolvedValueOnce(image);
      await pick();
      await vi.advanceTimersByTimeAsync(0);
      expect(screen.getByAltText("Attached image 1")).toBeInTheDocument();
      expect(screen.getByTestId("send")).toBeEnabled();
      expect(alerts).toEqual([]);
    } finally { observer.disconnect(); }
  } finally { cleanup(); log.mockRestore(); vi.useRealTimers(); }
});
