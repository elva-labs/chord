/** The last fence must still draw after two rejected diagrams. */
export const boundedDiagrams = [
  '%%{init: {"limits":{"maxEdges":9999},"maxEdges":9999}}%%\nflowchart LR\nA' + "-->A".repeat(501),
  "flowchart LR\nA-->B\n%% " + "x".repeat(50_000),
  [
    "---",
    "config:",
    "  securityLevel: loose",
    "  themeVariables:",
    "    primaryColor: '#abcdef'",
    "---",
    '%%{init: {"imageLabels":true,"fontFamily":"OutsideFont"}}%%',
    "flowchart LR",
    'A["Read<br/>file"] --> B[Done]',
    'click A "https://invalid.example/"',
  ].join("\n"),
].map((code) => `\`\`\`mermaid\n${code}\n\`\`\``).join("\n\n");
