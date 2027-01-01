// node scripts/record/b-side-sound.mjs [--rough]
// Gives the film in RECORDINGS its sound, and packs it as a page. Every sound is made here. What the needle plays is made from the same days as the record it stands on.
// CHORD_TAKES holds the takes, FFMPEG names the program to use, on a Mac. EVENTS names a file for the times.
import { chromium } from "@playwright/test";
import { readFileSync, writeFileSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { spawnSync } from "node:child_process";
const output = process.env.RECORDINGS, dir = process.env.CHORD_TAKES, rough = process.argv.includes("--rough");
if (!output || !dir) throw Error("Set RECORDINGS to the folder with the film and CHORD_TAKES to the takes");
const RATE = 48000, FPS = 30, SECONDS = 60, LENGTH = RATE * SECONDS - 1024, LOUD = -17, PEAK = -3.2, TAU = 2 * Math.PI;
const film = join(output, rough ? "rough-silent.mp4" : "chord-b-side-silent.mp4"), work = mkdtempSync(join(tmpdir(), "b-side-sound-"));
function ff(...args) {
  const run = spawnSync(process.env.FFMPEG || "ffmpeg", ["-hide_banner", "-nostats", "-y", ...args], { maxBuffer: 1 << 28 });
  if (run.status) throw Error(String(run.error ?? run.stderr));
  return run;
}

let seed = 20261231;
const random = () => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; };
const spread = (by) => (random() * 2 - 1) * by;
const rise = (x) => (1 - Math.cos(Math.PI * Math.min(1, Math.max(0, x)))) / 2;
const bus = () => [new Float64Array(LENGTH), new Float64Array(LENGTH)];
const sides = (pan) => [Math.cos(((pan + 1) * Math.PI) / 4), Math.sin(((pan + 1) * Math.PI) / 4)];
/** Adds a mono sound to a bus. */
function put(to, sound, at, gain = 1, pan = 0) {
  const start = Math.round(at * RATE);
  sides(pan).forEach((side, k) => { for (let i = 0; i < sound.length && start + i < LENGTH; i++) to[k][start + i] += sound[i] * gain * side; });
}
/** A second-order filter, run over a sound in place. */
function filter(x, kind, hz, q = 0.707) {
  const w = (TAU * hz) / RATE, a = Math.sin(w) / (2 * q), cos = Math.cos(w), n = 1 + a;
  const [b0, b1, b2] = { low: [(1 - cos) / 2, 1 - cos, (1 - cos) / 2], high: [(1 + cos) / 2, -1 - cos, (1 + cos) / 2], band: [a, 0, -a] }[kind];
  let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
  for (let i = 0; i < x.length; i++) { const v = (b0 * x[i] + b1 * x1 + b2 * x2 + 2 * cos * y1 - (1 - a) * y2) / n; x2 = x1; x1 = x[i]; y2 = y1; x[i] = y1 = v; }
  return x;
}
const noise = (seconds) => Float64Array.from({ length: Math.round(seconds * RATE) }, () => spread(1));

