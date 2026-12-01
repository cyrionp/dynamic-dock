// Made-up results for working on the launcher in a browser
// (`npx vite`, then open /launcher.html). Never used inside the app.

import { demo } from "../dock/demo.js";

const BUILTINS = [
  { kind: "setting", title: "Display settings", glyph: "gear", target: "ms-settings:display" },
  { kind: "setting", title: "Bluetooth and devices", glyph: "gear", target: "ms-settings:bluetooth" },
  { kind: "setting", title: "Windows Update", glyph: "gear", target: "ms-settings:windowsupdate" },
  { kind: "setting", title: "Device Manager", glyph: "cpu", target: "devmgmt.msc" },
  { kind: "command", title: "Lock the computer", glyph: "lock", target: "sys:lock" },
  { kind: "command", title: "Shut down", glyph: "power", target: "sys:shutdown", confirm: true },
  { kind: "command", title: "Empty the Recycle Bin", glyph: "trash", target: "sys:emptyBin", confirm: true },
  { kind: "command", title: "Hide or show the cat", glyph: "cat", target: "dock:toggleCat" },
  { kind: "command", title: "Dynamic Dock settings", glyph: "sliders", target: "dock:settings" },
];

const apps = () =>
  demo.apps.map((a) => ({
    kind: "app",
    key: `app:${a.id.toLowerCase()}`,
    title: a.name,
    icon: a.path,
    target: a.id,
    path: a.path,
    running: demo.tasks.some((w) => w.exe.toLowerCase() === a.path.toLowerCase()),
  }));

const windows = () =>
  demo.tasks.map((w) => ({
    kind: "window",
    key: `win:${w.appId}`,
    title: w.title,
    subtitle: w.exe.split("\\").pop().replace(/\.exe$/i, ""),
    icon: w.icon,
    hwnd: w.hwnd,
    running: true,
  }));

