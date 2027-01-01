// A record cut from a history. Each day is a groove, and once round is 24 hours. The first day lies at the rim and the needle works inwards.
const TAU = 2 * Math.PI, RAD = Math.PI / 180;
const PLUM = "#2b1830", VINYL = "#150c19", PINK = "#ffa0b2", PAPER = "#fff2e2";
const DAY = 1440, DECEMBER = 89, RIM = 0.955, NEAR = 0.262, REST = 1.08;
const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x));
const ease = (x) => (1 - Math.cos(Math.PI * clamp(x))) / 2;
const out = (x) => 1 - (1 - clamp(x)) ** 3;
const mix = (a, b, t) => a + (b - a) * t;
const grain = (i) => { const s = Math.sin(i * 127.1 + 3.7) * 43758.5453; return s - Math.floor(s); };

// The arm stands beside the record and swings over it, so an hour lies along the arm's own curve.
const ARM = { at: -47 * RAD, far: 1.42, long: 1.34 };
const needle = (r) => ARM.at + Math.acos((ARM.far ** 2 + r * r - ARM.long ** 2) / (2 * ARM.far * r));
/** Where a minute of the day lies on a groove. A record turned by as many degrees as the minute is of the day has it under the needle. */
const hour = (r, minute) => needle(r) - (minute / DAY) * TAU;
// As on any record, a loud groove takes more room than a quiet one.
const EDGES = [0];
for (const day of MINUTES) EDGES.push(EDGES.at(-1) + 0.8 + Math.sqrt(day.length) / 9);
/** How far in the needle stands after so many days, a part of a day included, and the days that lie outside a distance. */
const edge = (day) => { const i = clamp(Math.floor(day), 0, MINUTES.length - 1); return RIM - ((RIM - NEAR) * (EDGES[i] + (EDGES[i + 1] - EDGES[i]) * (day - i))) / EDGES.at(-1); };
const dayAt = (r) => { let i = 0; while (i < MINUTES.length - 1 && edge(i + 1) > r) i++; return i + clamp((edge(i) - r) / (edge(i) - edge(i + 1))); };
const inkOf = (day) => (day >= DECEMBER ? PAPER : PINK);
/** How many commits lie within about `wide` minutes of a minute of a day. */
function busy(day, minute, wide = 13) {
  let sum = 0;
  for (const m of day ?? []) { let x = Math.abs(m - minute); x = Math.min(x, DAY - x) / wide; if (x < 3) sum += Math.exp(-x * x); }
  return sum;
}
/** The grooves of a history, one line a day that swells where the work is. */
const drawn = new Map();
function grooves(days) {
  if (drawn.has(days)) return drawn.get(days);
  const found = days.flatMap((minutes, day) => {
    if (!minutes.length) return [];
    const wide = Math.max(edge(day) - edge(day + 1), 0.0049), r = edge(day + 0.5), n = 720, path = new Path2D(), quick = minutes.length > 60 ? 0.74 : 0.95;
    const half = Array.from({ length: n + 1 }, (_, i) => wide * 0.48 * Math.tanh(quick * Math.sqrt(busy(minutes, (i / n) * DAY))));
    for (const side of [1, -1]) for (let j = 0; j <= n; j++) { const i = side > 0 ? j : n - j, q = r + side * half[i], a = hour(r, (i / n) * DAY); path.lineTo(q * Math.cos(a), q * Math.sin(a)); }
    return [{ r, path, ink: inkOf(day) }];
  });
  drawn.set(days, found);
  return found;
}
/** The hours at the rim: midnight and noon the longest, then six and eighteen. */
function hours(c) {
  c.save(); c.strokeStyle = PAPER; c.globalAlpha *= 0.75; c.lineWidth = 0.0034; c.beginPath();
  for (let h = 0; h < 24; h++) { const a = hour(0.97, h * 60), long = h % 12 === 0 ? 0.024 : h % 6 === 0 ? 0.018 : 0.009; c.moveTo(0.985 * Math.cos(a), 0.985 * Math.sin(a)); c.lineTo((0.985 - long) * Math.cos(a), (0.985 - long) * Math.sin(a)); }
  c.stroke(); c.restore();
}
/** The grooves as a picture, for a page that draws them on every frame. */
const plates = new Map();
function plate(days, size) {
  const px = Math.min(3600, Math.ceil(size * 3)), key = px;
  let p = plates.get(days);
  if (p?.key !== key) {
    const canvas = document.createElement("canvas"), c = canvas.getContext("2d");
    canvas.width = canvas.height = px; c.setTransform(px / 2.02, 0, 0, px / 2.02, px / 2, px / 2);
    for (const { path, ink } of grooves(days)) { c.fillStyle = ink; c.fill(path); }
    plates.set(days, (p = { key, canvas }));
  }
  return p.canvas;
}

