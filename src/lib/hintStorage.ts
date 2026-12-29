/** Where the window keeps its own records of hints and of the first
    conversations. */
export const hintStorage = (): Pick<Storage, "getItem" | "setItem"> => localStorage;