const MIN = 60;
const now = Math.round(Date.now() / 1000);
const thumb = (a, b) =>
  "data:image/svg+xml;utf8," +
  encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="100"><defs><linearGradient id="g" x2="1" y2="1"><stop offset="0" stop-color="${a}"/><stop offset="1" stop-color="${b}"/></linearGradient></defs><rect width="160" height="100" fill="url(#g)"/><circle cx="118" cy="34" r="16" fill="#fff8"/><path d="M0 100 L52 48 L96 100Z" fill="#0004"/></svg>`,
  );

const CLIPS = [
  { title: "git push -u origin feature/launcher", subtitle: "WindowsTerminal", at: now - 2 * MIN, running: true },
  { title: "1920×1080", subtitle: "SnippingTool", at: now - 6 * MIN, image: thumb("#6a8cff", "#c86bfa"), glyph: "palette" },
  { title: "https://github.com/cyrionp/dynamic-dock", subtitle: "chrome", at: now - 14 * MIN },
  { title: "Toplantı yarın 10:30'da, odada değil Meet'te.", subtitle: "Telegram", at: now - 42 * MIN },
  { title: "const hits = await call(\"palette_query\", { text });", subtitle: "Code", at: now - 3 * 60 * MIN, args: "4" },
  { title: "kadir@example.com", subtitle: "Outlook", at: now - 26 * 60 * MIN },
].map((c, i) => ({ kind: "clip", key: `clip:${i}`, glyph: "clipboard", target: String(i), args: "", image: "", ...c }));

const FILES = [
  ["Fatura_Kasim_2026.pdf", "C:\\Users\\Kadir\\Downloads"],
  ["Dynamic Dock tasarım.fig", "C:\\Users\\Kadir\\Desktop"],
  ["dynamic-dock", "C:\\Users\\Kadir\\Desktop\\Projeler", true],
  ["dock-ekran-goruntusu.png", "C:\\Users\\Kadir\\Desktop"],
  ["DynamicDock_0.9.0_x64-setup.exe", "C:\\Users\\Kadir\\Downloads"],
  ["notlar.md", "", false, true],
  ["sunum-final-v3.pptx", "", false, true],
].map(([name, folder, dir, recent]) => ({
  kind: "file",
  key: `file:${name}`,
  title: name,
  subtitle: folder,
  glyph: dir ? "folder" : "file",
  target: `${folder}\\${name}`,
  path: `${folder}\\${name}`,
  args: recent ? "recent" : "",
}));

const UNITS = {
  km: [0.621371, "mi"],
  mi: [1.609344, "km"],
  kg: [2.204623, "lb"],
  lb: [0.453592, "kg"],
  gb: [1024, "MB"],
};

function convert(raw) {
  const m = raw.match(/^(-?[\d.,]+)\s*(km|mi|kg|lb|gb|c|f)\b/i);
  if (!m) return [];
  const v = parseFloat(m[1].replace(",", "."));
  const u = m[2].toLowerCase();
  const fmt = (x) => String(Math.round(x * 1e4) / 1e4);
  if (u === "c") return [{ answer: `${fmt(v * 1.8 + 32)} °F`, value: v * 1.8 + 32 }];
  if (u === "f") return [{ answer: `${fmt((v - 32) / 1.8)} °C`, value: (v - 32) / 1.8 }];
  const [k, to] = UNITS[u];
  return [{ answer: `${fmt(v * k)} ${to}`, value: v * k }].map((c) => ({ ...c, question: `${m[1]} ${m[2]}` }));
}

function widget(raw) {
  const m = raw.match(/^(timer|zamanlayıcı|note|not|todo|vol|ses)\s+(.+)$/i);
  if (!m) return null;
  const what = { timer: "timer", zamanlayıcı: "timer", note: "note", not: "note", todo: "todo", vol: "volume", ses: "volume" }[m[1].toLowerCase()];
  const glyph = { timer: "timer", note: "note", todo: "check", volume: "volume" }[what];
  let value = "";
  let title = m[2];
  if (what === "timer") {
    const t = m[2].match(/^(\d+)\s*(s|sn|m|dk|h|sa)?/i);
    if (!t) return null;
    const mult = { s: 1e3, sn: 1e3, h: 36e5, sa: 36e5 }[(t[2] || "m").toLowerCase()] || 6e4;
    value = String(+t[1] * mult);
    title = m[2].slice(t[0].length).trim();
  }
  if (what === "volume") [value, title] = [m[2].replace("%", ""), ""];
  return { kind: "widget", key: `widget:${what}`, title, subtitle: what, glyph, target: what, args: value, score: 5800 };
}

function score(q, title) {
  const t = title.toLowerCase();
  if (t.startsWith(q)) return 900;
  if (t.split(/\s+/).some((w) => w.startsWith(q))) return 700;
  if (t.includes(q)) return 500;
  let i = 0;
  for (const c of t) if (c === q[i]) i++;
  return i === q.length && q.length > 2 ? 300 : 0;
}

function calc(text) {
  const expr = text.replace(/^=/, "").replace(/,/g, ".").replace(/[x×]/g, "*").replace(/÷/g, "/").replace(/\^/g, "**");
  if (!/^[\d\s+\-*/().%]+$/.test(expr) || !/\d/.test(expr) || !/[+\-*/%(]/.test(expr.slice(1))) return null;
  try {
    const v = Function(`"use strict"; return (${expr})`)();
    return Number.isFinite(v) ? String(Math.round(v * 1e10) / 1e10) : null;
  } catch {
    return null;
  }
}

export function demoSearch(text) {
  const raw = text.trim();
  if (!raw) {
    const suggested = apps()
      .slice(0, 4)
      .map((h) => ({ ...h, group: "suggested" }));
    return [...suggested, ...windows().map((h) => ({ ...h, group: "windows" }))];
  }
  const out = [];
  const v = calc(raw);
  if (v != null) out.push({ kind: "calc", key: "calc", title: v, subtitle: raw.replace(/^=/, ""), score: 5000 });
  if (raw.startsWith("=")) return out;
  const lead = text.trimStart();
  if (lead.startsWith("c ")) {
    const q = raw.slice(2).trim().toLowerCase();
    return CLIPS.filter((c) => !q || c.title.toLowerCase().includes(q));
  }
  if (lead.startsWith("f ")) {
    const q = raw.slice(2).trim().toLowerCase();
    return FILES.filter((f) => !q || score(q, f.title)).slice(0, 40);
  }
  for (const c of convert(raw)) out.push({ kind: "convert", key: "convert", title: c.answer, subtitle: c.question || raw, target: String(c.value), glyph: "sparkle", score: 4900 });
  const w = widget(raw);
  if (w) out.push(w);
  if (/^yt\s+\S/.test(raw)) out.push({ kind: "web", key: "kw:yt", title: raw.slice(3), subtitle: "YouTube", glyph: "globe", score: 6000 });
  const q = raw.replace(/^(>|w |\?)/, "").trim().toLowerCase();
  const pool = raw.startsWith(">") ? BUILTINS : raw.startsWith("w ") ? windows() : raw.startsWith("?") ? [] : [...apps(), ...BUILTINS, ...windows(), ...(q.length > 1 ? FILES : [])];
  for (const h of pool) {
    const s = score(q, h.title);
    if (s || !q) out.push({ key: `${h.kind}:${h.target || h.title}`, ...h, score: s + (h.kind === "app" ? 60 : 0) });
  }
  out.sort((a, b) => b.score - a.score);
  if (q && !raw.startsWith("w ") && !raw.startsWith(">") && !out.some((h) => h.key === "kw:yt")) out.push({ kind: "web", key: "web", title: q, subtitle: "google", glyph: "globe" });
  return out.slice(0, 30);
}
