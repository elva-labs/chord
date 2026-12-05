import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { parse as parseSvelte } from "svelte/compiler";
import ts from "typescript";
import { describe, expect, it } from "vitest";

/**
 * Guards against harness-id literals (`claude-code`, `codex`, `antigravity`)
 * creeping back into the window (`src/`).
 *
 * The window decides behaviour from harness descriptions and capabilities,
 * never by branching on a harness id. Every remaining literal in `src/` waits
 * on a later core chunk to move its data or route into the harness contract,
 * or is a documented compatibility alias, and is listed explicitly below with
 * why it is still there. Adding a new literal anywhere fails this test, and
 * removing one asks for its count here to be lowered (or its entry dropped)
 * in the same change.
 */

interface Allowed {
  count: number;
  why: string;
}

const ALLOW_LIST: Record<string, Allowed> = {
  "src/lib/agents.svelte.ts": {
    count: 11,
    why: "Shipped agent presets (sonnet/opus) and fixed effort lists wait for models and efforts on harness descriptions; source-to-harness map waits for installed agents to carry their harness from the core.",
  },
  "src/lib/codexProfiles.svelte.ts": {
    count: 1,
    why: "Profile lookup calls the codex_profiles route with the codex account directory until the generic harness_profiles route lands.",
  },
  "src/lib/components/AgentsTab.svelte": {
    count: 2,
    why: "Installed-agent source groups wait for the core to send each installed agent's harness id.",
  },
  "src/lib/conductor.svelte.ts": {
    count: 4,
    why: "modelBelow cheaper-model hint waits for model tiers on harness descriptions (2); LEGACY_AGENT_HARNESSES keeps the two legacy agent-argument harness aliases for one release (2).",
  },
  "src/lib/core.ts": {
    count: 2,
    why: "InstalledAgent.source union waits for the core to send each installed agent's harness id.",
  },
  "src/lib/limitsWords.ts": {
    count: 5,
    why: "Per-harness sign-in hints, sign-in page phrasing and the no-plan line wait for SignIn words on harness descriptions.",
  },
  "src/lib/modelCatalog.svelte.ts": {
    count: 3,
    why: "Model catalog reader dispatches to codex_models and antigravity_models until the generic harness_models route lands.",
  },
  "src/lib/models.ts": {
    count: 8,
    why: "Static model lists and mostCapable wait for models and tiers on harness descriptions.",
  },
  "src/lib/sessions.svelte.ts": {
    count: 1,
    why: "keptBy subagent-tools note waits for description words or a capability in the remaining window cleanup.",
  },
  "src/lib/settingsTools.svelte.ts": {
    count: 4,
    why: "Workflow settings description and listed models text wait for models on harness descriptions.",
  },
  "src/lib/workflows.svelte.ts": {
    count: 4,
    why: "Shipped defaultWorkflow and directWorkflow presets wait for model tiers on harness descriptions and first heard harness defaults.",
  },
};

const SOURCE_EXTENSIONS = new Set([".ts", ".svelte"]);
const HARNESS_LITERAL = /(?<![A-Za-z0-9_-])(claude-code|codex|antigravity)(?![A-Za-z0-9_-])/g;
const EXACT_HARNESS_ID = /^(?:claude-code|codex|antigravity)$/;

interface Hit {
  line: number;
  literal: string;
}

/** 1-based line number of character `offset` in `source`. */
function lineAt(source: string, offset: number): number {
  let line = 1;
  for (let i = 0; i < offset && i < source.length; i += 1) {
    if (source.charCodeAt(i) === 10) line += 1;
  }
  return line;
}

/** Scans `text` for harness-id tokens, reporting lines relative to `fullSource`
    starting at `startOffset`. When `raw` spans multiple lines, each match's
    offset inside `raw` pins its line. */
function collectMatches(
  text: string,
  fullSource: string,
  startOffset: number,
  raw?: string,
): Hit[] {
  const hits: Hit[] = [];
  const multiline = raw !== undefined && raw.includes("\n");
  let searchFrom = 0;
  for (const match of text.matchAll(HARNESS_LITERAL)) {
    const literal = match[1];
    let offset = startOffset;
    if (multiline) {
      const at = raw.indexOf(literal, searchFrom);
      if (at >= 0) {
        offset = startOffset + at;
        searchFrom = at + literal.length;
      }
    }
    hits.push({ line: lineAt(fullSource, offset), literal });
  }
  return hits;
}

/** Parses TypeScript or JavaScript source with the TypeScript compiler and
    collects every harness-id literal in strings, templates, regexes, and
    identifiers (comments are trivia and never visited). */
