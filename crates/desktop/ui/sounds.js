// Muhabbet'in kendi sesleri — Web Audio ile anlık üretilir, dosya yok.
let ctx = null;
let enabled = true;
function ac() {
  if (!ctx) ctx = new (window.AudioContext || window.webkitAudioContext)();
  if (ctx.state === 'suspended') ctx.resume();
  return ctx;
}
export function setSoundsEnabled(v) { enabled = v; }

function tone(freq, start, dur, { type = 'sine', gain = 0.12, glide } = {}) {
  const c = ac();
  const o = c.createOscillator();
  const g = c.createGain();
  o.type = type;
  o.frequency.setValueAtTime(freq, c.currentTime + start);
  if (glide) o.frequency.exponentialRampToValueAtTime(glide, c.currentTime + start + dur);
  g.gain.setValueAtTime(0.0001, c.currentTime + start);
  g.gain.exponentialRampToValueAtTime(gain, c.currentTime + start + 0.012);
  g.gain.exponentialRampToValueAtTime(0.0001, c.currentTime + start + dur);
  o.connect(g).connect(c.destination);
  o.start(c.currentTime + start);
  o.stop(c.currentTime + start + dur + 0.05);
}

export const sounds = {
  message() { if (!enabled) return; tone(880, 0, 0.12, { gain: 0.08 }); tone(1320, 0.07, 0.16, { gain: 0.07 }); },
  mention() { if (!enabled) return; tone(988, 0, 0.1); tone(1319, 0.08, 0.1); tone(1568, 0.16, 0.2); },
  join() { if (!enabled) return; tone(523, 0, 0.12, { type: 'triangle' }); tone(784, 0.09, 0.18, { type: 'triangle' }); },
  leave() { if (!enabled) return; tone(784, 0, 0.12, { type: 'triangle' }); tone(523, 0.09, 0.2, { type: 'triangle' }); },
  mute() { if (!enabled) return; tone(600, 0, 0.08, { type: 'square', gain: 0.04, glide: 400 }); },
  unmute() { if (!enabled) return; tone(400, 0, 0.08, { type: 'square', gain: 0.04, glide: 650 }); },
  friend() { if (!enabled) return; tone(660, 0, 0.1); tone(880, 0.1, 0.1); tone(1100, 0.2, 0.18); },
};

// Gelen arama zil sesi (döngü)
let ringTimer = null;
export function startRing() {
  stopRing();
  const once = () => { if (!enabled) return; [0, 0.18, 0.36].forEach((t, i) => tone([659, 784, 988][i], t, 0.22, { type: 'triangle', gain: 0.1 })); tone(988, 0.9, 0.22, { type: 'triangle', gain: 0.08 }); tone(784, 1.08, 0.3, { type: 'triangle', gain: 0.08 }); };
  once();
  ringTimer = setInterval(once, 2600);
}
export function stopRing() { clearInterval(ringTimer); ringTimer = null; }
// Giden arama bekleme sesi
let dialTimer = null;
export function startDial() { stopDial(); const once = () => { if (enabled) { tone(440, 0, 0.5, { gain: 0.05 }); tone(480, 0, 0.5, { gain: 0.05 }); } }; once(); dialTimer = setInterval(once, 2200); }
export function stopDial() { clearInterval(dialTimer); dialTimer = null; }

export function audioContext() { return ac(); }