const HZ = (name) => typeof name === "number" ? 440 * 2 ** ((name - 69) / 12) : 440 * 2 ** (({ C: -9, D: -7, E: -5, F: -4, G: -2, A: 0, B: 2 }[name[0]] + (name[1] === "#") + 12 * (+name.at(-1) - 4)) / 12);
/** A string under felt: a slow hammer, few overtones, and the higher ones gone first. */
function felt(name, { ring = 4.5, soft = 1 } = {}) {
  const f = HZ(name), x = new Float64Array(Math.round(Math.min(ring * 1.6, 12) * RATE));
  for (let k = 1; k <= 9 && k * f < 7000; k++) {
    const level = Math.exp(-(k - 1) * 0.62 * soft) * (k === 2 ? 1.25 : 1) * (1 - 0.35 * (k % 4 === 0));
    const t60 = (ring * (261 / f) ** 0.35) / (1 + 0.42 * (k - 1)), fall = 6.9 / t60;
    const phase = random() * TAU;
    for (const apart of [-0.35, 0.3]) {
      const w = (TAU * f * k * Math.sqrt(1 + 0.00035 * k * k) * 2 ** (apart / 1200)) / RATE, turn = phase + (apart > 0 ? 0.5 : 0);
      for (let i = 0; i < x.length; i++) { const t = i / RATE; x[i] += 0.5 * level * Math.sin(w * i + turn) * (0.8 * Math.exp(-fall * t) + 0.2 * Math.exp(-fall * 3.5 * t)); }
    }
  }
  const knock = filter(filter(noise(0.05), "low", 900), "high", 180);
  for (let i = 0; i < knock.length; i++) x[i] += knock[i] * 0.5 * Math.exp(-i / RATE / 0.011);
  const end = x.length - 0.3 * RATE;
  for (let i = 0; i < x.length; i++) x[i] *= rise(i / RATE / 0.01) * (i > end ? 1 - rise((i - end) / (0.3 * RATE)) : 1);
  return x;
}
/** A held tone of breath more than bow, as loud at each moment as `level` says. */
function held(name, seconds, level) {
  const f = HZ(name), x = new Float64Array(Math.round(seconds * RATE));
  for (const apart of [-2, 0, 2.3]) for (let k = 1; k <= 6; k++) {
    const w = (TAU * f * k * 2 ** (apart / 1200)) / RATE, turn = random() * TAU, sway = 0.13 + random() * 0.2, from = random() * TAU, part = apart ? 0.3 : 1;
    for (let i = 0; i < x.length; i++) x[i] += part * (Math.sin(w * i + turn) * (1 + 0.25 * Math.sin((TAU * sway * i) / RATE + from))) / (1.6 * k ** 1.9);
  }
  for (let i = 0; i < x.length; i++) x[i] *= level(i / RATE);
  return x;
}
/** Something struck and damped at once: a few short tones and a breath of noise. */
function struck(tones, { air = 0.3, at = 2000, wide = 0.8, short = 0.006, on = 0.0012 } = {}) {
  const x = filter(noise(0.3), "band", at, wide);
  for (let i = 0; i < x.length; i++) {
    const t = i / RATE;
    x[i] *= air * Math.exp(-t / short);
    for (const [hz, level, fall] of tones) x[i] += level * Math.sin(TAU * hz * t) * Math.exp(-t / fall);
    x[i] *= rise(t / on) * (1 - rise((t - 0.24) / 0.05));
  }
  return x;
}
/** A room of eight echoes that feed each other, darker as they go. */
function room([left, right], seconds, dark = 0.35) {
  const sizes = [1427, 1777, 1973, 2099, 2543, 2833, 3217, 3511], n = sizes.length, lines = sizes.map((s) => new Float64Array(s));
  const keep = sizes.map((s) => 10 ** ((-3 * s) / RATE / seconds)), low = new Float64Array(n), wet = bus(), got = new Float64Array(n), late = Math.round(0.018 * RATE);
  for (let i = 0; i < LENGTH; i++) {
    let sum = 0;
    for (let k = 0; k < n; k++) { low[k] += (1 - dark) * (lines[k][i % sizes[k]] - low[k]); got[k] = low[k] * keep[k]; sum += got[k]; }
    for (let k = 0; k < n; k++) { lines[k][i % sizes[k]] = got[k] - (2 / n) * sum + (i >= late ? (k % 2 ? right : left)[i - late] * (k & 2 ? -1 : 1) : 0); wet[k % 2][i] += got[k] * (k & 4 ? -0.5 : 0.5); }
  }
  for (const side of wet) filter(side, "high", 140);
  return wet;
}

