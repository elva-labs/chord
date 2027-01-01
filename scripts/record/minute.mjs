import { chromium } from "@playwright/test";
import { readFileSync, writeFileSync, mkdtempSync, readdirSync, linkSync, rmSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { execFileSync } from "node:child_process";
const cuts = [
  [0, "Claude Code, Codex and Antigravity CLI. One app."],
  [4, "Ask for it before you build it."],
  [11, "Pair your phone in seconds."],
  [19, "Pick it up on your phone."],
  [27, "Answer from anywhere."],
  [35, "Nothing is handed over until it's approved."],
  [42, "Agents that show you what they did."],
  [48, "Your laptop, your desktop, your server."],
  [53, "End-to-end encrypted. Only you can read it."],
  [56, "Chord. Open source, for macOS, Windows, Linux and Android."],
];
const output = process.env.RECORDINGS;
if (!output) throw Error("Set RECORDINGS to the output directory");
const rough = process.argv.includes("--rough");
const dir = process.env.CHORD_TAKES || mkdtempSync(join(tmpdir(), "chord-takes-"));
if (!process.env.CHORD_TAKES)
  execFileSync("npm", ["run", "record"], { env: { ...process.env, CHORD_TAKES: dir }, stdio: "inherit" });
const frames = mkdtempSync(join(tmpdir(), "chord-frames-"));
const browser = await chromium.launch();
const read = (file) => readFileSync(file, "utf8");
try {
  const stage = await browser.newPage();
  await stage.setContent(read("scripts/record/minute.html"));
  await stage.evaluate(
    async ({ mark, font }) => {
      window.paths = Array.from(
        new DOMParser().parseFromString(mark, "image/svg+xml").querySelectorAll("path"),
        (p) => p.getAttribute("d"),
      );
      document.fonts.add(
        await new FontFace("Archivo", "url(data:font/woff2;base64," + font + ")", { weight: "600" }).load(),
      );
    },
    {
      mark: read("src-tauri/icons/mark.svg"),
      font: readFileSync("node_modules/@fontsource/archivo/files/archivo-latin-600-normal.woff2").toString(
        "base64",
      ),
    },
  );
  for (const file of readdirSync(dir)) {
    const key = file.split(".")[0];
    if (file.endsWith(".json"))
      await stage.evaluate(([key, value]) => (points[key] = value), [key, JSON.parse(read(join(dir, file)))]);
    if (file.endsWith(".png"))
      await stage.evaluate(
        async ([key, data]) => {
          const img = new Image();
          img.src = "data:image/png;base64," + data;
          await img.decode();
          shots[key] = img;
        },
        [key, readFileSync(join(dir, file)).toString("base64")],
      );
  }
  // Frame ranges within each scene where neither the app nor the camera changes.
  const holds = [
    [[56, 119]],
    [
      [131, 144],
      [145, 160],
      [161, 209],
    ],
    [
      [0, 46],
      [63, 79],
      ...Array.from({ length: 5 }, (_, i) => [80 + i * 12, 91 + i * 12]),
      [140, 145],
      [182, 239],
    ],
    [
      [0, 31],
      [40, 81],
      [90, 137],
      [187, 230],
    ],
    [
      [0, 82],
      [99, 132],
      [137, 167],
      [168, 192],
      [193, 239],
    ],
    [
      [0, 41],
      [42, 77],
      [78, 119],
      [120, 154],
      [155, 182],
      [183, 209],
    ],
    [
      [0, 61],
      [62, 85],
      [161, 179],
    ],
    [
      [0, 15],
      [16, 49],
      [103, 149],
    ],
    [
      [0, 16],
      [71, 89],
    ],
    [[82, 119]],
  ];
  let last;
  for (let n = 0; n < 1800; n++) {
    const i = cuts.findLastIndex(([s]) => s * 30 <= n);
    const [sec, copy] = cuts[i],
      t = n - sec * 30;
    const file = join(frames, n + ".jpg");
    if (!t) console.log(sec, copy);
    // Inclusive runs of identical frames. Each run keeps its first frame.
    const skip = rough ? t % 3 : holds[i].some(([from, to]) => t > from && t <= to);
    if (t && skip) {
      linkSync(last, file);
      continue;
    }
    const data = await stage.evaluate(
      ([i, t, copy]) => {
        draw(i, t, copy);
        return canvas.toDataURL("image/jpeg", 0.98).split(",")[1];
      },
      [i, t, copy],
    );
    writeFileSync(file, Buffer.from(data, "base64"));
    last = file;
  }
} finally {
  await browser.close();
}
const ff = (...args) =>
  execFileSync(process.env.FFMPEG || "ffmpeg", ["-loglevel", "error", "-y", "-threads", "2", ...args], {
    stdio: "inherit",
  });
const video = join(output, rough ? "rough.mp4" : "chord-one-minute.mp4");
ff(
  "-framerate",
  "30",
  "-i",
  join(frames, "%d.jpg"),
  "-an",
  "-c:v",
  "libx264",
  "-threads",
  "3",
  "-preset",
  rough ? "ultrafast" : "veryfast",
  "-crf",
  rough ? "19" : "15",
  "-pix_fmt",
  "yuv420p",
  "-movflags",
  "+faststart",
  video,
);
ff(
  "-i",
  video,
  "-vf",
  "select='eq(mod(n,30),15)',scale=384:216,tile=5x12",
  "-frames:v",
  "1",
  join(output, rough ? "rough-sheet.png" : "contact-sheet.png"),
);
if (!rough) {
  ff("-ss", "3", "-i", video, "-frames:v", "1", join(output, "poster.png"));
  writeFileSync(
    join(output, "cuts.json"),
    JSON.stringify(
      {
        seconds: 60,
        starts: cuts.map(([start]) => start),
        scenes: cuts.map(([start, line]) => ({ start, line })),
      },
      null,
      2,
    ) + "\n",
  );
}
rmSync(frames, { recursive: true });
if (!process.env.CHORD_TAKES) rmSync(dir, { recursive: true });
