import { fireEvent, render, screen } from "@testing-library/svelte";
import CheckDigits from "../../src/pages/CheckDigits.svelte";
import Finishing from "../../src/pages/Finishing.svelte";
import Scan from "../../src/pages/Scan.svelte";
import Stuck from "../../src/pages/Stuck.svelte";
import TypedCode from "../../src/pages/TypedCode.svelte";
import { pairing, resetPairing } from "../../src/pairing.svelte";
import { current, followHistory, push, resetRoute } from "../../src/route.svelte";
import { fakePhone } from "./fakePhone";

let stop = () => {};

beforeEach(() => {
  resetRoute();
  resetPairing();
  pairing.view = { state: "unpaired", ended: null };
  stop = followHistory();
});

afterEach(() => {
  stop();
  delete window.__CHORD_PHONE__;
});

describe("the typed code", () => {
  it("reads what is typed as the account does, and continues once all eight are in", async () => {
    const fake = fakePhone();
    window.__CHORD_PHONE__ = fake.phone;
    render(TypedCode);
    const field = screen.getByTestId("code-field") as HTMLInputElement;
    expect(document.activeElement).toBe(field);
    const continueButton = screen.getByTestId("continue");

    await fireEvent.input(field, { target: { value: "hx4f-9kq" } });
    expect(field.value).toBe("HX4F9KQ");
    expect(continueButton).toBeDisabled();
    const cells = screen.getByTestId("pcode").querySelectorAll(".cell");
    expect([...cells].map((cell) => cell.textContent).join("")).toBe("HX4F9KQ");

    await fireEvent.input(field, { target: { value: "HX4F9KQl" } });
    expect(field.value).toBe("HX4F9KQ1");
    expect(continueButton).toBeEnabled();
    await fireEvent.click(continueButton);
    expect(fake.phone.pairCode).toHaveBeenCalledWith("HX4F9KQ1");
  });

  it("says why the camera could not be used, and why a code did not go through", async () => {
    const fake = fakePhone();
    fake.answerCode(new Error("That code is not known or has run out."));
    window.__CHORD_PHONE__ = fake.phone;
    pairing.why = "This phone has no camera, so type the code instead.";
    render(TypedCode);
    expect(screen.getByTestId("typed-why")).toHaveTextContent("no camera");
    const field = screen.getByTestId("code-field");
    await fireEvent.input(field, { target: { value: "HX4F9KQ2" } });
    await fireEvent.click(screen.getByTestId("continue"));
    await vi.waitFor(() => expect(screen.getByTestId("typed-said")).toHaveTextContent("not known"));

    // Typing again clears it.
    await fireEvent.input(field, { target: { value: "HX4F9KQ" } });
    expect(screen.queryByTestId("typed-said")).toBeNull();
  });
});

describe("Check the digits", () => {
  it("waits for the desktop before it shows the digits", () => {
    render(CheckDigits, { digits: null, desktop: null, name: "Pixel 9", trouble: false });
    expect(screen.getByRole("heading")).toHaveTextContent("Sent to your desktop");
    expect(screen.getByTestId("check-fine")).toHaveTextContent("Waiting for your desktop");
    expect(screen.getByTestId("phone-name")).toHaveTextContent("Pixel 9");
  });

  it("shows the digits and the desktop's name for entry", () => {
    render(CheckDigits, { digits: "482 117", desktop: "studio", name: "Pixel 9", trouble: false });
    expect(screen.getByRole("heading")).toHaveTextContent("Type these digits on studio");
    expect(screen.getByTestId("digits")).toHaveTextContent("482 117");
    expect(screen.getByTestId("check-fine")).toHaveTextContent("Waiting for studio");
  });

  it("isolates each mention of the desktop's name from the text around it", () => {
    const { container } = render(CheckDigits, {
      digits: "482 117",
      desktop: "studio",
      name: "Pixel 9",
      trouble: false,
    });
    const isolated = [...container.querySelectorAll("bdi")].map((bdi) => bdi.textContent);
    expect(isolated).toEqual(["studio", "studio"]);
    const rest = container.cloneNode(true) as HTMLElement;
    rest.querySelectorAll("bdi").forEach((bdi) => bdi.remove());
    expect(rest.textContent).not.toContain("studio");
  });

  it("announces the digits to a screen reader once they come, one by one", async () => {
    const shown = render(CheckDigits, { digits: null, desktop: null, name: "Pixel 9", trouble: false });
    const said = screen.getByRole("status");
    expect(said).toHaveAttribute("aria-live", "polite");
    expect(said).toHaveTextContent(/^$/);
    await shown.rerender({ digits: "482 117", desktop: "studio", name: "Pixel 9", trouble: false });
    expect(screen.getByRole("status")).toBe(said);
    expect(said).toHaveTextContent("The six digits are 4 8 2, 1 1 7");
    expect(screen.getByTestId("digits")).toHaveAttribute("aria-hidden", "true");
  });

  it("says when the account cannot be reached, and cancels", async () => {
    const fake = fakePhone();
    window.__CHORD_PHONE__ = fake.phone;
    render(CheckDigits, { digits: "482 117", desktop: "studio", name: "Pixel 9", trouble: true });
    expect(screen.getByTestId("check-fine")).toHaveTextContent("cannot reach your account");
    await fireEvent.click(screen.getByTestId("cancel"));
    expect(fake.phone.pairCancel).toHaveBeenCalledTimes(1);
  });
});

