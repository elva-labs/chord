// The record with a groove for each day. Once round is 24 hours, the first day lies at the rim and the needle works inwards.
// As on any record, a loud groove takes more room than a quiet one: a day is as wide as it is busy.
const RIM = 0.955, NEAR = 0.262, DECEMBER = 89, DAY = 1440, LANE = 0.0054;
const EDGES = [0];
for (const day of MINUTES) EDGES.push(EDGES.at(-1) + 0.8 + Math.sqrt(day.length) / 9);
/** How far in the needle stands after so many days, a part of a day included, and the day it is on at a distance. */
const edge = (day) => { const i = Math.min(MINUTES.length - 1, Math.floor(day)); return RIM - ((RIM - NEAR) * (EDGES[i] + (EDGES[i + 1] - EDGES[i]) * (day - i))) / EDGES.at(-1); };
const dayAt = (r) => { let i = 0; while (i < MINUTES.length - 1 && edge(i + 1) > r) i++; return Math.min(MINUTES.length, i + clamp((edge(i) - r) / (edge(i) - edge(i + 1)))); };
const inkOf = (day) => (day >= DECEMBER ? PAPER : PINK);
/** Where a minute of the day lies on a groove. The hours bend with the arm, so that the needle is on one hour all the way in. */
const hour = (r, minute) => needle(r) - (minute / DAY) * TAU;
/** How busy a day is at a minute, the commits within about `wide` minutes counted, and the neighbouring days a little when `lean` is set. */
function busy(day, minute, wide, lean = 0) {
  let sum = 0;
  for (const [d, w] of lean ? [[day, 1], [day - 1, lean], [day + 1, lean]] : [[day, 1]]) for (const m of MINUTES[d] ?? []) { let x = Math.abs(m - minute); x = Math.min(x, DAY - x) / wide; if (x < 3) sum += w * Math.exp(-x * x); }
  return sum;
}
/** A busy day is cut in several lanes, its commits dealt out between them. */
function lanes(day) {
  const wide = edge(day) - edge(day + 1), n = Math.max(1, Math.round(wide / LANE)), found = Array.from({ length: n }, (_, k) => ({ r: edge(day) - (wide * (k + 0.5)) / n, thick: Math.max(wide / n, LANE * 0.8), minutes: [] }));
  MINUTES[day].forEach((m, i) => found[Math.floor(grain(day * 31 + i) * n)].minutes.push(m));
  return found;
}
const LOOKS = {
  /** A stroke for a commit. Strokes join when commits are close, and are heavier the more there are. */
  strokes(c, day) {
    for (const { r, thick, minutes } of lanes(day)) {
      const runs = [];
      for (const m of minutes) { const last = runs.at(-1); if (last && m - last.to <= 13) { last.to = m; last.n++; } else runs.push({ from: m, to: m, n: 1 }); }
      c.lineCap = "round";
      for (const { from, to, n } of runs) {
        c.globalAlpha = Math.min(1, 0.8 + 0.06 * n); c.lineWidth = thick * Math.min(0.86, 0.56 + 0.1 * Math.sqrt(n));
        c.beginPath(); c.arc(0, 0, r, hour(r, to + 4), hour(r, from - 4)); c.stroke();
      }
    }
  },
  /** One line a day that swells where the work is, as a cut groove does with the sound. */
  grooves(c, day) {
    const wide = edge(day) - edge(day + 1), r = edge(day + 0.5), n = 720;
    if (!MINUTES[day].length) return;
    const half = Array.from({ length: n + 1 }, (_, i) => Math.max(wide, LANE * 0.9) * 0.45 * Math.tanh(0.62 * Math.sqrt(busy(day, (i / n) * DAY, 13)) * (MINUTES[day].length > 60 ? 0.8 : 1.3)));
    c.beginPath();
    for (const side of [1, -1]) for (let j = 0; j <= n; j++) { const i = side > 0 ? j : n - j, q = r + side * half[i], a = hour(r, (i / n) * DAY); c.lineTo(q * Math.cos(a), q * Math.sin(a)); }
    c.fill();
  },
  /** A dot for a commit, larger where several fall together. */
  dots(c, day) {
    for (const { r, thick, minutes } of lanes(day)) {
      const step = ((thick * 1.05) / r / TAU) * DAY, found = new Map();
      for (const m of minutes) { const k = Math.floor(m / step); found.set(k, (found.get(k) ?? 0) + 1); }
      for (const [k, n] of found) { const a = hour(r, (k + 0.5) * step); c.beginPath(); c.arc(r * Math.cos(a), r * Math.sin(a), thick * Math.min(0.52, 0.32 + 0.1 * Math.sqrt(n)), 0, TAU); c.fill(); }
    }
  },
};
/** Cuts the days `from` to `to` into a picture of the record, which `press` makes. */
function cutDays(c, look, from, to) {
  for (let day = from; day < to; day++) { c.save(); c.strokeStyle = c.fillStyle = inkOf(day); LOOKS[look](c, day); c.restore(); }
}
function press(size) {
  const px = Math.min(3000, Math.ceil(size * 2.02)), canvas = document.createElement("canvas"), c = canvas.getContext("2d");
  canvas.width = canvas.height = px; c.setTransform(px / 2.02, 0, 0, px / 2.02, px / 2, px / 2);
  // The hours stand at the rim: midnight and noon the longest, then six and eighteen.
  c.strokeStyle = PAPER; c.globalAlpha = 0.75; c.lineWidth = 0.0034; c.beginPath();
  for (let h = 0; h < 24; h++) { const a = hour(0.97, h * 60), long = h % 12 === 0 ? 0.024 : h % 6 === 0 ? 0.018 : 0.009; c.moveTo(0.985 * Math.cos(a), 0.985 * Math.sin(a)); c.lineTo((0.985 - long) * Math.cos(a), (0.985 - long) * Math.sin(a)); }
  c.stroke(); c.globalAlpha = 1;
  return { canvas, c, size };
}
