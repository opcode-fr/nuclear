// The five drawings of "Take it apart". They illustrate; only pi.js really computes.
import { stage, crosses, nucleon, gluon, still, count, $, BG, LINE, INK, MUTED, NUCLEON, GLUON, PION, PHOTON, BAD, TAU } from './stage.js';

const GOLDEN = Math.PI * (3 - Math.sqrt(5)); // sunflower angle
const MONO = 'ui-monospace, Menlo, Consolas, monospace';

// ------------------------------------------------------------------ fission
export function fission() {
  const ALL = 64, DIGITS = 32; // nucleons drawn, digits in each
  const canvas = $('fission-stage'), status = $('fission-status');
  const dots = Array.from({ length: ALL }, () => ({ x: null, y: 0, vx: 0, vy: 0 }));
  let pieces = [[0, ALL]], placed = [];

  // Pieces in reading order, in centred rows, as large as the plate allows.
  function place(w, h) {
    const labels = pieces.length <= 16;
    for (let s = Math.min(1.7, h / 260); ; s *= .96) {
      const rows = [];
      for (const [a, b] of pieces) {
        const r = s * (11.5 * Math.sqrt(b - a) + 6);
        const o = { a, b, r, w: Math.max(2 * r + 16, labels ? 104 : 0), h: 2 * r + (labels ? 40 : 14) };
        let row = rows[rows.length - 1];
        if (!row || row.w + o.w > w - 24) rows.push(row = { w: 0, h: 0, items: [] });
        row.items.push(o); row.w += o.w; row.h = Math.max(row.h, o.h);
      }
      const total = rows.reduce((t, r) => t + r.h, 0);
      if (total > h - 30 && s > .2) continue;
      let y = (h - total) / 2;
      placed = [];
      for (const row of rows) {
        let x = (w - row.w) / 2;
        for (const o of row.items) { placed.push({ ...o, s, x: x + o.w / 2, y: y + row.h / 2 - (labels ? 12 : 0) }); x += o.w; }
        y += row.h;
      }
      return;
    }
  }

  const wake = stage(canvas, (c, w, h, dt) => {
    place(w, h);
    crosses(c, w, h);
    let moving = false;
    for (const p of placed) {
      for (let i = p.a; i < p.b; i++) {
        const k = i - p.a, r = p.b - p.a > 1 ? p.s * 11.5 * Math.sqrt(k + .4) : 0, d = dots[i];
        const tx = p.x + r * Math.cos(k * GOLDEN), ty = p.y + r * Math.sin(k * GOLDEN);
        if (d.x === null || still()) { d.x = tx; d.y = ty; d.vx = d.vy = 0; }
        const slow = Math.exp(-12 * dt);
        d.vx = (d.vx + (tx - d.x) * 300 * dt) * slow; d.vy = (d.vy + (ty - d.y) * 300 * dt) * slow;
        d.x += d.vx * dt; d.y += d.vy * dt;
        if (Math.abs(tx - d.x) + Math.abs(ty - d.y) > .3 || Math.abs(d.vx) + Math.abs(d.vy) > 2) moving = true;
        nucleon(c, d.x, d.y, p.s * 10);
      }
      if (pieces.length <= 16) {
        c.fillStyle = MUTED; c.font = `15px ${MONO}`; c.textAlign = 'center';
        c.fillText(`${p.a * DIGITS}–${p.b * DIGITS - 1}`, p.x, p.y + p.r + 20);
      }
    }
    return moving;
  });

  function split(i) {
    const [a, b] = pieces[i];
    if (b - a < 2) return;
    pieces.splice(i, 1, [a, (a + b) / 2], [(a + b) / 2, b]);
    for (let j = a; j < b; j++) { const t = Math.random() * TAU; dots[j].vx += 420 * Math.cos(t); dots[j].vy += 420 * Math.sin(t); }
    tell();
  }
  function tell() {
    const n = pieces.length;
    status.textContent = n === 1 ? 'One piece. Only one machine can work on it.'
      : n === ALL ? '64 pieces, and the drawing stops here. Nuclear aims for about two seconds of work per piece. Much smaller, and the trip over the network would cost more than the work.'
        : `${n} pieces. Up to ${n} machines can work at once.`;
    $('split').disabled = n === ALL;
    wake();
  }
  $('split').addEventListener('click', () => {
    let best = 0;
    pieces.forEach(([a, b], i) => { if (b - a > pieces[best][1] - pieces[best][0]) best = i; });
    split(best);
  });
  $('unsplit').addEventListener('click', () => { pieces = [[0, ALL]]; tell(); });
  canvas.addEventListener('click', (e) => {
    const r = canvas.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top;
    const i = placed.findIndex((p) => Math.hypot(x - p.x, y - p.y) < p.r + 6);
    if (i >= 0) split(i);
  });
}

