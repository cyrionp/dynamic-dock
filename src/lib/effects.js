// Live effects: what each one is called, and the animated themes that turn
// a set of them on at once. Shared by the dock (dock/effects.js draws them)
// and the settings window.

/** The on/off switches (and choices) one by one, in the order Settings shows
 * them. Everything else under `effects` is a general setting a theme keeps. */
export const EFFECT_KEYS = [
  // background
  "gradient",
  "aurora",
  "particles",
  "shimmer",
  "wallpaper",
  // edge
  "neon",
  "breathe",
  "appColor",
  "glitch",
  // icons
  "float",
  "pulse",
  "notify",
  "wave",
  // reacting to things
  "music",
  "timeOfDay",
  "weather",
  "load",
];

/** Every effect off, with the choices that come with some of them. */
export const EFFECTS_OFF = {
  gradient: false,
  aurora: false,
  particles: false,
  particleKind: "dust",
  shimmer: false,
  wallpaper: false,
  neon: false,
  neonColors: "rainbow",
  breathe: false,
  appColor: false,
  glitch: false,
  float: false,
  pulse: false,
  notify: "off",
  wave: false,
  music: false,
  timeOfDay: false,
  weather: false,
  load: false,
};

// `theme` (optional) is the colour theme it switches to; `fx` the effects it
// turns on, all others go off. `preview` colours the card in Settings.
export const FX_PRESETS = [
  {
    id: "neonNight",
    name: "Neon Night",
    blurb: "A glowing line runs around the bar under the stars",
    theme: "neon",
    fx: { neon: true, neonColors: "accent", breathe: true, particles: true, particleKind: "stars", float: true, pulse: true, wave: true, notify: "bounce" },
    preview: ["#0d0b1a", "#ff3df2", "#7c5cff"],
  },
  {
    id: "aurora",
    name: "Aurora",
    blurb: "Northern lights drift slowly behind your icons",
    theme: "aurora",
    fx: { aurora: true, particles: true, particleKind: "stars", shimmer: true, float: true, pulse: true, notify: "bounce" },
    preview: ["#151030", "#8ef0b5", "#7c5cff"],
  },
  {
    id: "winter",
    name: "Winter",
    blurb: "Gentle snow and a frosty shine",
    theme: "winter",
    fx: { particles: true, particleKind: "snow", shimmer: true, breathe: true, pulse: true, wave: true, notify: "bounce" },
    preview: ["#14202e", "#9ad8ff", "#ffffff"],
  },
  {
    id: "calm",
    name: "Calm",
    blurb: "Only a slow breathing glow, nothing else moves",
    theme: null,
    fx: { breathe: true },
    preview: ["#1b1e27", "#7c9cff", "#7c9cff"],
  },
  {
    id: "cyberpunk",
    name: "Cyberpunk",
    blurb: "RGB edges, flowing neon and a glitch now and then",
    theme: "cyberpunk",
    fx: { neon: true, neonColors: "rainbow", glitch: true, gradient: true, pulse: true, wave: true, notify: "shake" },
    preview: ["#0b0b12", "#fcee0a", "#00f0ff"],
  },
];

/** The effects of `preset`, on top of everything off. */
export function presetEffects(preset) {
  return { ...EFFECTS_OFF, ...preset.fx };
}

/** True when the saved effects are exactly the preset's. */
export function matchesPreset(effects, preset) {
  const want = presetEffects(preset);
  if (!EFFECT_KEYS.every((k) => effects[k] === want[k])) return false;
  if (want.particles && effects.particleKind !== want.particleKind) return false;
  return !want.neon || effects.neonColors === want.neonColors;
}
