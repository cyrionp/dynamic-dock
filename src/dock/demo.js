// Sample data for working on the dock in a browser (`npm run dev`), where
// there is no Windows to ask. Never used inside the app.

const COLORS = ["#4f8cff", "#ff6b5b", "#2ecc71", "#f5b041", "#a569bd", "#16a085", "#e84393", "#00b4d8"];

function letterIcon(key) {
  const name = key.split(/[\\/]/).pop().replace(/\.exe$/i, "");
  let h = 0;
  for (const c of name) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  const color = COLORS[h % COLORS.length];
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${color}"/><stop offset="1" stop-color="${color}" stop-opacity=".7"/></linearGradient></defs><rect x="4" y="4" width="56" height="56" rx="14" fill="url(#g)"/><text x="32" y="42" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="28" font-weight="600" fill="#fff">${name.charAt(0).toUpperCase()}</text></svg>`;
  return `data:image/svg+xml;base64,${btoa(svg)}`;
}

const w = (hwnd, exe, title, extra = {}) => ({
  hwnd,
  title,
  exe: `C:\\Program Files\\${exe}.exe`,
  appId: `c:\\program files\\${exe}.exe`.toLowerCase(),
  icon: `C:\\Program Files\\${exe}.exe`,
  minimized: false,
  active: false,
  ...extra,
});

let cpu = 18;

/** A made-up window picture for the preview list; each window its own shape. */
function preview(w) {
  const shapes = [[16, 10], [4, 3], [21, 9], [3, 4]];
  const [aw, ah] = shapes[w.hwnd % shapes.length];
  const W = 320;
  const H = Math.round((W * ah) / aw);
  const color = COLORS[w.hwnd % COLORS.length];
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}"><rect width="${W}" height="${H}" fill="#1e1f26"/><rect width="${W}" height="22" fill="${color}"/><rect x="14" y="36" width="${W * 0.55}" height="10" rx="5" fill="#ffffff30"/><rect x="14" y="56" width="${W * 0.8}" height="8" rx="4" fill="#ffffff18"/><rect x="14" y="72" width="${W * 0.7}" height="8" rx="4" fill="#ffffff18"/><rect x="14" y="${H - 50}" width="${W - 28}" height="36" rx="6" fill="${color}40"/></svg>`;
  return `data:image/svg+xml;base64,${btoa(svg)}`;
}

