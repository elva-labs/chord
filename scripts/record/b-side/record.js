// A record cut from a history: one turn holds every day, and every mark is a commit.
const TAU = 2 * Math.PI, RAD = Math.PI / 180;
const PLUM = "#2b1830", VINYL = "#150c19", PINK = "#ffa0b2", PAPER = "#fff2e2";
const SLOTS = 120, ROWS = 52, INNER = 0.3, PITCH = 0.0125, OUTER = INNER + ROWS * PITCH, MOST = 358;
const STEP = TAU / SLOTS;
/** Degrees a second at playing speed. */
const SPEED = 30;
const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
const ease = (x) => (1 - Math.cos(Math.PI * clamp(x))) / 2;
const out = (x) => 1 - (1 - clamp(x)) ** 3;
const mix = (a, b, t) => a + (b - a) * t;
const grain = (i) => { const s = Math.sin(i * 127.1 + 3.7) * 43758.5453; return s - Math.floor(s); };

// The arm stands beside the record and swings over it, so a day is cut along the arm's own curve.
const ARM = { at: -47 * RAD, far: 1.42, long: 1.34 };
const needle = (r) => ARM.at + Math.acos((ARM.far ** 2 + r * r - ARM.long ** 2) / (2 * ARM.far * r));
const SEAM = needle(0.62);
const rowsOf = (n) => (n ? Math.max(1, Math.min(n, Math.round(ROWS * Math.sqrt(n / MOST)))) : 0);
const reach = (n) => INNER + rowsOf(n) * PITCH;
const colourOf = (i) => (i >= 89 ? PAPER : PINK);

/** Draws the commits `from` to `to` of a day, its rows outwards, on a record of radius one that stands at its start. */
function marks(c, i, n, from = 0, to = n, { pop = 0 } = {}) {
  const rows = rowsOf(n), day = -i * STEP, wide = STEP * 0.93;
  // The ink lies under the marks too, a little thinner, so the lines between them never turn it grey.
  c.strokeStyle = colourOf(i); c.lineCap = "butt";
  const under = new Path2D(), cut = new Path2D();
  for (let j = Math.floor((from * rows) / n); j < rows; j++) {
    const a = Math.floor((j * n) / rows), b = Math.floor(((j + 1) * n) / rows), k = b - a;
    if (a >= to) break;
    const r = INNER + (j + 0.5) * PITCH + (b >= to - rows * 0.03 ? pop : 0), mid = needle(r) + day, gap = k > 1 ? Math.min(0.0022 / r, (wide / k) * 0.2) : 0;
    under.moveTo(r * Math.cos(mid - wide / 2), r * Math.sin(mid - wide / 2)); under.arc(0, 0, r, mid - wide / 2, mid - wide / 2 + wide * clamp((to - a) / k));
    for (let m = 0; m < k; m++) if (a + m >= from && a + m < to) {
      const s = mid - wide / 2 + (wide * m) / k + gap / 2;
      cut.moveTo(r * Math.cos(s), r * Math.sin(s)); cut.arc(0, 0, r, s, s + wide / k - gap);
    }
  }
  c.save(); c.globalAlpha *= 0.8; c.lineWidth = PITCH; c.stroke(under); c.restore();
  c.lineWidth = PITCH * 0.88; c.stroke(cut);
}

/** Keeps finished days as a picture, so that only the day under the needle is drawn again. */
const plates = new Map();
function plate(name, days, upto, size) {
  const px = Math.min(4096, 2 ** Math.ceil(Math.log2(size * 2.02))), key = name + px;
  let p = plates.get(key);
  if (!p) { const canvas = document.createElement("canvas"); canvas.width = canvas.height = px; plates.set(key, (p = { c: canvas.getContext("2d"), canvas, upto: 0 })); }
  if (p.upto > upto) { p.c.setTransform(1, 0, 0, 1, 0, 0); p.c.clearRect(0, 0, px, px); p.upto = 0; }
  p.c.setTransform(px / 2.02, 0, 0, px / 2.02, px / 2, px / 2);
  for (; p.upto < upto; p.upto++) if (days[p.upto]) marks(p.c, p.upto, days[p.upto]);
  return p.canvas;
}

