// The sound of a finished timer, made on the spot with Web Audio: a rising
// three-note bell that repeats for about 13 seconds or until it is silenced.
// All of it is scheduled at once on the audio clock, so a busy or throttled
// page can't cut it short. Each alarm opens its own audio context and closes
// it again: one kept from hours ago may belong to a speaker that is gone.

const NOTES = [880, 1175, 1568]; // Hz
const NOTE_GAP = 0.2;
const NOTE_LEN = 1.3;
const REPEATS = 6;
const EVERY = 2.2; // seconds from one bell to the next
const LEAD_IN = 0.5; // speakers and headsets that sleep swallow the first moment

let current = null;

function bell(ac, out, at) {
  let last;
  NOTES.forEach((f, i) => {
    const t = at + i * NOTE_GAP;
    const o = ac.createOscillator();
    const g = ac.createGain();
    o.type = "sine";
    o.frequency.value = f;
    g.gain.setValueAtTime(0.0001, t);
    g.gain.exponentialRampToValueAtTime(0.28, t + 0.02);
    g.gain.exponentialRampToValueAtTime(0.0001, t + NOTE_LEN);
    o.connect(g).connect(out);
    o.start(t);
    o.stop(t + NOTE_LEN + 0.05);
    last = o;
  });
  return last;
}

/** Rings from the start, also when an earlier alarm is still going. */
export function startAlarm() {
  stopAlarm();
  try {
    const ac = new AudioContext();
    const out = ac.createGain();
    out.connect(ac.destination);
    const alarm = { ac, out };
    current = alarm;
    if (ac.state === "suspended") ac.resume().catch(() => {});
    let last;
    for (let i = 0; i < REPEATS; i++) last = bell(ac, out, ac.currentTime + LEAD_IN + i * EVERY);
    last.onended = () => {
      if (current === alarm) stopAlarm();
    };
  } catch {
    // no sound, no problem
  }
}

/** Fades out and frees the audio device. */
export function stopAlarm() {
  if (!current) return;
  const { ac, out } = current;
  current = null;
  out.gain.setTargetAtTime(0, ac.currentTime, 0.02);
  setTimeout(() => ac.close().catch(() => {}), 150);
}
