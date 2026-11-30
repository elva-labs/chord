import { describe, expect, it } from "vitest";
import { altFor, asImage, framePolicy, MOST } from "$lib/mermaid";

/**
 * Mermaid lays a diagram out in a frame that loads nothing and runs only
 * the scripts that carry its nonce, and the window shows the SVG it hands
 * back as a picture from a `data:` address, with the window's fonts inside
 * it and a name for a screen reader.
 */

/** An SVG as Mermaid draws one: sized to its box, with an HTML label. */
const DRAWN =
  `<svg xmlns="http://www.w3.org/2000/svg" id="diagram-1" width="100%" viewBox="-8 -8 320.5 140" style="max-width: 320.5px;">` +
  `<style>#diagram-1{font-family:Inter;fill:#333}</style>` +
  `<g><rect width="10" height="10"/><foreignObject width="50" height="20"><div xmlns="http://www.w3.org/1999/xhtml"><span class="nodeLabel"><p>Start<br>here</p></span></div></foreignObject></g>` +
  `</svg>`;

const FACES = `@font-face{font-family:Inter;src:url("data:font/woff2;base64,AAAA")}`;

/** The SVG a picture's address holds. */
function inside(src: string): Document {
  const prefix = "data:image/svg+xml;charset=utf-8,";
  expect(src.startsWith(prefix)).toBe(true);
  return new DOMParser().parseFromString(decodeURIComponent(src.slice(prefix.length)), "image/svg+xml");
}

describe("the frame a diagram is laid out in", () => {
  it("loads nothing but data: images and fonts, and runs only its nonce's scripts", () => {
    const policy = framePolicy("abc123");
    expect(policy).toContain("default-src 'none'");
    expect(policy).toContain("script-src 'nonce-abc123';");
    expect(policy).toContain("img-src data:;");
    expect(policy).toContain("font-src data:;");
    expect(policy).toContain("webrtc 'block'");
    expect(policy).not.toMatch(/https?:|\*|'self'|blob:|unsafe-eval/);
    expect(policy.split("; ").find((one) => one.startsWith("script-src"))).not.toContain("unsafe-inline");
  });
});

describe("a diagram shown as a picture", () => {
  it("is a data: address of the SVG, well formed, labels and all", () => {
    const src = asImage(DRAWN, "")!;
    const svg = inside(src);
    expect(svg.querySelector("parsererror")).toBeNull();
    expect(svg.documentElement.localName).toBe("svg");
    expect(svg.documentElement.textContent).toContain("Start");
    expect(svg.documentElement.textContent).toContain("here");
  });

  it("carries the window's fonts in a style of its own, ahead of the diagram's", () => {
    const svg = inside(asImage(DRAWN, FACES)!).documentElement;
    const styles = [...svg.children].filter((one) => one.localName === "style");
    expect(styles).toHaveLength(2);
    expect(styles[0].textContent).toBe(FACES);
    expect(styles[1].textContent).toContain("font-family:Inter");
  });

  it("has the size it was laid out at", () => {
    const svg = inside(asImage(DRAWN, "")!).documentElement;
    expect(svg.getAttribute("width")).toBe("320.5");
    expect(svg.getAttribute("height")).toBe("140");
    expect(svg.getAttribute("style") ?? "").not.toContain("max-width");
  });

  it("refuses what is not an SVG, and an SVG too large", () => {
    expect(asImage(`<img src="https://evil.example/x.png">`, "")).toBeNull();
    expect(asImage("", "")).toBeNull();
    expect(asImage(DRAWN + " ".repeat(MOST), "")).toBeNull();
  });
});

describe("what a diagram is called", () => {
  it("is its first line that says something", () => {
    expect(altFor("\n%% a comment\n%%{init: {}}%%\n  flowchart LR\nA-->B")).toBe("flowchart LR");
  });

  it("is its title when its front matter has one", () => {
    expect(altFor('---\ntitle: "The flow"\n---\nflowchart LR\nA-->B')).toBe("The flow");
    expect(altFor("---\nconfig:\n  look: classic\n---\nsequenceDiagram\nA->>B: hi")).toBe("sequenceDiagram");
  });

  it("is Diagram when nothing does", () => {
    expect(altFor("")).toBe("Diagram");
    expect(altFor("%% only a comment\n")).toBe("Diagram");
  });
});
