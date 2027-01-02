// Reads the piece where there is no page: the page's own scripts, run here.
import { readFileSync } from "node:fs";
const read = (name) => readFileSync(new URL(name, import.meta.url), "utf8");
export const { WHOLE, FILM, written, held, MINUTES, turned, dayOf } = new Function(["history.js", "record.js", "piece.js"].map(read).join("\n") + "\nreturn { WHOLE, FILM, written, held, MINUTES, turned, dayOf };")();
