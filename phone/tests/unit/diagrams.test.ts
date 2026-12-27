import { expect, it } from "vitest";
import { diagrams } from "../../src/diagrams";

it("loads only the two bundled scripts in an opaque frame when a fence needs drawing", () => {
  const node = document.createElement("article");
  expect(diagrams(node, false)).toBeUndefined();
  node.innerHTML = '<pre><code class="language-mermaid">graph TD; A-->B</code></pre>';
  const close = diagrams(node, false);
  try {
    const frame = document.querySelector("iframe")!;
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(frame.referrerPolicy).toBe("no-referrer");
    const doc = new DOMParser().parseFromString(frame.srcdoc, "text/html");
    const policy = doc.querySelector("meta")!.content;
    expect(policy).toContain("default-src 'none'");
    expect(policy).toContain("connect-src 'none'");
    expect(policy).toContain("frame-src 'none'");
    expect(policy).toContain("worker-src 'none'");
    expect(policy).toContain("img-src data:");
    expect(policy).toContain("font-src data:");
    expect(doc.scripts).toHaveLength(2);
    for (const script of doc.scripts) {
      expect(script.nonce).toBeTruthy();
      expect(policy).toContain(`script-src 'nonce-${script.nonce}';`);
    }
    expect(frame.srcdoc).not.toContain("graph TD");
  } finally {
    close?.();
  }
  expect(document.querySelector("iframe")).toBeNull();
});
