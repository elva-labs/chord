/** The words in the composer before any context is added. A quoted
    selection and a command name can both come from the agent. */
export function userRequest(draft: string): string | undefined {
  const words = draft.split(/\r?\n/).filter((line) => !/^\s*>/.test(line)).join("\n").trim();
  return words === "" || words.startsWith("/") ? undefined : words;
}
