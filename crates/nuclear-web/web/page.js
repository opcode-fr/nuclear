// Page of the browser gluon: reads the `nuclear:` link (URL fragment or
// field), waits for the user's consent (opt-in, design § 6.3), then
// hands everything over to the network worker. The page does nothing else: its
// timers are throttled in the background, those of the workers are not (spike 1).
const $ = (id) => document.getElementById(id);
const params = new URLSearchParams(location.search);

$('link').value = decodeURIComponent(location.hash.slice(1));
$('channels').value = params.get('channels') || Math.max(1, (navigator.hardwareConcurrency || 2) - 1);

// Last state, readable by the end-to-end tests.
window.nuclear = { state: 'waiting' };

$('compute').onclick = () => {
  $('compute').disabled = true;
  const w = new Worker(new URL('./gluon.js', import.meta.url), { type: 'module' });
  w.onmessage = (e) => {
    Object.assign(window.nuclear, e.data);
    $('status').textContent = JSON.stringify(window.nuclear, null, 1);
  };
  w.onerror = (e) => {
    Object.assign(window.nuclear, { state: 'error', detail: e.message });
    $('status').textContent = JSON.stringify(window.nuclear, null, 1);
  };
  w.postMessage({ link: $('link').value, channels: Number($('channels').value), key: params.get('key') });
};
