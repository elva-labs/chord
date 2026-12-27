import { ScriptKind } from "typescript/ast";
import { API } from "typescript/sync";

const api = new API();

/** Parse TypeScript, including fragments extracted from Svelte components.
 * @param {string} file
 * @param {string} source
 */
export function parseTypeScript(file, source) {
  const retained = api.createSourceFile(file, source, { scriptKind: ScriptKind.TS });
  // The decoded tree remains usable after releasing the native copy.
  retained.dispose();
  return retained.sourceFile;
}