/** When each day is cut, as a share of the work: a busy day holds the needle longer. */
function work(days, from = 0) {
  const costs = days.map((n, i) => (i < from ? 0 : 0.35 + Math.sqrt(n) / 7)), sum = costs.reduce((a, b) => a + b);
  let at = 0;
  const starts = costs.map((v) => { const s = at; at += v / sum; return s; });
  return (u) => {
    if (u <= 0) return from;
    if (u >= 1) return days.length;
    let i = starts.findLastIndex((s) => s <= u);
    return i + (u - starts[i]) / (costs[i] / sum);
  };
}
/** A sprung tip that follows `target`, a function of time, worked out from a second back so that any frame can be drawn alone. */
function sprung(target, t, { stiff = 1500, loose = 52, back = 0.9 } = {}) {
  const dt = 1 / 480;
  let x = target(t - back), v = 0;
  for (let s = t - back; s < t; s += dt) { v += (stiff * (target(s) - x) - loose * v) * dt; x += v * dt; }
  return x;
}

let layer;
/**
 * Draws the record with its middle at x, y.
 * turn: how far it has gone round, in degrees; before: the same a frame ago, for the blur of a moving thing.
 * cut: how many days are on it, a part of a day included. tip: how far out the needle stands; lift: 0 on the record, 1 off it.
 * seat: how far the label is turned on the record. rings: waves through the grooves, each {at, by}. label: "mark" for Chord's cut circle, or "plain".
 */
