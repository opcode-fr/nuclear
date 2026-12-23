// From the decimals of π to a score, without I/O. A digit always gives the same
// note: nothing is faked. What is composed around it: the rhythm, in phrases of
// 8 bars, the accompaniment of each style, and the chords, chosen by dynamic programming (Viterbi, like
// harmonizations by hidden Markov model): those that best carry the
// melody while following one another by the tonal rules (rest, momentum, tension).
//
// The idea of the harmonic minor scale comes from "Song from Pi" (D. Macdonald,
// 2015); neither its chords nor its arrangement are reused.
export const PI = ((n) => {
  const u = 10n ** BigInt(n + 10);
  const at = (x) => { let t = u / x, s = t, k = 1n, g = -1n; while (t) { t /= x * x; k += 2n; s += g * (t / k); g = -g; } return s; };
  return String((16n * at(5n) - 4n * at(239n)) / 10n ** 10n);
})(10000);

const REST = 0, MOMENTUM = 1, TENSION = 2;
// Moving from one function to another; tension to momentum sounds backwards.
const NEXT = [[0, .6, .4], [.3, 0, .9], [1.2, -2, 0]];

// A style, bars of 8 eighth notes:
// - eighth: its duration, in seconds; swing: 1 = straight, more = the second eighth note drags
// - notes: MIDI pitches of the digits 0 to 9; phrase: their durations, bar by bar
// - chords: [bass, notes, function], one per bar, chosen by `tune`
// - melodyLine, main: instruments; muffled: treble cutoff of each, in Hz
// - bass: [eighth note, duration, degree of the chord, force]
// - plate: [eighth note, duration, force, gap between the notes]
// - drums: { sound: [[eighth note, force], …] }; pad, rain: backgrounds, as a volume
export const STYLES = [
  {
    name: 'Cassette', text: 'Soft piano, bass and drums, on an old tape.',
    eighth: .39, swing: 1.18, phrases: 4, melodyLine: 'piano', main: 'piano', muffled: [2600, 1500],
    notes: [62, 64, 67, 69, 72, 74, 76, 79, 81, 84],
    phrase: [[3, 1, 2, 2], [3, 3, 2], [2, 1, 1, 4], [3, 5], [3, 1, 2, 2], [3, 3, 2], [1, 1, 2, 4], [3, 5]],
    chords: [[45, [9, 0, 4, 7, 11], REST], [41, [5, 9, 0, 4, 7], MOMENTUM], [38, [2, 5, 9, 0, 4], MOMENTUM], [36, [0, 4, 7, 11, 2], REST], [40, [4, 7, 11, 2], TENSION], [43, [7, 11, 2, 5, 9], TENSION]],
    bass: [[0, 2.6, 0, .62], [3, 1, 0, .5], [5, 2.6, 2, .6]],
    plate: [[0, 4.6, .36, .05], [5, 2.8, .22, 0]],
    drums: { 'bass-drum': [[0, .95], [3, .7], [5, .7]], snare1: [[2, .5]], snare2: [[6, .55]], hihat2: [[0, .22], [3, .13], [6, .22]], hihat1: [[1, .13], [2, .22], [4, .22], [5, .13], [7, .13]] },
  },
  {
    name: 'Night', text: 'Electric piano, slow and round, for driving late at night.',
    eighth: .45, swing: 1.24, phrases: 4, melodyLine: 'electric', main: 'electric', muffled: [3200, 1700],
    notes: [57, 60, 62, 65, 67, 69, 72, 74, 77, 79],
    phrase: [[4, 1, 3], [3, 1, 4], [2, 2, 1, 3], [8], [4, 1, 3], [3, 1, 4], [1, 1, 2, 1, 3], [8]],
    chords: [[38, [2, 5, 9, 0, 4], REST], [46, [10, 2, 5, 9, 0], MOMENTUM], [43, [7, 10, 2, 5, 9], MOMENTUM], [41, [5, 9, 0, 7], REST], [45, [9, 0, 4, 7], TENSION], [36, [0, 4, 7, 10, 2], TENSION]],
    bass: [[0, 3.4, 0, .75], [5, 1, 0, .5], [6, 1.8, 2, .6]],
    plate: [[0, 7, .34, .09]],
    drums: { 'bass-drum': [[0, .9], [5, .75]], stick: [[2, .4], [6, .45]], shaker1: [[0, .1], [2, .1], [4, .1], [6, .1]], shaker2: [[1, .16], [3, .16], [5, .16], [7, .16]] },
  },
  {
    name: 'Jazz', text: 'Vibraphone, piano and walking bass, at the back of the club.',
    eighth: .31, swing: 1.32, phrases: 5, melodyLine: 'vibraphone', main: 'piano', muffled: [5000, 1900],
    notes: [65, 67, 69, 72, 74, 77, 79, 81, 84, 86],
    phrase: [[3, 1, 1, 3], [2, 1, 3, 2], [1, 1, 1, 3, 2], [3, 5], [3, 1, 1, 3], [2, 1, 3, 2], [1, 1, 1, 1, 1, 3], [3, 5]],
    chords: [[41, [5, 9, 0, 4, 7], REST], [38, [2, 5, 9, 0, 4], REST], [43, [7, 10, 2, 5, 9], MOMENTUM], [46, [10, 2, 5, 9, 0], MOMENTUM], [36, [0, 4, 7, 10, 2], TENSION], [45, [9, 0, 4, 7, 2], TENSION]],
    bass: [[0, 1.9, 0, .62], [2, 1.9, 1, .52], [4, 1.9, 2, .58], [6, 1.9, 3, .52]],
    plate: [[1, 1.2, .26, 0], [4, 2.4, .3, .03]],
    drums: { 'bass-drum': [[0, .5], [4, .35]], hihat2: [[0, .16], [4, .16]], hihat1: [[2, .26], [3, .14], [6, .26], [7, .14]], stick: [[6, .3]] },
  },
  {
    name: 'Rain', text: 'Piano alone behind the window, no drums.',
    eighth: .5, swing: 1, phrases: 3, melodyLine: 'piano', main: 'piano', muffled: [2200, 1300], pad: .11, rain: .05,
    notes: [60, 63, 65, 67, 70, 72, 75, 77, 79, 82],
    phrase: [[4, 4], [3, 1, 4], [2, 2, 4], [8], [4, 4], [3, 1, 4], [2, 1, 1, 4], [8]],
    chords: [[36, [0, 3, 7, 10, 2], REST], [44, [8, 0, 3, 7, 10], MOMENTUM], [41, [5, 8, 0, 3, 7], MOMENTUM], [39, [3, 7, 10, 2, 5], REST], [43, [7, 10, 2, 5], TENSION], [46, [10, 2, 5, 8, 0], TENSION]],
    bass: [[0, 7.6, 0, .5]],
    plate: [[1, 6.6, .25, 1]],
    drums: {},
  },
  {
    name: 'Kalimba', text: 'Kalimba and electric piano, livelier, in the sun.',
    eighth: .335, swing: 1.12, phrases: 5, melodyLine: 'kalimba', main: 'electric', muffled: [6000, 1500],
    notes: [62, 64, 67, 69, 71, 74, 76, 79, 81, 83],
    phrase: [[2, 1, 2, 3], [1, 1, 2, 2, 2], [2, 1, 2, 3], [3, 5], [2, 1, 2, 3], [1, 1, 2, 2, 2], [1, 2, 1, 2, 2], [3, 5]],
    chords: [[43, [7, 11, 2, 6, 9], REST], [40, [4, 7, 11, 2], REST], [36, [0, 4, 7, 11, 2], MOMENTUM], [45, [9, 0, 4, 7, 11], MOMENTUM], [38, [2, 6, 9, 0, 4], TENSION], [47, [11, 2, 6, 9], TENSION]],
    bass: [[0, 1.4, 0, .7], [3, 1.8, 2, .55], [6, 1.6, 0, .6]],
    plate: [[0, 2.6, .24, .04], [3, 4.4, .26, .04]],
    drums: { 'bass-drum': [[0, .8], [3, .6], [6, .5]], snare1: [[4, .4]], shaker1: [[0, .14], [2, .14], [4, .14], [6, .14]], shaker2: [[1, .1], [3, .1], [5, .1], [7, .1]] },
  },
  {
    name: 'Classical', text: 'Solo piano, in two voices: π on top, a chord ringing below.',
    compose: classical, eighth: .36, muffled: [5200, 3400], echo: [3.5, .34], band: false,
    scale: [9, 11, 0, 2, 4, 5, 7], // A minor; a digit reads its note in it modulo 7
    phrase: [4, 2, 4, 2, 2, 2, 2, 6], // four bars in triple time
    // One chord per phrase. stream: the second voice picks out the chord; octaves: doubled melody.
    parts: [
      { chords: [[9, 0, 4], [9, 0, 4]], force: .62 },
      { chords: [[5, 9, 0], [0, 4, 7], [2, 5, 9], [9, 0, 4]], force: .72, stream: true },
      { chords: [[5, 9, 0], [4, 7, 11]], force: .86, stream: true, octaves: true },
      { chords: [[9, 0, 4], [9, 0, 4]], force: .56 },
    ],
  },
];