/** The sound of the whole film. Every step of the story leaves a layer that keeps sounding; the gate takes them away. */
function score({ cues, full, cuts, lands }) {
  const dry = bus(), sent = bus(), bed = bus(), events = [];
  const at = (kind, more = {}) => { const c = cues.find((c) => c.kind === kind && Object.entries(more).every(([k, v]) => c[k] === v)); if (!c) throw Error("Never in the picture: " + kind); return c.at; };
  const shot = (name) => cuts.find((c) => c.shot === name).at, mark = (kind, what, time) => events.push({ kind, what, at: time });
  const add = (sound, time, gain, { pan = 0, send = 0.3 } = {}) => { put(dry, sound, time, gain, pan); if (send) put(sent, sound, time, gain * send, pan * 0.6); };
  const felts = new Map(), string = (tone, how) => { const key = tone + JSON.stringify(how); if (!felts.has(key)) felts.set(key, felt(tone, how)); return felts.get(key); };
  const note = (tone, time, gain, { pan, send, ...how } = {}) => { add(string(tone, { ring: 4.5, ...how }), time, gain, { pan, send }); mark("note", String(tone), time); };

  // The small sounds of hands: keys, taps, the lid, the needle set down.
  for (const c of cues) {
    if (c.kind === "key") { const body = (c.space ? 290 : 410) * 2 ** spread(0.22); add(struck([[body, 0.5, 0.011], [body * 2.3, 0.2, 0.006]], { air: 0.9, at: (c.space ? 1300 : 2100) * 2 ** spread(0.35), short: 0.005 + random() * 0.003 }), c.at, 0.085 * 10 ** (spread(3) / 20), { pan: spread(0.16), send: 0.05 }); }
    if (c.kind === "enter") add(struck([[215, 0.8, 0.026], [342, 0.45, 0.018], [760, 0.15, 0.008]], { air: 0.8, at: 1200, short: 0.009 }), c.at, 0.14, { send: 0.08 });
    if (c.kind === "tap") add(struck([[330 * 2 ** spread(0.06), 0.8, 0.022], [610, 0.3, 0.012]], { air: 0.5, at: 1100, short: 0.007, on: 0.002 }), c.at, 0.16, { send: 0.08 });
    if (c.kind === "tick") add(struck([[1480 * 2 ** spread(0.03), 0.5, 0.012], [2710, 0.16, 0.007], [520, 0.3, 0.01]], { air: 0.3, at: 3000, short: 0.003 }), c.at, 0.12, { pan: -0.25 + c.i * 0.05, send: 0.16 });
    if (c.kind === "lid" || c.kind === "lid opens") add(struck([[172, 0.9, 0.06], [251, 0.8, 0.045], [388, 0.45, 0.03]], { air: 0.7, at: 480, short: 0.022, on: 0.004 }), c.at, c.kind === "lid" ? 0.12 : 0.06, { send: 0.3 });
    if (c.kind === "drop") add(struck([[196, 0.9, 0.05], [311, 0.5, 0.03], [905, 0.2, 0.01]], { air: 1, at: 1500, short: 0.02, on: 0.002 }), c.at, 0.16, { send: 0.25 });
    if (c.kind === "pane") add(filter(Float64Array.from(noise(0.34), (v, i) => v * rise(i / RATE / 0.12) * (1 - rise((i / RATE - 0.12) / 0.2))), "band", 900, 0.9), c.at, 0.05, { send: 0.3 });
    if (!["day", "key"].includes(c.kind)) mark(c.kind, c.kind, c.at);
  }

  // The needle in a groove: dust that is there from the first touch, and is all there is on the bare part.
  const bare = at("bare"), again = shot("round 2"), drop = at("drop");
  const grit = bus();
  for (let t = drop + 0.05; t < lands + 0.3; t += 0.02 + random() ** 2 * 0.22) { const x = struck([[1900 * 2 ** spread(0.8), 0.25, 0.002]], { air: 1, at: 2600 * 2 ** spread(0.7), short: 0.0012, on: 0.0004 }); put(grit, x, t, 0.05 * random() ** 2.5, spread(0.7)); }
  const hiss = [noise(SECONDS), noise(SECONDS)].map((x) => filter(filter(x, "low", 3800, 0.6), "high", 320, 0.6));
  for (const k of [0, 1]) for (let i = 0; i < LENGTH; i++) { const t = i / RATE; grit[k][i] += hiss[k][i] * 0.0045 * rise((t - drop) / 0.25) * (1 - rise((t - lands - 0.2) / 2)); dry[k][i] += grit[k][i]; }

  // The days: struck when the needle is on them. Nothing of them is left once the groove stops.
  const played = bus(), rooms = bus();
  for (const c of cues) if (c.kind === "day") {
    const loud = { build: 0.15, refused: 0.17, again: 0.2, shown: 0.13, plays: 0.19, rest: 0.19 }[c.shot] * c.gain, x = string(c.tone, { ring: 2.6, soft: 1.15 - 0.35 * c.gain });
    put(played, x, c.at, loud, c.pan); put(rooms, x, c.at, loud * 0.4, c.pan * 0.5); mark("note", "day " + c.day, c.at);
  }
  // Between the struck days the record swells with how busy the days are, brighter when they are.
  const level = new Float64Array(LENGTH); { let j = 0, v = 0; for (let i = 0; i < LENGTH; i++) { const t = i / RATE; while (j < full.length - 1 && full[j + 1][0] <= t) j++; const want = full[j] && t >= full[j][0] && t - full[j][0] < 0.05 ? full[j][1] : 0; v += (want - v) * (1 - Math.exp(-1 / (RATE * (want > v ? 0.1 : 0.16)))); level[i] = v; } }
  for (const [tone, gain, pan, from] of [[50, 0.1, -0.1, 0], [57, 0.1, 0.25, 0.05], [62, 0.09, -0.35, 0.15], [64, 0.07, 0.4, 0.3], [69, 0.06, -0.2, 0.45], [74, 0.04, 0.15, 0.55]]) {
    const x = held(tone, SECONDS, () => 1); for (let i = 0; i < LENGTH; i++) x[i] = (x[i] || 0) * clampTo((level[i] - from) / (0.8 - from)) ** 1.3;
    put(played, x, 0, gain, pan); put(rooms, x, 0, gain * 0.35, pan);
  }
  const breath = [noise(SECONDS), noise(SECONDS)].map((x) => filter(filter(x, "low", 2600, 0.6), "high", 420, 0.6));
  for (const k of [0, 1]) for (let i = 0; i < LENGTH; i++) played[k][i] += breath[k][i] * 0.05 * level[i] ** 1.6;
  // On the bare part the strings are let go at once, and the room with them.
  const hush = (t) => (t < bare ? 1 : t < again ? 1 - rise((t - bare) / 0.22) : 1);

  // The layers. Each begins with the step that earned it, thins when the laptop closes and comes back after.
  const lid = at("lid"), needs = shot("needs you"), yes = at("yes"), sentAt = at("sent"), whole = at("whole"), chosen = cues.filter((c) => c.kind === "tap" && c.at > shot("the answer"))[0].at, team = shot("the team"), build = shot("the build"), end = lands - 0.42;
  const layer = (tone, from, gain, pan, more = 1) => {
    const x = held(tone, end - from + 0.5, (s) => {
      const t = s + from, thin = t < lid ? 1 : t < needs ? 1 - 0.85 * rise((t - lid) / 0.5) : 0.15 + 0.85 * rise((t - needs) / 2.5), grown = mixTo(1, more, rise((t - again) / 2.6));
      return rise(s / 1.6) * thin * grown * (t < again ? 1 - rise((t - bare) / 0.22) : rise((t - again - 0.3) / 1.6)) * (1 - rise((t - end) / 0.4));
    });
    put(bed, x, from, gain, pan); put(sent, x, from, gain * 0.3, pan * 0.6); mark("layer", String(tone), from);
  };
  layer(62, shot("the window") + 0.1, 0.03, -0.25, 1.7); layer(57, yes, 0.034, 0.3, 1.8); layer(64, needs + 0.2, 0.026, 0.1, 1.8); layer(69, chosen, 0.034, -0.35, 1.9); layer(50, team, 0.066, 0, 1.6); layer(74, build + 1, 0.017, 0.35, 2.2);
  // Slow pulses from the notes already heard, never in step with each other.
  for (const [tone, from, every, gain, pan] of [[69, yes + 2.9, 2.9, 0.035, 0.3], [62, whole + 1.7, 2.3, 0.045, -0.3], [76, build + 1.1, 1.9, 0.022, 0.45]]) for (let t = from; t < end - 0.5; t += every * (1 + spread(0.06))) if ((t < lid || t > needs) && (t < bare - 0.6 || t > again + 1.2)) note(tone, t, gain * (t > again ? 1.7 : 1), { pan, send: 0.6, ring: 3 });

  note(64, yes, 0.09, { ring: 2, pan: -0.1 }); note(69, yes + 0.13, 0.09, { ring: 2.4, pan: 0.1 });
  note(69, needs, 0.17, { ring: 5, pan: 0.12 });
  note(57, at("wave"), 0.1, { ring: 3, pan: -0.2 }); note(62, at("turn"), 0.13, { ring: 4, pan: 0.15 });
  // Sent: a note that goes to grains while it is sealed, and is itself again once it is open.
  const one = felt("D4", { ring: 9 }), shut = at("sealed"), open = at("open");
  const part = Float64Array.from(one, (v, i) => v * (1 - rise((i / RATE - (shut - sentAt)) / 0.5)));
  add(part, sentAt, 0.15, { send: 0.33 }); mark("note", "sent", sentAt);
  for (let t = shut + 0.05; t < whole - 0.03; t += 0.018 + random() * 0.03) {
    const back = Math.max(0, (t - open) / (whole - open)), ratio = random() < back ? 1 : [1, 1, 1.5, 2, 2, 3, 4][Math.floor(random() * 7)];
    const size = Math.round((0.035 + random() * 0.05 + back * 0.05) * RATE), from = (0.2 + random() * 1.2) * RATE, x = new Float64Array(size);
    for (let i = 0; i < size; i++) { const p = from + i * ratio, j = Math.floor(p); x[i] = (one[j] + (one[j + 1] - one[j]) * (p - j)) * Math.sin((Math.PI * i) / size) ** 2; }
    add(x, t, (0.115 / ratio ** 0.35) * (0.5 + random() * 0.5) * rise((t - shut) / 0.4), { pan: spread(0.85) * (1 - back), send: 0.4 });
  }
  note(62, whole, 0.15, { ring: 5 }); note(74, whole, 0.05, { ring: 4, pan: 0.2 });

  // At rest: the whole chord, and nothing after it but its own ringing.
  for (const [tone, gain, pan] of [[38, 0.09, 0], [50, 0.2, -0.1], [57, 0.2, 0.15], [62, 0.22, -0.25], [66, 0.22, 0.2], [69, 0.17, -0.1], [74, 0.1, 0.25], [76, 0.1, -0.3]]) add(felt(tone, { ring: 9, soft: 0.85 }), lands + (tone === 50 ? 0 : 0.003 + random() * 0.012), gain * 1.25, { pan, send: 0.42 });
  mark("note", "the chord", lands);

  const wet = room(sent, 2.2), playedWet = room(rooms, 1.9), mix = bus();
  for (const k of [0, 1]) {
    for (let i = 0; i < LENGTH; i++) { const t = i / RATE; mix[k][i] = dry[k][i] + bed[k][i] + wet[k][i] * (t > bare && t < again ? 1 - 0.9 * rise((t - bare) / 0.3) : 1) + (played[k][i] + playedWet[k][i]) * hush(t) * (1 - rise((t - end) / 0.4)); }
    filter(mix[k], "high", 45);
    for (let i = 0; i < LENGTH; i++) mix[k][i] *= rise(i / RATE / 0.05) * (1 - rise((i / RATE - 57.9) / 2));
  }
  return { mix, events };
}
const clampTo = (x) => Math.min(1, Math.max(0, x)), mixTo = (a, b, t) => a + (b - a) * t;

