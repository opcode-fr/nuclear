// The same graph, read as git or as Nuclear.
const INK = '#0f1519', PAPER = '#f3ecdc', NUCLEON = '#c9770a', GLUON = '#11806f', PION = '#c43f6b'; // darker, for paper
const LANES = [30, 96, 162], MID = 96, X0 = 60, X1 = 330, X2 = 585, X3 = 900;

const ring = (x, y, r) => {
  let d = '';
  for (let i = 0; i <= 168; i++) {
    const t = Math.PI * 2 * i / 168;
    d += `${i ? 'L' : 'M'}${(x + r * (.84 * Math.cos(t) + .2 * Math.cos(12 * t))).toFixed(1)} ${(y + r * (.84 * Math.sin(t) + .2 * Math.sin(12 * t))).toFixed(1)}`;
  }
  return `<path d="${d}" stroke="${GLUON}" stroke-width="3.5"/>`;
};
const nucleon = (x, y, r) => `<circle cx="${x}" cy="${y}" r="${r}" fill="${NUCLEON}"/><g fill="${PAPER}" fill-opacity=".75">${
  [-90, 30, 150].map((a) => `<circle cx="${x + .43 * r * Math.cos(a * Math.PI / 180)}" cy="${y + .43 * r * Math.sin(a * Math.PI / 180)}" r="${.27 * r}"/>`).join('')}</g>`;
const commit = (x, y, r, fill = PAPER) => `<circle cx="${x}" cy="${y}" r="${r}" fill="${fill}" stroke="${INK}" stroke-width="6"/>`;
const pion = (x, y, r) => `<circle cx="${x}" cy="${y}" r="${r}" fill="${PION}"/><circle cx="${x - .42 * r}" cy="${y}" r="${.25 * r}" fill="${PAPER}"/><circle cx="${x + .42 * r}" cy="${y}" r="${.25 * r}" fill="${PAPER}"/>`;
const lanes = (style) => LANES.map((y) => `<path d="M${X0} ${MID}C${X0 + 110} ${MID} ${X0 + 100} ${y} ${X1 - 60} ${y}H${X2 + 60}C${X3 - 130} ${y} ${X3 - 130} ${MID} ${X3} ${MID}" stroke="${INK}" ${style}/>`).join('');
const each = (f) => LANES.map(f).join('');

export function graph() {
  document.getElementById('graph').innerHTML = `
<g class="g">${lanes('stroke-width="6"')}${commit(X0, MID, 15)}
${each((y, i) => commit(X1 - 20 + i * 14, y, 12) + (i === 1 ? '' : commit(X1 + 90 - i * 12, y, 12)))}
${each((y) => `<path d="M${X2 - 14} ${y}l10 11l20-23" stroke="${PAPER}" stroke-width="22"/><path d="M${X2 - 14} ${y}l10 11l20-23" stroke="${INK}" stroke-width="6"/>`)}
${commit(X3, MID, 20, INK)}</g>
<g class="n">${lanes('stroke-width="5" stroke-dasharray="0 11"')}
${[[0, 0], [21, -12], [21, 12], [0, 24], [0, -24], [-21, 12], [-21, -12]].map(([x, y]) => nucleon(X0 + x, MID + y, 14)).join('')}
${each((y) => `<circle cx="${X1 - 20}" cy="${y}" r="29" fill="${PAPER}"/>` + ring(X1 - 20, y, 27) + nucleon(X1 - 20, y, 12) + pion(X1 + 90, y, 12))}
${each((y) => `<path d="M${X2 - 16} ${y}H${X2 + 16}" stroke="${PAPER}" stroke-width="30"/><path d="M${X2 - 13} ${y - 6}h26M${X2 - 13} ${y + 6}h26" stroke="${GLUON}" stroke-width="5"/>`)}
${pion(X3, MID, 34)}</g>`;
  const git = document.querySelector('.git'), buttons = git.querySelectorAll('[data-set]');
  for (const b of buttons) {
    b.addEventListener('click', () => {
      git.dataset.mode = b.dataset.set;
      for (const o of buttons) o.setAttribute('aria-pressed', o === b);
    });
  }
}