// ----------------------------------------------------------------- machines
export function machines() {
  const WORK = 600, SECONDS = 2, FAST = 10, CELLS = 192; // pieces, seconds each, clock, cores drawn
  const KINDS = [
    { name: 'Old laptop', cores: 2, speed: .5, color: NUCLEON },
    { name: 'Phone', cores: 4, speed: .7, color: PION },
    { name: 'Browser tab', cores: 4, speed: .8, color: GLUON },
    { name: 'Server', cores: 32, speed: 1, color: PHOTON },
  ].map((k) => ({ ...k, n: 0 }));
  const status = $('machines-status'), box = $('steppers');
  let cores = [], left = WORK, done = [], clock = 0, told = 0, returned = 0;

  const minutes = (s) => { s = Math.ceil(s); return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min${s % 60 ? ` ${s % 60} s` : ''}`; };
  const give = (c) => { c.busy = left > 0; c.p = 0; if (c.busy) left--; };
  function change(k, by) {
    k.n += by;
    returned = 0;
    if (by > 0) {
      for (let i = 0; i < k.cores; i++) { const c = { k, speed: k.speed * (.9 + .2 * Math.random()) }; give(c); cores.push(c); }
    } else {
      const gone = cores.filter((c) => c.k === k).slice(-k.cores);
      returned = gone.filter((c) => c.busy).length;
      left += returned;
      cores = cores.filter((c) => !gone.includes(c));
      for (const c of cores) if (!c.busy) give(c);
    }
    cores.sort((a, b) => KINDS.indexOf(a.k) - KINDS.indexOf(b.k));
    for (const o of KINDS) { o.count.textContent = o.n; o.minus.disabled = !o.n; o.plus.disabled = cores.length + o.cores > CELLS; }
    tell(); wake();
  }
  function tell() {
    const speed = cores.reduce((t, c) => t + c.speed, 0);
    if (done.length === WORK) status.textContent = `Done in ${minutes(clock)}. The old laptop alone would need ${minutes(WORK * SECONDS / (2 * .5))}.`;
    else if (!speed) status.textContent = `Nobody is working. ${count(WORK - done.length)} pieces are waiting.`;
    else status.textContent = `${count(done.length)} of ${WORK} pieces done. At this pace, ${minutes((WORK - done.length) * SECONDS / speed)} to go.${returned ? ` ${returned} went back on the pile.` : ''}`;
  }
  for (const k of KINDS) {
    const row = Object.assign(document.createElement('div'), { className: 'stepper' });
    row.style.setProperty('--c', k.color);
    row.innerHTML = `<span><i></i>${k.name}<small>${k.cores} ${k.speed < .6 ? 'slow ' : ''}cores</small></span><button type="button" aria-label="Unplug: ${k.name}">−</button><b aria-live="polite"></b><button type="button" aria-label="Plug in: ${k.name}">+</button>`;
    [k.minus, k.plus] = row.querySelectorAll('button');
    k.count = row.querySelector('b');
    k.minus.addEventListener('click', () => change(k, -1));
    k.plus.addEventListener('click', () => change(k, 1));
    box.append(row);
  }

  const wake = stage($('machines-stage'), (c, w, h, dt) => {
    if (cores.length && done.length < WORK) {
      clock += dt * FAST;
      for (const o of cores) {
        if (!o.busy) continue;
        o.p += dt * FAST * o.speed / SECONDS;
        if (o.p >= 1) { done.push(o.k.color); give(o); }
      }
      if ((told += dt) > .25 || done.length === WORK) { told = 0; tell(); }
    }
    // the chip
    const nx = w > 560 ? 16 : 12, ny = CELLS / nx, strip = 34;
    const s = Math.min((w - 46) / nx, (h - strip - 52) / ny), W = s * nx, H = s * ny, x0 = (w - W) / 2, y0 = 23;
    c.strokeStyle = LINE; c.lineWidth = 2;
    c.strokeRect(x0 - 11, y0 - 11, W + 22, H + 22);
    c.beginPath();
    for (let i = 0; i < nx; i++) { const x = x0 + (i + .5) * s; c.moveTo(x, y0 - 11); c.lineTo(x, y0 - 21); c.moveTo(x, y0 + H + 11); c.lineTo(x, y0 + H + 21); }
    for (let i = 0; i < ny; i++) { const y = y0 + (i + .5) * s; c.moveTo(x0 - 11, y); c.lineTo(x0 - 21, y); c.moveTo(x0 + W + 11, y); c.lineTo(x0 + W + 21, y); }
    c.stroke();
    for (let i = 0; i < CELLS; i++) {
      const x = x0 + (i % nx) * s + 2, y = y0 + Math.floor(i / nx) * s + 2, q = s - 4, o = cores[i];
      c.fillStyle = o ? o.k.color : LINE;
      c.globalAlpha = o ? .28 : .38; c.fillRect(x, y, q, q);
      c.globalAlpha = 1;
      if (o && o.busy) { const k = q * Math.min(1, o.p); c.fillRect(x, y + q - k, q, k); }
    }
    // the work done, in the colour of who did it
    const y = h - 23, t = W / WORK;
    c.fillStyle = LINE; c.fillRect(x0, y, W, 22);
    done.forEach((color, i) => { c.fillStyle = color; c.fillRect(x0 + i * t, y, t + .4, 22); });
    return cores.length > 0 && done.length < WORK;
  });
  $('machines-again').addEventListener('click', () => { left = WORK; done = []; clock = returned = 0; for (const c of cores) give(c); tell(); wake(); });
  change(KINDS[0], 1);
}

// --------------------------------------------------------------------- liar
export function liar() {
  const N = 7, status = $('liar-status'), box = $('liar-buttons'), go = $('liar-go');
  const hash = () => Array.from({ length: 6 }, () => '0123456789abcdef'[Math.floor(Math.random() * 16)]).join('');
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const fresh = () => Array.from({ length: N }, () => ({ liar: false, banned: false, busy: false, inside: false, links: false, hash: '', verdict: 0, x: 0, y: 0, turn: Math.random() * 6 }));
  let g = fresh(), run = 0, running = false, accepted = 0, flights = [], pulse = 0;
  const live = () => g.filter((o) => !o.banned), liars = () => live().filter((o) => o.liar).length;
  const buttons = g.map((_, i) => {
    const b = Object.assign(document.createElement('button'), { type: 'button' });
    b.addEventListener('click', () => {
      const o = g[i];
      if (running || o.banned) return;
      if (!o.liar && g.filter((p) => p.liar).length >= 3) { status.textContent = 'Three is the most here: at least four of the seven must stay honest.'; return; }
      o.liar = !o.liar;
      const n = liars();
      status.textContent = n ? `${n === 1 ? 'One liar' : `${n} liars`} among them. The others don't know.` : 'Everyone is honest.';
      sync();
    });
    box.append(b);
    return b;
  });
  function sync() {
    g.forEach((o, i) => {
      buttons[i].setAttribute('aria-label', `Gluon ${i + 1}${o.banned ? ', banned' : ' lies'}`);
      buttons[i].setAttribute('aria-pressed', o.liar);
      buttons[i].disabled = running || o.banned;
    });
    go.disabled = running;
    wake();
  }

  const at = (x1, y1, x2, y2, k) => { const q = 1 - k, m = (y1 + y2) / 2; return [q ** 3 * x1 + 3 * q * q * k * x1 + 3 * q * k * k * x2 + k ** 3 * x2, q ** 3 * y1 + 3 * q * q * k * m + 3 * q * k * k * m + k ** 3 * y2]; };
  const wake = stage($('liar-stage'), (c, w, h, dt) => {
    crosses(c, w, h);
    const wide = w > 640, r = wide ? Math.min(46, w / 19) : Math.min(36, w / 10), sx = w / 2, sy = wide ? 62 : 42, from = sy + (wide ? 30 : 24);
    g.forEach((o, i) => {
      if (wide) { const k = (i - 3) / 3; o.x = w / 2 + k * (w / 2 - r - 22); o.y = h * .68 - 60 * k * k; }
      else { const top = i < 4; o.x = w / 2 + (top ? i - 1.5 : i - 5) * w / 4.15; o.y = h * (top ? .46 : .78); }
      const b = buttons[i].style;
      b.left = `${o.x}px`; b.top = `${o.y}px`; b.width = b.height = `${2 * r + 8}px`;
    });
    for (const o of g) {
      if (!o.links) continue;
      const m = (from + o.y - r) / 2;
      c.strokeStyle = o.verdict < 0 ? BAD : NUCLEON; c.lineWidth = 2; c.globalAlpha = .6;
      c.beginPath(); c.moveTo(sx, from); c.bezierCurveTo(sx, m, o.x, m, o.x, o.y - r); c.stroke(); c.globalAlpha = 1;
    }
    pulse = still() ? 0 : Math.max(0, pulse - dt * 2);
    nucleon(c, sx, sy, (wide ? 30 : 24) * (1 + .18 * pulse));
    c.textAlign = 'center';
    let moving = pulse > 0;
    for (const o of g) {
      if (o.busy && !still()) { o.turn += dt * 2.4; moving = true; }
      const red = o.banned;
      c.globalAlpha = o.banned && !o.verdict ? .45 : 1;
      gluon(c, o.x, o.y, r, { color: red ? BAD : GLUON, turn: o.turn, gap: red ? .16 : 0 });
      if (o.liar) { // horns, for our eyes only
        c.strokeStyle = BAD; c.lineWidth = 4; c.beginPath();
        for (const s of [-1, 1]) { c.moveTo(o.x + s * r * .55, o.y - r * .95); c.quadraticCurveTo(o.x + s * r * .98, o.y - r * 1.05, o.x + s * r * .88, o.y - r * 1.5); }
        c.stroke();
      }
      if (o.inside) nucleon(c, o.x, o.y, r * .42, red ? BAD : NUCLEON);
      c.font = `600 ${wide ? 17 : 15}px ${MONO}`;
      c.fillStyle = red ? BAD : o.verdict > 0 ? GLUON : INK;
      c.fillText(o.hash || (o.banned ? 'banned' : ''), o.x, o.y + r + 24);
      c.globalAlpha = 1;
    }
    flights = flights.filter((f) => {
      f.t += dt / .55;
      const k = Math.min(1, f.t), [x, y] = at(sx, from, f.o.x, f.o.y - r, k * k * (3 - 2 * k));
      nucleon(c, x, y, r * .42);
      if (f.t >= 1) f.o.inside = f.o.busy = true;
      return f.t < 1;
    });
    return moving || flights.length > 0;
  });

  async function copies(list, truth) {
    pulse = 1;
    for (const o of list) { o.links = true; if (still()) o.inside = true; else flights.push({ o, t: 0 }); }
    wake(); await sleep(1250);
    for (const o of list) { o.busy = false; o.inside = true; o.hash = o.liar ? hash() : truth; }
    wake(); await sleep(500);
  }
  async function play(id) {
    let order = [], caught = 0;
    for (let round = 0; round < 3 || liars(); round++) {
      if (order.length < 2) order = live().map((o) => [Math.random(), o]).sort((a, b) => a[0] - b[0]).map((o) => o[1]);
      const truth = hash(), voted = order.splice(0, 2), right = () => voted.filter((o) => o.hash === truth).length;
      status.textContent = 'The same piece, sent to two gluons.';
      await copies(voted, truth);
      if (id !== run) return;
      if (voted[0].hash === voted[1].hash) {
        status.textContent = 'Same answer twice. Accepted.';
      } else {
        status.textContent = 'The answers differ. More copies, until three agree.';
        await sleep(700);
        while (id === run && right() < 3) {
          const more = live().filter((o) => !voted.includes(o)).slice(0, 3 - right());
          voted.push(...more);
          await copies(more, truth);
        }
        if (id !== run) return;
        const wrong = voted.filter((o) => o.hash !== truth);
        for (const o of wrong) { o.banned = true; o.verdict = -1; }
        caught += wrong.length; order = [];
        status.textContent = `Three agree. ${wrong.length > 1 ? 'The others are' : 'The odd one out is'} banned.`;
      }
      for (const o of voted) o.verdict ||= 1;
      accepted++;
      wake(); await sleep(1500);
      if (id !== run) return;
      for (const o of g) { o.hash = ''; o.verdict = 0; o.inside = o.links = false; }
      wake(); await sleep(200);
      if (id !== run) return;
    }
    running = false;
    status.textContent = `${accepted} results accepted, all of them right. ${caught ? `${caught === 1 ? 'One liar' : `${caught} liars`} out.` : 'Nobody lied. Turn one of them, to see.'}`;
    sync();
  }
  go.addEventListener('click', () => { running = true; accepted = 0; sync(); play(++run); });
  $('liar-reset').addEventListener('click', () => { run++; running = false; g = fresh(); flights = []; status.textContent = 'Tap a gluon to turn it into a liar.'; sync(); });
  sync();
}