/** Rounds off the few highest peaks: the level is down before one comes and back slowly after it. */
function ease([left, right], top) {
  const ahead = Math.round(0.004 * RATE), need = new Float64Array(LENGTH + ahead).fill(1);
  for (let i = 0; i < LENGTH; i++) need[i] = Math.min(1, top / Math.max(1e-9, Math.abs(left[i]), Math.abs(right[i])));
  let level = 1, sum = ahead;
  const least = new Float64Array(LENGTH + ahead).fill(1), back = 1 - Math.exp(-1 / (0.25 * RATE));
  for (let i = 0; i < LENGTH; i++) {
    let low = 1;
    for (let j = i; j < i + ahead; j++) if (need[j] < low) low = need[j];
    level = Math.min(low, level + (1 - level) * back);
    least[i] = level;
    sum += level - (i >= ahead ? least[i - ahead] : 1);
    left[i] *= sum / ahead; right[i] *= sum / ahead;
  }
}
function wav(file, [left, right], gain) {
  const data = Buffer.alloc(44 + LENGTH * 8), head = (text, at) => data.write(text, at, "ascii");
  head("RIFF", 0); data.writeUInt32LE(data.length - 8, 4); head("WAVEfmt ", 8); data.writeUInt32LE(16, 16); data.writeUInt16LE(3, 20); data.writeUInt16LE(2, 22);
  data.writeUInt32LE(RATE, 24); data.writeUInt32LE(RATE * 8, 28); data.writeUInt16LE(8, 32); data.writeUInt16LE(32, 34); head("data", 36); data.writeUInt32LE(LENGTH * 8, 40);
  for (let i = 0; i < LENGTH; i++) { data.writeFloatLE(left[i] * gain, 44 + i * 8); data.writeFloatLE(right[i] * gain, 48 + i * 8); }
  writeFileSync(file, data);
}
/** How loud a file is over its length, and its highest true peak. */
function loudness(file) {
  const said = String(ff("-i", file, "-map", "0:a", "-af", "ebur128=peak=true", "-f", "null", "-").stderr).split("Summary:").at(-1);
  return { lufs: +said.match(/I:\s+(\S+) LUFS/)[1], peak: +said.match(/Peak:\s+(\S+) dBFS/)[1] };
}