function scanTypeScript(
  code: string,
  filePath: string,
  fullSource: string,
  baseOffset: number,
  prefixLength = 0,
): Hit[] {
  const hits: Hit[] = [];
  const sourceFile = ts.createSourceFile(
    filePath,
    code,
    ts.ScriptTarget.Latest,
    true,
    ts.ScriptKind.TS,
  );

  const visit = (node: ts.Node) => {
    if (
      ts.isStringLiteral(node) ||
      ts.isNoSubstitutionTemplateLiteral(node) ||
      ts.isTemplateHead(node) ||
      ts.isTemplateMiddle(node) ||
      ts.isTemplateTail(node)
    ) {
      const start = node.getStart(sourceFile);
      const raw = code.slice(start, node.getEnd());
      hits.push(
        ...collectMatches(node.text, fullSource, baseOffset + start - prefixLength, raw),
      );
      return;
    }
    if (ts.isIdentifier(node)) {
      if (EXACT_HARNESS_ID.test(node.text)) {
        const start = node.getStart(sourceFile);
        hits.push({ line: lineAt(fullSource, baseOffset + start - prefixLength), literal: node.text });
      }
      return;
    }
    if (ts.isRegularExpressionLiteral(node)) {
      const start = node.getStart(sourceFile);
      const raw = node.getText(sourceFile);
      hits.push(...collectMatches(raw, fullSource, baseOffset + start - prefixLength, raw));
      return;
    }
    ts.forEachChild(node, visit);
  };

  ts.forEachChild(sourceFile, visit);
  return hits;
}

interface Positioned {
  start: number;
  end: number;
}

function isPositioned(value: unknown): value is Positioned {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as Positioned).start === "number" &&
    typeof (value as Positioned).end === "number"
  );
}

/** Parses a Svelte component with `svelte/compiler` and scans its script blocks
    and template expressions with TypeScript, and its markup text and attribute
    values directly (HTML and JS comments are skipped). */
function scanSvelte(source: string, filePath: string): Hit[] {
  const ast = parseSvelte(source, { modern: true });
  const hits: Hit[] = [];

  const scanScript = (block: { content?: unknown } | null | undefined) => {
    if (!isPositioned(block?.content)) return;
    const { start, end } = block.content;
    hits.push(...scanTypeScript(source.slice(start, end), filePath, source, start));
  };

  const scanExpression = (expr: unknown) => {
    if (!isPositioned(expr)) return;
    const slice = source.slice(expr.start, expr.end);
    hits.push(...scanTypeScript(`(${slice})`, filePath, source, expr.start, 1));
  };

  const scanStatement = (stmt: unknown) => {
    if (!isPositioned(stmt)) return;
    const slice = source.slice(stmt.start, stmt.end);
    hits.push(...scanTypeScript(slice, filePath, source, stmt.start));
  };

  const scanPattern = (pattern: unknown) => {
    if (!isPositioned(pattern)) return;
    const slice = source.slice(pattern.start, pattern.end);
    hits.push(...scanTypeScript(`(${slice}) => {}`, filePath, source, pattern.start, 1));
  };

  const walk = (node: unknown) => {
    if (Array.isArray(node)) {
      for (const item of node) walk(item);
      return;
    }
    if (typeof node !== "object" || node === null) return;
    const rec = node as Record<string, unknown>;
    const type = rec.type;
    if (typeof type !== "string") return;
    if (type === "Comment") return;
    if (type === "Text" && typeof rec.data === "string" && isPositioned(rec)) {
      hits.push(...collectMatches(rec.data, source, rec.start, source.slice(rec.start, rec.end)));
      return;
    }
    if (type === "ConstTag") {
      scanStatement(rec.declaration);
      return;
    }
    if (
      type === "ExpressionTag" ||
      type === "HtmlTag" ||
      type === "RenderTag" ||
      type === "AttachTag" ||
      type === "SpreadAttribute"
    ) {
      scanExpression(rec.expression);
      return;
    }
    if (type === "DebugTag") {
      if (Array.isArray(rec.identifiers)) for (const id of rec.identifiers) scanExpression(id);
      return;
    }
    if (type === "IfBlock") {
      scanExpression(rec.test);
      walk(rec.consequent);
      walk(rec.alternate);
      return;
    }
    if (type === "EachBlock") {
      scanExpression(rec.expression);
      scanPattern(rec.context);
      scanExpression(rec.key);
      walk(rec.body);
      walk(rec.fallback);
      return;
    }
    if (type === "AwaitBlock") {
      scanExpression(rec.expression);
      scanPattern(rec.value);
      scanPattern(rec.error);
      walk(rec.pending);
      walk(rec.then);
      walk(rec.catch);
      return;
    }
    if (type === "KeyBlock") {
      scanExpression(rec.expression);
      walk(rec.fragment);
      return;
    }
    if (type === "SnippetBlock") {
      if (Array.isArray(rec.parameters)) for (const param of rec.parameters) scanPattern(param);
      walk(rec.body);
      return;
    }
    if (type === "Attribute") {
      if (typeof rec.name === "string" && EXACT_HARNESS_ID.test(rec.name) && isPositioned(rec)) {
        hits.push({ line: lineAt(source, rec.start), literal: rec.name });
      }
      walk(rec.value);
      return;
    }
    if (type.endsWith("Directive")) {
      if (type === "StyleDirective") walk(rec.value);
      scanExpression(rec.expression);
      return;
    }
    if (type === "SvelteElement") {
      scanExpression(rec.tag);
      walk(rec.attributes);
      walk(rec.fragment);
      return;
    }
    if (type === "SvelteComponent") {
      scanExpression(rec.expression);
      walk(rec.attributes);
      walk(rec.fragment);
      return;
    }
    if (type === "Fragment") {
      walk(rec.nodes);
      return;
    }
    // Elements, components, boundaries, etc.
    walk(rec.attributes);
    walk(rec.fragment);
  };

  scanScript(ast.module);
  scanScript(ast.instance);
  walk(ast.fragment);
  return hits.sort((a, b) => a.line - b.line);
}

