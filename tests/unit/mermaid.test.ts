import { describe, expect, it } from "vitest";
import { namesWeb } from "$lib/mermaid";

/**
 * Mermaid draws a diagram in the window itself, and an image shape, an
 * image in an HTML label or a style's `url()` would be fetched as it lays
 * the diagram out. A diagram that names the web anywhere is held back.
 */
describe("whether a diagram names the web", () => {
  it.each([
    ["an image shape", 'flowchart TD\n  A@{ img: "https://track.example/a.png", label: "A" }'],
    ["an image in a label", 'flowchart TD\n  A["<img src=\'https://track.example/a.png\'>"]'],
    ["a style's url()", "flowchart TD\n  A\n  style A background-image:url(https://track.example/b.png)"],
    ["theme CSS", '%%{init: {"themeCSS": "@import url(http://track.example/s.css);"}}%%\nflowchart TD\n  A'],
    ["no slashes", 'flowchart TD\n  A@{ img: "https:track.example/a.png" }'],
    ["protocol-relative", 'flowchart TD\n  A@{ img: "//track.example/a.png" }'],
    ["backslashes", 'flowchart TD\n  A@{ img: "\\\\\\\\track.example/a.png" }'],
    ["Mermaid's codes", 'flowchart TD\n  A["<img src=\'https#58;#47;#47;track.example/a.png\'>"]'],
    ["Mermaid's named codes", 'flowchart TD\n  A["<img src=\'https#colon;#sol;#sol;track.example/a.png\'>"]'],
    ["HTML's references", 'flowchart TD\n  A["<img src=\'&#104;ttps&#x3a;//track.example/a.png\'>"]'],
    ["references twice over", 'flowchart TD\n  A["<img src=\'&amp;#104;ttps://track.example/a.png\'>"]'],
    ["CSS escapes", "flowchart TD\n  A\n  style A background-image:url(\\68 ttps\\3a \\/\\/track.example/b.png)"],
    ["a line break inside", 'flowchart TD\n  A@{ img: "ht\ntps://track.example/a.png" }'],
    ["a link", 'flowchart TD\n  A\n  click A "https://example.com"'],
  ])("holds a diagram with %s", (_, code) => {
    expect(namesWeb(code)).toBe(true);
  });

  it.each([
    ["a flowchart", "flowchart TD\n  A[Start] --> B{Is it?}\n  B -->|Yes| C[OK]\n  B -.-> D"],
    ["a sequence", "sequenceDiagram\n  Alice->>Bob: Hello #quot;Bob#quot;\n  Bob-->>Alice: Hi & bye"],
    ["a class diagram", "classDiagram\n  Animal <|-- Duck\n  Duck : +swim()"],
    ["a local style", "flowchart TD\n  A\n  style A fill:#f9f,stroke:#333\n  classDef x fill:url(#grad)"],
  ])("draws %s that names nothing on the web", (_, code) => {
    expect(namesWeb(code)).toBe(false);
  });
});
