// node scripts/record/b-side/history.mjs <commit>
// Writes days.js: how many commits each UTC day of the history holds, in the whole log and in its first 64 KB.
import { createReadStream, mkdtempSync, openSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { spawnSync } from "node:child_process";
const commit = process.argv[2];
if (!commit) throw Error("Name the commit to read the history of");
const dir = mkdtempSync(join(tmpdir(), "b-side-")), log = join(dir, "log.txt");
spawnSync("git", ["log", "--reverse", "--format=%aI", commit], { stdio: ["ignore", openSync(log, "w"), "inherit"] });
/** A file stream hands over 64 KB at a time. Stopping after the first is the fault the reviewer finds. */
async function read(all) {
  let text = "";
  for await (const part of createReadStream(log, "utf8")) { text += part; if (!all) break; }
  const lines = text.split("\n").slice(0, -1).map((line) => Math.floor(Date.parse(line) / 864e5)), first = Math.min(...lines), days = Array(Math.max(...lines) - first + 1).fill(0);
  for (const day of lines) days[day - first]++;
  return { first, days };
}
const whole = await read(true), part = await read(false);
rmSync(dir, { recursive: true });
if (whole.first !== part.first) throw Error("The two readings start on different days");
writeFileSync("scripts/record/b-side/days.js", `// Made by history.mjs from ${commit}.\nconst FIRST = ${whole.first};\nconst DAYS = ${JSON.stringify(whole.days)};\nconst PART = ${JSON.stringify(part.days)};\n`);
console.log(whole.days.length, "days,", whole.days.reduce((a, b) => a + b), "commits; the first 64 KB holds", part.days.length, "days,", part.days.reduce((a, b) => a + b), "commits");