// The recorded notes of each instrument (sound-<instrument><note>.mp3); the
// others are played by speeding up or slowing down the nearest one.
const RECORDED = {
  piano: Array.from({ length: 13 }, (_, i) => 37 + 4 * i),
  electric: [48, 56, 64, 72, 80],
  vibraphone: [67, 74, 81, 88],
  kalimba: [61, 66, 71, 75, 81],
  glass: [75],
};
export function recording({ instrument, m, sound }) {
  if (sound) return { name: sound, speed: 1 };
  const source = RECORDED[instrument].reduce((a, b) => (Math.abs(b - m) < Math.abs(a - m) ? b : a));
  return { name: instrument + source, speed: 2 ** ((m - source) / 12) };
}

const BAR = 8; // in eighth notes

// The melody of a phrase: { t, duration } in eighth notes, and the note of each digit.
function melody(v, k) {
  const l = [];
  let t = 0;
  for (const bar of v.phrase) for (const duration of bar) l.push({ t: (t += duration) - duration, duration, m: v.notes[+PI[(k + l.length) % PI.length]] });
  return l;
}

// How well a chord carries the notes of its bar (weight: duration and strong beat).
function fit([, notes], playing, begin) {
  let s = 0;
  for (const { t, duration, m } of playing) {
    const common = Math.min(t + duration, begin + BAR) - Math.max(t, begin);
    if (common <= 0) continue;
    const weight = common * (t === begin ? 1.5 : 1);
    if (notes.includes(m % 12)) s += weight;
    // A semitone away from a note of the chord, it clashes; otherwise it is a color.
    else s -= weight * (notes.some((n) => [1, 11].includes((m - n + 12) % 12)) ? 2 : .5);
  }
  return s;
}

