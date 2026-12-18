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
