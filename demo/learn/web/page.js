import { deHex } from './network.js';
import { Training } from './training.js';

const $ = (i) => document.getElementById(i);
const config = await (await fetch('config.json')).json();
const number = new Intl.NumberFormat('en-US');

// Latest state, readable by the end-to-end trials.
window.nuclear = {};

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
if (!invitee) $('status').textContent = 'The training is by invitation: open the full link you were sent.';

// Only a guest can invite: they pass on their own link, with the same expiry date.
$('share').hidden = $('ip').hidden = !invitee;
$('share').onclick = async () => {
  const url = `${location.origin}${location.pathname}${location.hash}`;
  try {
    if (navigator.share) await navigator.share({ title: 'Training a model together', text: 'Come and train a small model with us.', url });
    else {
      await navigator.clipboard.writeText(url);
      $('share-status').textContent = 'Link copied. Anyone who receives it can take part and invite others too.';
    }
  } catch (e) {
    if (e.name !== 'AbortError') $('share-status').textContent = 'The link could not be copied: copy the full address of this page instead.';
  }
};

const COLORS = ['#e3e6dc', '#8fb5a4', '#1f6b52', '#b3261e'];
let grid = new Uint8Array(config.grains);
function draw() {
  const cv = $('grid');
  const large = cv.clientWidth * devicePixelRatio;
  const side = Math.max(1, Math.floor(Math.min(large / 8, Math.sqrt((large * 60 * devicePixelRatio) / grid.length))));
  const perRow = Math.max(1, Math.floor(large / side));
  cv.width = perRow * side;
  cv.height = Math.ceil(grid.length / perRow) * side;
  const x = cv.getContext('2d');
  const border = side > 4 ? devicePixelRatio : 0;
  grid.forEach((e, i) => {
    x.fillStyle = e & 4 ? '#ff7a59' : COLORS[e & 3];
    x.fillRect((i % perRow) * side, Math.floor(i / perRow) * side, side - border, side - border);
  });
}
$('generation').textContent = `${number.format(config.generations)} generations`;
$('remaining').textContent = 'to go; the ones already done appear when you take part';
draw();
addEventListener('resize', draw);

const plural = (n, word) => `${number.format(n)} ${word}${n === 1 ? '' : 's'}`;
let node = null; // null: not started, or paused

function followed(e) {
  Object.assign(window.nuclear, e);
  if (e.error) {
    $('status').textContent = /invit/.test(e.error) ? 'This invitation has expired or was withdrawn.' : `Stopped: ${e.error}`;
    $('join').disabled = true;
    if (/invit/.test(e.error)) $('share').hidden = true;
    return;
  }
  grid = e.grid;
  draw();
  $('generation').textContent = `Generation ${number.format(Math.min(e.g + 1, e.generations))}`;
  $('remaining').textContent = `of ${number.format(e.generations)}`;
  if (e.bits !== undefined) {
    $('bits').textContent = `${e.bits.toLocaleString('en-US', { maximumFractionDigits: 2, minimumFractionDigits: 2 })} bits per letter on pages it never read (4.3 for a model that only knows letter frequencies).`;
    $('sample').textContent = 'le capitaine ' + e.sample;
  }
  if (e.finished) {
    $('join').hidden = true;
    $('status').textContent = 'Finished, thank you.';
    $('network').textContent = plural(e.participants, 'participant');
    return;
  }
  if (!node) return;
  $('network').textContent = `${plural(e.nodes, 'browser')} right now, ${plural(e.cores, 'core')} at work. You computed ${plural(e.computed, 'block')}.${e.children ? ` You coordinate ${plural(e.children, 'browser')}.` : ''}`;
  $('status').textContent = e.branch ? 'Your browser is training. Pause it or close the page whenever you like: the work already done is kept.' : 'Looking for the other browsers…';
}

async function start() {
  $('channels').disabled = true;
  $('status').textContent = 'Starting…';
  node = new Training({ invitation, channels: Number($('channels').value), config, followed });
  try {
    await node.start();
    node.follow();
    $('join').textContent = 'Pause the training';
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
  $('join').textContent = 'Resume the training';
  $('join').disabled = $('channels').disabled = false;
}

$('join').onclick = () => {
  $('join').disabled = true;
  return node ? suspend() : start();
};
// Disabled in the HTML: a click before the end of loading would be lost.
$('join').disabled = !invitee;
