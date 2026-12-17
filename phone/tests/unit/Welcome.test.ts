import { render, screen } from "@testing-library/svelte";
import Welcome from "../../src/pages/Welcome.svelte";
import { account } from "../../src/stage.svelte";

afterEach(() => {
  account.stage = null;
});

describe("Welcome", () => {
  it("shows the mark and the name, and no stage for production", () => {
    account.stage = { issuer: "https://chord.elva.land/", production: true };
    render(Welcome);
    expect(screen.getByTestId("welcome-mark").querySelector("svg")).not.toBeNull();
    expect(screen.getByRole("heading", { name: "Chord" })).toBeInTheDocument();
    expect(screen.queryByTestId("welcome-stage")).toBeNull();
  });

  it("says when the build is a development one", () => {
    account.stage = { issuer: "https://dev.example/", production: false };
    render(Welcome);
    expect(screen.getByTestId("welcome-stage")).toHaveTextContent("Development build");
  });
});
