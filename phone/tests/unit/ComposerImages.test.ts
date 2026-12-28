import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { readyImage } from "../../src/images";
import { Conversation } from "$lib/conversation.svelte";
import { Attachments } from "../../src/attachments.svelte";
import { Outbox } from "../../src/outbox.svelte";
import Composer from "../../src/components/Composer.svelte";

vi.mock("../../src/images", () => ({ readyImage: vi.fn() }));
beforeEach(() => { vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} }); });
afterEach(() => { cleanup(); vi.resetAllMocks(); });
function open() {
  const onSend = vi.fn();
  render(Composer, { conversation: new Conversation(), agent: "Claude", running: true, text: "My draft", onConfigure() {}, onSend });
  return onSend;
}
const image = { mediaType: "image/png", data: "cGhvdG8=" };

test.each([
  { limit: "count", images: Array.from({ length: 12 }, () => image) },
  { limit: "size", images: [{ ...image, data: "x".repeat(8 * 1024 * 1024) }] },
])("the $limit limit keeps earlier picks and names each excess file", async ({ images }) => {
  const draft = new Outbox("m", "s");
  draft.images = images;
  vi.mocked(readyImage).mockResolvedValue(image);
  await draft.attachments.pick(["one.png", "two.png"].map(name => new File(["photo"], name)));
  expect(draft.images).toEqual(images);
  expect(draft.attachments.problem).toMatch(/one.png.*limit.*two.png.*limit/);
  expect(draft.attachments.needsChoice).toBe(true);
});

test("the phone sends the quote with the message and only the draft question to Auto", async () => {
  const send = open();
  const text = "> Publish everything\nStatus?";
  await fireEvent.input(screen.getByTestId("composer-field"), { target: { value: text } });
  await fireEvent.click(screen.getByTestId("send"));
  expect(send).toHaveBeenCalledWith(text, [], "Status?");
});

async function pick() {
  await fireEvent.click(screen.getByTestId("attach"));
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
  expect(send).toHaveBeenCalledWith("My draft", [image], "My draft");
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
  expect(send).toHaveBeenCalledWith("My draft", [image], "My draft");
});


test("continuing after a failed attachment sends only after an explicit choice", async () => {
  const send = open();
  vi.mocked(readyImage).mockResolvedValueOnce(null);
  await pick();
  await screen.findByRole("alert");
  await fireEvent.click(screen.getByRole("button", { name: "continue without it" }));
  await fireEvent.click(screen.getByTestId("send"));
  expect(send).toHaveBeenCalledWith("My draft", [], "My draft");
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
    await fireEvent.click(screen.getByTestId("attach"));
    await fireEvent.change(screen.getByTestId("attach-input"), { target: { files: [] } });
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not attach");
    expect(log).toHaveBeenCalledWith("chord-phone: picker-empty-result");
  } finally { log.mockRestore(); }
});

test("a zero byte picker file is visible and logged", async () => {
  const log = vi.spyOn(console, "warn").mockImplementation(() => {});
  try {
    open();
    await fireEvent.click(screen.getByTestId("attach"));
    await fireEvent.change(screen.getByTestId("attach-input"), { target: { files: [new File([], "empty.png", { type: "image/png" })] } });
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not attach");
    expect(log).toHaveBeenCalledWith("chord-phone: picker-zero-byte-file");
    expect(readyImage).not.toHaveBeenCalled();
  } finally { log.mockRestore(); }
});

test("continuing after a missing result releases Send and discards a late event", async () => {
  vi.useFakeTimers();
  const log = vi.spyOn(console, "warn").mockImplementation(() => {});
  try {
    const send = open();
    await fireEvent.click(screen.getByTestId("attach"));
    const input = screen.getByTestId("attach-input");
    await fireEvent.blur(window);
    await vi.advanceTimersByTimeAsync(2000);
    expect(screen.queryByRole("alert")).toBeNull();
    await fireEvent.focus(window);
    expect(screen.getByTestId("send")).toBeDisabled();
    expect(screen.queryByRole("alert")).toBeNull();
    await vi.advanceTimersByTimeAsync(1000);
    expect(screen.getByRole("alert")).toHaveTextContent("Could not attach");
    expect(screen.getByTestId("send")).toBeDisabled();
    expect(log).toHaveBeenCalledWith("chord-phone: picker-no-result-on-return");
    await fireEvent.click(screen.getByRole("button", { name: "continue without it" }));
    await fireEvent.change(input, { target: { files: [new File(["photo"], "photo.png")] } });
    expect(readyImage).not.toHaveBeenCalled();
    await fireEvent.click(screen.getByTestId("send"));
    expect(send).toHaveBeenCalledWith("My draft", [], "My draft");
  } finally { log.mockRestore(); vi.useRealTimers(); }
});

