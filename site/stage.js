// What the drawings share: a canvas that sleeps, and the particles of docs/images/generate.py.
export const BG = '#0f1519', LINE = '#33414a', INK = '#f3ecdc', MUTED = '#aab5b9';
export const NUCLEON = '#f6a63c', GLUON = '#45c4b0', PION = '#f283a5', PHOTON = '#f7e08a', BAD = '#ff6257';
export const TAU = 2 * Math.PI;
const motion = matchMedia('(prefers-reduced-motion: reduce)');
export const still = () => motion.matches;
export const $ = (id) => document.getElementById(id);
export const count = (n) => Math.round(n).toLocaleString('en-US');

// draw(ctx, w, h, dt) returns true while something moves. Otherwise, or off screen,
// no frame is asked for: an idle page costs nothing.
export function stage(canvas, draw) {
  const ctx = canvas.getContext('2d');
  let w = 0, h = 0, asked = 0, last = 0, seen = false;
  const frame = (now) => {
    asked = 0;
    if (!seen || !w) return;
    const k = canvas.width / w;
    ctx.setTransform(k, 0, 0, k, 0, 0);
    ctx.clearRect(0, 0, w, h);
    const dt = last ? Math.min(.05, (now - last) / 1000) : .016;
    last = now;
    if (draw(ctx, w, h, dt)) asked = requestAnimationFrame(frame); else last = 0;
  };
  const wake = () => { if (!asked && seen) asked = requestAnimationFrame(frame); };
  new ResizeObserver(() => {
    const r = canvas.getBoundingClientRect(), k = Math.min(2, devicePixelRatio || 1);
    w = r.width; h = r.height;
    canvas.width = Math.round(w * k); canvas.height = Math.round(h * k);
    wake();
  }).observe(canvas);
  new IntersectionObserver((e) => { seen = e[e.length - 1].isIntersecting; last = 0; wake(); }, { rootMargin: '80px' }).observe(canvas);
  return wake;
}

// The fiducial crosses of a bubble-chamber plate.
export function crosses(c, w, h) {
  c.strokeStyle = MUTED; c.globalAlpha = .5; c.lineWidth = 1.5; c.beginPath();
  for (const x of [9, w - 9]) for (const y of [9, h - 9]) { c.moveTo(x - 7, y); c.lineTo(x + 7, y); c.moveTo(x, y - 7); c.lineTo(x, y + 7); }
  c.stroke(); c.globalAlpha = 1;
}

export function nucleon(c, x, y, r, color = NUCLEON) {
  c.fillStyle = color; c.beginPath(); c.arc(x, y, r, 0, TAU); c.fill();
  if (r < 4) return;
  const alpha = c.globalAlpha;
  c.fillStyle = BG; c.globalAlpha = alpha * .55; c.beginPath();
  for (const a of [-TAU / 4, TAU / 12, 5 * TAU / 12]) {
    const px = x + .43 * r * Math.cos(a), py = y + .43 * r * Math.sin(a);
    c.moveTo(px + .27 * r, py); c.arc(px, py, .27 * r, 0, TAU);
  }
  c.fill(); c.globalAlpha = alpha;
}

// A ring of loops; gap opens it (a banned gluon).
export function gluon(c, x, y, r, { color = GLUON, width = 3, turn = 0, gap = 0, loops = 12 } = {}) {
  const d = r * .2, R = r * .84, n = loops * 14;
  c.strokeStyle = color; c.lineWidth = width; c.lineJoin = c.lineCap = 'round'; c.beginPath();
  for (let i = 0; i <= n; i++) {
    const t = TAU * i / n * (1 - gap) + gap * Math.PI;
    c.lineTo(x + R * Math.cos(t + turn) + d * Math.cos(loops * t + turn), y + R * Math.sin(t + turn) + d * Math.sin(loops * t + turn));
  }
  c.stroke();
}

export function dotted(c, color, width, gap) {
  c.strokeStyle = color; c.lineWidth = width; c.lineCap = c.lineJoin = 'round'; c.setLineDash([0, gap]);
}
