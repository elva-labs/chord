// node scripts/record/b-side/history.mjs <commit>
// Writes history.js: the minute of the day of every commit, for each day of the history, in the whole log and in its first 64 KB.
import { createReadStream, mkdtempSync, openSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { spawnSync } from "node:child_process";
const commit = process.argv[2];
if (!commit) throw Error("Name the commit to read the history of");
const dir = mkdtempSync(join(tmpdir(), "b-side-")), log = join(dir, "log.txt");
spawnSync("git", ["log", "--reverse", "--format=%aI", commit], { stdio: ["ignore", openSync(log, "w"), "inherit"] });
// A commit made on GitHub or on a machine without a time zone is recorded in UTC, its offset zero. It was made in Sweden, so it is laid at Swedish time, by that date's own offset. All others keep the time they recorded.
const swedish = new Intl.DateTimeFormat("sv-SE", { timeZone: "Europe/Stockholm", dateStyle: "short", timeStyle: "short" });
const local = (line) => (/(Z|\+00:00)$/.test(line) ? swedish.format(new Date(line)) : line.slice(0, 16).replace("T", " "));
/** A file stream hands over 64 KB at a time. Stopping after the first is the fault the reviewer finds. */
async function read(all) {
  let text = "";
  for await (const part of createReadStream(log, "utf8")) { text += part; if (!all) break; }
  const lines = text.split("\n").slice(0, -1), when = lines.map(local), day = (w) => Date.parse(w.slice(0, 10)) / 864e5, first = Math.min(...when.map(day)), days = Array.from({ length: Math.max(...when.map(day)) - first + 1 }, () => []);
  for (const w of when) days[day(w) - first].push(+w.slice(11, 13) * 60 + +w.slice(14, 16));
  for (const list of days) list.sort((a, b) => a - b);
  return { first, days, commits: lines.length, moved: lines.filter((l, i) => l.slice(0, 16).replace("T", " ") !== when[i]).length };
}
const whole = await read(true), part = await read(false);
rmSync(dir, { recursive: true });
if (whole.first !== part.first) throw Error("The two readings start on different days");
const unlike = part.days.flatMap((d, i) => (String(d) === String(whole.days[i]) ? [] : [[i, d]]));
writeFileSync(new URL("history.js", import.meta.url), `// Made by history.mjs from ${commit}.\nconst FIRST = ${whole.first};\nconst MINUTES = [\n${whole.days.map((d) => `[${d}]`).join(",\n")}\n];\n/** What the first 64 KB of the log hold. */\nconst PART = MINUTES.slice(0, ${part.days.length});\n${unlike.map(([i, d]) => `PART[${i}] = [${d}];\n`).join("")}`);
console.log(whole.days.length, "days,", whole.commits, "commits,", whole.moved, "of them moved from UTC; the first 64 KB holds", part.days.length, "days,", part.commits, "commits, unlike the whole on", unlike.map(([i]) => i).join());
