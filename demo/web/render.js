// The mixer, in a worker: a score and sounds become a stereo WAV.
// Handmade rather than with Web Audio (OfflineAudioContext): far less computation,
// and exactly the same sound everywhere.
import { STYLES, recording, score } from './harmony.js';

const HZ = 32000;
const END_S = 3; // the last note rings out
const SIDES = { hihat1: .25, hihat2: .25, shaker1: -.3, shaker2: -.3, stick: .1 };

// Fixed pseudo-random sequence: same sound at every visit.
function chance() {
  let g = 1;
  return () => (g = (g * 48271) % 2147483647) / 1073741823.5 - 1;
}

// Second-order low-pass (Audio EQ Cookbook, R. Bristow-Johnson).
function muffle(x, f) {
  const w = (2 * Math.PI * f) / HZ;
  const [c, al] = [Math.cos(w), Math.sin(w) / Math.SQRT2];
  const [b, a1, a2] = [(1 - c) / 2 / (1 + al), (-2 * c) / (1 + al), (1 - al) / (1 + al)];
  let [x1, x2, y1, y2] = [0, 0, 0, 0];
  for (let i = 0; i < x.length; i++) {
    const y = b * (x[i] + 2 * x1 + x2) - a1 * y1 - a2 * y2;
    x2 = x1; x1 = x[i]; y2 = y1; y1 = y;
    x[i] = y;
  }
  return x;
}

// Sines and cosines of a transform of size n, computed once.
function tables(n) {
  const [cos, sin] = [new Float64Array(n / 2), new Float64Array(n / 2)];
  for (let i = 0; i < n / 2; i++) { cos[i] = Math.cos((2 * Math.PI * i) / n); sin[i] = -Math.sin((2 * Math.PI * i) / n); }
  return { cos, sin };
}

// Fast Fourier transform, in place. The inverse is obtained by swapping re and im.
function fft(re, im, { cos, sin }) {
  const n = re.length;
  for (let i = 1, j = 0; i < n; i++) {
    let b = n >> 1;
    for (; j & b; b >>= 1) j ^= b;
    j ^= b;
    if (i < j) { let t = re[i]; re[i] = re[j]; re[j] = t; t = im[i]; im[i] = im[j]; im[j] = t; }
  }
  for (let l = 2; l <= n; l *= 2) {
    const [m, step] = [l / 2, n / l];
    for (let i = 0; i < n; i += l) for (let j = 0; j < m; j++) {
      // No array assignment here: Safari does not optimize it, six times slower.
      const p = i + j, q = p + m, c = cos[j * step], s = sin[j * step];
      const u = re[q] * c - im[q] * s, v = re[q] * s + im[q] * c;
      re[q] = re[p] - u; im[q] = im[p] - v;
      re[p] += u; im[p] += v;
    }
  }
}

// The hall: a noise that dies away, different on the left and right, convolved by blocks
// at half the sample rate. Left and right are the real and imaginary parts.
function hall(tx, g, d, duration, level, random) {
  const [n, block] = [131072, 65536];
  const nb = Math.min(block, duration * (HZ / 2));
  const [hr, hi, re, im] = [0, 0, 0, 0].map(() => new Float64Array(n));
  let energy = 0;
  for (const h of [hr, hi]) for (let i = 0, l = 0; i < nb; i++) {
    l += .4 * (random() - l);
    energy += (h[i] = l * Math.exp((-6.5 * i) / nb)) ** 2;
  }
  const t = tables(n);
  fft(hr, hi, t);
  const k = level / Math.sqrt(energy / 2) / n;
  for (let begin = 0; begin < tx.length; begin += block) {
    re.fill(0); im.fill(0);
    re.set(tx.subarray(begin, begin + block));
    fft(re, im, t);
    for (let i = 0; i < n; i++) {
      const u = re[i] * hr[i] - im[i] * hi[i];
      im[i] = re[i] * hi[i] + im[i] * hr[i];
      re[i] = u;
    }
    fft(im, re, t);
    for (let i = 0, p = begin * 2; i < n - 1 && p + 1 < g.length; i++, p += 2) {
      g[p] += k * re[i]; g[p + 1] += (k * (re[i] + re[i + 1])) / 2;
      d[p] += k * im[i]; d[p + 1] += (k * (im[i] + im[i + 1])) / 2;
    }
  }
}

