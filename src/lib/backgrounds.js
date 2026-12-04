// Background pictures for the dock: the built-in ones, the user's own, and
// how a picture is laid into a pill. Shared by the dock (dock/background.js
// draws them) and the settings window (which also prepares the user's own).
//
// Kept light on purpose:
// - Built-in pictures are small SVGs made here, so they cost no download
//   and stay sharp at any size.
// - A picture of the user's is shrunk once, when it is added, to at most
//   MAX_W × MAX_H and saved as WebP in the app's data folder. The dock
//   reads each one once and keeps it as a blob URL; every pill showing it
//   shares the same decoded image.
// - Nothing moves: the picture, its blur and its tint are drawn once and
//   only drawn again when the pill changes size.

import { call, inTauri } from "./tauri.js";

/** Pictures are shrunk to fit this box when added. */
export const MAX_W = 1920;
export const MAX_H = 1080;
/** At most this many of the user's own pictures are kept. */
export const MAX_LIBRARY = 24;

export const FITS = {
  cover: "Fill",
  contain: "Fit",
  stretch: "Stretch",
  tile: "Tile",
  center: "Actual size",
};

/** How one picture is shown. */
export function layerDefaults() {
  return {
    // "" none, "b:<id>" built in, "u:<id>" the user's own.
    image: "",
    fit: "cover",
    // Which part shows, in % across and down.
    x: 50,
    y: 50,
    zoom: 1,
    opacity: 1,
    // In CSS pixels.
    blur: 0,
    // -1 darkest … 0 as is … 1 lightest: keeps the icons readable.
    shade: -0.2,
    tint: "",
    tintAmount: 0.3,
    saturation: 1,
  };
}

export function backgroundDefaults() {
  return {
    enabled: false,
    // "all": one picture for the whole dock; "each": one per part.
    scope: "all",
    // With "all" on the three islands: one picture running across all three,
    // as if seen through three windows, instead of the whole picture in each.
    span: true,
    all: layerDefaults(),
    left: layerDefaults(),
    center: layerDefaults(),
    right: layerDefaults(),
    // The user's own pictures: { id, name }.
    library: [],
  };
}

const ID_RE = /^[0-9a-f]{16}$/;
export const isUserId = (id) => ID_RE.test(id);

/** Drops library entries that can't be files of ours. */
export function cleanLibrary(list) {
  const seen = new Set();
  return (Array.isArray(list) ? list : [])
    .filter((x) => x && isUserId(x.id) && !seen.has(x.id) && seen.add(x.id))
    .map((x) => ({ id: x.id, name: typeof x.name === "string" ? x.name.slice(0, 80) : "" }))
    .slice(-MAX_LIBRARY);
}

/* ---------- built-in pictures ---------- */