describe("Finishing", () => {
  it("says it finishes, and when the account cannot be reached", async () => {
    const view = render(Finishing, { trouble: false });
    expect(screen.getByRole("heading")).toHaveTextContent("Finishing the pairing");
    expect(screen.getByTestId("finishing-fine")).toHaveTextContent("Finishing");
    await view.rerender({ trouble: true });
    expect(screen.getByTestId("finishing-fine")).toHaveTextContent("as soon as the network is back");
  });

  it("says a cancel is being undone while the phone signs out", () => {
    render(Finishing, { trouble: false, cancelling: true });
    expect(screen.getByTestId("cancelling")).toBeInTheDocument();
    expect(screen.getByRole("heading")).toHaveTextContent("Cancelling the pairing");
    expect(screen.getByTestId("finishing-fine")).toHaveTextContent("Cancelling");
  });
});

describe("Stuck", () => {
  it("says what is wrong and tries again", async () => {
    const fake = fakePhone();
    window.__CHORD_PHONE__ = fake.phone;
    render(Stuck, { trouble: "unwiped" });
    expect(screen.getByRole("heading")).toHaveTextContent("Not everything was deleted");
    await fireEvent.click(screen.getByTestId("retry"));
    expect(fake.phone.pairRetry).toHaveBeenCalledTimes(1);
    await vi.waitFor(() => expect(pairing.view).toEqual({ state: "unpaired", ended: "removed" }));
  });

  it("offers a reset only for a damaged record, and says what it deletes before it does", async () => {
    const fake = fakePhone();
    window.__CHORD_PHONE__ = fake.phone;
    const view = render(Stuck, { trouble: "unreadable" });
    expect(screen.queryByTestId("reset")).toBeNull();
    await view.rerender({ trouble: "damaged" });
    await fireEvent.click(screen.getByTestId("reset"));
    expect(fake.phone.pairReset).not.toHaveBeenCalled();
    expect(screen.getByTestId("reset-words")).toHaveTextContent("deletes everything this phone keeps");
    expect(screen.getByTestId("reset-words")).toHaveTextContent("Then remove the old entry for this phone on a computer.");
    await fireEvent.click(screen.getByTestId("reset-keep"));
    expect(screen.queryByTestId("reset-words")).toBeNull();
    await fireEvent.click(screen.getByTestId("reset"));
    await fireEvent.click(screen.getByTestId("reset-confirm"));
    expect(fake.phone.pairReset).toHaveBeenCalledTimes(1);
    await vi.waitFor(() => expect(pairing.view).toEqual({ state: "unpaired", ended: null }));
  });
});

describe("Scan", () => {
  it("makes the page see-through while it is up, and puts the camera away as it goes", () => {
    const fake = fakePhone();
    window.__CHORD_PHONE__ = fake.phone;
    pairing.scanning = true;
    const view = render(Scan);
    expect(document.documentElement.classList.contains("scanning")).toBe(true);
    view.unmount();
    expect(document.documentElement.classList.contains("scanning")).toBe(false);
    expect(fake.phone.pairScanCancel).toHaveBeenCalledTimes(1);
  });

  it("goes to the typed code in its place", async () => {
    const fake = fakePhone();
    window.__CHORD_PHONE__ = fake.phone;
    push({ screen: "scan" });
    render(Scan);
    await fireEvent.click(screen.getByTestId("type-instead"));
    expect(current()).toEqual({ screen: "code" });
  });
});

it("offers Cancel on a troubled finish and reports an unsaved cancellation", async () => {
  const fake = fakePhone();
  fake.phone.pairCancel = async () => { throw { message: "Cancellation could not be saved" }; };
  window.__CHORD_PHONE__ = fake.phone;
  render(Finishing, { trouble: true });
  await fireEvent.click(screen.getByTestId("cancel"));
  await vi.waitFor(() => expect(screen.getByRole("status")).toHaveTextContent("Cancellation could not be saved"));
});