export function render(style, k, sounds) {
  // echo: duration of the hall in seconds, and its volume; band: the wear of the cassette.
  const { muffled, rain, echo = rain ? [4, .4] : [2, .22], band = true } = STYLES[style];
  const { notes, times } = score(style, k);
  const random = chance();
  const total = Math.ceil((times.at(-1) + END_S) * HZ);
  const [g, d, tx] = [new Float32Array(total), new Float32Array(total), new Float32Array(Math.ceil(total / 2) + 1)];
  const muffledSounds = new Map();
  const sound = (name, f) => {
    if (!f) return sounds.get(name);
    const key = name + f;
    if (!muffledSounds.has(key)) muffledSounds.set(key, muffle(sounds.get(name).slice(), f));
    return muffledSounds.get(key);
  };
  const kicks = notes.filter((n) => n.sound === 'bass-drum').map((n) => n.t * HZ);
  let kick = 0;

  for (const n of notes.sort((a, b) => a.t - b.t)) {
    // A human does not play to the nearest thousandth.
    const begin = Math.max(0, Math.round((n.t + (n.sound ? .003 : .008) * random()) * HZ));
    let force = n.force * (1 + .08 * random());
    const glass = n.instrument === 'glass';
    const { name, speed } = recording(n);
    const x = sound(name, n.sound || glass ? 0 : muffled[n.main]);
    const [rise, release] = n.sound ? [1, 1] : glass ? [1.3 * HZ, 2 * HZ] : [.002 * HZ, (n.main ? .25 : .5) * HZ];
    const held = n.sound ? x.length : Math.max(rise, n.duration * HZ);
    // Low notes on the left, as on the keyboard; same power everywhere.
    const side = n.sound ? (SIDES[n.sound] ?? 0) : Math.max(-.5, Math.min(.5, (n.m - 62) / 45));
    const [vg, vd] = [Math.cos(((side + 1) * Math.PI) / 4) * force, Math.sin(((side + 1) * Math.PI) / 4) * force];
    const reverb = (n.sound ? .12 : n.main ? .5 : .8) * force * .5;
    const end = Math.min(total - begin, Math.floor((x.length - 2) / speed), Math.floor(held + release));
    while (kick + 1 < kicks.length && kicks[kick + 1] <= begin) kick++;
    let c = kick;
    for (let i = 0; i < end; i++) {
      const p = i * speed, e = p | 0;
      let s = x[e] + (x[e + 1] - x[e]) * (p - e);
      if (i < rise) s *= i / rise;
      if (i > held) s *= 1 - (i - held) / release;
      if (!n.sound) { // the piano fades a little under the bass drum
        while (kicks[c + 1] <= begin + i) c++;
        const dt = begin + i - kicks[c];
        if (dt >= 0 && dt < 9600) s *= 1 - .28 * (1 - dt / 9600) ** 2;
      }
      g[begin + i] += s * vg;
      d[begin + i] += s * vd;
      tx[(begin + i) >> 1] += s * reverb;
    }
  }
  hall(tx, g, d, ...echo, random);
  if (rain) rainDown(g, d, rain, random);
  if (band) cassette(g, d, random);
  return { wav: wav(g, d), nb: times.length - 1, times };
}

// The rain is not recorded: a soft noise that undulates, and drops on the window.
function rainDown(g, d, volume, random) {
  for (const x of [g, d]) {
    let [l, low, drop, phase, step] = [0, 0, 0, 0, 0];
    for (let i = 0; i < x.length; i++) {
      l += .35 * (random() - l);
      low += .02 * (l - low);
      if (random() > .9996) { drop = .5 + .5 * random(); phase = 0; step = .25 + .12 * random(); }
      drop *= .992;
      x[i] += volume * ((l - low) * (.8 + .2 * Math.sin((i / HZ) * .7)) + .35 * drop * Math.sin((phase += step)));
    }
  }
}

// An old tape: it saturates gently, its speed wavers, it hisses and crackles.
function cassette(g, d, random) {
  for (const x of [g, d]) {
    for (let i = 0; i < x.length; i++) x[i] = Math.tanh(1.6 * x[i]);
    // From the end to the start: we only read back samples not touched yet.
    for (let i = x.length - 1; i >= 0; i--) {
      const t = i / HZ;
      const p = i - HZ * (.002 + .0011 * (1 + Math.sin(2.83 * t)) + .00006 * Math.sin(33.3 * t));
      const e = Math.floor(p);
      x[i] = e < 0 ? 0 : x[e] + (x[e + 1] - x[e]) * (p - e);
    }
    muffle(x, 6500);
  }
  let [l, crackle] = [0, 0];
  for (let i = 0; i < g.length; i++) {
    l += .2 * (random() - l);
    if (random() > .9994) crackle = .06 * random() ** 3;
    const s = l * .008 + crackle * random();
    crackle *= .85;
    g[i] += s;
    d[i] += s;
  }
}

function wav(...channels) {
  const [nb, n] = [channels[0].length, channels.length];
  let [max, energy] = [.01, 0];
  for (const x of channels) for (let i = 0; i < nb; i++) { max = Math.max(max, Math.abs(x[i])); energy += x[i] * x[i]; }
  // Same average volume from one style to another, without ever clipping.
  const volume = Math.min(29000 / max, 3300 / Math.sqrt(energy / (nb * n)));
  const o = new DataView(new ArrayBuffer(44 + nb * n * 2));
  const word = (i, t) => [...t].forEach((c, j) => o.setUint8(i + j, c.charCodeAt(0)));
  word(0, 'RIFF'); o.setUint32(4, 36 + nb * n * 2, true); word(8, 'WAVEfmt ');
  o.setUint32(16, 16, true); o.setUint16(20, 1, true); o.setUint16(22, n, true);
  o.setUint32(24, HZ, true); o.setUint32(28, HZ * n * 2, true); o.setUint16(32, n * 2, true); o.setUint16(34, 16, true);
  word(36, 'data'); o.setUint32(40, nb * n * 2, true);
  const x = new Int16Array(o.buffer, 44);
  for (let i = 0; i < nb; i++) {
    const v = volume * Math.min(1, (nb - i) / (END_S * HZ));
    for (let c = 0; c < n; c++) x[i * n + c] = channels[c][i] * v;
  }
  return o.buffer;
}

if (typeof WorkerGlobalScope !== 'undefined') {
  const sounds = new Map(); // kept from one piece to the next
  onmessage = ({ data }) => {
    for (const [name, x] of data.sounds) sounds.set(name, x);
    const r = render(data.style, data.k, sounds);
    postMessage(r, [r.wav]);
  };
}