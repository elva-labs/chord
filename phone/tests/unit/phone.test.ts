import { NO_INSETS, readInsets } from "../../src/phone";

describe("readInsets", () => {
  it("reads the four sides the bridge reports", () => {
    expect(readInsets('{"top":24,"right":0,"bottom":48,"left":0}')).toEqual({ top: 24, right: 0, bottom: 48, left: 0 });
  });

  it("takes anything that is not a side as no inset", () => {
    expect(readInsets('{"top":"24","bottom":-3,"left":null}')).toEqual(NO_INSETS);
    expect(readInsets("not json")).toEqual(NO_INSETS);
    expect(readInsets(undefined)).toEqual(NO_INSETS);
  });
});
