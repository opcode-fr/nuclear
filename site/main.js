import { drawLetters } from './letters.js';
import { still } from './stage.js';
import { chamber } from './chamber.js';
import { graph } from './graph.js';
import { fission, machines, liar, cascade, fusion } from './scenes.js';
import { beAGluon } from './pi.js';

drawLetters(still());
for (const start of [chamber, graph, fission, machines, liar, cascade, fusion, beAGluon]) {
  try { start(); } catch (e) { console.error(e); } // one broken drawing must not take the others down
}
