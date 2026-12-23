import { PI, STYLES } from './harmony.js';
import { Music } from './music.js';
import { drawStaff } from './staff.js';
import { Network, deHex } from './network.js';

const $ = (i) => document.getElementById(i);
const config = await (await fetch('config.json')).json();
const number = new Intl.NumberFormat('en-US');
$('far').textContent = config.far;

// Latest state, readable by the end-to-end trials.
window.nuclear = {};

// ---------------- music ----------------

const audio = $('audio');
const music = new Music(audio);
const calm = matchMedia('(prefers-reduced-motion: reduce)');

let prepared; // the latest choice, ready or being prepared
let chosen;

function staff() {
  const p = music.position;
  drawStaff($('staff'), PI, calm.matches ? Math.floor(p) : p);
  const place = `Digit ${number.format(Math.floor(p) % PI.length)} of ${number.format(PI.length - 1)}`;
  if ($('place').textContent !== place) $('place').textContent = place;
}
function animate() {
  staff();
  if (!audio.paused) requestAnimationFrame(animate);
}

function launch() {
  $('sound').textContent = '';
  audio.play().catch((e) => {
    if (e.name !== 'AbortError') $('sound').textContent = 'Your browser blocked the sound: press play.';
  });
}
const buttons = STYLES.map((v, n) => {
  const b = document.createElement('button');
  b.textContent = v.name;
  // First piece still being prepared: the click waits for it, it is not lost.
  b.onclick = async () => { if (await (n === chosen ? prepared : (prepared = choose(n)))) launch(); };
  $('styles').append(b);
  return b;
});
async function choose(n, k) {
  // The choice shows right away, even if the old piece still plays for a moment.
  show(n);
  $('sound').textContent = 'Getting ready…';
  const ok = await music.choose(n, k).catch((e) => {
    console.error(e);
    if (chosen !== n) return false; // another choice is already under way
    show(music.style);
    if (!music.piece) chosen = null; // the same button lets you try again
    prepared = Promise.resolve(true);
    $('sound').textContent = 'The sounds are not loading: check your connection and try again.';
    return false;
  });
  if (ok) {
    $('sound').textContent = '';
    $('play').disabled = false;
    staff();
  }
  return ok;
}
function show(n) {
  chosen = n;
  buttons.forEach((b, j) => b.setAttribute('aria-pressed', j === n));
  $('style').textContent = STYLES[n].text;
}
$('play').onclick = () => (audio.paused ? launch() : audio.pause());
// The state comes from the player: keyboard keys and the lock screen count too.
audio.addEventListener('play', () => { playState(true); requestAnimationFrame(animate); });
audio.addEventListener('playing', () => { $('sound').textContent = "Can't hear anything? Check the volume and the audio output of your device."; });
audio.addEventListener('pause', () => { if (!audio.ended) playState(false); });
function playState(played) {
  $('play').classList.toggle('playing', played);
  $('play').setAttribute('aria-label', played ? 'Pause' : 'Play');
}
if (navigator.mediaSession) navigator.mediaSession.metadata = new MediaMetadata({ title: 'π set to music' });
// Each visit starts somewhere else in π, and the button jumps there again.
const atRandom = () => Math.floor(Math.random() * PI.length);
$('elsewhere').onclick = async () => { if (await (prepared = choose(chosen ?? 0, atRandom()))) launch(); };
prepared = choose(0, atRandom());

// ---------------- calculation ----------------

const cores = navigator.hardwareConcurrency || 2;
const half = Math.max(1, Math.floor(cores / 2));
for (const [n, t] of new Map([[1, 'one core'], [half, `half (${half} cores)`], [Math.max(1, cores - 1), `almost all (${cores - 1} cores)`]])) {
  const o = new Option(t, n);
  o.selected = n === half;
  $('channels').append(o);
}
const request = Number(new URLSearchParams(location.search).get('channels'));
if (request) $('channels').append(new Option(`${request}`, request, true, true));

const invitation = deHex(location.hash.slice(1));
const invitee = invitation.length >= 172;
if (!invitee) $('status').textContent = "The calculation is by invitation: open the full link you were sent. The music is for everyone.";

// Only a guest can invite: they pass on their own link, with the same expiry date.
$('share').hidden = $('ip').hidden = !invitee;
$('share').onclick = async () => {
  const url = `${location.origin}${location.pathname}${location.hash}`;
  try {
    if (navigator.share) await navigator.share({ title: 'π set to music', text: 'Come and compute π with us, to music.', url });
    else {
      await navigator.clipboard.writeText(url);
      $('share-status').textContent = 'Link copied. Anyone who receives it can take part and invite others too.';
    }
  } catch (e) {
    if (e.name !== 'AbortError') $('share-status').textContent = "The link could not be copied: copy the full address of this page instead.";
  }
};

