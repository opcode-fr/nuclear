// node --test demo/harmony.test.mjs
import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync } from 'node:fs';
import { PI, STYLES, tune, recording, score } from './web/harmony.js';
import { render } from './web/render.js';

test('a digit always gives its note, in the order of π', () => {
  assert.ok(PI.startsWith('31415926535897932384626433'));
  assert.ok(PI.length === 10001 && PI.endsWith('5256375678')); // published value
  STYLES.forEach((v, n) => {
    const { notes, times } = score(n, 40);
    const playedNotes = notes.filter((x) => !x.main).map((x) => x.m);
    const digits = [...PI.slice(40, 40 + times.length - 1)];
    assert.ok(times.every((t, i) => !i || t > times[i - 1]));
    if (v.compose) { // the octave is free, not the name of the note
      const melodyLine = times.slice(0, -1).map((t) => notes.find((x) => !x.main && x.t === t).m % 12);
      assert.deepEqual(melodyLine, digits.map((c) => v.scale[c % 7]));
      return;
    }
    assert.deepEqual(playedNotes, digits.map((c) => v.notes[+c]));
    assert.ok(v.phrase.every((m) => m.reduce((a, b) => a + b) === 8), 'bars of 8 eighth notes');
  });
});

test('the chords carry the melody, each phrase ends at rest', () => {
  STYLES.forEach((v, n) => {
    if (v.compose) return; // its chords are written in advance
    const { notes } = score(n, 0);
    const melody = notes.filter((x) => !x.main), main = notes.filter((x) => x.main === 1);
    let [correct, clash, all] = [0, 0, 0];
    const bar = 8 * v.eighth;
    for (const x of melody) {
      const d = Math.floor(x.t / bar + 1e-6) * bar;
      const pcs = new Set(main.filter((y) => y.t < d + bar - 1e-6 && y.t >= d - 1e-6).map((y) => y.m % 12));
      all += x.duration;
      if (pcs.has(x.m % 12)) correct += x.duration;
      else if ([...pcs].some((p) => [1, 11].includes((x.m - p + 12) % 12))) clash += x.duration;
    }
    console.log(`${v.name}: ${Math.round((100 * correct) / all)}% on the chord, ${Math.round((100 * clash) / all)}% a semitone away`);
    assert.ok(correct / all > .6 && clash / all < .2);
    assert.equal(tune(v, [], 8).at(-1), 0);
  });
});

test('Classical: a line that sings, a second voice on the chord, everywhere in π', () => {
  const n = STYLES.findIndex((v) => v.name === 'Classical');
  const chords = STYLES[n].parts.flatMap((p) => p.chords);
  for (let k = 0; k < PI.length; k += 97) {
    const { notes, times } = score(n, k);
    const melodyLine = times.slice(0, -1).map((t) => notes.find((x) => !x.main && x.t === t).m);
    const jumps = melodyLine.slice(1).map((m, i) => Math.abs(m - melodyLine[i]));
    assert.ok(jumps.reduce((a, b) => a + b) / jumps.length < 4.5 && Math.max(...jumps) <= 12, `k = ${k}`);
    for (const x of notes) {
      assert.ok(x.duration > 0 && x.force > 0 && x.t >= 0);
      const { speed } = recording(x);
      assert.ok(speed > .75 && speed < 1.35, `note ${x.m}`);
    }
    const begins = chords.map((_, i) => times[i * STYLES[n].phrase.length]);
    for (const x of notes.filter((y) => y.main && y.t < times.at(-2))) {
      const i = begins.findLastIndex((t) => t <= x.t + 1e-9);
      assert.ok(chords[i].includes(x.m % 12), `k = ${k}, note ${x.m}`);
    }
  }
});

test('the mixer puts each note at its time, without clipping', () => {
  // Trial sounds: a short burst, recognizable by its attack.
  const burst = Float32Array.from({ length: 3200 }, (_, i) => Math.sin(i * .2) * Math.exp(-i / 300));
  STYLES.forEach((v, n) => {
    const sounds = new Map(score(n, 0).notes.map((x) => [recording(x).name, burst]));
    for (const name of sounds.keys()) assert.ok(existsSync(new URL(`web/sound-${name}.mp3`, import.meta.url)), name);
    const begin = performance.now();
    const { wav, times } = render(n, 0, sounds);
    console.log(`${v.name}: rendered in ${Math.round(performance.now() - begin)} ms`);
    const x = new Int16Array(wav, 44);
    assert.equal(x.length / 2, Math.ceil((times.at(-1) + 3) * 32000));
    const force = (t) => { let s = 0; for (let i = Math.round(t * 32000) * 2; i < Math.round((t + .03) * 32000) * 2; i++) s += x[i] ** 2; return s; };
    for (const t of times.slice(1, -1)) assert.ok(force(t) > force(t - .05), `${v.name}, note at ${t} s`);
    assert.ok(x.every((s) => Math.abs(s) <= 29000));
    assert.deepEqual(Buffer.from(render(n, 0, sounds).wav), Buffer.from(wav), 'same sound at every rendering');
  });
});