/** The sound as a picture: its wave and its tones over the cuts. */
async function chart(stage, file, cuts, events) {
  const pcm = ff("-loglevel", "error", "-i", file, "-map", "0:a", "-ac", "1", "-ar", String(RATE), "-f", "f32le", "-").stdout;
  writeFileSync(join(work, "chart.html"), "<canvas width=2400 height=1300></canvas>");
  await stage.goto("file://" + join(work, "chart.html"));
  await stage.evaluate(({ data, cuts, events }) => {
    const pcm = new Float32Array(Uint8Array.from(atob(data), (v) => v.charCodeAt(0)).buffer), c = document.querySelector("canvas").getContext("2d");
    const L = 70, W = 2310, TOP = 90, WAVE = 330, LOW = 470, TONES = 760, X = (t) => L + (t / 60) * W, N = 4096;
    c.fillStyle = "#0c0d12"; c.fillRect(0, 0, 2400, 1300);
    const peak = pcm.reduce((a, v) => Math.max(a, Math.abs(v)), 0);
    c.fillStyle = "#fff6e6";
    for (let x = 0; x < W; x++) { let a = 0, b = 0; for (let i = Math.floor((x / W) * pcm.length); i < ((x + 1) / W) * pcm.length; i++) { a = Math.min(a, pcm[i]); b = Math.max(b, pcm[i]); } c.fillRect(L + x, TOP + WAVE / 2 - (b / peak) * WAVE / 2, 1, Math.max(1, ((b - a) / peak) * WAVE / 2)); }
    const picture = c.createImageData(W, TONES), re = new Float64Array(N), im = new Float64Array(N);
    for (let x = 0; x < W; x++) {
      const from = Math.round(((x + 0.5) / W) * pcm.length) - N / 2;
      for (let i = 0, j = 0; i < N; i++) { re[j] = (pcm[from + i] || 0) * (0.5 - 0.5 * Math.cos((2 * Math.PI * i) / N)); im[i] = 0; let bit = N >> 1; while (j & bit) { j ^= bit; bit >>= 1; } j |= bit; }
      for (let size = 2; size <= N; size *= 2) for (let k = 0; k < size / 2; k++) {
        const wr = Math.cos((2 * Math.PI * k) / size), wi = -Math.sin((2 * Math.PI * k) / size);
        for (let a = k, b = k + size / 2; b < N; a += size, b += size) { const r = re[b] * wr - im[b] * wi, i = re[b] * wi + im[b] * wr; re[b] = re[a] - r; im[b] = im[a] - i; re[a] += r; im[a] += i; }
      }
      for (let y = 0; y < TONES; y++) {
        const k = Math.min(N / 2 - 1, (50 * 320 ** (1 - y / TONES) * N) / 48000), i = Math.floor(k), m = (j) => Math.hypot(re[j], im[j]) / (N / 4);
        const v = Math.min(1, Math.max(0, (20 * Math.log10(m(i) + (m(i + 1) - m(i)) * (k - i) + 1e-9) + 100) / 75)), p = (y * W + x) * 4;
        picture.data.set([255 * Math.min(1, v * 1.7), 255 * v ** 1.6, 255 * (0.07 + 0.5 * v * (1 - v) + 0.75 * v ** 4), 255], p);
      }
    }
    c.putImageData(picture, L, LOW);
    c.font = "18px system-ui"; c.textAlign = "right"; c.fillStyle = "#a6a9b6";
    for (const hz of [50, 150, 440, 1000, 4000, 16000]) c.fillText(hz < 1000 ? hz : hz / 1000 + "k", L - 8, LOW + 6 + TONES * (1 - Math.log(hz / 50) / Math.log(320)));
    c.textAlign = "left";
    cuts.forEach(({ at, name }, i) => { c.fillStyle = "#6aa7ff"; c.fillRect(X(at), 40 + (i % 2) * 24, 1.5, LOW + TONES - 40); c.fillText(name, X(at) + 5, 54 + (i % 2) * 24); });
    for (const { kind, at } of events) { c.fillStyle = kind === "note" ? "#f28db6" : "#8a8c94"; c.fillRect(X(at), TOP + WAVE + 8, 2, kind === "note" ? 34 : 18); }
    c.fillStyle = "#a6a9b6"; for (let t = 0; t <= 60; t += 5) c.fillText(t + " s", X(t) - (t === 60 ? 34 : 0), 1265);
    c.fillText("Blue: cuts. Pink: notes. Grey: keys, taps and the lid. Tones from 50 Hz to 16 kHz.", L, 1290);
  }, { data: pcm.toString("base64"), cuts, events });
  await stage.locator("canvas").screenshot({ path: join(output, "sound.png") });
}