export function tune(v, playing, nb) {
  let states = v.chords.map(() => ({ s: 0, rest: [] }));
  for (let i = 0; i < nb; i++) {
    states = v.chords.map((a, j) => {
      let s = fit(a, playing, i * BAR);
      // Punctuation: tension in the middle and before the end, back to the first chord at the end.
      if (i === nb / 2 - 1 || i === nb - 2) s += a[2] === TENSION ? 3 : 0;
      if (i === 0) s += j === 0 ? 2 : 0;
      if (i === nb - 1) s += j === 0 ? 8 : 0;
      let best = null;
      states.forEach((e, p) => {
        const same = p === j ? -1.5 : NEXT[v.chords[p][2]][a[2]] + ((a[0] - v.chords[p][0] + 24) % 12 === 5 ? .5 : 0);
        const total = e.s + s + (i ? same : 0);
        if (!best || total > best.s) best = { s: total, rest: [...e.rest, j] };
      });
      return best;
    });
  }
  return states.reduce((a, b) => (b.s > a.s ? b : a)).rest;
}

// Note of the chord nearest to `near`: the hand moves as little as possible.
const nearest = (pc, near) => pc + 12 * Math.round((near - pc) / 12);

// The accompaniment of a bar. `end`: the last one of the piece, which settles.
function accompany(v, notes, t, [bass, pcs], end) {
  const played = (instrument, m, q, duration, force) => notes.push({ t: t + q, duration, m, force, main: 1, instrument });
  for (const [q, duration, degree, force] of end ? [[0, 8, 0, v.bass[0][3]]] : v.bass) played('piano', bass + ((pcs[degree % pcs.length] - pcs[0] + 12) % 12), q, duration, force);
  // Close voicing around middle C, without the root note, already in the bass.
  const votes = pcs.slice(1).map((pc) => nearest(pc, 57)).sort((a, b) => a - b);
  for (const [q, duration, force, gap] of end ? [[0, 8, v.plate[0][2], v.plate[0][3]]] : v.plate) votes.forEach((m, i) => played(v.main, m, q + i * gap, duration - i * gap, force));
  if (v.pad) for (const m of votes.slice(-3)) played('glass', m + 12, 0, BAR, v.pad);
  for (const [sound, hits] of Object.entries(v.drums)) for (const [q, force] of hits) if (!end || q === 0) notes.push({ t: t + q, duration: 1, sound, force, main: 2 });
}