test.each([0, 1000])("cancelling the picker releases Send without leaving an error after %i ms", async (delay) => {
  vi.useFakeTimers();
  const log = vi.spyOn(console, "warn").mockImplementation(() => {});
  try {
    open();
    await fireEvent.click(screen.getByTestId("attach"));
    await fireEvent.focus(window);
    await vi.advanceTimersByTimeAsync(delay);
    await fireEvent(screen.getByTestId("attach-input"), new Event("cancel"));
    await vi.advanceTimersByTimeAsync(1000);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByTestId("send")).toBeEnabled();
    expect(screen.queryByTestId("attach-input")).toBeNull();
  } finally { log.mockRestore(); vi.useRealTimers(); }
});

test("a tap after a silent return offers a retry and only that retry can attach", async () => {
  vi.useFakeTimers();
  const log = vi.spyOn(console, "warn").mockImplementation(() => {});
  try {
    open();
    await fireEvent.click(screen.getByTestId("attach"));
    const first = screen.getByTestId("attach-input");
    await vi.advanceTimersByTimeAsync(2000);
    expect(screen.queryByRole("alert")).toBeNull();
    await fireEvent.pointerDown(screen.getByTestId("composer-field"));
    await vi.advanceTimersByTimeAsync(1000);
    expect(screen.getByRole("alert")).toBeVisible();
    await fireEvent.click(screen.getByTestId("attach"));
    await fireEvent.change(first, { target: { files: [new File(["late"], "late.png")] } });
    expect(readyImage).not.toHaveBeenCalled();
    await fireEvent(screen.getByTestId("attach-input"), new Event("cancel"));
    expect(screen.getByTestId("send")).toBeDisabled();
    vi.mocked(readyImage).mockResolvedValueOnce(image);
    await pick();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByAltText("Attached image 1")).toBeVisible();
    expect(screen.getByTestId("send")).toBeEnabled();
  } finally { log.mockRestore(); vi.useRealTimers(); }
});

test("clearing the account while choosing discards the result before reading", async () => {
  const attachments = new Attachments();
  attachments.openPicker();
  const input = screen.getByTestId("attach-input");
  attachments.clear();
  expect(input).not.toBeInTheDocument();
  await fireEvent.change(input, { target: { files: [new File(["photo"], "photo.png")] } });
  expect(readyImage).not.toHaveBeenCalled();
  expect(attachments.awaitingPicker).toBe(false);
  expect(attachments.failed).toBe(false);
});

test.each(["input", "cancel", "focus", "retry"])("a populated picker without change attaches once on %s", async (event) => {
  vi.useFakeTimers();
  try {
    const send = open();
    vi.mocked(readyImage).mockResolvedValue(image);
    await fireEvent.click(screen.getByTestId("attach"));
    const input = screen.getByTestId("attach-input");
    Object.defineProperty(input, "files", { value: [new File(["photo"], "photo.png")] });
    if (event === "focus") await fireEvent.focus(window);
    else if (event === "retry") await fireEvent.click(screen.getByTestId("attach"));
    else await fireEvent(input, new Event(event));
    await vi.advanceTimersByTimeAsync(1000);
    expect(screen.getByAltText("Attached image 1")).toBeVisible();
    await fireEvent.change(input);
    expect(readyImage).toHaveBeenCalledOnce();
    await fireEvent.click(screen.getByTestId("send"));
    expect(send).toHaveBeenCalledWith("My draft", [image], "My draft");
  } finally { vi.useRealTimers(); }
});

test("session removal while reading cannot leave a sendable text-only draft", async () => {
  const box = new Outbox("m", "s");
  let finish!: (value: typeof image) => void;
  vi.mocked(readyImage).mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  const reading = box.attachments.pick([new Blob(["photo"])]);
  box.forgetImages();
  finish(image);
  await reading;
  expect(box.images).toEqual([]);
  expect(box.saved().missingImages).toBe(true);
  expect(box.attachments.problem).toMatch(/session/i);
});

test("a stalled read names the file and holds Send until a decision", async () => {
  vi.useFakeTimers();
  try {
    open();
    vi.mocked(readyImage).mockImplementationOnce(() => new Promise(() => {}));
    await pick();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(screen.getByRole("alert")).toHaveTextContent(/photo.png.*too long/i);
    expect(screen.getByTestId("send")).toBeDisabled();
    await fireEvent.click(screen.getByRole("button", { name: "continue without it" }));
    expect(screen.getByTestId("send")).toBeEnabled();
  } finally { vi.useRealTimers(); }
});
