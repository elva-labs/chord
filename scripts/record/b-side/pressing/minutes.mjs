// node scripts/record/b-side/pressing/minutes.mjs <commit>
// Writes minutes.js: the minute of the day of every commit, for each day of the history, as the commits record their own time.
import { writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
const commit = process.argv[2];
if (!commit) throw Error("Name the commit to read the history of");
const lines = spawnSync("git", ["log", "--format=%aI", commit], { encoding: "utf8", maxBuffer: 1 << 28 }).stdout.trim().split("\n");
const days = lines.map((l) => Date.parse(l.slice(0, 10)) / 864e5), first = Math.min(...days), found = Array.from({ length: Math.max(...days) - first + 1 }, () => []);
lines.forEach((l, i) => found[days[i] - first].push(+l.slice(11, 13) * 60 + +l.slice(14, 16)));
for (const day of found) day.sort((a, b) => a - b);
writeFileSync("scripts/record/b-side/pressing/minutes.js", `// Made by minutes.mjs from ${commit}.\nconst BEGAN = ${first};\nconst MINUTES = [\n${found.map((d) => `[${d}]`).join(",\n")}\n];\n`);
console.log(found.length, "days,", lines.length, "commits");