export const demo = {
  preview,
  locks: { caps: true, num: true, scroll: false },
  privacy: {
    microphone: [{ name: "Discord", path: "C:\\Program Files\\Discord.exe" }],
    camera: [{ name: "WindowsCamera", path: "" }],
  },
  bluetooth: {
    available: true,
    devices: [
      { id: "1", name: "MX Master 3S", kind: "mouse", battery: 64 },
      { id: "2", name: "Xbox Wireless Controller", kind: "gamepad", battery: 12 },
      { id: "3", name: "WH-1000XM5", kind: "headphones", battery: 80 },
      { id: "4", name: "Keychron K2", kind: "keyboard", battery: null },
    ],
  },
  shelf: [
    { path: "C:\\Users\\me\\Desktop\\Holiday.jpg", name: "Holiday.jpg", exists: true, dir: false, size: 4812031, image: true },
    { path: "C:\\Users\\me\\Documents\\Report.pdf", name: "Report.pdf", exists: true, dir: false, size: 391022, image: false },
    { path: "C:\\Users\\me\\Projects\\site", name: "site", exists: true, dir: true, size: 0, image: false },
    { path: "C:\\Users\\me\\Downloads\\old.zip", name: "old.zip", exists: false, dir: false, size: 0, image: false },
  ],
  tasks: [
    w(1, "Firefox", "Dynamic Dock — GitHub — Mozilla Firefox", { active: true }),
    w(2, "Firefox", "Rust documentation — Mozilla Firefox"),
    w(3, "Code", "lib.rs — dynamic-dock — Visual Studio Code"),
    w(4, "Spotify", "Spotify Premium"),
    w(5, "Discord", "#general | Discord"),
    w(6, "Explorer", "Downloads", { minimized: true }),
  ],
  badges: { "c:\\program files\\discord.exe": "3", "c:\\program files\\spotify.exe": "•" },
  notifications: 4,
  // A picture an app put on its taskbar button (as WhatsApp does).
  overlays: {
    3: `data:image/svg+xml;base64,${btoa('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="8" fill="#25d366"/><text x="8" y="12" text-anchor="middle" font-family="Segoe UI, sans-serif" font-size="11" font-weight="700" fill="#fff">5</text></svg>')}`,
  },
  media: {
    hasSession: true,
    playing: true,
    title: "Midnight City",
    artist: "M83",
    source: "Spotify.exe",
    thumbnail: null,
    timeline: { positionMs: 72000, durationMs: 243000 },
    at: Date.now(),
  },
  // YouTube audio, for working on the widget in a browser.
  youtube: {
    available: true,
    enabled: true,
    engine: "light",
    tools: { installed: true, busy: false, step: "", percent: 0, version: "2026.11.30", error: "" },
    loading: false,
    error: "",
    track: { id: "demo0000001", title: "A long talk about small habits", channel: "Some Podcast", thumbnail: "", durationMs: 5400000, chapters: [], live: false },
    timeline: { playing: true, buffering: false, positionMs: 1260000, durationMs: 5400000 },
    rate: 1,
    ad: false,
    signedIn: null,
    queue: [
      { id: "demo0000003", title: "Interview: building things slowly", channel: "Another Show", thumbnail: "", durationMs: 4200000 },
      { id: "demo0000004", title: "Late night set, live", channel: "A Comedian", thumbnail: "", durationMs: 2700000 },
    ],
    recent: [
      { id: "demo0000001", title: "A long talk about small habits", channel: "Some Podcast", thumbnail: "", durationMs: 5400000, positionMs: 1260000, at: 0 },
      { id: "demo0000002", title: "Stand-up special, full show", channel: "A Comedian", thumbnail: "", durationMs: 3600000, positionMs: 600000, at: 0 },
    ],
  },
  audio: {
    available: true,
    devices: [
      { id: "a", name: "Speakers (Realtek Audio)", kind: "speakers", isDefault: false, bluetooth: false },
      { id: "b", name: "Headphones (AirPods Pro)", kind: "headphones", isDefault: true, bluetooth: true, battery: 80 },
    ],
  },
  volume: { level: 0.42, muted: false },
  stats() {
    cpu = Math.max(3, Math.min(97, cpu + (Math.random() - 0.5) * 18));
    return {
      cpu,
      memory: 47 + Math.random() * 3,
      memoryUsed: 7.6e9,
      memoryTotal: 16e9,
      drives: [
        { name: "C:", total: 512e9, free: 180e9 },
        { name: "D:", total: 1000e9, free: 610e9 },
      ],
      netDown: Math.random() * 2.4e6,
      netUp: Math.random() * 2e5,
      online: true,
      battery: 76,
      charging: false,
      uptimeSecs: 3 * 3600 + 25 * 60,
    };
  },
  icon: letterIcon,
  apps: ["Firefox", "Code", "Spotify", "Discord", "Steam", "Notion", "Figma", "Terminal", "Photoshop", "Slack", "Obsidian", "Word", "Excel", "Calculator"].map((n) => ({
    name: n,
    id: `C:\\Program Files\\${n}.exe`,
    path: `C:\\Program Files\\${n}.exe`,
  })),
  tray: [
    { name: "OneDrive", path: "C:\\OneDrive.exe", icon: null },
    { name: "Steam", path: "C:\\Steam.exe", icon: null },
    { name: "Discord", path: "C:\\Discord.exe", icon: null },
    { name: "NVIDIA", path: "C:\\NVIDIA.exe", icon: null },
  ],
};
