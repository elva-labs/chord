import { phonePort } from "../../../dev-port.js";

describe("phonePort", () => {
  it("is ten above the desktop's, so moving one moves both", () => {
    expect(phonePort({})).toBe(1430);
    expect(phonePort({ CHORD_DEV_PORT: "5200" })).toBe(5210);
  });

  it("leaves no port past the last a server can listen on", () => {
    expect(() => phonePort({ CHORD_DEV_PORT: "65530" })).toThrow(/no room/);
  });
});
