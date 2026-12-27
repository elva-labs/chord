// Runs only in the sandbox. The parent's message is data, never markup.
window.addEventListener("message", async ({ source, data }) => {
  if (source !== parent || !Array.isArray(data?.blocks)) return;
  const results = [];
  for (const code of data.blocks) {
    try {
      const library = /** @type {Window & {mermaid?: typeof import("mermaid").default}} */ (window).mermaid;
      if (!library || typeof code !== "string" || code.length > 50000) throw Error();
      library.initialize({
        startOnLoad: false, securityLevel: "stricter", imageLabels: false, theme: "base",
        limits: { maxSourceLength: 50000, maxEdges: 500, maxOutputLength: 8000000 },
        output: { cssVariables: false },
        flowchart: { curve: "basis", useMaxWidth: false, padding: 6, rankSpacing: 18 },
        themeVariables: {
          darkMode: data.dark,
          rowOdd: data.dark ? "#283031" : "#eef3f2",
          rowEven: data.dark ? "#202526" : "#ffffff",
          git0: "#8ccfc5", git1: "#91bde5",
          pie1: data.dark ? "#20534e" : "#bde4df",
          pie2: data.dark ? "#374568" : "#c2cfef",
          fontSize: "14px", primaryColor: data.dark ? "#171b1c" : "#ffffff",
          primaryBorderColor: data.dark ? "#58c0b4" : "#16706a",
          primaryTextColor: data.dark ? "#e6eae9" : "#14181a",
          lineColor: data.dark ? "#82908e" : "#6b7776",
        },
        secure: ["fontFamily", "theme", "themeVariables", "htmlLabels"],
      });
      const { svg } = await library.render("diagram-" + results.length, code);
      results.push(svg.length <= 8000000 ? svg : null);
    } catch { results.push(null); }
  }
  parent.postMessage({ results }, "*");
}, { once: true });
