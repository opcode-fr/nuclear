// A regular second: a worker's timers are not throttled when the tab goes to the background.
setInterval(() => postMessage(0), 1000);
