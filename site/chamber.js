// The opening image: a collision in a bubble chamber. Tap to make another one.
import { stage, crosses, dotted, still, $, NUCLEON, GLUON, PION, PHOTON, INK, TAU } from './stage.js';

const LIFE = 2.6; // seconds for the tracks to be drawn
const rnd = (a, b) => a + Math.random() * (b - a);

// A charged particle losing energy: it starts straight, then curls in.
function spiral(angle, turns, size, sign) {
  const n = Math.round(90 * turns), pts = [[0, 0]];
  let x = 0, y = 0, a = angle;
  for (let i = 0; i < n; i++) {
    const k = i / n, step = size * (1 - k) ** 1.1 + .5;
    a += sign * (TAU * turns / n) * (.25 + 1.5 * k);
    x += step * Math.cos(a); y += step * Math.sin(a);
    pts.push([x, y]);
  }
  return pts;
}

// The five tracks of the README banner, or a random set: angle, turns, size, side, colour.
const BANNER = [[-.55, 2.6, 5.6, 1, NUCLEON], [.35, 3.1, 4.7, -1, GLUON], [1.75, 2, 2.9, -1, GLUON], [-1.5, 2.4, 3, 1, PION], [-2.75, 2.3, 1.9, 1, NUCLEON]];
const random = () => [NUCLEON, GLUON, PION, GLUON, NUCLEON].map((color) => [rnd(0, TAU), rnd(1.8, 3.2), rnd(1.6, 5), Math.random() < .5 ? 1 : -1, color]);

export function chamber() {
  const canvas = $('chamber');
  let hits = null;
  const hit = (x, y, set, scale, photon) => ({
    x, y, photon, t: still() ? LIFE : 0,
    tracks: set.map(([a, n, s, g, color]) => ({ pts: spiral(a, n, s * scale, g), color })),
  });
  const dust = Array.from({ length: 130 }, () => [Math.random(), Math.random()]);

  const wake = stage(canvas, (c, w, h, dt) => {
    const wide = w > 800;
    hits ??= [hit(wide ? .76 : .6, wide ? .25 : .2, BANNER, wide ? Math.min(1.75, w / 820) : .9, -.2)];
    c.fillStyle = INK; c.globalAlpha = .2;
    for (const [x, y] of dust) c.fillRect(x * w, y * h, 2, 2);
    let moving = false;
    hits.forEach((p, i) => {
      p.t += dt;
      const k = Math.min(1, p.t / LIFE), e = 1 - (1 - k) ** 3, x = p.x * w, y = p.y * h;
      if (k < 1) moving = true;
      const fade = .95 * .6 ** (hits.length - 1 - i);
      c.globalAlpha = .5 * fade; dotted(c, INK, 2.4, 8); // the incoming particle
      c.beginPath(); c.moveTo(0, y - x * .18); c.lineTo(x, y); c.stroke();
      c.globalAlpha = fade;
      for (const t of p.tracks) {
        dotted(c, t.color, wide ? 4 : 3, wide ? 8 : 6.5);
        c.beginPath(); c.moveTo(x, y);
        const n = Math.ceil(t.pts.length * e);
        for (let j = 1; j < n; j++) c.lineTo(x + t.pts[j][0], y + t.pts[j][1]);
        c.stroke();
      }
      c.setLineDash([]);
      c.strokeStyle = PHOTON; c.lineWidth = 3; c.beginPath(); // a photon does not curl
      const far = (wide ? 330 : 130) * e, q = p.photon;
      for (let s = 0; s < far; s += 2) {
        const a = 9 * Math.min(1, s / 25, (far - s) / 25) * Math.sin(TAU * s / 24);
        c.lineTo(x + s * Math.cos(q) - a * Math.sin(q), y + s * Math.sin(q) + a * Math.cos(q));
      }
      c.stroke();
      const flash = (1 - k) ** 4;
      c.fillStyle = INK; c.beginPath(); c.arc(x, y, 6, 0, TAU); c.fill();
      c.globalAlpha = .18 * fade + .5 * flash; c.beginPath(); c.arc(x, y, 15 + 60 * flash, 0, TAU); c.fill();
      c.globalAlpha = 1;
    });
    crosses(c, w, h);
    return moving;
  });
  canvas.addEventListener('click', (e) => {
    const r = canvas.getBoundingClientRect();
    hits.push(hit((e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height, random(), r.width > 800 ? 1.3 : .8, rnd(0, TAU)));
    if (hits.length > 4) hits.shift();
    wake();
  });
}