// ------------------------------------------------------------------ cascade
export function cascade() {
  // A sunflower of 100 gluons, then a sunflower of sunflowers, twice.
  const flower = (c) => Array.from({ length: 100 }, (_, i) => { const r = c * Math.sqrt(i + 2.2); return [r * Math.cos(i * GOLDEN), r * Math.sin(i * GOLDEN)]; });
  const R1 = 10.9, R2 = 1.27 * R1 * 10.1 + R1, R3 = 1.27 * R2 * 10.1 + R2;
  const P1 = flower(1), P2 = flower(1.27 * R1), P3 = flower(1.27 * R2);
  const [a, b, c0] = [P3[9], P2[14], P1[23]];
  const CAM = [[a[0] + b[0] + c0[0], a[1] + b[1] + c0[1]], [a[0] + b[0], a[1] + b[1]], a, [0, 0]], VIEW = [1.7, R1 * 1.12, R2 * 1.06, R3 * 1.04];
  const TEXT = ['This is you.', 'One machine hands out the work and joins the results.', 'A hundred of those machines answer to a single one.', 'Each dot is now a hundred gluons, and each machine still talks to about a hundred others.'];
  const slider = $('zoom'), number = $('cascade-count'), text = $('cascade-text'), next = $('zoom-next');
  let z = 0, goal = null, sprites = null;

  const makeSprites = () => [5, 18, 64].map((r) => { // a hundred dots, at three sizes
    const s = document.createElement('canvas'), c = s.getContext('2d'), k = r / (R1 + .3);
    s.width = s.height = 2 * r; c.fillStyle = GLUON;
    for (const [x, y] of P1) { c.beginPath(); c.arc(r + x * k, r + y * k, Math.max(.62, .52 * k), 0, TAU); c.fill(); }
    return { r, s };
  });
  const fade = (px, from, to) => Math.max(0, Math.min(1, (px - from) / (to - from)));

  const wake = stage($('cascade-stage'), (c, w, h, dt) => {
    sprites ??= makeSprites();
    if (goal !== null) {
      z = still() ? goal : Math.min(goal, z + dt * .55);
      slider.value = z;
      if (z >= goal) goal = null;
      tell();
    }
    const i = Math.min(2, Math.floor(z)), v = VIEW[i] * (VIEW[i + 1] / VIEW[i]) ** (z - i), q = (v - VIEW[i]) / (VIEW[i + 1] - VIEW[i]);
    const cx = CAM[i][0] + (CAM[i + 1][0] - CAM[i][0]) * q, cy = CAM[i][1] + (CAM[i + 1][1] - CAM[i][1]) * q;
    const k = Math.min(w, h) / 2 / v, X = (x) => w / 2 + (x - cx) * k, Y = (y) => h / 2 + (y - cy) * k;
    const off = (x, y, r) => X(x) + r * k < 0 || X(x) - r * k > w || Y(y) + r * k < 0 || Y(y) - r * k > h;
    const links = (x, y, pts, alpha, width) => {
      if (alpha <= 0) return;
      c.strokeStyle = PHOTON; c.globalAlpha = alpha; c.lineWidth = width; c.beginPath();
      for (const [px, py] of pts) { c.moveTo(X(x), Y(y)); c.lineTo(X(x + px), Y(y + py)); }
      c.stroke(); c.globalAlpha = 1;
    };
    const node = (x, y, r) => {
      if (r < 1.2) return;
      c.fillStyle = BG; c.strokeStyle = INK; c.lineWidth = Math.max(1, r * .22);
      c.beginPath(); c.arc(X(x), Y(y), r, 0, TAU); c.fill(); c.stroke();
      c.fillStyle = INK; c.beginPath(); c.arc(X(x), Y(y), r * .42, 0, TAU); c.fill();
    };
    const r1 = R1 * k, sprite = sprites.find((s) => s.r >= r1) ?? sprites[2];
    for (const p3 of P3) {
      if (off(p3[0], p3[1], R2)) continue;
      links(p3[0], p3[1], P2, .34 * fade(R2 * k, 60, 200), 1);
      for (const p2 of P2) {
        const x = p3[0] + p2[0], y = p3[1] + p2[1];
        if (off(x, y, R1)) continue;
        if (r1 < 64) c.drawImage(sprite.s, X(x) - r1, Y(y) - r1, 2 * r1, 2 * r1);
        else {
          links(x, y, P1, .4 * fade(r1, 64, 150), 1.2);
          for (const p of P1) {
            const px = X(x + p[0]), py = Y(y + p[1]), r = .62 * k;
            if (px < -r || px > w + r || py < -r || py > h + r) continue;
            if (r < 7) { c.fillStyle = GLUON; c.beginPath(); c.arc(px, py, r * .84, 0, TAU); c.fill(); }
            else gluon(c, px, py, r, { width: Math.max(1, Math.min(6, r * .06)) });
          }
        }
        node(x, y, Math.min(20, r1 * .09));
      }
      node(p3[0], p3[1], Math.min(20, R2 * k * .055));
    }
    links(0, 0, P3, .45 * fade(R3 * k, 120, 320), 1);
    node(0, 0, Math.min(20, R3 * k * .05));
    // you
    const mx = X(CAM[0][0]), my = Y(CAM[0][1]), r = Math.max(7, .62 * k + 3);
    nucleon(c, mx, my, Math.max(3.2, .26 * k));
    if (z > .25) {
      c.strokeStyle = PION; c.lineWidth = 3; c.beginPath(); c.arc(mx, my, r, 0, TAU); c.stroke();
      c.font = '600 17px "Avenir Next", "Segoe UI", sans-serif'; c.textAlign = 'left'; c.lineJoin = 'round';
      c.lineWidth = 5; c.strokeStyle = BG; c.strokeText('you', mx + r + 6, my + 6);
      c.fillStyle = PION; c.fillText('you', mx + r + 6, my + 6);
    }
    return goal !== null;
  });
  function tell() {
    const n = 100 ** z;
    number.textContent = `${count(n < 1000 ? n : Math.round(n / 100) * 100)} ${n < 1.5 ? 'gluon' : 'gluons'}`;
    text.textContent = TEXT[Math.round(z)];
    next.textContent = z >= 3 ? 'Back to you' : 'One level up';
    slider.setAttribute('aria-valuetext', number.textContent);
  }
  slider.addEventListener('input', () => { z = +slider.value; goal = null; tell(); wake(); });
  next.addEventListener('click', () => {
    if (z >= 3) { z = 0; slider.value = 0; tell(); } else goal = Math.min(3, Math.floor((goal ?? z) + 1.001));
    wake();
  });
  tell();
}

