// node scripts/record/last-light-sound.mjs
// Gives chord-last-light.mp4 in RECORDINGS its sound. Every sound is made here, and its time is the frame the cut draws it on.
// CHORD_TAKES holds the takes, FFMPEG names the program to use, on a Mac. EVENTS names a file for the times.
import { chromium } from "@playwright/test";
import { readFileSync, writeFileSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { spawnSync } from "node:child_process";
const output = process.env.RECORDINGS, dir = process.env.CHORD_TAKES;
if (!output || !dir) throw Error("Set RECORDINGS to the folder with the film and CHORD_TAKES to the takes");
const RATE = 48000, FPS = 30, SECONDS = 60, LENGTH = RATE * SECONDS - 1024, LOUD = -17, PEAK = -2.6, TAU = 2 * Math.PI;
const film = join(output, "chord-last-light.mp4"), work = mkdtempSync(join(tmpdir(), "last-light-sound-"));
function ff(...args) {
  const run = spawnSync(process.env.FFMPEG || "ffmpeg", ["-hide_banner", "-nostats", "-y", ...args], { maxBuffer: 1 << 28 });
  if (run.status) throw Error(String(run.error ?? run.stderr));
  return run;
}

/** Runs the cut without its pictures and keeps the first frame of everything that is heard. */
async function timeline(stage) {
  await stage.goto("file://" + resolve("scripts/record/last-light.html"));
  const boxes = Object.fromEntries(readdirSync(dir).filter((f) => f.endsWith(".json")).map((f) => [f.slice(0, -5), JSON.parse(readFileSync(join(dir, f), "utf8"))]));
  const keys = readdirSync(dir).filter((f) => f.endsWith(".png")).map((f) => f.slice(0, -4));
  return stage.evaluate(({ found, keys }) => {
    Object.assign(boxes, found);
    ready();
    for (const key of keys) shots[key] = { key, density: 1, width: 1, height: 1 };
    const first = {}, before = {};
    let frame = 0, calls = 0, wide = 0;
    const see = (what) => (first[what] ??= frame);
    /** Sees a movement on the frame it has begun. */
    const begun = (what, value) => { if (value > 0.001 && !(before[what] > 0.001)) see(what); before[what] = value; };
    const shot = () => CUTS.findLast(([at]) => at <= frame / 30 + 1e-6)[1];
    c.drawImage = (image) => image.key && see(image.key);
    const rect = c.rect.bind(c), words = say;
    c.rect = (x, y, w, h) => { wide = w; rect(x, y, w, h); };
    window.sealed = () => see("sealed");
    window.picture = () => see("picture " + shot());
    window.strip = () => see("colour");
    window.touch = (x, y, t) => begun(`touch ${shot()} ${calls++}`, t);
    window.arrow = (x, y, press) => begun("press " + shot(), press);
    window.say = (text, x, ...rest) => {
      words(text, x, ...rest);
      see(text);
      // A wiped line is whole once the wipe has passed its last letter.
      if (wide >= x + c.measureText(text).width * 0.94) see(text + " whole");
    };
    for (; frame < 1800; frame++) { calls = 0; wide = 0; draw(frame); }
    const light = Object.fromEntries(keys.filter((k) => /^day\d/.test(k)).map((k) => [k, day.altitude(+k.slice(3))]));
    return { first, light, cuts: CUTS.map(([at, name]) => ({ at, name })) };
  }, { found: boxes, keys });
}

let seed = 20270329;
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

const HZ = (name) => 440 * 2 ** (({ C: -9, D: -7, E: -5, F: -4, G: -2, A: 0, B: 2 }[name[0]] + (name[1] === "#") + 12 * (+name.at(-1) - 4)) / 12);
/** A string under felt: a slow hammer, few overtones, and the higher ones gone first. */
function felt(name, { ring = 4.5, soft = 1, phases = [] } = {}) {
  const f = HZ(name), x = new Float64Array(Math.round(Math.min(ring * 1.6, 12) * RATE));
  for (let k = 1; k <= 9 && k * f < 7000; k++) {
    const level = Math.exp(-(k - 1) * 0.62 * soft) * (k === 2 ? 1.25 : 1) * (1 - 0.35 * (k % 4 === 0));
    const t60 = (ring * (261 / f) ** 0.35) / (1 + 0.42 * (k - 1)), fall = 6.9 / t60;
    const phase = phases[k] ?? random() * TAU;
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
function held(name, seconds, level, phases = []) {
  const f = HZ(name), x = new Float64Array(Math.round(seconds * RATE));
  for (const apart of [-2, 0, 2.3]) for (let k = 1; k <= 6; k++) {
    const w = (TAU * f * k * 2 ** (apart / 1200)) / RATE, turn = (!apart && phases[k]) || random() * TAU, sway = 0.13 + random() * 0.2, from = random() * TAU, part = apart ? (phases.length ? 0.1 : 0.3) : 1;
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

/** What each step of the story leaves sounding: tones already heard, held or come back to slowly, and air that grows brighter. */
function growing({ at, build, refused, right, go, mark }) {
  const out = bus(), sent = bus(), end = mark + 0.1;
  /** Layers by the moment they enter, how long they take to, and their tones. Before the gate each grows on; after it all are there at once. */
  const layers = [
    [at("window0"), 2.5, [["A3", 0.05, -0.3], ["E4", 0.022, 0.3]]],
    [at("list"), 2, [["A4", 0.045, 0.35], ["A3", 0.03, -0.5]]],
    [at("colour"), 1.5, [["D4", 0.07, -0.25], ["D3", 0.045, 0.1]]],
    [at("team0"), 2, [["E4", 0.04, 0.5], ["A4", 0.03, -0.6], ["B4", 0.012, 0.6]]],
    [build, 1.5, [["A3", 0.05, 0.4], ["D5", 0.022, -0.45], ["E5", 0.014, 0.55]]],
    [right, 1, [["D3", 0.03, -0.1], ["A4", 0.03, 0.2], ["D5", 0.02, 0.7]]],
    [at("shown0"), 3, [["E5", 0.016, -0.7], ["A5", 0.01, 0.6], ["D4", 0.04, 0.6], ["B4", 0.014, -0.3]]],
    [at("full1153"), 1.2, [["F#4", 0.05, 0.3], ["F#5", 0.012, -0.5], ["F#4", 0.03, -0.6]]],
  ];
  for (const [from, slow, tones] of layers) for (const [name, gain, pan] of tones) {
    const x = held(name, end - from, (t) => rise(t / slow) * (from < right ? 1 - 0.999 * rise((t + from - refused) / 0.3) + 0.999 * rise((t + from - right - 0.12) / 0.9) : 1));
    put(out, x, from, gain, pan); put(sent, x, from, gain * 0.35, -pan);
  }
  // Pulses: one tone each, every one at a pace of its own, so that no beat and no tune comes of them.
  for (const [name, from, pace, gain, pan] of [["A4", at("list") + 1.9, 2.9, 0.05, 0.5], ["D4", at("sealed") + 3.4, 2.3, 0.07, -0.4], ["E4", at("team0") + 1.1, 1.9, 0.05, 0.6], ["A3", build + 0.7, 2.6, 0.07, -0.2], ["E5", right + 1.5, 1.7, 0.022, -0.7], ["D5", at("shown0") + 1, 1.3, 0.025, 0.75], ["A5", at("shown0") + 1.6, 2.1, 0.012, 0.1]]) {
    const x = felt(name, { ring: 3.5, soft: 1.5 }), step = pace * RATE;
    for (let t = from; t < mark - 1.6; t += pace * (1 + spread(0.09))) {
      if (t > refused - 1 && t < right + 0.6) continue;
      const soft = gain * 10 ** (spread(2) / 20);
      put(out, x.subarray(0, Math.min(x.length, Math.round(step * 3))), t, soft, pan); put(sent, x, t, soft * 0.7, -pan);
    }
  }
  // Air: dark in the room, then tape, then the evening outside.
  for (const k of [0, 1]) {
    let a = 0, b = 0, low = 0;
    for (let i = 0; i < LENGTH; i++) {
      const t = i / RATE, open = 420 * 2 ** (3.6 * Math.min(1, t / 52) ** 1.3), g = 1 - Math.exp((-TAU * open) / RATE);
      a += g * (spread(1) - a); b += g * (a - b); low += 0.018 * (b - low);
      const grown = 0.065 * (0.5 + 0.9 * (t / 52) ** 1.2) * (420 / open) ** 0.35, sway = 1 + 0.16 * Math.sin(t * 0.83 + k) + 0.1 * Math.sin(t * 2.1 + 2 * k);
      out[k][i] += (b - low) * grown * sway * rise((t - 0.1) / 3);
    }
  }
  const wet = room(sent, 3.2, 0.45);
  for (const k of [0, 1]) for (let i = 0; i < LENGTH; i++) out[k][i] += wet[k][i] * (1 - 0.97 * (rise((i / RATE - refused) / 0.5) - rise((i / RATE - right) / 0.5)));
  return out;
}
/** A sound as loudness hears it, squared and summed over both sides up to each moment. */
function heard(sides) {
  const sum = new Float64Array(LENGTH + 1);
  for (const side of sides) {
    let x = side;
    for (const [b0, b1, b2, a1, a2] of [[1.53512485958697, -2.69169618940638, 1.19839281085285, -1.69065929318241, 0.73248077421585], [1, -2, 1, -1.99004745483398, 0.99007225036621]]) {
      const y = new Float64Array(LENGTH); let x1 = 0, x2 = 0, y1 = 0, y2 = 0;
      for (let i = 0; i < LENGTH; i++) { const v = b0 * x[i] + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2; x2 = x1; x1 = x[i]; y2 = y1; y[i] = y1 = v; }
      x = y;
    }
    for (let i = 0; i < LENGTH; i++) sum[i + 1] += x[i] * x[i];
  }
  for (let i = 0; i < LENGTH; i++) sum[i + 1] += sum[i];
  return sum;
}
/** How loud each shot is to be, in LUFS, bed and events together: it grows but for the closed lid and the gate. */
const GROWTH = { "the request": -39.3, "the window": -35.5, pairing: -32.5, "the lid": -42, "needs you": -28, "the card": -27.6, "two ideas": -26.8, "the answer": -25.5, sealed: -24.4, "the team": -22.9, "the build": -22.4, refused: -36, held: -36, "round 2": -20.8, "hour by hour": -20.9, "go now": -19.7, "the mark": -38 };
/** Lays the bed under the events, as loud in each shot as the events leave room for. */
function fit(mix, bed, cuts, events, { lid, refused, right, mark }) {
  const spans = cuts.map(({ at, name }) => [name === "the lid" ? lid : at, name]);
  spans.splice(spans.findIndex(([, name]) => name === "round 2"), 1, [cuts.find(({ name }) => name === "round 2").at, "held"], [right, "round 2"]);
  const gains = spans.map(() => 1), ends = spans.map((_, i) => spans[i + 1]?.[0] ?? mark), mean = (sum, a, b) => (sum[Math.round(b * RATE)] - sum[Math.round(a * RATE)]) / ((b - a) * RATE);
  const over = heard(mix), level = new Float64Array(LENGTH);
  // The bed steps back a little before anything that is to be heard over it, and comes slowly again.
  const back = new Float64Array(LENGTH).fill(1);
  for (const { kind, at } of events) if (kind !== "swell" && kind !== "grains") {
    const deep = kind === "note" ? 0.28 : kind === "key" ? 0.75 : 0.6;
    for (let i = Math.max(0, Math.round((at - 0.07) * RATE)); i < (at + 0.5) * RATE && i < LENGTH; i++) { const t = i / RATE - at; back[i] = Math.min(back[i], 1 - deep * rise((t + 0.07) / 0.06) * (1 - rise((t - 0.1) / 0.4))); }
  }
  const draw = () => {
    for (let i = 0, k = 0; i < LENGTH; i++) {
      const t = i / RATE;
      while (k + 1 < spans.length && t >= spans[k + 1][0]) k++;
      const slow = spans[k][1] === "the mark" ? 0.75 : spans[k][1] === "the lid" || spans[k][1] === "refused" ? 0.35 : 0.9, before = k ? gains[k - 1] : 0;
      level[i] = before * (gains[k] / Math.max(before, 1e-4)) ** rise((t - spans[k][0]) / slow) * (k ? 1 : 0) + (k ? 0 : gains[0] * rise(t / 2));
      level[i] *= back[i];
      if (t > mark) level[i] *= 1 - rise((t - mark) / 0.1);
    }
  };
  for (let round = 0; round < 6; round++) {
    draw();
    const under = heard(bed.map((side) => side.map((v, i) => v * level[i])));
    spans.forEach(([from, name], i) => {
      const want = 10 ** ((GROWTH[name] + 0.691) / 10), room = Math.max(want * 0.05, want - mean(over, from, ends[i]));
      gains[i] = Math.min(8, Math.max(0.004, gains[i] * Math.sqrt(room / Math.max(1e-12, mean(under, from, ends[i])))));
    });
  }
  draw();
  if (process.env.EVENTS) console.log(spans.map(([from, name], i) => `${name} bed ${(20 * Math.log10(gains[i])).toFixed(1)} events ${(-0.691 + 10 * Math.log10(mean(over, from, ends[i]) + 1e-12)).toFixed(1)}`).join("\n"));
  for (const k of [0, 1]) for (let i = 0; i < LENGTH; i++) mix[k][i] += bed[k][i] * level[i];
}
/** The sound of the whole film, from the frames its picture changes on. */
function score({ first, light, cuts }) {
  const at = (what) => { if (first[what] === undefined) throw Error("Never in the picture: " + what); return first[what] / FPS; };
  const dry = bus(), sent = bus(), wrong = bus(), events = [];
  const mark = (kind, what, time) => events.push({ kind, what, at: time });
  function note(name, what, gain, { pan = 0, send = 0.34, to = dry, after = 0, ...how } = {}) {
    const x = felt(name, how), time = at(what) + after;
    put(to, x, time, gain, pan);
    if (to === dry) put(sent, x, time, gain * send, pan * 0.5);
    if (!after) mark("note", `${name} on ${what}`, time);
  }
  function hit(kind, what, sound, gain, { pan = 0, send = 0.05 } = {}) {
    put(dry, sound, at(what), gain, pan); put(sent, sound, at(what), gain * send, pan); mark(kind, what, at(what));
  }

  // Keys: the space bar is lower, and no two are struck alike.
  const source = readFileSync("scripts/record/last-light.ts", "utf8"), text = (name) => source.match(new RegExp(`const ${name} = "(.*)";`))[1];
  const typing = (take, words, from, loud = 1) => {
    for (let i = from + 1; i <= words.length; i++) {
      const space = words[i - 1] === " ", body = (space ? 290 : 410) * 2 ** spread(0.22);
      hit("key", take + i, struck([[body, 0.5, 0.011], [body * 2.3, 0.2, 0.006]], { air: 0.9, at: (space ? 1300 : 2100) * 2 ** spread(0.35), short: 0.005 + random() * 0.003 }), 0.1 * loud * 10 ** (spread(3.5) / 20), { pan: spread(0.16) });
    }
  };
  const enter = () => struck([[215, 0.8, 0.026], [342, 0.45, 0.018], [760, 0.15, 0.008]], { air: 0.8, at: 1200, short: 0.009 });
  const tap = (at = 1100) => struck([[330 * 2 ** spread(0.06), 0.8, 0.022], [610, 0.3, 0.012]], { air: 0.5 * (at / 1100), at, short: 0.007, on: 0.002 });
  typing("ask", text("ASK"), 16);
  hit("enter", "window0", enter(), 0.15);
  for (let i = 1; i <= 6; i++) hit("tick", "pair" + i, struck([[1480 * 2 ** spread(0.03), 0.5, 0.012], [2710, 0.16, 0.007], [520, 0.3, 0.01]], { air: 0.3, at: 3000, short: 0.003 }), 0.19, { pan: -0.25 + i * 0.05, send: 0.16 });
  note("E5", "press pairing", 0.1, { ring: 2, pan: -0.1 });
  note("A5", "press pairing", 0.1, { ring: 2.4, pan: 0.1, after: 0.13 });

  // The lid, and the room it leaves.
  hit("lid", "attic", struck([[172, 0.9, 0.06], [251, 0.8, 0.045], [388, 0.45, 0.03]], { air: 0.7, at: 480, short: 0.022, on: 0.004 }), 0.11, { send: 0.3 });
  const quiet = (time, seconds, level, low, high) => {
    for (const k of [0, 1]) {
      const x = filter(filter(noise(seconds), "low", high, 0.6), "high", low, 0.6);
      for (let i = 0; i < x.length; i++) dry[k][Math.round(time * RATE) + i] += x[i] * level(i / RATE);
    }
  };
  quiet(at("attic"), 2.6, (t) => 0.009 * rise(t / 0.9) * (1 - rise((t - 1.9) / 0.7)), 160, 700);

  // A breath of the same room under the whole film, so that its silences are quiet and not empty.
  quiet(0.05, 57.9, (t) => 0.0028 * rise((t - 0.1) / 2) * (1 - rise((t - 55) / 2.8)), 160, 900);

  note("A4", "list", 0.2, { ring: 5, pan: 0.12 });
  for (const touch of ["needs you 0", "the card 0", "the answer 0", "the answer 1"]) hit("tap", "touch " + touch, tap(/needs/.test(touch) ? 1100 : 2000), /answer/.test(touch) ? 0.25 : 0.22);

  // Sent: the first note of the chord. Sealed, the same note is only grains of itself.
  const first_ = felt("D4", { ring: 9 }), sealed = at("End-to-end encrypted."), open = at("You own your data."), whole = at("You own your data. whole");
  const sentAt = at("colour"), part = Float64Array.from(first_, (v, i) => v * (1 - rise((i / RATE - (sealed - sentAt)) / 0.55)));
  put(dry, part, sentAt, 0.19); put(sent, part, sentAt, 0.07); mark("note", "D4 on colour", sentAt);
  for (let t = sealed + 0.05; t < whole - 0.03; t += 0.018 + random() * 0.03) {
    const back = Math.max(0, (t - open) / (whole - open)), ratio = random() < back ? 1 : [1, 1, 1.5, 2, 2, 3, 4][Math.floor(random() * 7)];
    const size = Math.round((0.035 + random() * 0.05 + back * 0.05) * RATE), from = (0.2 + random() * 1.2) * RATE, x = new Float64Array(size);
    for (let i = 0; i < size; i++) { const p = from + i * ratio, j = Math.floor(p); x[i] = (first_[j] + (first_[j + 1] - first_[j]) * (p - j)) * Math.sin((Math.PI * i) / size) ** 2; }
    const gain = (0.15 / ratio ** 0.35) * (0.5 + random() * 0.5) * rise((t - sealed) / 0.4), pan = spread(0.85) * (1 - back);
    put(dry, x, t, gain, pan); put(sent, x, t, gain * 0.4, pan);
  }
  mark("grains", "sealed", sealed);
  note("D4", "You own your data. whole", 0.18, { ring: 5 });
  note("D5", "You own your data. whole", 0.06, { ring: 4, pan: 0.2 });
  events.pop();

  hit("lid opens", "team0", struck([[262, 0.6, 0.03], [395, 0.5, 0.022]], { air: 0.6, at: 800, short: 0.014, on: 0.004 }), 0.22, { send: 0.3 });
  hit("tick", "press the team", tap(2400), 0.3);
  typing("build", text("BUILD"), 0, 1.75);
  hit("enter", "media0", enter(), 0.28);

  // A pane opens beside the conversation: a latch let go, no more.
  for (const pane of ["media1", "shown2"]) hit("pane", pane, struck([[1175, 0.4, 0.016], [1760, 0.28, 0.012], [392, 0.3, 0.02]], { air: 0.5, at: 2600, short: 0.007, on: 0.004 }), pane === "media1" ? 0.28 : 0.36, { pan: 0.35, send: 0.25 });

  // The strip fills.
  const build = at("open890"), refused = at("early1140"), right = at("right1140"), full = 1.5;
  for (const [name, gain, pan] of [["A3", 0.1, -0.4], ["D4", 0.085, 0.3], ["E4", 0.06, -0.15], ["A4", 0.035, 0.45]]) {
    const x = held(name, refused - build + 0.1, (t) => rise(t / full) ** 1.5 * (1 - rise((t - full - 0.15) / (refused - build - full - 0.1))));
    put(dry, x, build, gain, pan); put(sent, x, build, gain * 0.4, pan);
  }
  mark("swell", "open890", build);
  // The wrong page is a semitone under the fifth. It is let go on the frame that puts the page right, its room with it.
  const phases = Array.from({ length: 10 }, (_, k) => 0.5 + k);
  note("G#4", "early1140", 0.135, { ring: 7, to: wrong, phases });
  put(wrong, held("G#4", right - refused + 0.2, (t) => rise(t / 1.4), phases), refused, 0.042);
  note("A4", "right1140", 0.22, { ring: 5 });
  note("D4", "right1140", 0.12, { ring: 5, pan: -0.15 });
  note("E5", "right1140", 0.035, { ring: 4, pan: 0.25 });
  events.splice(-2);

  // The day stepped through: the higher the sun, the higher the note. The chord's third is kept back for the evening.
  const hours = Object.keys(light).sort((a, b) => first[a] - first[b]), scale = ["D4", "E4", "A4", "B4", "D5", "E5"], top = Math.max(...Object.values(light));
  for (let i = 1; i < hours.length; i += 2) note(scale[Math.round(Math.max(0, light[hours[i]] / top) ** 1.2 * 5)], hours[i], 0.21, { ring: 2.6, pan: (i / 12 - 0.5) * 0.6 });

  note("F#4", "full1153", 0.32, { ring: 6 });
  const go = at("picture go now"), mark_ = at("Chord");
  quiet(go, mark_ - go + 1, (t) => 0.02 * rise(t / 2) * (1 - rise((t - (mark_ - go - 1.2)) / 2)) * (1 + 0.3 * Math.sin(t * 1.9) + 0.2 * Math.sin(t * 3.1 + 1)), 350, 2600);
  for (const [name, gain, pan] of [["D3", 0.1, -0.1], ["A3", 0.105, 0.15], ["D4", 0.115, -0.25], ["F#4", 0.115, 0.2], ["A4", 0.085, -0.1], ["E5", 0.055, 0.3]]) note(name, "Chord", gain * 1.9, { ring: 9, pan, send: 0.42, after: /^D/.test(name) ? 0 : 0.004 + random() * 0.014 });
  events.splice(-1);
  events.at(-1).what = "the chord on Chord";
  // The same chord held behind the strings, so that it has a floor under it.
  for (const [name, gain, pan] of [["D3", 0.05, 0], ["A3", 0.06, -0.5], ["D4", 0.055, 0.5], ["F#4", 0.05, -0.35], ["A4", 0.035, 0.4], ["D5", 0.022, -0.6], ["E5", 0.02, 0.6], ["F#5", 0.012, 0.2]]) {
    const x = held(name, 4.1, (t) => rise(t / 0.35) * Math.exp(-t / 3));
    put(dry, x, mark_, gain * 3, pan); put(sent, x, mark_, gain * 0.9, pan);
  }

  const bed = growing({ at, build, refused, right, go, mark: mark_ });
  const wet = room(sent, 2.2), off = room(wrong.map((side) => side.map((v) => v * 0.3)), 2), mix = bus();
  for (const k of [0, 1]) {
    for (let i = 0; i < LENGTH; i++) {
      const t = i / RATE;
      mix[k][i] = dry[k][i] + wet[k][i] + (wrong[k][i] + off[k][i]) * (1 - rise((t - right) / 0.06));
    }
    for (const side of [mix[k], bed[k]]) filter(side, "high", 45);
  }
  fit(mix, bed, cuts, events, { lid: at("attic"), refused, right, mark: mark_ });
  for (const k of [0, 1]) {
    for (let i = 0; i < LENGTH; i++) mix[k][i] *= 1 - rise((i / RATE - 57.4) / 2.4);
  }
  return { mix, events };
}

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

const browser = await chromium.launch();
try {
  const stage = await browser.newPage();
  stage.on("pageerror", (error) => { throw error; });
  const lines = await timeline(stage), { mix, events } = score(lines), sound = join(work, "sound.wav"), done = join(output, "chord-last-light-sound.mp4");
  wav(sound, mix, 1);
  const gain = 10 ** ((LOUD - loudness(sound).lufs) / 20);
  ease(mix, 10 ** (PEAK / 20) / gain);
  wav(sound, mix, gain);
  wav(sound, mix, gain * 10 ** ((LOUD - loudness(sound).lufs) / 20));
  // The system's own encoder: ffmpeg's leaves small ticks in long quiet notes.
  const set = (picture, rate, to) => ff("-i", picture, "-i", sound, "-map", "0:v", "-map", "1:a", "-c:v", "copy", "-c:a", "aac_at", "-b:a", rate, "-movflags", "+faststart", to);
  set(film, "192k", done);
  // The film as one page to send, with a smaller picture, and the poster on it until it is played.
  const small = join(work, "small.mp4"), still = join(work, "poster.jpg"), data = (file) => readFileSync(file).toString("base64");
  for (const end of [["-pass", "1", "-f", "null", "-"], ["-pass", "2", small]]) ff("-i", film, "-an", "-vf", "scale=1280:720:flags=lanczos", "-c:v", "libx264", "-threads", "4", "-preset", "slower", "-b:v", "190k", "-passlogfile", join(work, "small"), ...end);
  set(small, "96k", join(work, "page.mp4"));
  ff("-i", join(output, "poster.png"), "-vf", "scale=800:-1:flags=lanczos", "-q:v", "7", still);
  writeFileSync(join(output, "film-sound.html"), `<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Last Light</title><style>body{margin:0;background:#0a0b10}video{width:100%;display:block}</style><video controls playsinline poster="data:image/jpeg;base64,${data(still)}" src="data:video/mp4;base64,${data(join(work, "page.mp4"))}"></video></html>`);
  await chart(stage, done, lines.cuts, events);
  if (process.env.EVENTS) writeFileSync(process.env.EVENTS, JSON.stringify(events, null, 1));
  console.log(done, loudness(done), events.length, "sounds, levelled by", (20 * Math.log10(gain)).toFixed(1), "dB");
} finally {
  await browser.close();
  rmSync(work, { recursive: true });
}
