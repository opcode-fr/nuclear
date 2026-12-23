// The staff: each digit of π sits at its own height, 0 at the bottom, 9 at the top, and
// scrolls to the left. The vertical line is the moment being played.
const STEP_PX = 52;

export function drawStaff(cv, digits, position) {
  const [l, h, d] = [cv.clientWidth, cv.clientHeight, devicePixelRatio];
  if (cv.width !== Math.round(l * d) || cv.height !== Math.round(h * d)) [cv.width, cv.height] = [Math.round(l * d), Math.round(h * d)];
  const x = cv.getContext('2d');
  const { fontFamily } = getComputedStyle(cv);
  x.setTransform(d, 0, 0, d, 0, 0);
  x.clearRect(0, 0, l, h);
  const head = Math.round(Math.min(l * .3, 420));
  const y = (c) => h - 34 - (c * (h - 68)) / 9;
  x.lineWidth = 1;
  x.strokeStyle = '#24453a';
  for (let c = 0; c < 10; c++) {
    x.beginPath();
    x.moveTo(0, Math.round(y(c)) + .5);
    x.lineTo(l, Math.round(y(c)) + .5);
    x.stroke();
  }
  x.strokeStyle = '#ff7a59';
  x.beginPath();
  x.moveTo(head + .5, 0);
  x.lineTo(head + .5, h);
  x.stroke();

  const played = Math.floor(position);
  const begin = Math.max(0, played - Math.ceil(head / STEP_PX) - 1);
  const end = played + Math.ceil((l - head) / STEP_PX) + 1;
  x.textAlign = 'center';
  x.textBaseline = 'middle';
  for (let k = begin; k <= end; k++) {
    const c = digits[k % digits.length];
    const px = head + (k - position) * STEP_PX;
    const current = k === played;
    const size = current ? 34 + 30 * Math.exp(-3 * (position - k)) : 34;
    x.font = `${size}px ${fontFamily}`;
    // A background under the digit: the staff line does not strike through it.
    x.fillStyle = '#10261f';
    x.fillRect(px - 13, y(+c) - 4, 26, 8);
    x.fillStyle = current ? '#ff7a59' : k < played ? '#f3efe2' : '#86a597';
    x.fillText(k % digits.length === 0 ? '3.' : c, px, y(+c) + 2);
  }
}
