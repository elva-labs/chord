/** A file an answer names, by its path in the folder the session works in,
    and the lines named with it. */
export interface NamedFile {
  path: string;
  lines: { from: number; to: number } | null;
}

/** What makes links of the files an answer names, given by the pane that
    draws the thread. A thread without it draws them as code. */
export interface FileLinks {
  /** The file the words name, or null for none. */
  find: (text: string) => NamedFile | null;
  /** Opens it, from what was clicked in the run `row`. */
  open: (file: NamedFile, row: string, from: HTMLElement) => void;
}

/** The context the thread's `FileLinks` is given under. */
export const fileLinks = Symbol("file-links");