const COLORS = ['#e3e6dc', '#8fb5a4', '#1f6b52', '#b3261e'];
let grid = new Uint8Array(config.grains);
function draw() {
  const cv = $('grid');
  const large = cv.clientWidth * devicePixelRatio;
  const side = Math.max(1, Math.floor(Math.sqrt((large * 200 * devicePixelRatio) / grid.length)));
  const perRow = Math.floor(large / side);
  cv.width = perRow * side;
  cv.height = Math.ceil(grid.length / perRow) * side;
  const x = cv.getContext('2d');
  const border = side > 4 ? devicePixelRatio : 0;
  grid.forEach((e, i) => {
    x.fillStyle = e & 4 ? '#ff7a59' : COLORS[e & 3];
    x.fillRect((i % perRow) * side, Math.floor(i / perRow) * side, side - border, side - border);
  });
}
$('percent').textContent = number.format(config.grains);
$('remaining').textContent = 'blocks in all; the ones already done appear when you take part';
draw();
addEventListener('resize', () => { staff(); draw(); });

function duration(s) {
  if (s < 90) return 'less than two minutes';
  if (s < 5400) return `about ${Math.round(s / 60)} minutes`;
  return s < 172800 ? `about ${Math.round(s / 3600)} hours` : `about ${Math.round(s / 86400)} days`;
}
const plural = (n, word) => `${number.format(n)} ${word}${n === 1 ? '' : 's'}`;

let node = null; // null: not started, or paused
let begin = null;

function followed(e) {
  Object.assign(window.nuclear, e);
  if (e.error) {
    $('status').textContent = /invit/.test(e.error) ? 'This invitation has expired or was withdrawn.' : `Stopped: ${e.error}`;
    $('join').disabled = true;
    if (/invit/.test(e.error)) $('share').hidden = true;
    return;
  }
  grid = e.grid;
  const completed = grid.filter((x) => (x & 3) === 1 || (x & 3) === 2).length;
  window.nuclear.completed = completed;
  draw();
  $('percent').textContent = `${(Math.floor((completed / grid.length) * 1000) / 10).toLocaleString('en-US')}%`;
  const count = `${number.format(completed)} of ${number.format(grid.length)} blocks`;
  $('remaining').textContent = count;
  if (e.finished) {
    $('join').hidden = true;
    $('status').textContent = 'Finished, thank you.';
    $('network').textContent = plural(e.participants, 'participant');
    $('done').hidden = false;
    $('result').textContent = e.digits.slice(0, config.expected.length);
    return;
  }
  if (!node) return;
  begin ??= { t: Date.now(), completed };
  const [dt, df] = [(Date.now() - begin.t) / 1000, completed - begin.completed];
  if (df >= 5 && dt > 20) $('remaining').textContent = `${count}, ${duration(((grid.length - completed) * dt) / df)} left`;
  $('network').textContent = `${plural(e.nodes, 'browser')} right now, ${plural(e.cores, 'core')} at work, ${plural(e.participants, 'participant')} since the start.${e.children ? ` You coordinate ${plural(e.children, 'browser')}.` : ''}`;
  $('status').textContent = e.wrong ? "A wrong result slipped in: everything is being checked again."
    : e.branch ? 'Your browser is computing. Pause it or close the page whenever you like: the work already done is kept.' : 'Looking for the other browsers…';
}

async function start() {
  $('channels').disabled = true;
  $('status').textContent = 'Starting…';
  begin = null;
  node = new Network({ invitation, channels: Number($('channels').value), config, followed });
  try {
    await node.start();
    node.follow();
    $('join').textContent = 'Pause the calculation';
    $('join').disabled = false;
  } catch (e) {
    console.error(e);
    followed({ error: e.message });
  }
}

async function suspend() {
  const n = node;
  node = null;
  await n.pause();
  $('network').textContent = '';
  $('status').textContent = 'Paused: nothing is running on your device any more, and the others carry on.';
  $('join').textContent = 'Resume the calculation';
  $('join').disabled = $('channels').disabled = false;
}

$('join').onclick = () => {
  $('join').disabled = true;
  return node ? suspend() : start();
};
// Disabled in the HTML: a click before the end of loading would be lost.
$('join').disabled = !invitee;