let layer;
/**
 * Draws the record with its middle at x, y.
 * days: the history on it, or null for a bare one. ink: draws other marks, in place of a history.
 * turn: how far it has gone round, in degrees; before: the same a frame ago, for the blur of a moving thing.
 * cut: how far in it is cut, as a distance for each angle behind the needle in degrees. Left out, all of it is.
 * tip: how far out the needle stands; lift: 0 on the record, 1 off it. seat: how far the label is turned on the record.
 * rings: waves through the grooves, each {at, by}. label: "mark" for Chord's cut circle, or "plain". quick: draws the grooves from a picture.
 */
function record(c, x, y, R, { days = MINUTES, ink = null, turn = 0, before = turn, cut = null, tip = null, lift = 0, rings = [], label = "mark", light = -128, arm = true, seat = 0, chips = [], quick = false } = {}) {
  const size = R * c.getTransform().a;
  c.save(); c.translate(x, y); c.scale(R, R);
  c.fillStyle = VINYL; c.beginPath(); c.arc(0, 0, 1, 0, TAU); c.fill();
  // The light stands still, and leans a little as the record, which is never quite flat, goes round.
  const sway = light * RAD + 0.05 * Math.sin(turn * RAD), glow = 1 + 0.14 * Math.sin(turn * RAD * 2 + 1);
  const sheen = (top, wide) => {
    const g = c.createConicGradient(sway - Math.PI / 2, 0, 0), white = (a) => `rgba(255,236,232,${clamp(a)})`;
    for (const mid of [0.25, 0.75]) for (const [at, v] of [[-wide, 0], [-wide * 0.45, 0.3], [0, 1], [wide * 0.45, 0.3], [wide, 0]]) g.addColorStop(mid + at, white(v * top * (mid > 0.5 ? 0.7 : 1)));
    return g;
  };
  c.fillStyle = sheen(0.13 * glow, 0.11); c.beginPath(); c.arc(0, 0, 0.975, 0, TAU); c.arc(0, 0, 0.24, TAU, 0, true); c.fill();
  const wave = (r) => rings.reduce((sum, { at, by }) => sum + by * Math.exp(-(((r - at) / 0.035) ** 2)), 0);
  c.strokeStyle = sheen(0.6 * glow, 0.14); c.lineWidth = 0.0024; c.beginPath();
  for (let r = 0.262; r < 0.962; r += 0.025) { const q = r + 0.012 * wave(r); c.moveTo(q, 0); c.arc(0, 0, q, 0, TAU); }
  c.stroke();
  c.strokeStyle = "rgba(255,157,180,.5)"; c.lineWidth = 0.004; c.beginPath(); c.arc(0, 0, 0.985, 0, TAU); c.stroke();

  layer ??= document.createElement("canvas");
  const { width, height } = c.canvas;
  if (layer.width !== width || layer.height !== height) { layer.width = width; layer.height = height; }
  const l = layer.getContext("2d"), T = c.getTransform();
  l.setTransform(1, 0, 0, 1, 0, 0); l.clearRect(0, 0, width, height); l.imageSmoothingQuality = "high";
  const moved = (turn - before) * 0.5, samples = quick || Math.abs(moved) < 0.02 ? 1 : 4;
  l.save(); l.setTransform(T);
  if (cut) {
    // What is cut lies outside the line the needle has drawn. It closes behind the needle as the record goes round.
    l.beginPath(); l.arc(0, 0, 1.01, 0, TAU);
    for (let d = 360; d >= 0; d -= 2) { const r = cut(d), a = needle(r) + d * RAD; l[d === 360 ? "moveTo" : "lineTo"](r * Math.cos(a), r * Math.sin(a)); }
    l.closePath(); l.clip("evenodd");
  }
  for (let s = 0; s < samples; s++) {
    // A moving line is laid down as the mean of where it was while the shutter stood open.
    l.setTransform(T); l.rotate((turn - moved * (samples === 1 ? 0 : (s + 0.5) / samples)) * RAD);
    l.globalAlpha = 1 / samples; l.globalCompositeOperation = samples > 1 ? "lighter" : "source-over";
    if (ink) ink(l, wave);
    else if (days && quick && !rings.length) l.drawImage(plate(days, size), -1.01, -1.01, 2.02, 2.02);
    else if (days) for (const { r, path, ink } of grooves(days)) { const w = 1 + (0.03 * wave(r)) / r; l.fillStyle = ink; if (w === 1) l.fill(path); else { l.save(); l.scale(w, w); l.fill(path); l.restore(); } }
  }
  l.restore();
  // The same light, fainter on the marks: their ink stays full.
  l.save(); l.globalCompositeOperation = "source-atop"; l.setTransform(T);
  l.fillStyle = sheen(0.2 * glow, 0.11); l.beginPath(); l.arc(0, 0, 1.01, 0, TAU); l.fill();
  for (const { at, by } of rings) { l.strokeStyle = `rgba(255,250,244,${clamp(by * 0.9)})`; l.lineWidth = 0.05; l.beginPath(); l.arc(0, 0, Math.max(0.001, at), 0, TAU); l.stroke(); }
  l.restore();
  c.save(); c.setTransform(1, 0, 0, 1, 0, 0); c.drawImage(layer, 0, 0); c.restore();
  c.save(); c.rotate(turn * RAD); hours(c); c.restore();

  c.save(); c.rotate((turn + seat) * RAD);
  c.fillStyle = label === "mark" ? VINYL : PINK; c.beginPath(); c.arc(0, 0, 0.222, 0, TAU); c.fill();
  if (label === "mark") {
    c.save(); c.scale(0.222 / 480, 0.222 / 480); c.translate(-512, -512);
    c.fillStyle = PAPER; c.fill(new Path2D("M967.33 663.89A480 480 0 1 1 313.34 75.04Z")); c.fillStyle = PINK; c.fill(new Path2D("M374.55 52.1A480 480 0 0 1 983.75 600.62Z"));
    c.restore();
  } else { c.strokeStyle = VINYL; c.lineWidth = 0.012; c.beginPath(); c.moveTo(0.07, 0); c.lineTo(0.17, 0); c.stroke(); }
  c.restore();
  c.fillStyle = VINYL; c.beginPath(); c.arc(0, 0, 0.018, 0, TAU); c.fill();

  c.lineCap = "round";
  for (const { a, r, long, alpha, wide = 0.005 } of chips) { c.strokeStyle = `rgba(255,250,244,${alpha})`; c.lineWidth = wide; c.beginPath(); c.arc(0, 0, r, a, a + long); c.stroke(); }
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
/** The notes of the tune light up on the groove that played them, and ride away from the needle with it. `tipAt` says where the needle stood. */
function lit(notes, tipAt, t, speed) {
  return notes.flatMap(({ t: at, vel }) => { const age = t - at, r = tipAt(at); return age < 0 || age > 1.3 || r > RIM ? [] : [{ r, a: needle(r) + age * speed * RAD - 0.03, long: 0.1 * (0.5 + vel), alpha: (1 - age / 1.3) ** 1.5 }]; });
}
/** The cuttings a busy hour throws from the needle while it cuts. */
function cuttings(days, tipAt, turnAt, t) {
  const found = [];
  for (let f = 0; f < 10; f++) {
    const s = Math.floor(t * 60 - f) / 60, age = (t - s) / 0.17, r = tipAt(s);
    if (age > 1 || r > RIM || busy(days[Math.floor(dayAt(r))], (((turnAt(s) % 360) + 360) % 360) * 4, 40) < 2) continue;
    for (let k = 0; k < 2; k++) { const q = grain(s * 71 + k); found.push({ a: needle(r) + (0.03 + 0.2 * age) * (0.5 + q), r: r + (0.02 + q * 0.07) * age * (k ? 1 : -0.7), long: 0.012 * (1 - age) + 0.003, alpha: 0.85 * (1 - age) }); }
  }
  return found;
}
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const dateOf = (i) => { const d = new Date((FIRST + i) * 864e5); return d.getUTCDate() + " " + MONTHS[d.getUTCMonth()]; };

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
  const { wide, R, x, y, left, size } = layout(w, h), days = s.days ?? MINUTES, total = days.flat().length, end = days.length - 1;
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
  if (s.under != null) words(c, dateOf(clamp(Math.floor(s.under), 0, MINUTES.length - 1)), wide ? left : w * 0.06, wide ? h * 0.9 : s.low ? h * 0.965 - size * 0.95 : h * 0.07, small * (wide ? 1 : 0.72), mono);
}