// ------------------------------------------------------------------- fusion
export function fusion() {
  const PI = ['243f', '6a88', '85a3', '08d3', '1319', '8a2e', '0370', '7344'];
  const box = $('pions'), status = $('fusion-status');
  let items;
  const pion = (text) => Object.assign(document.createElement('span'), { className: 'pion', textContent: text });
  function reset() { items = PI.map(pion); draw(); status.textContent = 'Eight results. Tap a link between two of them.'; }
  function draw() {
    box.replaceChildren();
    items.forEach((p, i) => {
      if (i === items.length - 1) { box.append(p); return; }
      const b = Object.assign(document.createElement('button'), { type: 'button', className: 'joint' });
      b.setAttribute('aria-label', `Join ${p.textContent} and ${items[i + 1].textContent}`);
      b.addEventListener('click', () => join(i));
      const link = Object.assign(document.createElement('span'), { className: 'link' });
      link.append(p, b);
      box.append(link);
    });
  }
  function join(i) {
    const before = new Map(items.map((p) => [p, p.getBoundingClientRect()]));
    const made = pion(items[i].textContent + items[i + 1].textContent);
    before.set(made, before.get(items[i]));
    items.splice(i, 2, made);
    if (items.length === 1) { made.textContent = '3.' + made.textContent; made.classList.add('whole'); }
    draw();
    if (!still()) {
      for (const p of items) {
        const from = before.get(p), to = p.getBoundingClientRect();
        p.animate([{ transform: `translate(${from.left - to.left}px, ${from.top - to.top}px)` }, { transform: 'none' }], { duration: 380, easing: 'cubic-bezier(.2,.9,.3,1)' });
      }
      made.animate([{ filter: 'brightness(1.5)' }, { filter: 'none' }], { duration: 600 });
    }
    (box.querySelectorAll('.joint')[Math.min(i, items.length - 2)] ?? $('fuse-reset')).focus({ preventScroll: true });
    status.textContent = items.length > 1 ? `${items.length} results left.` : 'One answer: the first 32 digits of π, in base 16. Any other order would have ended here too.';
  }
  $('fuse-reset').addEventListener('click', reset);
  reset();
}
