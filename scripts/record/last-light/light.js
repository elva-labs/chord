// The sun over one place on one day, and the day drawn as columns of its light.
const MINUTE = 60_000;
/** How far a zone's clocks stand from UTC at an instant, in minutes. */
function offsetAt(zone, t) {
  const p = Object.fromEntries(new Intl.DateTimeFormat("en-GB", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric" }).formatToParts(t).map((x) => [x.type, +x.value]));
  return Math.round((Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute) - t) / MINUTE);
}
/** The sun's height over the horizon in degrees. */
function altitudeAt(t, { lat, lon }) {
  const at = new Date(t), utc = at.getUTCHours() * 60 + at.getUTCMinutes() + at.getUTCSeconds() / 60;
  const g = (2 * Math.PI / 365) * ((Date.UTC(at.getUTCFullYear(), at.getUTCMonth(), at.getUTCDate()) - Date.UTC(at.getUTCFullYear(), 0, 1)) / 864e5 + (utc / 60 - 12) / 24);
  const eq = 229.18 * (0.000075 + 0.001868 * Math.cos(g) - 0.032077 * Math.sin(g) - 0.014615 * Math.cos(2 * g) - 0.040849 * Math.sin(2 * g));
  const d = 0.006918 - 0.399912 * Math.cos(g) + 0.070257 * Math.sin(g) - 0.006758 * Math.cos(2 * g) + 0.000907 * Math.sin(2 * g) - 0.002697 * Math.cos(3 * g) + 0.00148 * Math.sin(3 * g);
  const h = ((utc + eq + 4 * lon) / 4 - 180) * Math.PI / 180, l = lat * Math.PI / 180;
  return Math.asin(Math.sin(l) * Math.sin(d) + Math.cos(l) * Math.cos(d) * Math.cos(h)) * 180 / Math.PI;
}
const SET = -0.833, BEST = 8;
/** A day at a place: every time in it is a minute of that place's own day. */
function dayAt(now, place) {
  const local = new Date(now + offsetAt(place.zone, now) * MINUTE);
  const midnight = Date.UTC(local.getUTCFullYear(), local.getUTCMonth(), local.getUTCDate());
  const instant = (m) => midnight + (m - offsetAt(place.zone, now)) * MINUTE;
  const altitude = (m) => altitudeAt(instant(m), place);
  /** What the place's clocks say at an instant, on the day's own count. */
  const told = (t) => Math.round((t - midnight) / MINUTE) + offsetAt(place.zone, t);
  let noon = midnight + (720 - 4 * place.lon) * MINUTE;
  // Beside the date line the sun's noon and the clocks' date can be a day apart.
  noon -= Math.floor(told(noon) / 1440) * 1440 * MINUTE;
  /** The same count by the clocks of now alone, for where the page's picture starts and ends. */
  const plain = (t) => Math.round((t - midnight) / MINUTE) + offsetAt(place.zone, now);
  const passes = (height, by, count = told) => {
    for (let t = noon; Math.abs(t - noon) < 760 * MINUTE; t += by * MINUTE) {
      const a = altitudeAt(t, place) - height, b = altitudeAt(t + by * MINUTE, place) - height;
      if (a * b <= 0) return count(t + (by * MINUTE * a) / (a - b || 1));
    }
    return null;
  };
  return { altitude, rise: passes(SET, -1), set: passes(SET, 1), best: passes(BEST, 1), noon: told(noon), dawn: passes(SET, -1, plain), dusk: passes(SET, 1, plain), now: local.getUTCHours() * 60 + local.getUTCMinutes() };
}
const clock = (m) => String(Math.floor((((m % 1440) + 1440) % 1440) / 60)).padStart(2, "0") + ":" + String(Math.floor(((m % 60) + 60) % 60)).padStart(2, "0");
/** What the page says at a minute of the day. */
function verdict(day, m) {
  if (day.set === null) return day.altitude(day.noon) > 0 ? ["Any time.", "The sun stays up today"] : ["Not today.", "The sun stays down"];
  const left = day.set - m;
  if (left <= 0) return ["Good night.", "The sun set at " + clock(day.set)];
  if (day.best === null || m >= day.best) return ["Go now.", left + (left === 1 ? " minute" : " minutes") + " of light left"];
  return ["Not yet.", "Best light from " + clock(day.best)];
}
const RAMP = [[-18, 14, 16, 30], [-12, 24, 26, 54], [-8, 52, 44, 92], [-5, 104, 66, 118], [-2.5, 176, 88, 112], [-0.5, 232, 112, 84], [2, 246, 152, 86], [5, 250, 190, 116], [9, 248, 214, 158], [15, 226, 220, 196], [24, 186, 208, 212], [36, 150, 190, 212], [50, 132, 178, 208]];
function sky(height) {
  if (height <= RAMP[0][0]) return RAMP[0].slice(1);
  for (let i = 1; i < RAMP.length; i++) if (height < RAMP[i][0]) {
    const a = RAMP[i - 1], b = RAMP[i], t = (height - a[0]) / (b[0] - a[0]);
    return [1, 2, 3].map((k) => a[k] + (b[k] - a[k]) * t);
  }
  return RAMP.at(-1).slice(1);
}
const rgb = (c, k = 1) => `rgb(${c.map((v) => Math.round(Math.max(0, Math.min(255, v * k)))).join(",")})`;
const grain = (i) => { const s = Math.sin(i * 127.1) * 43758.5453; return s - Math.floor(s); };
/** A stretch of the day as columns, `step` minutes each. */
function strip(c, day, { x = 0, y = 0, w, h, from, to, step = 10, k = 1 }) {
  const n = Math.round((to - from) / step);
  for (let i = 0; i < n; i++) {
    const m = from + (i + 0.5) * step, l = Math.round(x + (w * i) / n), r = Math.round(x + (w * (i + 1)) / n);
    c.fillStyle = rgb(sky(day.altitude(m)), k * (0.965 + 0.07 * grain(m)));
    c.fillRect(l, y, r - l, h);
  }
}
const INK = "#17162b", PAPER = "#fff6e6";
/** Where the sun stands in a page of w by h, and how large it is. */
function sunIn(day, m, { w, h, from, to, horizon, tall }) {
  const height = day.altitude(m) - SET, top = h * (tall ? 0.34 : 0.47), r = tall ? w * 0.13 : h * 0.105;
  // At sunset the last of it touches the horizon.
  const sunk = r * Math.min(1, Math.max(0, 1 - height / 5));
  return { x: ((m - from) / (to - from)) * w, y: horizon + sunk - Math.sign(height) * (Math.abs(height) / 50) ** 0.62 * (horizon - top), r };
}
/** The stretch of the day a page shows: sunrise to after sunset, or on a tall page the evening, moved back to hold an earlier minute and starting no earlier than the day once it is up. */
function spanOf(day, m, tall) {
  const ten = (v) => Math.round(v / 10) * 10;
  if (!tall) return day.dusk === null || day.dawn === null ? { from: 360, to: 1320 } : { from: ten(day.dawn - 80), to: ten(day.dusk + 125) };
  const from = Math.min(day.dusk === null ? 900 : Math.round((day.dusk - 295) / 15) * 15, Math.max(Math.round(m / 15) * 15 - 255, m > day.dawn ? Math.round(day.dawn / 15) * 15 + 15 : 0));
  return { from, to: from + 360 };
}
/** The page's picture. Under the horizon the day lies darker, as on water. */
function picture(c, day, m, w, h, { sun = true, columns = 1, from, to } = {}) {
  const tall = h > w * 0.9;
  from ??= tall ? 900 : 360;
  to ??= tall ? 1260 : 1320;
  const step = tall ? 15 : 10, horizon = Math.round(h * (tall ? 0.74 : 0.72));
  c.save(); c.beginPath(); c.rect(0, 0, w * columns, h); c.clip();
  strip(c, day, { w, h: horizon, from, to, step });
  strip(c, day, { y: horizon, w, h: h - horizon, from, to, step, k: 0.74 });
  const s = sunIn(day, m, { w, h, from, to, horizon, tall });
  if (sun) {
    c.fillStyle = PAPER;
    c.save(); c.beginPath(); c.rect(0, 0, w, horizon); c.clip(); c.beginPath(); c.arc(s.x, s.y, s.r, 0, 7); c.fill(); c.restore();
    c.globalAlpha = 0.5;
    if (s.y - s.r < horizon) for (let i = 0; i < (tall ? 4 : 5); i++) { const l = s.r * (1.5 - i * 0.26); c.fillRect(s.x - l / 2, horizon + h * (0.016 + i * 0.03), l, h * 0.0075); }
  }
  c.restore();
  return { ...s, horizon };
}
