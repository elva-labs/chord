import { account, loadStage, stageWords } from "../../src/stage.svelte";
import { fakePhone } from "./fakePhone";

describe("stageWords", () => {
  it("says nothing for production or before the app has said", () => {
    expect(stageWords(null)).toBeNull();
    expect(stageWords({ issuer: "https://chord.elva.land/", production: true })).toBeNull();
  });

  it("names a development build, and one with no service", () => {
    expect(stageWords({ issuer: "https://dev.example/", production: false })).toBe("Development build");
    expect(stageWords({ issuer: null, production: false })).toBe("Development build, no account service");
  });
});

describe("loadStage", () => {
  it("keeps what the app says", async () => {
    await loadStage(fakePhone({ issuer: "https://dev.example/", production: false }).phone);
    expect(account.stage).toEqual({ issuer: "https://dev.example/", production: false });
  });

  it("knows nothing when the app fails to say", async () => {
    await loadStage(fakePhone(new Error("gone")).phone);
    expect(account.stage).toBeNull();
  });
});