function record(c, x, y, R, { days = DAYS, name = "days", turn = 0, before = turn, cut = days.length, tip = null, lift = 0, rings = [], label = "mark", light = -128, wake = 1, arm = true, seat = 0, chips = [], plate: own = null, shutter = 0.5 } = {}) {
  const d = c.getTransform().a, size = R * d;
  c.save(); c.translate(x, y); c.scale(R, R);
  c.fillStyle = VINYL; c.beginPath(); c.arc(0, 0, 1, 0, TAU); c.fill();
  // The light stands still, and leans a little as the record, which is never quite flat, goes round.
  const sway = light * RAD + 0.05 * Math.sin(turn * RAD), glow = (1 + 0.14 * Math.sin(turn * RAD * 2 + 1)) * wake;
  const sheen = (top, wide) => {
    const g = c.createConicGradient(sway - Math.PI / 2, 0, 0), ink = (a) => `rgba(255,236,232,${clamp(a)})`;
    for (const mid of [0.25, 0.75]) for (const [at, v] of [[-wide, 0], [-wide * 0.45, 0.3], [0, 1], [wide * 0.45, 0.3], [wide, 0]]) g.addColorStop(mid + at, ink(v * top * (mid > 0.5 ? 0.7 : 1)));
    return g;
  };
  c.fillStyle = sheen(0.13 * glow, 0.11); c.beginPath(); c.arc(0, 0, 0.975, 0, TAU); c.arc(0, 0, INNER - 0.03, TAU, 0, true); c.fill();
  const wave = (r) => rings.reduce((sum, { at, by }) => sum + by * Math.exp(-(((r - at) / 0.035) ** 2)), 0);
  c.strokeStyle = sheen(0.6 * glow, 0.14); c.lineWidth = 0.0024;
  c.beginPath();
  for (let k = 0; k < 27; k++) { const r = INNER - 0.012 + k * PITCH * 2 + 0.3 * PITCH; const q = r + 0.012 * wave(r); c.moveTo(q, 0); c.arc(0, 0, q, 0, TAU); }
  c.stroke();
  c.strokeStyle = "rgba(255,157,180,.5)"; c.lineWidth = 0.004; c.beginPath(); c.arc(0, 0, 0.985, 0, TAU); c.stroke();

  const box = Math.ceil(size * 2.02);
  layer ??= document.createElement("canvas");
  const view = { w: c.canvas.width, h: c.canvas.height };
  if (layer.width !== view.w || layer.height !== view.h) { layer.width = view.w; layer.height = view.h; }
  const l = layer.getContext("2d");
  l.setTransform(1, 0, 0, 1, 0, 0); l.globalCompositeOperation = "source-over"; l.globalAlpha = 1; l.clearRect(0, 0, view.w, view.h); l.imageSmoothingQuality = "high";
  const T = c.getTransform(), whole = Math.floor(cut), part = cut - whole, picture = own ?? plate(name, days, whole, size);
  const moved = (turn - before) * shutter, samples = Math.abs(moved) < 0.02 ? 1 : Math.min(8, 1 + Math.ceil((Math.abs(moved) * RAD * size) / 1.6));
  const spun = (to, a) => { to.setTransform(T); to.rotate(a * RAD); };
  const ticks = (to) => {
    to.strokeStyle = PAPER; to.lineWidth = 0.0034; to.globalAlpha *= 0.75; to.beginPath();
    for (let i = 0; i < SLOTS; i++) { const a = SEAM - (i - 0.5) * STEP, long = [0, 28, 59, 89].includes(i) ? 0.03 : 0.011; to.moveTo(0.985 * Math.cos(a), 0.985 * Math.sin(a)); to.lineTo((0.985 - long) * Math.cos(a), (0.985 - long) * Math.sin(a)); }
    to.stroke(); to.globalAlpha /= 0.75;
  };
  for (let s = 0; s < samples; s++) {
    const a = turn - moved * (samples === 1 ? 0 : (samples - 1 - s) / (samples - 1));
    l.globalAlpha = 1 / samples; l.globalCompositeOperation = samples > 1 ? "lighter" : "source-over";
    spun(l, a);
    if (rings.length) {
      const bands = 48;
      for (let k = 0; k < bands; k++) {
        const a0 = 0.24 + (k * 0.76) / bands, a1 = 0.24 + ((k + 1) * 0.76) / bands, r = (a0 + a1) / 2, w = 1 + (0.03 * wave(r)) / r;
        l.save(); l.scale(w, w); l.beginPath(); l.arc(0, 0, a1 + 0.0008, 0, TAU); l.arc(0, 0, a0, TAU, 0, true); l.clip(); l.drawImage(picture, -1.01, -1.01, 2.02, 2.02); l.restore();
      }
    } else l.drawImage(picture, -1.01, -1.01, 2.02, 2.02);
    if (part > 0 && days[whole]) marks(l, whole, days[whole], 0, Math.ceil(part * days[whole]), { pop: 0.01 * (1 - part) });
    if (!own) ticks(l);
  }
  // The same light, fainter on the marks: their ink stays full.
  l.globalAlpha = 1; l.globalCompositeOperation = "source-atop"; l.setTransform(T);
  l.fillStyle = `rgba(21,12,25,${mix(0.62, 0, wake)})`; l.beginPath(); l.arc(0, 0, 1.01, 0, TAU); l.fill();
  l.fillStyle = sheen(0.2 * glow, 0.11); l.beginPath(); l.arc(0, 0, 1.01, 0, TAU); l.fill();
  for (const { at, by } of rings) { l.strokeStyle = `rgba(255,250,244,${clamp(by * 0.9)})`; l.lineWidth = 0.05; l.beginPath(); l.arc(0, 0, Math.max(0.001, at), 0, TAU); l.stroke(); }
  c.save(); c.setTransform(1, 0, 0, 1, 0, 0); c.drawImage(layer, 0, 0); c.restore();

  c.save(); c.rotate((turn + seat) * RAD);
  c.fillStyle = label === "mark" ? VINYL : PINK; c.beginPath(); c.arc(0, 0, 0.222, 0, TAU); c.fill();
  if (label === "mark") {
    c.save(); c.scale(0.222 / 480, 0.222 / 480); c.translate(-512, -512);
    c.fillStyle = PAPER; c.fill(new Path2D("M967.33 663.89A480 480 0 1 1 313.34 75.04Z")); c.fillStyle = PINK; c.fill(new Path2D("M374.55 52.1A480 480 0 0 1 983.75 600.62Z"));
    c.restore();
  } else { c.strokeStyle = VINYL; c.lineWidth = 0.012; c.beginPath(); c.moveTo(0.07, 0); c.lineTo(0.17, 0); c.stroke(); }
  c.restore();
  c.fillStyle = VINYL; c.beginPath(); c.arc(0, 0, 0.018, 0, TAU); c.fill();

  for (const { a, r, long, alpha } of chips) { c.strokeStyle = `rgba(255,242,226,${alpha})`; c.lineWidth = 0.005; c.beginPath(); c.arc(0, 0, r, a, a + long); c.stroke(); }
  if (arm && tip !== null) tonearm(c, tip, lift);
  c.restore();
}
function tonearm(c, tip, lift) {
  const px = ARM.far * Math.cos(ARM.at), py = ARM.far * Math.sin(ARM.at), a = needle(tip), tx = tip * Math.cos(a), ty = tip * Math.sin(a), way = Math.atan2(ty - py, tx - px), up = 1 + lift * 0.02;
  c.save(); c.translate(px, py); c.rotate(way); c.scale(up, up);
  const L = ARM.long;
  // Its shadow falls further off as it is raised.
  for (const [shift, colour] of [[0.014 + lift * 0.03, "rgba(10,4,12,.45)"], [0, PAPER]]) {
    c.save(); c.rotate(-way); c.translate(shift * 0.5, shift); c.rotate(way);
    c.strokeStyle = c.fillStyle = colour; c.lineCap = "round"; c.lineWidth = 0.021;
    c.beginPath(); c.moveTo(-0.2, 0); c.lineTo(L - 0.1, 0); c.stroke();
    c.beginPath(); c.roundRect(-0.29, -0.045, 0.14, 0.09, 0.012); c.fill();
    c.beginPath(); c.moveTo(L - 0.15, -0.032); c.lineTo(L - 0.03, -0.032); c.lineTo(L, -0.004); c.lineTo(L, 0.004); c.lineTo(L - 0.03, 0.032); c.lineTo(L - 0.15, 0.032); c.closePath(); c.fill();
    c.beginPath(); c.arc(0, 0, 0.085, 0, TAU); c.fill();
    c.restore();
  }
  c.fillStyle = PLUM; c.beginPath(); c.arc(0, 0, 0.05, 0, TAU); c.fill();
  c.fillStyle = PINK; c.fillRect(L - 0.13, -0.012, 0.06, 0.024);
  c.restore();
}
/** The cuttings a busy day throws from the needle. */
function cuttings(days, when, t) {
  const found = [];
  for (let f = 0; f < 9; f++) {
    const s = Math.floor(t * 60 - f) / 60, day = when(s), i = Math.floor(day), n = days[i];
    if (!n || n < 90 || i >= days.length) continue;
    const age = (t - s) / 0.16;
    if (age < 0 || age > 1) continue;
    const r = INNER + (day - i) * rowsOf(n) * PITCH, q = grain(s * 60);
    for (let k = 0; k < 2; k++) found.push({ a: needle(r) + (0.03 + 0.2 * age) * (0.5 + grain(s * 71 + k)), r: r + (0.03 + q * 0.07) * age * (k ? 1 : -0.6), long: 0.012 * (1 - age) + 0.004, alpha: 0.85 * (1 - age) });
  }
  return found;
}
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const dateOf = (i) => { const d = new Date((FIRST + i) * 864e5); return d.getUTCDate() + " " + MONTHS[d.getUTCMonth()]; };