// Eighth notes to seconds, swing included.
function seconds({ swing, eighth }, t) {
  const [times, rest] = [Math.floor(t / 2), t % 2];
  return (times * 2 + (rest < 1 ? rest * swing : swing + (rest - 1) * (2 - swing))) * eighth;
}

// Score of a piece from digit `k`: the time of each digit, in
// seconds, and the notes { t, duration, force, main, instrument and m, or sound }.
// main: 0 the melody, 1 the accompaniment, 2 the drums.
export function score(style, k) {
  const v = STYLES[style];
  if (v.compose) return v.compose(v, k);
  const eighths = v.phrase.length * BAR;
  const [notes, times] = [[], []];
  for (let p = 0; p < v.phrases; p++) {
    const [begin, playing] = [p * eighths, melody(v, k + times.length)];
    for (const { t, duration, m } of playing) {
      times.push(seconds(v, begin + t));
      const momentum = Math.sin((Math.PI * t) / eighths); // the phrase rises then falls
      notes.push({ t: begin + t, duration, m, force: .62 + .2 * momentum + (t % 8 === 0 ? .12 : t % 4 === 0 ? .06 : 0), main: 0, instrument: v.melodyLine });
    }
    tune(v, playing, v.phrase.length).forEach((j, i, rest) => accompany(v, notes, begin + i * BAR, v.chords[j], p === v.phrases - 1 && i === rest.length - 1));
  }
  for (const n of notes) [n.t, n.duration] = [seconds(v, n.t), n.duration * v.eighth];
  times.push(v.phrases * eighths * v.eighth);
  return { notes, times };
}


// ---------------- the Classical style ----------------

// A digit keeps its note name; its octave is chosen so that the line sings:
// small intervals, without treading water, around a pitch `centre(i)` that can move.
function place(names, centre, [low, high]) {
  let states = [{ cost: 0, line: [] }];
  names.forEach((name, i) => {
    const next = [];
    for (let m = low; m <= high; m++) {
      if (m % 12 !== name) continue;
      let best = null;
      for (const { cost, line } of states) {
        const jump = Math.abs(m - (line.at(-1) ?? m));
        const total = cost + jump + (jump > 7 ? jump : 0) + (jump || !i ? 0 : 1) + .35 * Math.abs(m - centre(i));
        if (!best || total < best.cost) best = { cost: total, line: [...line, m] };
      }
      next.push(best);
    }
    states = next;
  });
  return states.reduce((a, b) => (b.cost < a.cost ? b : a)).line;
}

