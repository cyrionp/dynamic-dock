// What's new: the short notes shown once after an update.
//
// Every change a user can notice adds one entry at the TOP of NOTES, in the
// same pull request. No version number is needed (it comes from the release
// tag): each computer remembers which ids it has shown, so an update shows
// every note added since the version it came from, also when it skipped some.
//
// - id: never changes and is never used again
// - icon: a name from icons.js
// - title, text: English, one or two short sentences for the user, not the
//   developer. Their Turkish goes in i18n-tr.js like every other text.

export const NOTES = [
  {
    id: "timer-alarm",
    icon: "timer",
    title: "A longer sound when a timer ends",
    text: "A finished timer now rings several times, for about 13 seconds, and no longer stays silent at times when you use more than one screen. Click the timer to silence it.",
  },
  {
    id: "notification-count",
    icon: "bell",
    title: "Notification count on the bell",
    text: "The Notifications button now shows how many notifications are waiting in Windows' notification centre. You can turn the number off in the button's own settings.",
  },
  {
    id: "settings-search",
    icon: "search",
    title: "Search in Settings",
    text: "Find any setting, theme or widget from the box at the top left of Settings, or with Ctrl+F. Pick a result and its page opens with the setting highlighted.",
  },
  {
    id: "live-island",
    icon: "island",
    title: "Live Island",
    text: "A black capsule on the dock that changes shape with your music, YouTube audio, timers and stopwatches. Click it for the buttons. Turn it on in Settings → Live Island.",
  },
  {
    id: "whats-new",
    icon: "sparkle",
    title: "What's new, after every update",
    text: "This small window opens once after an update and tells you what changed. You can open it again in Settings → Updates & about.",
  },
];

/** How many notes to show when the window is opened by hand. */
const RECENT = 12;

/** True when version `a` is newer than `b` ("0.12.0" > "0.9.4"). */
export function isNewer(a, b) {
  const parts = (v) => String(v).split(/[.+-]/).slice(0, 3).map((n) => parseInt(n, 10) || 0);
  const [x, y] = [parts(a), parts(b)];
  for (let i = 0; i < 3; i++) {
    if ((x[i] || 0) !== (y[i] || 0)) return (x[i] || 0) > (y[i] || 0);
  }
  return false;
}

/**
 * What to do with Rust's `whats_new_state`:
 * - "remember": a new install; nothing is new to this user, only note it down
 * - "show": first start after an update
 * - "none": same version as last time, or an older one with nothing new
 */
export function afterStart(state, notes = NOTES) {
  if (!state || state.version === state.lastVersion) return "none";
  if (state.freshInstall && !state.lastVersion) return "remember";
  if (unseen(state, notes).length || isNewer(state.version, state.lastVersion)) return "show";
  return "none";
}

export const unseen = (state, notes = NOTES) => notes.filter((n) => !state?.seen?.includes(n.id));

/** The notes the window lists. Empty after an update without any. */
export function notesToShow(state, notes = NOTES) {
  const fresh = unseen(state, notes);
  if (fresh.length) return fresh;
  return afterStart(state, notes) === "show" ? [] : notes.slice(0, RECENT);
}