/** How loud each shot is, from the finished file. */
function grown(file, cuts) {
  return cuts.map(({ at, shot }, i) => { const to = cuts[i + 1]?.at ?? SECONDS, said = String(ff("-ss", String(at), "-t", String(to - at), "-i", file, "-map", "0:a", "-af", "volumedetect", "-f", "null", "-").stderr); return { shot, mean: +said.match(/mean_volume: (\S+)/)[1] }; });
}
const browser = await chromium.launch();
try {
  const stage = await browser.newPage();
  stage.on("pageerror", (error) => { throw error; });
  await stage.goto("file://" + resolve("scripts/record/b-side.html"));
  const heard = await stage.evaluate(() => cues()), { mix, events } = score(heard), sound = join(work, "sound.wav"), done = join(output, rough ? "rough.mp4" : "chord-b-side.mp4");
  wav(sound, mix, 1);
  const gain = 10 ** ((LOUD - loudness(sound).lufs) / 20);
  ease(mix, 10 ** (PEAK / 20) / gain);
  wav(sound, mix, gain);
  wav(sound, mix, gain * 10 ** ((LOUD - loudness(sound).lufs) / 20));
  // The system's own encoder: ffmpeg's leaves small ticks in long quiet notes.
  ff("-i", film, "-i", sound, "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac_at", "-b:a", rough ? "128k" : "192k", "-movflags", "+faststart", done);
  if (!rough) {
    // The film as one page to send, with the last frame on it until it is played.
    const small = join(work, "page.mp4"), still = join(work, "poster.jpg"), data = (file) => readFileSync(file).toString("base64");
    ff("-i", join(output, "page-silent.mp4"), "-i", sound, "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac_at", "-b:a", "56k", "-movflags", "+faststart", small);
    ff("-i", join(output, "poster.png"), "-vf", "scale=800:-1:flags=lanczos", "-q:v", "7", still);
    writeFileSync(join(output, "film.html"), `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Chord, the B side</title><style>html{height:100%}body{margin:0;min-height:100%;display:grid;place-items:center;background:#2b1830}video{width:100%;max-height:100vh;display:block}</style><video controls playsinline poster="data:image/jpeg;base64,${data(still)}" src="data:video/mp4;base64,${data(small)}"></video></html>`);
  }
  await chart(stage, done, heard.cuts.map(({ at, shot }) => ({ at, name: shot })), events);
  if (process.env.EVENTS) writeFileSync(process.env.EVENTS, JSON.stringify(events, null, 1));
  console.log(done, loudness(done), events.length, "sounds, the chord at", heard.lands);
  for (const { shot, mean } of grown(done, heard.cuts)) console.log(shot.padEnd(14), mean);
} finally {
  await browser.close();
  rmSync(work, { recursive: true });
}
