import { followScreen, pageIsDark, screen } from "../../src/screen.svelte";
import { fakePhone } from "./fakePhone";

const root = document.documentElement;
const inset = (side: string) => root.style.getPropertyValue(`--inset-${side}`);

afterEach(() => {
  root.removeAttribute("data-theme");
  root.removeAttribute("style");
});

describe("pageIsDark", () => {
  it("takes the stamp over the system", () => {
    expect(pageIsDark("dark", false)).toBe(true);
    expect(pageIsDark("light", true)).toBe(false);
    expect(pageIsDark(null, true)).toBe(true);
    expect(pageIsDark(null, false)).toBe(false);
  });
});

describe("followScreen", () => {
  it("stamps the insets the phone reports and follows them", () => {
    const fake = fakePhone();
    fake.move({ top: 30, right: 0, bottom: 20, left: 0 });
    const stop = followScreen(fake.phone);
    expect(inset("top")).toBe("30px");
    expect(inset("bottom")).toBe("20px");

    fake.move({ top: 0, right: 40, bottom: 20, left: 12 });
    expect(inset("top")).toBe("0px");
    expect(inset("right")).toBe("40px");
    expect(inset("left")).toBe("12px");
    expect(screen.insets.right).toBe(40);

    stop();
    expect(fake.listeners()).toBe(0);
  });

  it("tells the bars the page's appearance once, and again when it changes", async () => {
    const fake = fakePhone();
    const stop = followScreen(fake.phone);
    expect(fake.bars).toEqual([false]);

    root.setAttribute("data-theme", "dark");
    await vi.waitFor(() => expect(fake.bars).toEqual([false, true]));
    expect(screen.dark).toBe(true);

    root.setAttribute("data-theme", "dark");
    root.setAttribute("data-theme", "light");
    await vi.waitFor(() => expect(fake.bars).toEqual([false, true, false]));
    stop();
  });
});