// Two voices on the piano: the melody follows π, the second one only plays the three notes of
// the chord, just below (Arvo Pärt's tintinnabuli rule; no work is reused).
function classical(v, k) {
  const span = v.phrase.reduce((a, b) => a + b);
  const total = v.phrase.length * v.parts.reduce((s, p) => s + p.chords.length, 0);
  const ms = place(Array.from({ length: total }, (_, i) => v.scale[+PI[(k + i) % PI.length] % 7]), (i) => 70 + 6 * Math.sin((Math.PI * i) / total), [64, 81]);
  const [notes, times] = [[], []];
  let begin = 0;
  const played = (m, t, duration, force, main = 1) => notes.push({ t: begin + t, duration, m, force, main, instrument: 'piano' });
  for (const { chords, force, stream, octaves } of v.parts) for (const chord of chords) {
    const deep = nearest(chord[0], 38);
    played(deep, 0, 13, .62 * force);
    played(deep + 12, .06, 13, .3 * force);
    played(nearest(chord[2], 45), 12, 12, .42 * force);
    let t = 0;
    for (const duration of v.phrase) {
      const m = ms[times.length];
      const momentum = force * (.82 + .2 * Math.sin((Math.PI * t) / span) + (t % 6 === 0 ? .08 : 0));
      played(m, t, duration + 2.5, momentum, 0);
      if (octaves && m <= 77) played(m + 12, t + .04, duration + 2, momentum * .42, 0);
      // The notes of the chord below the melody, from the nearest to the lowest, without a semitone.
      const votes = Array.from({ length: 24 }, (_, i) => m - 2 - i).filter((x) => chord.includes(x % 12));
      if (stream) for (let q = 0; q < duration; q++) played(votes[[0, 2, 1, 3, 2, 1][(t + q) % 6]], t + q, 3.5, (q ? .3 : .38) * force);
      else played(votes[times.length % 2], t, duration + 2.5, .46 * force);
      times.push(begin + t);
      t += duration;
    }
    begin += span;
  }
  // As a pianist lifts the pedal: the second voice dies away when the melody comes to clash with it.
  const melodyLine = notes.filter((n) => !n.main);
  for (const n of notes) if (n.main && n.duration < 12) {
    const bump = melodyLine.find((c) => c.t > n.t + .5 && c.t < n.t + n.duration && [1, 11].includes((c.m - n.m + 120) % 12));
    if (bump) n.duration = bump.t - n.t;
  }
  [33, 45, 52, 57, 60, 64, 69].forEach((m, i) => played(m, i * .35, 14, .34)); // the home chord, alone, to finish
  times.push(begin + 8);

  // The tempo breathes: it slows down at the edges of the phrases, and more so at the end.
  const STEP = 1 / 20;
  const cumulative = [0];
  for (let i = 0; i < (begin + 40) / STEP; i++) {
    const border = 2 * (((i * STEP) % span) / span) - 1;
    const end = Math.max(0, (Math.min(i * STEP, begin) - begin + 10) / 10);
    cumulative.push(cumulative.at(-1) + STEP * v.eighth * (1 + .16 * border ** 4 + .4 * end));
  }
  const inSeconds = (t) => {
    const e = Math.floor(t / STEP);
    return cumulative[e] + (cumulative[e + 1] - cumulative[e]) * (t / STEP - e);
  };
  for (const n of notes) [n.t, n.duration] = [inSeconds(n.t), inSeconds(n.t + n.duration) - inSeconds(n.t)];
  return { notes, times: times.map(inSeconds) };
}
