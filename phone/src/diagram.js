// Runs only in the sandbox. The parent's message is data, never markup.
window.addEventListener("message", async ({ source, data }) => {
  if (source !== parent || !Array.isArray(data?.blocks)) return;
  const results = [];
  for (const code of data.blocks) {
    try {
      const library = /** @type {Window & {mermaid?: typeof import("mermaid").default}} */ (window).mermaid;
      if (!library || typeof code !== "string" || code.length > 50000) throw Error();
      library.initialize({
        startOnLoad: false, securityLevel: "strict", theme: "base",
        flowchart: { useMaxWidth: false, padding: 6, rankSpacing: 18 },
        themeVariables: {
          fontSize: "14px", primaryColor: data.dark ? "#171b1c" : "#ffffff",
          primaryBorderColor: data.dark ? "#58c0b4" : "#16706a",
          primaryTextColor: data.dark ? "#e6eae9" : "#14181a",
          lineColor: data.dark ? "#82908e" : "#6b7776",
        },
        secure: ["secure", "startOnLoad", "securityLevel", "maxTextSize", "maxEdges", "themeCSS", "themeVariables", "htmlLabels"],
      });
      const { svg } = await library.render("diagram-" + results.length, code);
      results.push(svg.length <= 8000000 ? svg : null);
    } catch { results.push(null); }
  }
  parent.postMessage({ results }, "*");
}, { once: true });
