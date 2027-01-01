import { fireEvent, render, screen } from "@testing-library/svelte";
import Welcome from "../../src/pages/Welcome.svelte";
import { pairing, resetPairing } from "../../src/pairing.svelte";
import { current, followHistory, resetRoute } from "../../src/route.svelte";
import { account } from "../../src/stage.svelte";

let stop = () => {};

beforeEach(() => {
  resetRoute();
  stop = followHistory();
  pairing.view = { state: "unpaired", ended: null };
});

afterEach(() => {
  stop();
  account.stage = null;
  resetPairing();
});

describe("Welcome", () => {
  it.each([
    ["expired", "ran out of time"],
    ["device-limit", "as many devices"],
    ["too-old", "newer Chord"],
    ["cancelled", "Pairing was cancelled"],
    ["cancel-offline", "Remove the new entry"],
  ] as const)("keeps the reason and Reset when paused after %s", (ended, words) => {
    pairing.view = { state: "unpaired", ended, paused: true };
    render(Welcome);
    expect(screen.getByTestId("welcome-said")).toHaveTextContent(words);
    expect(screen.getByTestId("reset")).toBeEnabled();
    expect(screen.getByTestId("scan")).toHaveClass("pri");
  });

  it("offers a reversible reset confirmation while paused", async () => {
    pairing.view = { state: "unpaired", ended: "key-changed", paused: true };
    render(Welcome);
    await fireEvent.click(screen.getByTestId("reset"));
    expect(screen.getByTestId("reset-words")).toHaveTextContent("unsent messages");
    await fireEvent.click(screen.getByTestId("reset-keep"));
    expect(screen.queryByTestId("reset-confirm")).toBeNull();
    expect(screen.getByTestId("type-code")).toHaveTextContent("Add this phone again");
  });

  it("shows the mark, what the app is for, the three steps and the two ways in", () => {
    account.stage = { issuer: "https://chord.elva.land/", production: true };
    render(Welcome);
    expect(screen.getByTestId("welcome-mark").querySelector("svg")).not.toBeNull();
    expect(screen.getByRole("heading", { name: "Your sessions, on your phone" })).toBeInTheDocument();
    expect(screen.getByTestId("welcome-steps").querySelectorAll("li")).toHaveLength(3);
    expect(screen.getByTestId("scan")).toHaveTextContent("Scan the code");
    expect(screen.getByTestId("type-code")).toHaveTextContent("Type the pairing code");
    expect(screen.queryByText(/account key/)).toBeNull();
    expect(screen.queryByTestId("welcome-stage")).toBeNull();
    expect(screen.queryByTestId("welcome-said")).toBeNull();
  });

  it("says when the build is a development one", () => {
    account.stage = { issuer: "https://dev.example/", production: false };
    render(Welcome);
    expect(screen.getByTestId("welcome-stage")).toHaveTextContent("Development build");
  });

  it("cannot pair in a build that talks to no account service", () => {
    pairing.view = { state: "no-service" };
    account.stage = { issuer: null, production: false };
    render(Welcome);
    expect(screen.getByTestId("scan")).toBeDisabled();
    expect(screen.getByTestId("type-code")).toBeDisabled();
    expect(screen.getByTestId("welcome-stage")).toHaveTextContent("no account service");
  });

  it("says why the last pairing ended", () => {
    pairing.view = { state: "unpaired", ended: "expired" };
    render(Welcome);
    expect(screen.getByTestId("welcome-said")).toHaveTextContent("ran out of time");
  });

  it("opens the typed code", async () => {
    render(Welcome);
    await fireEvent.click(screen.getByTestId("type-code"));
    expect(current()).toEqual({ screen: "code" });
  });
});