// What is heard: a day passing under the needle sounds as high and as full as it is long.
const TONES = [50, 57, 62, 64, 66, 69, 71, 74, 76, 78, 81];
/** The notes of a history, each on its day. The days that stand over their neighbours are struck; the rest only swell. */
function tune(days) {
  const notes = [];
  days.forEach((n, i) => {
    if (!n || n < (days[i - 1] ?? 0) || n <= (days[i + 1] ?? 0)) return;
    const size = Math.sqrt(n / MOST), k = Math.round(size * (TONES.length - 1)), pan = (i / SLOTS - 0.5) * 0.7;
    notes.push({ day: i, tone: TONES[Math.max(2, k)], gain: 0.3 + 0.7 * size, pan });
    if (n > 90) notes.push({ day: i, tone: TONES[Math.max(0, k - 4)], gain: 0.55 * size, pan: -pan });
    if (n > 240) notes.push({ day: i, tone: TONES[Math.max(0, k - 7)], gain: 0.5 * size, pan: 0 });
  });
  return notes;
}
/** How full the sound is at a moment of the history, the days on either side included. */
function fullness(days, at) {
  let sum = 0;
  for (let k = -2; k <= 2; k++) { const i = Math.floor(at) + k; sum += Math.sqrt((days[i] ?? 0) / MOST) * Math.max(0, 1 - Math.abs(i + 0.5 - at) / 2.2); }
  return sum / 2.2;
}
const many = (n) => n.toLocaleString("en-GB");
function words(c, text, x, y, size, { font = "Archivo", weight = 600, colour = PLUM, tight = -0.02, align = "left" } = {}) {
  c.font = `${weight} ${size}px ${font}`; c.letterSpacing = size * tight + "px"; c.textAlign = align; c.textBaseline = "alphabetic"; c.fillStyle = colour; c.fillText(text, x, y); c.letterSpacing = "0px"; c.textAlign = "left";
}
/** Where the record and the words stand in a page of w by h. */
function layout(w, h) {
  const wide = w > h * 1.25;
  if (wide) { const R = Math.min(h * 0.445, w * 0.25); return { wide, R, x: w - R * 1.2 - w * 0.022, y: h / 2, left: w * 0.046, size: w * 0.128 }; }
  const R = Math.min(w * 0.44, h * 0.37); return { wide, R, x: w / 2, y: Math.max(h * 0.04 + R * 1.06, h * 0.43), left: w * 0.06, size: w * 0.165 };
}
/** The page: the sleeve, and the record on it. In a narrow window the day stands at the top, or with `low` over the name. */
function sleeve(c, w, h, s) {
  const { wide, R, x, y, left, size } = layout(w, h), total = (s.days ?? DAYS).reduce((a, b) => a + b), end = (s.days ?? DAYS).length - 1;
  c.fillStyle = PINK; c.fillRect(0, 0, w, h);
  record(c, x, y, R, s);
  const mono = { font: "Plex", weight: 500, tight: 0 }, small = size * (wide ? 0.2 : 0.34), lines = [`${many(total)} commits`, `${dateOf(0)} \u2013 ${dateOf(end)} 2026`];
  if (wide) {
    words(c, "Chord", left - size * 0.05, h * 0.5, size, { weight: 800, tight: -0.05 });
    lines.forEach((line, i) => words(c, line, left, h * 0.5 + small * (1.75 + 1.4 * i), small, mono));
  } else {
    const base = h * 0.965;
    words(c, "Chord", left - size * 0.05, base, size, { weight: 800, tight: -0.05 });
    lines.forEach((line, i) => words(c, line, w - left, base - small * 0.6 * 1.45 * (1 - i), small * 0.6, { ...mono, align: "right" }));
  }
  if (s.under != null && s.under < SLOTS) words(c, dateOf(Math.floor(s.under)), wide ? left : w * 0.06, wide ? h * 0.9 : s.low ? h * 0.965 - size * 0.95 : h * 0.07, small * (wide ? 1 : 0.72), mono);
}