/** Finds every harness-id literal outside comments in `source`, choosing the
    parser by `filePath`'s extension. */
function findLiterals(source: string, filePath = "sample.ts"): Hit[] {
  return filePath.endsWith(".svelte")
    ? scanSvelte(source, filePath)
    : scanTypeScript(source, filePath, source, 0);
}

/** Every `.ts` and `.svelte` file under `dir`, sorted by POSIX path. */
function sourceFiles(dir: string): string[] {
  const found: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      found.push(...sourceFiles(full));
    } else if (entry.isFile()) {
      const dot = entry.name.lastIndexOf(".");
      if (dot >= 0 && SOURCE_EXTENSIONS.has(entry.name.slice(dot))) found.push(full);
    }
  }
  return found.sort();
}

describe("harness-id literals in src/", () => {
  it("parses TypeScript strings, nested templates, interpolations and comments accurately", () => {
    const sample = [
      '// "claude-code" and codex in a line comment',
      '/* "antigravity" in a block comment */',
      'import { readProfiles } from "$lib/codexProfiles.svelte";',
      'const route = "codex_models";',
      'const other = "antigravity_models";',
      'const a = "claude-code";',
      "const b = 'codex';",
      "const c = `antigravity`;",
      "const map = { codex: 1, antigravity: 2 };",
      'const msg = "pick claude-code or codex";',
      'const commentLike = "// codex /* claude-code */";',
      "const nested = `outer ${`//`} codex`;",
      "const commentInExpr = `${/* codex */ 1}`;",
      "const realInExpr = `${/* ignore */ 'antigravity'}`;",
    ].join("\n");
    expect(findLiterals(sample, "sample.ts")).toEqual([
      { line: 6, literal: "claude-code" },
      { line: 7, literal: "codex" },
      { line: 8, literal: "antigravity" },
      { line: 9, literal: "codex" },
      { line: 9, literal: "antigravity" },
      { line: 10, literal: "claude-code" },
      { line: 10, literal: "codex" },
      { line: 11, literal: "codex" },
      { line: 11, literal: "claude-code" },
      { line: 12, literal: "codex" },
      { line: 14, literal: "antigravity" },
    ]);
  });

  it("parses Svelte scripts, markup, attributes, expressions and comments accurately", () => {
    const sample = [
      '<script lang="ts">',
      '  // "codex" in script comment',
      '  const x = `outer ${`//`} claude-code`;',
      '  const y = `${/* antigravity */ 1}`;',
      "</script>",
      '<!-- "codex" in HTML comment -->',
      '<p>//</p><div data-harness="codex"></div>',
      "<div>{/* codex */ 1}</div>",
      '<Comp opts={{ codex: 1 }} />',
      '{#if true}{@const z = "antigravity"}{/if}',
    ].join("\n");
    expect(findLiterals(sample, "Sample.svelte")).toEqual([
      { line: 3, literal: "claude-code" },
      { line: 7, literal: "codex" },
      { line: 9, literal: "codex" },
      { line: 10, literal: "antigravity" },
    ]);
  });

  it("allows no harness-id literals outside the explicit allow-list", () => {
    const hitsByFile: Record<string, Hit[]> = {};

    for (const file of sourceFiles("src")) {
      const rel = relative(".", file).replaceAll("\\", "/");
      const hits = findLiterals(readFileSync(file, "utf8"), rel);
      if (hits.length > 0) hitsByFile[rel] = hits;
    }

    const files = [...new Set([...Object.keys(ALLOW_LIST), ...Object.keys(hitsByFile)])].sort();
    const mismatches: string[] = [];
    for (const file of files) {
      const expected = Object.hasOwn(ALLOW_LIST, file) ? ALLOW_LIST[file].count : 0;
      const found = hitsByFile[file] ?? [];
      if (found.length === expected) continue;
      const where =
        found.length === 0 ? "none" : found.map((hit) => `L${hit.line}:${hit.literal}`).join(", ");
      mismatches.push(`${file}: expected ${expected}, found ${found.length} (${where})`);
    }

    expect(mismatches, "harness-id literal count mismatches in src/").toEqual([]);
  });
});
