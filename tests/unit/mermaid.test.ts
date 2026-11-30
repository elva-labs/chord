import { describe, expect, it } from "vitest";
import { cleanDiagram, cssLoads, FRAME_POLICY } from "$lib/mermaid";

/**
 * Mermaid lays a diagram out in a frame that loads nothing, and the SVG it
 * hands back is cleared of all that could load from outside the document
 * before the window shows it. These are SVGs as Mermaid draws them for
 * diagrams that name the web, by a directive's font, an image shape, an
 * escaped address, an HTML label and a style.
 */

const SVG = (inner: string) =>
  `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" id="d" viewBox="0 0 100 50">${inner}</svg>`;

/** Every address left in the SVG that could be fetched: an attribute
    or a style holding a web address, a `url()` that is not `#`, or an
    element that loads. */
function loads(svg: SVGSVGElement): string[] {
  const found: string[] = [];
  for (const element of [svg, ...svg.querySelectorAll("*")]) {
    if (/^(image|use|feImage|img|iframe|link|video|audio|source|object|embed)$/i.test(element.localName))
      found.push(element.localName);
    for (const attribute of element.attributes) {
      if (element.localName === "a" && attribute.name === "href") continue;
      // A namespace is a name, never fetched.
      if (attribute.name.startsWith("xmlns")) continue;
      if (/https?:|\/\/|url\(\s*["']?[^#\s"']/i.test(attribute.value)) found.push(attribute.value);
    }
    if (element.localName === "style" && cssLoads(element.textContent ?? "")) found.push(element.textContent ?? "");
  }
  return found;
}

describe("the frame a diagram is laid out in", () => {
  it("loads nothing but data: images and fonts", () => {
    expect(FRAME_POLICY).toContain("default-src 'none'");
    expect(FRAME_POLICY).toContain("img-src data:;");
    expect(FRAME_POLICY).toContain("font-src data:;");
    expect(FRAME_POLICY).not.toMatch(/https?:|\*|'self'|blob:|unsafe-eval/);
  });
});

describe("a diagram's SVG cleared before it is shown", () => {
  it.each([
    [
      "a directive's font that spells a background",
      `<style>#d{font-family:x; background-image: url(https:evil.example/c4);}</style><g><text>A</text></g>`,
    ],
    ["an image shape", `<g><image href="https:evil.example/c6" width="10" height="10"/><text>A</text></g>`],
    ["an image shape by xlink", `<g><image xlink:href="https://evil.example/c7"/></g>`],
    [
      "an image in an HTML label",
      `<foreignObject width="50" height="20"><div xmlns="http://www.w3.org/1999/xhtml"><img src="https://track.example/a.png"><span>A</span></div></foreignObject>`,
    ],
    ["a style with an escape", `<style>#d .node{background:u\\72l(https://evil.example/e)}</style>`],
    ["an import", `<style>@import "https://evil.example/s.css";</style>`],
    ["an image set", `<style>#d{background:image-set("https://evil.example/i.png" 1x)}</style>`],
    ["a style attribute", `<g style="background:url(https://evil.example/b.png)"><text>A</text></g>`],
    ["a paint server elsewhere", `<rect fill="url(https://evil.example/p.svg#g)"/>`],
    ["a use elsewhere", `<use href="https://evil.example/u.svg#g"/>`],
    ["a filter image", `<filter id="f"><feImage href="https://evil.example/f.png"/></filter>`],
    ["an animation that retargets", `<a><set attributeName="href" to="https://evil.example/x"/></a>`],
    [
      "HTML in a label that loads",
      `<foreignObject><div xmlns="http://www.w3.org/1999/xhtml"><video poster="https://evil.example/v.png"></video><link rel="stylesheet" href="https://evil.example/l.css"><iframe src="https://evil.example/f"></iframe><div background="https://evil.example/bg.png">x</div><input type="image" src="https://evil.example/i.png"><picture><source srcset="https://evil.example/s.png"></picture></div></foreignObject>`,
    ],
    ["a gradient from elsewhere", `<linearGradient id="g" href="https://evil.example/g.svg#x"/>`],
  ])("keeps nothing that loads from %s", (_, inner) => {
    const svg = cleanDiagram(SVG(inner));
    expect(svg).not.toBeNull();
    expect(loads(svg!)).toEqual([]);
  });

  it("keeps the diagram itself: its style, local references, labels and shapes", () => {
    const svg = cleanDiagram(
      SVG(
        `<style>#d{font-family:inherit;fill:#333}#d .node rect{fill:#eee;stroke:#999}</style>` +
          `<defs><marker id="m"><path d="M0,0L10,5"/></marker><linearGradient id="g"/></defs>` +
          `<path d="M0,0L50,0" marker-end="url(#m)" style="stroke:#333"/>` +
          `<rect fill="url(#g)" class="node" width="10" height="10"/>` +
          `<foreignObject width="50" height="20"><div xmlns="http://www.w3.org/1999/xhtml"><span class="nodeLabel"><p>Start <b>here</b></p></span></div></foreignObject>`,
      ),
    )!;
    expect(svg.querySelector("style")?.textContent).toContain("fill:#eee");
    expect(svg.querySelector("svg > path")?.getAttribute("marker-end")).toBe("url(#m)");
    expect(svg.querySelector("rect")?.getAttribute("fill")).toBe("url(#g)");
    expect(svg.querySelector("foreignObject")?.textContent).toBe("Start here");
    expect(svg.ownerDocument).toBe(document);
  });

  it("keeps a link to the web as one the viewer opens outside, and no other", () => {
    const svg = cleanDiagram(
      SVG(
        `<a xlink:href="https://example.com/doc" target="_blank"><text>web</text></a>` +
          `<a href="javascript:alert(1)"><text>script</text></a>` +
          `<a href="file:///etc/passwd"><text>file</text></a>`,
      ),
    )!;
    const links = [...svg.querySelectorAll("a")];
    expect(links.map((a) => a.getAttribute("href"))).toEqual(["https://example.com/doc", null, null]);
    expect(links[0].hasAttribute("target")).toBe(false);
    expect(links[0].getAttributeNS("http://www.w3.org/1999/xlink", "href")).toBeNull();
  });

  it("drops scripts and event handlers", () => {
    const svg = cleanDiagram(SVG(`<script>alert(1)</script><g onclick="alert(1)" onload="x()"><text>A</text></g>`))!;
    expect(svg.querySelector("script")).toBeNull();
    expect(svg.querySelector("g")?.getAttributeNames()).toEqual([]);
  });

  it("refuses what is not an SVG", () => {
    expect(cleanDiagram(`<img src="https://evil.example/x.png">`)).toBeNull();
    expect(cleanDiagram("")).toBeNull();
  });
});
