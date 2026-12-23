// Plays the known decimals of π (score: harmony.js, mixing: render.js). No link
// with the calculation: the page plays what is known while we search further.
//
// Each piece is rendered in advance as WAV and played by an <audio> element, like
// a podcast: the direct sound of Web Audio is cut by the silent mode of
// iPhones, while the tab shows that it is playing. Pause and resume are native.
import { recording, score } from './harmony.js';

export class Music {
  constructor(audio) {
    this.audio = audio;
    this.style = 0;
    this.request = 0;
    audio.addEventListener('ended', () => this.playNext());
    audio.addEventListener('timeupdate', () => {
      const m = this.piece;
      if (m && audio.duration - audio.currentTime < 20) this.next ??= this.render(this.style, m.k + m.nb);
    });
  }

  // Digit being played, with its fraction: used for the display.
  get position() {
    const m = this.piece;
    if (!m) return 0;
    const t = this.audio.currentTime;
    let i = m.times.findIndex((x) => x > t) - 1;
    if (i < 0) i = t > 0 ? m.nb - 1 : 0;
    return m.k + i + Math.min(.999, (t - m.times[i]) / (m.times[i + 1] - m.times[i]));
  }

  // Ready before the first click: Safari only allows sound within the gesture itself.
  // Without `k`, we stay where we are, or where a jump still being prepared was going.
  async choose(style, k = this.target ?? Math.floor(this.position)) {
    const d = ++this.request;
    this.target = k;
    this.next = null;
    const m = await this.render(style, k).catch((e) => {
      if (d === this.request && this.piece) this.target = null;
      throw e;
    });
    if (d !== this.request) return false;
    this.next = null; // prepared in the meantime for the old style
    this.style = style;
    this.target = null;
    this.load(m);
    return true;
  }

  // A rendering overtaken by another choice is skipped: repeated clicks do not wait.
  render(style, k) {
    const d = this.request;
    return render(style, k, () => d === this.request);
  }

  load(m) {
    if (this.piece) URL.revokeObjectURL(this.piece.url);
    this.piece = m;
    this.audio.src = m.url;
  }

  async playNext() {
    const [d, before] = [this.request, this.piece];
    const m = await (this.next ?? this.render(this.style, this.piece.k + this.piece.nb));
    if (d !== this.request || before !== this.piece) return;
    this.next = null;
    this.load(m);
    await this.audio.play();
  }
}

// Real instruments (VCSL, public domain; prepared by demo/sounds.py), loaded
// when a piece needs them: nobody downloads a style they do not listen to.
const decoder = new OfflineAudioContext(1, 1, 32000); // at the mixer's sample rate
async function download(name) {
  const r = await fetch(`sound-${name}.mp3`);
  if (!r.ok) throw new Error(`sound ${name}: ${r.status}`);
  const x = (await decoder.decodeAudioData(await r.arrayBuffer())).getChannelData(0);
  // The MP3 adds a silence at the start, which varies from one browser to another.
  return [name, x.slice(Math.max(0, x.findIndex((s) => Math.abs(s) > .02) - 32))];
}

let mixer;
const sent = new Set();
let queue = Promise.resolve(); // one rendering at a time
function render(style, k, useful) {
  const r = queue.then(async () => {
    if (!useful()) return null;
    const names = new Set(score(style, k).notes.map((n) => recording(n).name));
    const sounds = new Map(await Promise.all([...names].filter((n) => !sent.has(n)).map(download)));
    mixer ??= new Worker('render.js', { type: 'module' });
    const m = await new Promise((ok, ko) => {
      mixer.onmessage = ({ data }) => ok(data);
      mixer.onerror = ko;
      mixer.postMessage({ sounds, style, k });
    });
    for (const n of sounds.keys()) sent.add(n);
    return { k, nb: m.nb, times: m.times, url: URL.createObjectURL(new Blob([m.wav], { type: 'audio/wav' })) };
  });
  queue = r.catch(() => {});
  return r;
}