// A small fixed random, so a picture looks the same every time.
function rng(seed) {
  let s = seed >>> 0;
  return () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const W = 1600;
const H = 240;
const svg = (body, w = W, h = H) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" preserveAspectRatio="none">${body}</svg>`;
const lin = (id, stops, x2 = 0, y2 = 1) =>
  `<linearGradient id="${id}" x1="0" y1="0" x2="${x2}" y2="${y2}">${stops.map(([o, c, a = 1]) => `<stop offset="${o}" stop-color="${c}" stop-opacity="${a}"/>`).join("")}</linearGradient>`;
const rad = (id, stops) => `<radialGradient id="${id}">${stops.map(([o, c, a = 1]) => `<stop offset="${o}" stop-color="${c}" stop-opacity="${a}"/>`).join("")}</radialGradient>`;

/** A ridge line from left to right, closed at the bottom. */
function ridge(r, base, amp, steps, h = H) {
  let d = `M0 ${h} L0 ${base}`;
  let y = base;
  for (let i = 1; i <= steps; i++) {
    const x = (W / steps) * i;
    y = Math.max(base - amp, Math.min(base + amp * 0.4, y + (r() - 0.55) * amp * 0.9));
    d += ` L${x.toFixed(0)} ${y.toFixed(0)}`;
  }
  return `${d} L${W} ${h} Z`;
}

/** A soft wave from left to right, closed at the bottom. */
function wave(base, amp, len, phase) {
  let d = `M0 ${H} L0 ${base}`;
  for (let x = 0; x <= W; x += 40) d += ` L${x} ${(base + Math.sin((x / len) * Math.PI * 2 + phase) * amp).toFixed(1)}`;
  return `${d} L${W} ${H} Z`;
}

function stars(r, n, maxY, color = "#fff") {
  let out = "";
  for (let i = 0; i < n; i++) {
    const s = r();
    out += `<circle cx="${(r() * W).toFixed(0)}" cy="${(r() * maxY).toFixed(0)}" r="${(0.6 + s * s * 1.8).toFixed(1)}" fill="${color}" opacity="${(0.35 + r() * 0.65).toFixed(2)}"/>`;
  }
  return out;
}

const ART = {
  mountains() {
    const r = rng(7);
    return svg(
      `<defs>${lin("s", [[0, "#2b1b4a"], [0.55, "#c4587a"], [1, "#ffb26b"]])}${rad("g", [[0, "#ffe2a8", 0.9], [1, "#ffe2a8", 0]])}</defs>
      <rect width="${W}" height="${H}" fill="url(#s)"/>
      <circle cx="1100" cy="150" r="140" fill="url(#g)"/><circle cx="1100" cy="150" r="38" fill="#ffe7b8"/>
      ${stars(r, 40, 80)}
      <path d="${ridge(r, 120, 60, 18)}" fill="#7a3a6b"/>
      <path d="${ridge(r, 160, 55, 24)}" fill="#4e2552"/>
      <path d="${ridge(r, 200, 40, 30)}" fill="#2a1534"/>`
    );
  },
  ocean() {
    return svg(
      `<defs>${lin("s", [[0, "#0b2a4a"], [1, "#0f5d7a"]])}</defs>
      <rect width="${W}" height="${H}" fill="url(#s)"/>
      <path d="${wave(70, 14, 520, 0)}" fill="#1b6f95" opacity=".55"/>
      <path d="${wave(105, 16, 430, 1.4)}" fill="#1f86a8" opacity=".6"/>
      <path d="${wave(140, 14, 610, 2.6)}" fill="#26a3be" opacity=".6"/>
      <path d="${wave(175, 12, 380, 0.7)}" fill="#3cc0cf" opacity=".55"/>
      <path d="${wave(205, 10, 700, 3.3)}" fill="#7fe0e0" opacity=".4"/>`
    );
  },
  night() {
    const r = rng(42);
    return svg(
      `<defs>${lin("s", [[0, "#05060f"], [0.6, "#0c1433"], [1, "#1b2350"]])}${lin("m", [[0, "#8a7dff", 0], [0.5, "#b9a8ff", 0.35], [1, "#8a7dff", 0]], 1, 0.3)}</defs>
      <rect width="${W}" height="${H}" fill="url(#s)"/>
      <path d="M-50 210 C 400 60, 900 200, 1650 40 L1650 110 C 900 260, 400 120, -50 260 Z" fill="url(#m)"/>
      ${stars(r, 260, H)}
      <circle cx="260" cy="70" r="22" fill="#f4f1ff"/><circle cx="270" cy="64" r="20" fill="#0a1028"/>`
    );
  },
  synthwave() {
    let grid = "";
    for (let i = 0; i <= 40; i++) {
      const x = (W / 40) * i;
      grid += `<line x1="${W / 2 + (x - W / 2) * 0.25}" y1="150" x2="${x * 3 - W}" y2="${H}" />`;
    }
    for (const y of [154, 160, 168, 180, 196, 216, 240]) grid += `<line x1="0" y1="${y}" x2="${W}" y2="${y}" />`;
    let bands = "";
    for (let i = 0; i < 6; i++) bands += `<rect x="640" y="${100 + i * 9}" width="320" height="${2 + i}" fill="#1a0b2e"/>`;
    return svg(
      `<defs>${lin("s", [[0, "#12002b"], [0.62, "#4a0f5c"], [0.63, "#120020"], [1, "#1a0033"]])}${lin("sun", [[0, "#ffe66d"], [1, "#ff3d8b"]])}<clipPath id="c"><circle cx="800" cy="150" r="110"/></clipPath></defs>
      <rect width="${W}" height="${H}" fill="url(#s)"/>
      <g clip-path="url(#c)"><rect x="680" y="40" width="240" height="110" fill="url(#sun)"/>${bands}</g>
      <g stroke="#ff3df2" stroke-opacity=".55" stroke-width="1.5">${grid}</g>`
    );
  },
  forest() {
    const r = rng(11);
    const trees = (n, base, h, color) => {
      let d = "";
      for (let i = 0; i < n; i++) {
        const x = r() * W;
        const th = h * (0.6 + r() * 0.6);
        const w = th * 0.32;
        d += `M${x.toFixed(0)} ${(base - th).toFixed(0)} L${(x + w).toFixed(0)} ${base} L${(x - w).toFixed(0)} ${base} Z `;
      }
      return `<path d="${d}" fill="${color}"/><rect y="${base}" width="${W}" height="${H - base}" fill="${color}"/>`;
    };
    return svg(
      `<defs>${lin("s", [[0, "#cfe3d4"], [1, "#7fa894"]])}</defs>
      <rect width="${W}" height="${H}" fill="url(#s)"/>
      ${trees(50, 150, 90, "#6c9784")}
      ${trees(45, 190, 110, "#3f6b59")}
      ${trees(40, 240, 140, "#1d3b31")}`
    );
  },
  dunes() {
    return svg(
      `<defs>${lin("s", [[0, "#ffd9a0"], [1, "#ff9e6b"]])}${lin("a", [[0, "#f2a65a"], [1, "#c46a3a"]])}${lin("b", [[0, "#d9814a"], [1, "#8c3f24"]])}</defs>
      <rect width="${W}" height="${H}" fill="url(#s)"/>
      <circle cx="420" cy="70" r="34" fill="#fff4d6" opacity=".9"/>
      <path d="M0 150 C 300 90, 520 190, 820 130 S 1300 110, 1600 160 L1600 240 L0 240 Z" fill="url(#a)"/>
      <path d="M0 200 C 260 150, 600 230, 900 180 S 1350 170, 1600 210 L1600 240 L0 240 Z" fill="url(#b)"/>`
    );
  },
  bokeh() {
    const r = rng(5);
    const colors = ["#ff7eb6", "#7cc8ff", "#ffd36e", "#9b8cff", "#6ff0c0"];
    let dots = "";
    for (let i = 0; i < 46; i++) {
      const c = colors[Math.floor(r() * colors.length)];
      dots += `<circle cx="${(r() * W).toFixed(0)}" cy="${(r() * H).toFixed(0)}" r="${(10 + r() * 46).toFixed(0)}" fill="${c}" opacity="${(0.12 + r() * 0.3).toFixed(2)}"/>`;
    }
    return svg(
      `<defs>${lin("s", [[0, "#140d24"], [1, "#22113a"]], 1, 1)}<filter id="f"><feGaussianBlur stdDeviation="5"/></filter></defs>
      <rect width="${W}" height="${H}" fill="url(#s)"/><g filter="url(#f)">${dots}</g>`
    );
  },
  lowpoly() {
    const r = rng(23);
    const cols = 26;
    const rows = 4;
    const cw = W / cols;
    const ch = H / rows;
    const pts = [];
    for (let y = 0; y <= rows; y++) {
      pts.push([]);
      for (let x = 0; x <= cols; x++) {
        const jx = x === 0 || x === cols ? 0 : (r() - 0.5) * cw * 0.7;
        const jy = y === 0 || y === rows ? 0 : (r() - 0.5) * ch * 0.7;
        pts[y].push([x * cw + jx, y * ch + jy]);
      }
    }
    const shade = (a, b, c) => {
      const cx = (a[0] + b[0] + c[0]) / 3;
      const cy = (a[1] + b[1] + c[1]) / 3;
      const h = 190 + (cx / W) * 70;
      const l = 22 + (1 - cy / H) * 22 + r() * 8;
      return `hsl(${h.toFixed(0)} 65% ${l.toFixed(0)}%)`;
    };
    let tris = "";
    const tri = (a, b, c) => (tris += `<path d="M${a[0].toFixed(0)} ${a[1].toFixed(0)}L${b[0].toFixed(0)} ${b[1].toFixed(0)}L${c[0].toFixed(0)} ${c[1].toFixed(0)}Z" fill="${shade(a, b, c)}"/>`);
    for (let y = 0; y < rows; y++) {
      for (let x = 0; x < cols; x++) {
        const [a, b, c, d] = [pts[y][x], pts[y][x + 1], pts[y + 1][x + 1], pts[y + 1][x]];
        tri(a, b, c);
        tri(a, c, d);
      }
    }
    return svg(`<g stroke="#000" stroke-opacity=".05" stroke-width="1">${tris}</g>`);
  },
  pastel() {
    return svg(
      `<defs>${rad("a", [[0, "#ffb3d1"], [1, "#ffb3d1", 0]])}${rad("b", [[0, "#a7c7ff"], [1, "#a7c7ff", 0]])}${rad("c", [[0, "#b8f5d8"], [1, "#b8f5d8", 0]])}${rad("d", [[0, "#ffe5a3"], [1, "#ffe5a3", 0]])}</defs>
      <rect width="${W}" height="${H}" fill="#f6f1ff"/>
      <ellipse cx="200" cy="80" rx="420" ry="200" fill="url(#a)"/>
      <ellipse cx="700" cy="200" rx="460" ry="200" fill="url(#b)"/>
      <ellipse cx="1150" cy="40" rx="440" ry="200" fill="url(#c)"/>
      <ellipse cx="1550" cy="200" rx="420" ry="200" fill="url(#d)"/>`
    );
  },
  sakura() {
    const r = rng(3);
    let petals = "";
    for (let i = 0; i < 70; i++) {
      const x = r() * W;
      const y = r() * H;
      const s = 4 + r() * 7;
      petals += `<ellipse cx="${x.toFixed(0)}" cy="${y.toFixed(0)}" rx="${s.toFixed(1)}" ry="${(s * 0.6).toFixed(1)}" transform="rotate(${(r() * 180).toFixed(0)} ${x.toFixed(0)} ${y.toFixed(0)})" fill="${r() > 0.5 ? "#ff9ec2" : "#ffc4d8"}" opacity="${(0.55 + r() * 0.4).toFixed(2)}"/>`;
    }
    return svg(
      `<defs>${lin("s", [[0, "#fff0f5"], [1, "#ffd6e6"]], 1, 1)}</defs>
      <rect width="${W}" height="${H}" fill="url(#s)"/>
      <path d="M-20 30 C 200 60, 300 20, 520 70 M 140 48 C 180 90, 230 100, 280 150 M 360 50 C 400 20, 430 10, 470 0" stroke="#7a4a52" stroke-width="7" fill="none" stroke-linecap="round"/>
      <path d="M1620 200 C 1400 170, 1300 220, 1100 180 M 1450 185 C 1420 140, 1380 120, 1340 90" stroke="#7a4a52" stroke-width="6" fill="none" stroke-linecap="round"/>
      ${petals}`
    );
  },
  // Patterns: small tiles, meant for "Tile".
  carbon() {
    return svg(
      `<rect width="16" height="16" fill="#151618"/><rect width="8" height="8" fill="#1f2124"/><rect x="8" y="8" width="8" height="8" fill="#1f2124"/>
      <rect width="8" height="4" fill="#26282c"/><rect x="8" y="8" width="4" height="8" fill="#26282c"/><rect x="12" y="0" width="4" height="8" fill="#1a1b1e"/><rect x="0" y="12" width="8" height="4" fill="#1a1b1e"/>`,
      16,
      16
    );
  },
  dots() {
    return svg(`<rect width="24" height="24" fill="#1b1e27"/><circle cx="6" cy="6" r="1.6" fill="#7c9cff" opacity=".5"/><circle cx="18" cy="18" r="1.6" fill="#7c9cff" opacity=".35"/>`, 24, 24);
  },
  hexagons() {
    const s = 14;
    const h = Math.sqrt(3) * s;
    const hex = (cx, cy) => {
      let d = "";
      for (let i = 0; i < 6; i++) {
        const a = (Math.PI / 3) * i;
        d += `${i ? "L" : "M"}${(cx + s * Math.cos(a)).toFixed(1)} ${(cy + s * Math.sin(a)).toFixed(1)}`;
      }
      return `${d}Z`;
    };
    const w = 3 * s;
    return svg(
      `<rect width="${w}" height="${h.toFixed(1)}" fill="#10161f"/><path d="${hex(0, 0)}${hex(w, 0)}${hex(0, h)}${hex(w, h)}${hex(1.5 * s, h / 2)}" fill="none" stroke="#36d1dc" stroke-opacity=".35" stroke-width="1.2"/>`,
      w,
      Number(h.toFixed(1))
    );
  },
};

// `fit` is what fits the picture best; `light` marks bright ones, where
// lightening keeps dark text readable better than darkening.
export const BUILTINS = [
  { id: "mountains", name: "Mountains", fit: "cover" },
  { id: "ocean", name: "Ocean", fit: "cover" },
  { id: "night", name: "Starry night", fit: "cover" },
  { id: "synthwave", name: "Synthwave", fit: "cover" },
  { id: "forest", name: "Misty forest", fit: "cover", light: true },
  { id: "dunes", name: "Dunes", fit: "cover", light: true },
  { id: "bokeh", name: "Bokeh", fit: "cover" },
  { id: "lowpoly", name: "Low poly", fit: "cover" },
  { id: "pastel", name: "Pastel", fit: "cover", light: true },
  { id: "sakura", name: "Sakura", fit: "cover", light: true },
  { id: "carbon", name: "Carbon", fit: "tile" },
  { id: "dots", name: "Dots", fit: "tile" },
  { id: "hexagons", name: "Hexagons", fit: "tile" },
];

export const builtinById = (id) => BUILTINS.find((b) => b.id === id);

const svgUrls = new Map();
function builtinUrl(id) {
  if (!ART[id]) return "";
  if (!svgUrls.has(id)) svgUrls.set(id, `data:image/svg+xml,${encodeURIComponent(ART[id]())}`);
  return svgUrls.get(id);
}

/* ---------- the user's own pictures ---------- */

const DEV_PREFIX = "dd.bg.";
const userUrls = new Map(); // id → Promise<blob URL | "">

/** A URL for `image` ("b:…" or "u:…"), or "" when there is none. */
export function imageUrl(image) {
  if (!image) return Promise.resolve("");
  if (image.startsWith("b:")) return Promise.resolve(builtinUrl(image.slice(2)));
  const id = image.slice(2);
  if (!image.startsWith("u:") || !isUserId(id)) return Promise.resolve("");
  if (!userUrls.has(id)) {
    const p = (async () => {
      try {
        if (!inTauri) {
          const data = localStorage.getItem(DEV_PREFIX + id);
          return data ? URL.createObjectURL(await (await fetch(data)).blob()) : "";
        }
        const buf = await call("background_load", { id });
        return URL.createObjectURL(new Blob([buf], { type: "image/webp" }));
      } catch {
        userUrls.delete(id);
        return "";
      }
    })();
    userUrls.set(id, p);
  }
  return userUrls.get(id);
}

/** Lets go of the decoded pictures no longer in `keep` (ids). */
export function releaseUnused(keep) {
  for (const [id, p] of userUrls) {
    if (keep.has(id)) continue;
    userUrls.delete(id);
    p.then((url) => url && URL.revokeObjectURL(url));
  }
}

/** The ids of the user's pictures that `bg` shows. */
export function usedIds(bg) {
  const out = new Set();
  for (const key of ["all", "left", "center", "right"]) {
    const img = bg[key]?.image || "";
    if (img.startsWith("u:")) out.add(img.slice(2));
  }
  return out;
}

async function hashHex(bytes) {
  const d = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
  return [...d.slice(0, 8)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/**
 * Shrinks a picture file to at most MAX_W × MAX_H, saves it as WebP and
 * returns its library entry. Throws if it isn't a picture.
 */
export async function addPicture(file) {
  const bitmap = await createImageBitmap(file);
  try {
    const k = Math.min(1, MAX_W / bitmap.width, MAX_H / bitmap.height);
    const w = Math.max(1, Math.round(bitmap.width * k));
    const h = Math.max(1, Math.round(bitmap.height * k));
    const canvas = new OffscreenCanvas(w, h);
    const ctx = canvas.getContext("2d");
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(bitmap, 0, 0, w, h);
    const blob = await canvas.convertToBlob({ type: "image/webp", quality: 0.88 });
    const bytes = new Uint8Array(await blob.arrayBuffer());
    const id = await hashHex(bytes);
    if (inTauri) {
      await call("background_save", { id, data: toBase64(bytes) });
    } else {
      localStorage.setItem(DEV_PREFIX + id, await blobToDataUrl(blob));
    }
    const name = (file.name || "").replace(/\.[^.]+$/, "");
    return { id, name };
  } finally {
    bitmap.close();
  }
}

/** Deletes saved pictures that the library no longer lists. */
export function prunePictures(library) {
  const keep = library.map((x) => x.id);
  if (inTauri) return call("background_prune", { keep }).catch(() => {});
  try {
    for (let i = localStorage.length - 1; i >= 0; i--) {
      const k = localStorage.key(i);
      if (k?.startsWith(DEV_PREFIX) && !keep.includes(k.slice(DEV_PREFIX.length))) localStorage.removeItem(k);
    }
  } catch {
    // ignore
  }
}

function toBase64(bytes) {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

const blobToDataUrl = (blob) =>
  new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(r.result);
    r.onerror = reject;
    r.readAsDataURL(blob);
  });

/* ---------- drawing ---------- */

/** The layer for a pill in `zone` ("left", "center", "right" or null for
 * the single pill), or null when it shows nothing. */
export function layerFor(bg, zone, split) {
  if (!bg.enabled) return null;
  if (bg.scope === "each") {
    // One pill only: the middle part's picture, else the first one set.
    const key = split && zone ? zone : ["center", "left", "right"].find((z) => bg[z].image);
    const l = key && bg[key];
    return l?.image ? l : null;
  }
  return bg.all.image ? bg.all : null;
}

/** CSS for the picture element (`.bgi-img`) of a layer, given its URL. */
export function imageStyle(layer, url) {
  const fit = FITS[layer.fit] ? layer.fit : "cover";
  const size = { cover: "cover", contain: "contain", stretch: "100% 100%", tile: "auto 100%", center: "auto" }[fit];
  const repeat = fit === "tile" ? "repeat" : "no-repeat";
  const pos = `${layer.x}% ${layer.y}%`;
  const filter = [
    layer.blur > 0 ? `blur(${layer.blur}px)` : "",
    layer.saturation !== 1 ? `saturate(${layer.saturation})` : "",
  ]
    .filter(Boolean)
    .join(" ");
  // A blurred picture fades at its edges: grow it a little to hide that.
  const grow = layer.blur > 0 ? 1 + Math.min(0.3, (layer.blur * 2.5) / 100) : 1;
  const scale = (layer.zoom || 1) * grow;
  return [
    `background-image:url("${url}")`,
    `background-size:${size}`,
    `background-repeat:${repeat}`,
    `background-position:${pos}`,
    `opacity:${layer.opacity}`,
    filter ? `filter:${filter}` : "",
    scale !== 1 ? `transform:scale(${scale})` : "",
    `transform-origin:${pos}`,
  ]
    .filter(Boolean)
    .join(";");
}

/** CSS for the tint over the picture (`.bgi-tint`), or "" for none. */
export function tintStyle(layer) {
  const parts = [];
  if (layer.shade < 0) parts.push(`rgba(0,0,0,${(-layer.shade * 0.85).toFixed(2)})`);
  if (layer.shade > 0) parts.push(`rgba(255,255,255,${(layer.shade * 0.8).toFixed(2)})`);
  if (layer.tint && layer.tintAmount > 0) parts.push(`color-mix(in srgb, ${layer.tint} ${Math.round(layer.tintAmount * 100)}%, transparent)`);
  if (!parts.length) return "";
  // Stacked as flat gradients, so one element does both.
  return `background:${parts.map((c) => `linear-gradient(${c},${c})`).join(",")}`;
}
