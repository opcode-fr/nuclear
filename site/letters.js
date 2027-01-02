// The stroke lettering of the README banner, extended to the letters this page needs.
// Each one: path on an 84-unit capital, width. The real text stays for screen readers.
const L = {
  A: ['M0 84L31 0L62 84M12 56H50', 62], B: ['M28 38H0V0H28a19 19 0 0 1 0 38H32a23 23 0 0 1 0 46H0V38', 55],
  C: ['M60 16A36 42 0 1 0 60 68', 60], D: ['M0 0V84H22a42 42 0 0 0 0-84Z', 64], E: ['M48 0H0V84H48M0 42H40', 48],
  F: ['M48 0H0V84M0 42H40', 46], G: ['M62 16A36 42 0 1 0 63 66V46H40', 63], H: ['M0 0V84M56 0V84M0 42H56', 56],
  I: ['M0 0V84', 0], K: ['M0 0V84M52 0L0 50M18 33L54 84', 54], L: ['M0 0V84H46', 46],
  M: ['M0 84V0L34 52L68 0V84', 68], N: ['M0 84V0L56 84V0', 56], O: ['M34 0a34 42 0 1 0 .01 0Z', 68],
  P: ['M0 84V0H30a25 25 0 0 1 0 50H0', 55], Q: ['M34 0a34 42 0 1 0 .01 0ZM42 60L66 88', 68], R: ['M0 84V0H30a24 24 0 0 1 0 48H0M30 48L54 84', 54],
  S: ['M50 14C45 5 37 0 27 0C12 0 3 8 3 20C3 48 53 35 53 63C53 76 42 84 27 84C14 84 5 79 0 69', 53],
  T: ['M0 0H60M30 0V84', 60], U: ['M0 0V55a28 29 0 0 0 56 0V0', 56], V: ['M0 0L31 84L62 0', 62],
  W: ['M0 0L23 84L46 14L69 84L92 0', 92], Y: ['M0 0L30 42L60 0M30 42V84', 60], '.': ['M0 84h.01', 0],
};
const TIGHT = /TA|AT|PA|AY|DA|YC|RT|LT/; // pairs that would leave a hole
const NS = 'http://www.w3.org/2000/svg';

function word(text) {
  const svg = document.createElementNS(NS, 'svg');
  const letters = [...text.toUpperCase()], back = [], front = [];
  let x = 0;
  letters.forEach((ch, i) => {
    const [d, w] = L[ch];
    for (const layer of [back, front]) { // back: a halo in the colour of the page, as on the banner
      const p = document.createElementNS(NS, 'path');
      p.setAttribute('d', d);
      p.setAttribute('transform', `translate(${x} 0)`);
      layer.push(p);
    }
    back[i].setAttribute('class', 'halo');
    front[i].setAttribute('pathLength', 1);
    x += w + (TIGHT.test(ch + (letters[i + 1] ?? '')) ? 12 : 27);
  });
  svg.append(...back, ...front);
  svg.setAttribute('viewBox', `-7 -9 ${x - 27 + 14} 102`);
  svg.setAttribute('aria-hidden', 'true');
  return svg;
}

export function drawLetters(still) {
  for (const el of document.querySelectorAll('[data-strokes]')) {
    const text = el.textContent;
    if ([...text.toUpperCase()].some((c) => c !== ' ' && !L[c])) continue;
    const sr = Object.assign(document.createElement('span'), { className: 'sr', textContent: text });
    const drawn = Object.assign(document.createElement('span'), { className: 'drawn' });
    drawn.append(...text.split(' ').map(word));
    el.replaceChildren(sr, drawn);
  }
  if (still) return;
  document.querySelectorAll('h1 path:not(.halo)').forEach((p, i) => {
    p.animate([{ strokeDasharray: '1 1', strokeDashoffset: 1, opacity: 0 }, { opacity: 1, offset: .05 },
      { strokeDasharray: '1 1', strokeDashoffset: 0, opacity: 1 }],
    { duration: 620, delay: i * 16, easing: 'ease-out', fill: 'backwards' });
  });
}
