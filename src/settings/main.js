// The settings window. Every change is saved at once; the dock hears about
// it and redraws. Nothing here needs a "Save" button.

import "./settings.css";
import { call, on, inTauri } from "../lib/tauri.js";
import {
  loadConfig,
  saveConfig,
  onConfigChange,
  defaults,
  normalise,
  CATALOG,
  GROUPS,
  ZONES,
  MAX_BARS,
  makeItem,
  hasApps,
  newUid,
  itemAllowed,
  hasIsland,
  placeIsland,
} from "../lib/config.js";
import { THEMES, themeColors } from "../lib/themes.js";
import { FX_PRESETS, EFFECTS_OFF, presetEffects, matchesPreset } from "../lib/effects.js";
import { BUILTINS, FITS, MAX_LIBRARY, builtinById, layerDefaults, imageUrl, imageStyle, tintStyle, layerFor, addPicture, prunePictures } from "../lib/backgrounds.js";
import { setLang, getLang, t, LANGUAGES } from "../lib/i18n.js";
import { icon } from "../lib/icons.js";
import { escapeHtml, debounce, baseName } from "../lib/util.js";
import { onUpdate, checkForUpdates, installUpdate, readVersion } from "../lib/updates.js";
import { demo } from "../dock/demo.js";
import { scan, prepare, find, markLabel } from "./search.js";

const app = document.getElementById("app");
let config = null;
let section = "general";
let openBar = 0;
let expanded = new Set(); // item uids whose options are open
let autostart = null;
let bgPart = "center"; // which part's picture the Background page edits
let bgBusy = false; // a picture is being added

/* ---------- reading and writing by path ---------- */

const get = (path) => path.split(".").reduce((o, k) => o?.[k], config);

function set(path, value) {
  const keys = path.split(".");
  const last = keys.pop();
  const obj = keys.reduce((o, k) => o[k], config);
  obj[last] = value;
}

const persist = debounce(async () => {
  config = await saveConfig(config);
  flash();
}, 200);

function changed({ rerender = false } = {}) {
  persist();
  if (rerender) render();
}

let flashTimer = 0;
function flash() {
  const el = document.querySelector(".saved");
  if (!el) return;
  el.classList.add("is-on");
  clearTimeout(flashTimer);
  flashTimer = setTimeout(() => el.classList.remove("is-on"), 1200);
}

/* ---------- controls ---------- */

const row = (label, control, hint = "") => `<div class="row"><div class="row-text"><div class="row-label">${label}</div>${hint ? `<div class="row-hint">${hint}</div>` : ""}</div><div class="row-ctl">${control}</div></div>`;

const toggle = (path, value = get(path)) => `<label class="toggle"><input type="checkbox" data-path="${path}" ${value ? "checked" : ""} /><span></span></label>`;

const select = (path, choices, value = get(path)) =>
  `<select class="select" data-path="${path}">${Object.entries(choices)
    .map(([k, v]) => `<option value="${escapeHtml(k)}" ${String(value) === k ? "selected" : ""}>${escapeHtml(t(v))}</option>`)
    .join("")}</select>`;

const range = (path, min, max, step, unit = "", value = get(path)) =>
  `<div class="range-wrap"><input class="range" type="range" data-path="${path}" data-num min="${min}" max="${max}" step="${step}" value="${value}" /><output>${fmt(value, step)}${unit}</output></div>`;

const fmt = (v, step) => (step < 1 ? Number(v).toFixed(step < 0.1 ? 2 : 1) : String(v));

const text = (path, placeholder = "", value = get(path)) => `<input class="input" data-path="${path}" value="${escapeHtml(value)}" placeholder="${escapeHtml(placeholder)}" />`;

const color = (path, fallback, value = get(path)) =>
  `<div class="color-wrap"><input type="color" data-path="${path}" value="${value || fallback}" />
   <button class="ghost ${value ? "" : "is-hidden"}" data-reset="${path}">${t("Theme default")}</button></div>`;

/* ---------- sections ---------- */

const SECTIONS = [
  ["general", "sliders", "General"],
  ["look", "palette", "Appearance"],
  ["motion", "sparkle", "Animations"],
  ["background", "image", "Background picture"],
  ["effects", "wand", "Live effects"],
  ["cat", "cat", "Cat"],
  ["bars", "layers", "Bars & widgets"],
  ["island", "island", "Live Island"],
  ["launcher", "search", "Launcher"],
  ["youtube", "youtube", "YouTube audio"],
  ["hotkeys", "keyboard", "Shortcuts"],
  ["experimental", "flask", "Experimental"],
  ["updates", "download", "Updates & about"],
];

function general() {
  return `<h2>${t("General")}</h2>
    <div class="card">
      ${row(t("Start with Windows"), `<label class="toggle"><input type="checkbox" data-autostart ${autostart ? "checked" : ""} ${autostart == null ? "disabled" : ""} /><span></span></label>`)}
      ${row(t("Language"), select("lang", Object.fromEntries(LANGUAGES.map((l) => [l.id, l.label]))))}
    </div>
    <h3>${t("Place")}</h3>
    <div class="card">
      ${row(t("Screens"), select("shell.monitors", { all: "All screens", primary: "Main screen only" }), t("On every screen the dock takes that screen's taskbar's place."))}
      ${row(t("Screen edge"), select("shell.position", { bottom: "Bottom", top: "Top" }))}
      ${row(t("Distance from the edge"), range("shell.margin", 0, 24, 1, " px"), t("The full width style always sits on the edge."))}
      ${row(t("Bar height"), range("shell.barHeight", 36, 80, 1, " px"))}
    </div>
    <h3>${t("Hiding")}</h3>
    <div class="card">
      ${row(t("Auto-hide"), select("shell.autoHide", { off: "Never", smart: "When a window touches it", always: "Always, show at the screen edge" }))}
      ${row(t("Delay before hiding"), range("behavior.autoHideDelay", 0, 2000, 50, " ms"))}
      ${row(t("Step aside for full-screen apps"), toggle("shell.hideOnFullscreen"), t("Games, videos and presentations get the whole screen."))}
    </div>
    <h3>${t("Using the dock")}</h3>
    <div class="card">
      ${row(t("Mouse wheel switches bars"), toggle("behavior.wheelSwitch"), t("Over an empty part of the dock."))}
      ${row(t("Show bar dots"), toggle("behavior.showBarDots"))}
      ${row(t("Go back to the first bar after"), range("behavior.returnToMain", 0, 120, 5, " s"), t("0 keeps the bar you picked."))}
      ${row(t("Tooltips"), toggle("behavior.tooltips"))}
    </div>
    <h3>${t("Working with Explorer's taskbar")}</h3>
    <div class="card">
      ${row(t("Unread badges on app icons"), toggle("shell.appBadges"), t("The dock takes the badges apps put on their taskbar button. If something in Windows misbehaves while the dock runs, try turning this off."))}
      ${row(t("Background apps open their own menu"), toggle("shell.trayMenus"), t("Experimental. A hidden window of the dock sits in front of Explorer's taskbar, and it can get in the way of copying and pasting files. Off: background apps open the old way."))}
    </div>`;
}

function themeCard(th) {
  const c = themeColors(th, false);
  const on = config.look.theme === th.id;
  return `<button class="theme ${on ? "is-on" : ""}" data-theme="${th.id}">
      <span class="theme-prev" style="background:${th.id === "system" ? "linear-gradient(90deg,#202020 50%,#f3f3f3 50%)" : c.bg}">
        <i style="background:${c.accent === "var(--sys-accent)" ? "#4cc2ff" : c.accent}"></i><i style="background:${c.fg};opacity:.7"></i><i style="background:${c.fg};opacity:.4"></i>
      </span>
      <b>${escapeHtml(th.name)}</b><small>${escapeHtml(t(th.blurb))}</small></button>`;
}

function look() {
  const th = THEMES.find((x) => x.id === config.look.theme) ?? THEMES[1];
  const c = themeColors(th, false);
  const solid = (v) => (/^#/.test(v) ? v : "#202020");
  return `<h2>${t("Appearance")}</h2>
    <div class="themes">${THEMES.map(themeCard).join("")}</div>
    <h3>${t("Shape")}</h3>
    <div class="card">
      ${row(t("Style"), select("look.style", { split: "Three islands", floating: "One floating bar", full: "Edge to edge, like the taskbar" }))}
      ${row(t("Corner roundness"), range("look.radius", 0, 30, 1, " px"))}
      ${row(t("Icon size"), range("look.iconSize", 20, 56, 1, " px"))}
      ${row(t("Space between items"), range("look.gap", 0, 16, 1, " px"))}
      ${row(t("Running indicator"), select("look.indicator", { dot: "Dots", line: "Line", none: "None" }))}
    </div>
    <h3>${t("Colours")}</h3>
    <div class="card">
      ${row(t("Background opacity"), range("look.opacity", 0, 1, 0.01))}
      ${row(t("Background"), color("look.background", solid(c.bg)))}
      ${row(t("Text and icons"), color("look.foreground", solid(c.fg)))}
      ${row(t("Accent"), color("look.accent", solid(c.accent)))}
      ${row(t("Border"), toggle("look.border"))}
      ${row(t("Shadow"), toggle("look.shadow"))}
    </div>
    <h3>${t("Text")}</h3>
    <div class="card">
      ${row(t("Font"), text("look.font", "Segoe UI Variable Text"))}
      ${row(t("Text size"), range("look.fontSize", 10, 16, 1, " px"))}
    </div>
    <h3>${t("Your own CSS")}</h3>
    <div class="card">
      <p class="row-hint">${t("For complete freedom: anything here is added to the dock's styles. Example: .pill { backdrop-filter: none; }")}</p>
      <textarea class="code" data-path="look.customCss" spellcheck="false" placeholder=".cell:hover { transform: rotate(-6deg); }">${escapeHtml(config.look.customCss)}</textarea>
    </div>`;
}

function motion() {
  return `<h2>${t("Animations")}</h2>
    <div class="card">
      ${row(t("Magnify icons under the pointer"), toggle("motion.magnify"))}
      ${row(t("Magnification"), range("motion.magnifyScale", 1.1, 2.2, 0.05, "×"))}
      ${row(t("Magnification reach"), range("motion.magnifyRange", 1, 5, 0.5, ""), t("How many neighbouring icons grow along."))}
      ${row(t("Bounce while an app starts"), toggle("motion.bounce"))}
      ${row(t("Hover effect"), select("motion.hover", { lift: "Lift", glow: "Glow", none: "None" }))}
    </div>
    <div class="card">
      ${row(t("Switching bars"), select("motion.switchStyle", { slide: "Slide", fade: "Fade", zoom: "Zoom", flip: "Flip", rise: "Rise", none: "None" }))}
      ${row(t("Animation speed"), range("motion.speed", 0.5, 2, 0.1, "×"), t("Higher is faster."))}
      ${row(t("Reduce motion"), toggle("motion.reduce"), t("Turns animations off almost entirely."))}
    </div>`;
}

/* ---------- background picture ---------- */

const PARTS = { left: "Left", center: "Middle", right: "Right" };

/** The key of the layer the page edits: "all" or a part. */
const bgKey = () => (config.background.scope === "each" ? bgPart : "all");

function bgCard(image, label, extra = "") {
  const on = config.background[bgKey()].image === image;
  const b = image.startsWith("b:") ? builtinById(image.slice(2)) : null;
  return `<button class="bg-card ${on ? "is-on" : ""}" data-bg-pick="${escapeHtml(image)}" title="${escapeHtml(label)}">
      <span class="bg-thumb ${b?.fit === "tile" ? "is-tile" : ""}" ${image ? `data-thumb="${escapeHtml(image)}"` : ""}>${image ? "" : icon("close")}</span>
      <small>${escapeHtml(label)}</small>${extra}</button>`;
}

/** A small dock with the chosen pictures, drawn like the real one. */
function bgPreviewHtml() {
  const th = THEMES.find((x) => x.id === config.look.theme) ?? THEMES[1];
  const c = themeColors(th, false);
  const bgc = config.look.background || (th.id === "system" ? "#202020" : c.bg);
  const split = config.look.style === "split";
  const pills = split ? ["left", "center", "right"] : [null];
  const icons = { left: 3, center: 6, right: 4 };
  return `<div class="bgp ${split ? "" : "is-one"}" style="--pb:${escapeHtml(bgc)};--po:${config.look.opacity};--pr:${config.look.radius}px">
    ${pills
      .map(
        (z) => `<div class="bgp-pill" data-zone="${z ?? ""}"><span class="bgi"><i class="bgi-img"></i><i class="bgi-tint"></i></span>${"<i class=\"bgp-ic\"></i>".repeat(z ? icons[z] : 11)}</div>`
      )
      .join("")}
  </div>`;
}

let previewVersion = 0;
async function paintPreview() {
  const box = document.querySelector(".bgp");
  if (!box) return;
  const bg = config.background;
  const split = !box.classList.contains("is-one");
  const v = ++previewVersion;
  const pills = [...box.querySelectorAll(".bgp-pill")];
  const layers = pills.map((p) => layerFor({ ...bg, enabled: true }, p.dataset.zone || null, split));
  const urls = await Promise.all(layers.map((l) => (l ? imageUrl(l.image) : "")));
  if (v !== previewVersion) return;
  const span = split && bg.scope === "all" && bg.span;
  const outer = box.getBoundingClientRect();
  pills.forEach((pill, i) => {
    const img = pill.querySelector(".bgi-img");
    const tint = pill.querySelector(".bgi-tint");
    const l = layers[i];
    img.style.cssText = l && urls[i] ? imageStyle(l, urls[i]) : "";
    tint.style.cssText = l && urls[i] ? tintStyle(l) : "";
    img.classList.toggle("is-span", span);
    if (span) {
      const r = pill.getBoundingClientRect();
      img.style.setProperty("--bgi-left", `${(outer.left - r.left).toFixed(1)}px`);
      img.style.setProperty("--bgi-width", `${outer.width.toFixed(1)}px`);
    }
  });
}

async function paintThumbs() {
  for (const el of document.querySelectorAll("[data-thumb]")) {
    const url = await imageUrl(el.dataset.thumb);
    if (url && el.isConnected) el.style.backgroundImage = `url("${url}")`;
  }
}

function backgroundPage() {
  const bg = config.background;
  const off = bg.enabled ? "" : " is-off";
  const key = bgKey();
  const layer = bg[key];
  const p = `background.${key}`;
  const split = config.look.style === "split";
  const own = bg.library
    .map((x) => bgCard(`u:${x.id}`, x.name || t("Your picture"), `<span class="bg-del" data-bg-del="${x.id}" title="${escapeHtml(t("Remove"))}">${icon("close")}</span>`))
    .join("");
  const full = bg.library.length >= MAX_LIBRARY;
  return `<h2>${t("Background picture")}</h2>
    <p class="lead">${t("Put a picture behind your icons: pick one of ours or add your own, for the whole dock or a different one for each part. Live effects play on top of it.")}</p>
    <div class="card">
      ${row(t("Background picture"), toggle("background.enabled"), t("Drawn once and kept: it uses no processor time while the dock is open."))}
    </div>
    <div class="cat-opts${off}">
    ${bgPreviewHtml()}
    <div class="card">
      ${row(t("Picture for"), select("background.scope", { all: "The whole dock", each: "Each part on its own" }))}
      ${bg.scope === "all" && split ? row(t("One picture across the three islands"), toggle("background.span"), t("Like looking at one picture through three windows. Off: each island shows the whole picture.")) : ""}
      ${bg.scope === "each" && !split ? `<p class="row-hint">${t("A picture per part needs the Three islands style (Appearance). With one bar, the middle part's picture is used.")}</p>` : ""}
    </div>
    ${
      bg.scope === "each"
        ? `<div class="tabs bg-parts">${Object.entries(PARTS)
            .map(([z, label]) => `<button class="tab ${z === bgPart ? "is-on" : ""}" data-bg-part="${z}">${t(label)}${bg[z].image ? " •" : ""}</button>`)
            .join("")}
            <button class="tab is-add" data-bg-copy>${icon("layers")} ${t("Use for all parts")}</button></div>`
        : ""
    }
    <h3>${t("Pictures")}</h3>
    <div class="bg-grid" data-bg-drop>
      ${bgCard("", t("None"))}
      <button class="bg-card bg-add ${bgBusy ? "is-busy" : ""}" data-bg-add ${full || bgBusy ? "disabled" : ""}>
        <span class="bg-thumb">${icon(bgBusy ? "restart" : "plus")}</span><small>${bgBusy ? t("Adding…") : t("Add your own")}</small></button>
      ${inTauri ? `<button class="bg-card bg-add" data-bg-wall ${full || bgBusy ? "disabled" : ""}><span class="bg-thumb">${icon("desktop")}</span><small>${t("From my wallpaper")}</small></button>` : ""}
      ${own}
      ${BUILTINS.map((b) => bgCard(`b:${b.id}`, t(b.name))).join("")}
    </div>
    <p class="row-hint fx-note">${t("Drop picture files here too. They are shrunk to screen size and kept in the app's folder, so the originals can move or go.")}${full ? " " + t("Up to {n} of your own; remove one to add another.", { n: MAX_LIBRARY }) : ""}</p>
    ${
      layer.image
        ? `<h3>${t("How it looks")}${bg.scope === "each" ? ` · ${t(PARTS[bgPart])}` : ""}</h3>
    <div class="card">
      ${row(t("Fit"), select(`${p}.fit`, FITS))}
      ${row(t("Across"), range(`${p}.x`, 0, 100, 1, "%"), t("Which part of the picture shows."))}
      ${row(t("Up and down"), range(`${p}.y`, 0, 100, 1, "%"))}
      ${row(t("Zoom"), range(`${p}.zoom`, 1, 3, 0.05, "×"))}
    </div>
    <div class="card">
      ${row(t("Picture opacity"), range(`${p}.opacity`, 0, 1, 0.01), t("Lower lets the theme's colour show through."))}
      ${row(t("Blur"), range(`${p}.blur`, 0, 20, 1, " px"))}
      ${row(t("Darken or lighten"), range(`${p}.shade`, -1, 1, 0.05), t("Below 0 darkens, above lightens: keeps icons and text readable."))}
      ${row(t("Saturation"), range(`${p}.saturation`, 0, 2, 0.05, "×"), t("0 is black and white."))}
      ${row(t("Tint"), color(`${p}.tint`, "#7c9cff"))}
      ${layer.tint ? row(t("Tint strength"), range(`${p}.tintAmount`, 0, 1, 0.05)) : ""}
      <div class="bar-tools"><button class="ghost" data-bg-reset>${icon("reset")} ${t("Reset the look")}</button></div>
    </div>`
        : ""
    }
    </div>`;
}

async function addBackgroundFiles(files) {
  const list = [...files].filter((f) => /^image\//.test(f.type) || /\.(jpe?g|png|webp|gif|bmp|avif)$/i.test(f.name));
  if (!list.length) return;
  bgBusy = true;
  render();
  let last = null;
  let failed = 0;
  for (const file of list) {
    if (config.background.library.length >= MAX_LIBRARY) break;
    try {
      const entry = await addPicture(file);
      if (!config.background.library.some((x) => x.id === entry.id)) config.background.library.push(entry);
      last = entry;
    } catch {
      failed++;
    }
  }
  bgBusy = false;
  if (last) pickBackground(`u:${last.id}`);
  changed({ rerender: true });
  if (failed) alertBox(t("That file couldn't be read as a picture."));
}

function pickBackground(image) {
  const layer = config.background[bgKey()];
  const was = layer.image.startsWith("b:") ? builtinById(layer.image.slice(2)) : null;
  const next = image.startsWith("b:") ? builtinById(image.slice(2)) : null;
  layer.image = image;
  // Patterns tile; going back to a picture fills again.
  if (next?.fit === "tile") layer.fit = "tile";
  else if (image && (was?.fit === "tile" || layer.fit === "tile")) layer.fit = "cover";
  config.background.enabled = true;
}

/* ---------- live effects ---------- */

function presetCard(p) {
  const on = matchesPreset(config.effects, p);
  const [bg, a, b] = p.preview;
  return `<button class="theme fxp-card ${on ? "is-on" : ""}" data-fx-preset="${p.id}">
      <span class="fxp" data-p="${p.id}" style="--pb:${bg};--pa:${a};--pc:${b}"><span class="fxp-fx"></span><i></i><i></i><i></i><i></i></span>
      <b>${escapeHtml(t(p.name))}</b><small>${escapeHtml(t(p.blurb))}</small></button>`;
}

function effectsPage() {
  const fx = config.effects;
  const off = fx.enabled ? "" : " is-off";
  const none = !Object.keys(EFFECTS_OFF).some((k) => typeof EFFECTS_OFF[k] === "boolean" && fx[k]) && fx.notify === "off";
  const sub = (show, html) => (show ? html : "");
  const weatherWidget = config.bars.flatMap((b) => ZONES.flatMap((z) => b.items[z])).find((x) => x.type === "weather" && x.opts.city);
  return `<h2>${t("Live effects")}</h2>
    <p class="lead">${t("Moving backgrounds, glowing edges and icons that come alive. Turn on any you like, or pick an animated theme that combines them.")}</p>
    <div class="card">
      ${row(t("Live effects"), toggle("effects.enabled"), t("They stop by themselves while the dock is hidden, a full-screen app is open or Reduce motion is on, and run on the graphics card."))}
    </div>
    <div class="cat-opts${off}">
    <h3>${t("Animated themes")}</h3>
    <div class="themes fx-presets">
      ${FX_PRESETS.map(presetCard).join("")}
      <button class="theme fxp-card ${none ? "is-on" : ""}" data-fx-preset="none">
        <span class="fxp" data-p="none" style="--pb:#1b1e27;--pa:#7c9cff;--pc:#7c9cff"><span class="fxp-fx"></span><i></i><i></i><i></i><i></i></span>
        <b>${t("Still")}</b><small>${t("Every effect off")}</small></button>
    </div>
    <p class="row-hint fx-note">${t("A theme turns its effects on and the others off; most also change the colours. You can still change each one below.")}</p>
    <h3>${t("Background")}</h3>
    <div class="card">
      ${row(t("Flowing gradient"), toggle("effects.gradient"), t("Colours slowly slide along the bar."))}
      ${row(t("Aurora"), toggle("effects.aurora"), t("Northern lights wave behind the icons."))}
      ${row(t("Floating particles"), toggle("effects.particles"))}
      ${sub(fx.particles, row(t("Particles"), select("effects.particleKind", { dust: "Dust", stars: "Stars", snow: "Snow", leaves: "Leaves" })))}
      ${sub(fx.particles || fx.weather, row(t("How many"), range("effects.amount", 0.5, 2, 0.1, "×")))}
      ${row(t("Shimmer"), toggle("effects.shimmer"), t("A light sweeps over the glass now and then."))}
      ${row(t("Breathe with the wallpaper"), toggle("effects.wallpaper"), t("Takes your wallpaper's colour and slowly glows with it."))}
    </div>
    <h3>${t("Edge and frame")}</h3>
    <div class="card">
      ${row(t("Spinning neon line"), toggle("effects.neon"))}
      ${sub(fx.neon, row(t("Colours"), select("effects.neonColors", { rainbow: "RGB rainbow", accent: "Accent colour" })))}
      ${row(t("Breathing glow"), toggle("effects.breathe"), t("A soft glow that slowly comes and goes."))}
      ${row(t("Edge in the active app's colour"), toggle("effects.appColor"), t("Taken from the icon of the app you're using."))}
      ${row(t("Glitch"), toggle("effects.glitch"), t("A short digital flicker every few seconds."))}
    </div>
    <h3>${t("Icons")}</h3>
    <div class="card">
      ${row(t("Icons float gently"), toggle("effects.float"))}
      ${row(t("Running dots pulse"), toggle("effects.pulse"))}
      ${row(t("On a new notification"), select("effects.notify", { off: "Nothing", bounce: "Jump", shake: "Shake" }))}
      ${row(t("Wave when the pointer arrives"), toggle("effects.wave"), t("The icons ripple outwards from the pointer."))}
    </div>
    <h3>${t("Reacting to things")}</h3>
    <div class="card">
      ${row(t("Equalizer while music plays"), toggle("effects.music"))}
      ${row(t("Colour by the time of day"), toggle("effects.timeOfDay"), t("Dawn, day, sunset and night each have their own tint."))}
      ${row(t("Weather effects"), toggle("effects.weather"), t("Rain, snow, clouds, lightning or sunshine, as it is outside."))}
      ${sub(fx.weather, row(t("City"), text("effects.weatherCity", weatherWidget?.opts.city || t("e.g. Istanbul")), weatherWidget ? t("Empty uses the Weather widget's city.") : ""))}
      ${row(t("Edge colour by the load"), toggle("effects.load"), t("Green when calm, turning red as the computer gets busy."))}
      ${sub(fx.load, row(t("Watch"), select("effects.loadSource", { cpu: "Processor", ram: "Memory", both: "Both" })))}
    </div>
    <h3>${t("Performance")}</h3>
    <div class="card">
      ${row(t("Run effects"), select("effects.when", { always: "Always", hover: "Only while the pointer is on the dock" }), t("Only on hover uses no power at all the rest of the time."))}
      ${row(t("Effect speed"), range("effects.speed", 0.5, 2, 0.1, "×"), t("Higher is faster."))}
      ${row(t("Strength"), range("effects.strength", 0.3, 1.5, 0.05, "×"))}
    </div>
    </div>`;
}

function cat() {
  const c = config.cat;
  const off = c.enabled ? "" : " is-off";
  const rate = { rare: "Rarely", sometimes: "Sometimes", often: "Often" };
  return `<h2>${t("Cat")}</h2>
    <p class="lead">${t("A little cat lives on your dock. It walks around, naps, plays with the pointer and tells you things now and then. Right-click it for more.")}</p>
    <div class="card">
      ${row(t("Show the cat"), toggle("cat.enabled"), t("Shortcut: {key}. Right-click the cat to hide it too.", { key: escapeHtml(config.hotkeys.toggleCat || "—") }))}
    </div>
    <div class="cat-opts${off}">
    <h3>${t("Looks")}</h3>
    <div class="card">
      ${row(t("Name"), text("cat.name", "Tarçın"))}
      ${row(t("Fur"), select("cat.fur", { ginger: "Ginger tabby", grey: "Grey", black: "Black", white: "White", brown: "Brown" }))}
      ${row(t("Size"), range("cat.size", 0.6, 1.6, 0.1, "×"))}
    </div>
    <h3>${t("What it does")}</h3>
    <div class="card">
      ${row(t("Walks around the dock"), toggle("cat.roam"), t("From island to island, hopping over the gaps."))}
      ${row(t("Naps when left alone"), toggle("cat.sleep"))}
      ${row(t("Reacts to the pointer"), toggle("cat.hover"), t("Looks at it, wakes up, purrs when you rest the pointer on it."))}
      ${row(t("Plays"), toggle("cat.play"), t("Chases a pointer that darts past, does tricks when clicked, can be picked up and moved."))}
      ${row(t("Notices the computer"), toggle("cat.system"), t("Gets tired when the processor is busy, worries about a low battery, dances to music."))}
      ${row(t("Break reminders"), select("cat.breaks", { 0: "Off", 30: "Every 30 minutes", 45: "Every 45 minutes", 60: "Every hour", 90: "Every 90 minutes" }), t("The cat stretches and tells you to take a break."))}
    </div>
    <h3>${t("Talking")}</h3>
    <div class="card">
      ${row(t("Speech bubbles"), toggle("cat.bubbles"))}
      ${row(t("How often it talks"), select("cat.bubbleRate", rate))}
    </div>
    <h3>${t("Sounds")}</h3>
    <div class="card">
      ${row(t("Meows"), toggle("cat.sound"), t("Made on the spot, no sound files."))}
      ${row(t("How often it meows by itself"), select("cat.meowRate", rate), t("It also meows when you click it."))}
      ${row(t("Purrs when petted"), toggle("cat.purr"))}
      ${row(t("Volume"), range("cat.volume", 0, 1, 0.05))}
      ${row(t("Quiet at night"), toggle("cat.quietNight"), t("No sounds of its own between 23:00 and 08:00."))}
      ${row(t("Try it"), `<button class="ghost" data-cat-meow>${icon("volume")} ${t("Meow")}</button>`)}
    </div>
    </div>`;
}

/* ---------- bars ---------- */

function itemRow(item, zone, index, bar) {
  const meta = CATALOG[item.type];
  const opts = Object.entries(meta.options ?? {});
  const open = expanded.has(item.uid);
  const appsCount = config.bars.reduce((n, b) => n + ZONES.reduce((m, z) => m + b.items[z].filter((x) => x.type === "apps").length, 0), 0);
  const locked = item.type === "apps" && appsCount <= 1;
  const list = bar.items[zone];
  return `<div class="item ${open ? "is-open" : ""}" data-uid="${item.uid}" data-zone="${zone}" draggable="true">
      <div class="item-head">
        <span class="item-drag">${icon("drag")}</span>
        <span class="item-ic">${icon(meta.icon)}</span>
        <span class="item-name">${escapeHtml(t(meta.label))}${item.type === "apps" && item.opts.pinned.length ? ` <em>${t("{n} pinned", { n: item.opts.pinned.length })}</em>` : ""}${itemAllowed(config, item.type) ? "" : ` <em>${CATALOG[item.type].experimental ? t("Experimental, turned off") : t("Turned off")}</em>`}</span>
        <span class="item-btns">
          <button class="icon-btn" data-move="-1" ${index === 0 ? "disabled" : ""} title="${t("Move left")}">${icon("left")}</button>
          <button class="icon-btn" data-move="1" ${index === list.length - 1 ? "disabled" : ""} title="${t("Move right")}">${icon("right")}</button>
          ${opts.length ? `<button class="icon-btn ${open ? "is-on" : ""}" data-expand title="${t("Options")}">${icon("gear")}</button>` : ""}
          <button class="icon-btn" data-remove ${locked ? `disabled title="${t("One bar must always show the open apps.")}"` : `title="${t("Remove")}"`}>${icon("close")}</button>
        </span>
      </div>
      ${open ? `<div class="item-opts">${opts.map(([k, o]) => optionRow(item, k, o)).join("")}</div>` : ""}
    </div>`;
}

function optionRow(item, key, o) {
  const path = `@${item.uid}.${key}`;
  const v = item.opts[key];
  switch (o.type) {
    case "bool":
      return row(t(o.label), toggle(path, v));
    case "number":
      return row(t(o.label), range(path, o.min, o.max, o.step, o.unit ? ` ${o.unit}` : "", v));
    case "select":
      return row(t(o.label), select(path, o.choices, v));
    case "text":
      return row(t(o.label), text(path, o.placeholder ? t(o.placeholder) : "", v));
    case "list":
      return key === "pinned" ? pinnedEditor(item) : launcherEditor(item);
    default:
      return "";
  }
}

function pinnedEditor(item) {
  const pins = item.opts.pinned;
  return `<div class="list-editor">
      <div class="row-label">${t("Pinned apps")}</div>
      ${pins.length ? "" : `<p class="row-hint">${t("Nothing pinned yet. Add apps here, or right-click a running app on the dock and choose “Pin to the dock”.")}</p>`}
      ${pins
        .map(
          (p, i) => `<div class="list-row" data-pin="${i}"><span>${escapeHtml(p.name || baseName(p.path || p.id))}</span><small>${escapeHtml(p.kind === "folder" ? `${t("Folder")} · ${p.apps.map((a) => a.name).join(", ")}` : p.path || p.id)}</small>
          <button class="icon-btn" data-pin-move="-1" ${i === 0 ? "disabled" : ""}>${icon("up")}</button>
          <button class="icon-btn" data-pin-move="1" ${i === pins.length - 1 ? "disabled" : ""}>${icon("down")}</button>
          <button class="icon-btn" data-pin-del>${icon("close")}</button></div>`
        )
        .join("")}
      <div class="list-add"><button class="ghost" data-pick-app="${item.uid}">${icon("plus")} ${t("Add from installed apps")}</button>
      <button class="ghost" data-pin-path="${item.uid}">${icon("file")} ${t("Add a program by path")}</button></div>
    </div>`;
}

function launcherEditor(item) {
  const entries = item.opts.entries;
  return `<div class="list-editor">
      <div class="row-label">${t("Shortcuts")}</div>
      <p class="row-hint">${t("A program, file, folder, web address or Windows location (shell:Downloads, ms-settings:display…).")}</p>
      ${entries
        .map(
          (e, i) => `<div class="list-row is-edit" data-entry="${i}">
          <input class="input" data-entry-field="name" value="${escapeHtml(e.name || "")}" placeholder="${t("Name")}" />
          <input class="input is-wide" data-entry-field="target" value="${escapeHtml(e.target || "")}" placeholder="C:\\…, https://…" />
          <input class="input" data-entry-field="args" value="${escapeHtml(e.args || "")}" placeholder="${t("Arguments")}" />
          <button class="icon-btn" data-entry-del>${icon("close")}</button></div>`
        )
        .join("")}
      <div class="list-add"><button class="ghost" data-entry-add="${item.uid}">${icon("plus")} ${t("Add shortcut")}</button>
      <button class="ghost" data-pick-app-launcher="${item.uid}">${icon("apps")} ${t("Add from installed apps")}</button></div>
    </div>`;
}

function bars() {
  const bar = config.bars[openBar] ?? config.bars[0];
  const tabs = config.bars
    .map((b, i) => `<button class="tab ${i === openBar ? "is-on" : ""}" data-bar-tab="${i}">${escapeHtml(b.name)}</button>`)
    .join("");
  return `<h2>${t("Bars & widgets")}</h2>
    <p class="lead">${t("The dock has up to three bars. Switch between them with the mouse wheel, the dots or the shortcuts. Each bar has a left, middle and right part; put anything anywhere. One bar always shows the open apps.")}</p>
    <div class="tabs">${tabs}${config.bars.length < MAX_BARS ? `<button class="tab is-add" data-bar-add>${icon("plus")} ${t("Add bar")}</button>` : ""}</div>
    <div class="card bar-card">
      ${row(t("Name"), `<input class="input" data-bar-name value="${escapeHtml(bar.name)}" />`)}
      <div class="bar-tools">
        <button class="ghost" data-bar-move="-1" ${openBar === 0 ? "disabled" : ""}>${icon("left")} ${t("Move earlier")}</button>
        <button class="ghost" data-bar-move="1" ${openBar === config.bars.length - 1 ? "disabled" : ""}>${t("Move later")} ${icon("right")}</button>
        <button class="ghost" data-bar-dup ${config.bars.length >= MAX_BARS ? "disabled" : ""}>${icon("layers")} ${t("Duplicate")}</button>
        <button class="ghost is-danger" data-bar-del ${config.bars.length <= 1 ? "disabled" : ""}>${icon("trash")} ${t("Delete bar")}</button>
      </div>
    </div>
    <div class="zones">${ZONES.map(
      (z) => `<div class="zone-col" data-drop="${z}">
        <div class="zone-head">${t({ left: "Left", center: "Middle", right: "Right" }[z])}</div>
        ${bar.items[z].map((item, i) => itemRow(item, z, i, bar)).join("")}
        <button class="add-item" data-add-to="${z}">${icon("plus")} ${t("Add")}</button>
      </div>`
    ).join("")}</div>`;
}

const hk = (path, label, hint = "") =>
  row(label, `<div class="hk"><input class="input hk-input" data-hotkey="${path}" value="${escapeHtml(get(path))}" placeholder="${t("Click, then press keys")}" readonly /><button class="icon-btn" data-hk-clear="${path}" title="${t("Clear")}">${icon("close")}</button></div>`, hint);

let paletteStatus = null;

function launcher() {
  const off = config.palette.enabled ? "" : " is-off";
  const taken = paletteStatus && !paletteStatus.hotkeyOk && config.palette.enabled && config.hotkeys.openLauncher;
  return `<h2>${t("Launcher")}</h2>
    <p class="lead">${t("Dynamic Launcher finds apps, open windows, Windows settings and dock commands as you type, does sums and searches the web. It learns what you pick and puts it first next time.")}</p>
    <div class="card">
      ${row(t("Dynamic Launcher"), toggle("palette.enabled"))}
      ${hk("hotkeys.openLauncher", t("Shortcut"), t("Alt+Space by default. The dock's launcher button opens it too."))}
      ${
        taken
          ? `<div class="warn-box">${icon("info")}<div><b>${t("{key} is taken", { key: escapeHtml(config.hotkeys.openLauncher) })}</b><p>${t("Another app (PowerToys Run, for one) already uses this shortcut, so it can't open Dynamic Launcher.")}</p>
              <div class="warn-btns"><button class="ghost" data-launcher-key="Ctrl+Alt+Space">${t("Use {key}", { key: "Ctrl+Alt+Space" })}</button><button class="ghost" data-launcher-key="Ctrl+Shift+Space">${t("Use {key}", { key: "Ctrl+Shift+Space" })}</button></div></div></div>`
          : ""
      }
    </div>
    <div class="cat-opts${off}">
    <h3>${t("Look")}</h3>
    <div class="card">
      ${row(t("Launcher opacity"), range("palette.opacity", 0.3, 1, 0.01), t("Only the launcher. The dock and its panels keep their own opacity (Appearance)."))}
    </div>
    <h3>${t("What it searches")}</h3>
    <div class="card">
      ${row(t("Apps"), `<span class="row-hint">${t("Always")}</span>`, t("Everything in Start, and the Shortcuts widget's entries."))}
      ${row(t("Open windows"), toggle("palette.windows"), t("Type w and a space to search only windows."))}
      ${row(t("Windows settings and tools"), toggle("palette.settings"), t("Display, Wi-Fi, Bluetooth, Device Manager…"))}
      ${row(t("Commands"), toggle("palette.commands"), t("Lock, sleep, shut down, empty the Recycle Bin, switch bars, hide the cat… Type > for commands only."))}
      ${row(t("Calculator"), toggle("palette.calc"), t("Type a sum: 12*(3+4), 2^10, 200*15%, sqrt(2). The answer shows as you type."))}
      ${row(t("Web search"), toggle("palette.web"), t("The last row searches the web. Type ? for the web only."))}
      ${row(t("Search engine"), select("palette.webEngine", { google: "Google", bing: "Bing", duckduckgo: "DuckDuckGo", yandex: "Yandex" }))}
      ${row(t("Unit converter"), toggle("palette.units"), t("10 km to mi, 72f c, 5 gb mb, 1,5 saat dakika. The answer shows as you type."))}
      ${row(t("Widget commands"), `<span class="row-hint">${t("With commands")}</span>`, t("timer 10m, note buy milk, todo pay rent, vol 30, mute, play, next."))}
    </div>
    <h3>${t("Files")}</h3>
    <div class="card">
      ${row(t("Search files"), toggle("palette.files.enabled"), t("Type f and a space for files only. Folders are watched, so new files show up at once."))}
      ${row(t("Recently opened files"), toggle("palette.files.recent"))}
      <div class="list-editor">
        <div class="row-label">${t("Folders")}</div>
        <div class="list-row"><span>${t("Desktop")}</span><small>${t("Always")}</small></div>
        <div class="list-row"><span>${t("Downloads")}</span><small>${t("Always")}</small></div>
        ${config.palette.files.folders
          .map((f, i) => `<div class="list-row" data-folder="${i}"><span>${escapeHtml(baseName(f) || f)}</span><small>${escapeHtml(f)}</small><button class="icon-btn" data-folder-del>${icon("close")}</button></div>`)
          .join("")}
        <div class="list-add"><button class="ghost" data-folder-add>${icon("plus")} ${t("Add a folder")}</button></div>
      </div>
    </div>
    <h3>${t("Your commands")}</h3>
    <div class="card">
      <div class="list-editor">
        <p class="row-hint">${t("Run anything by name. What you type after the name goes in place of {q}, or at the end.")}</p>
        ${config.palette.scripts
          .map(
            (c, i) => `<div class="list-row is-line" data-script="${i}">
            <input class="input" data-script-field="name" value="${escapeHtml(c.name || "")}" placeholder="${t("Name")}" />
            <input class="input is-wide" data-script-field="command" value="${escapeHtml(c.command || "")}" placeholder="git -C C:\\code\\app pull" />
            <select class="select" data-script-field="shell">${["powershell", "cmd", "program"].map((x) => `<option value="${x}" ${(c.shell || "powershell") === x ? "selected" : ""}>${t({ powershell: "PowerShell", cmd: "Command Prompt", program: "Program" }[x])}</option>`).join("")}</select>
            <label class="mini-check" title="${t("Keep the window open")}"><input type="checkbox" data-script-field="keepOpen" ${c.keepOpen ? "checked" : ""} />${t("Keep open")}</label>
            <button class="icon-btn" data-script-del>${icon("close")}</button></div>`
          )
          .join("")}
        <div class="list-add"><button class="ghost" data-script-add>${icon("plus")} ${t("Add a command")}</button></div>
      </div>
    </div>
    <h3>${t("Search keywords")}</h3>
    <div class="card">
      <div class="list-editor">
        <p class="row-hint">${t("Type a keyword, a space and what to look for: yt lo-fi searches YouTube. {q} marks where the search goes.")}</p>
        ${config.palette.keywords
          .map(
            (k, i) => `<div class="list-row is-line" data-kw="${i}">
            <input class="input is-key" data-kw-field="key" value="${escapeHtml(k.key || "")}" placeholder="yt" />
            <input class="input" data-kw-field="name" value="${escapeHtml(k.name || "")}" placeholder="${t("Name")}" />
            <input class="input is-wide" data-kw-field="url" value="${escapeHtml(k.url || "")}" placeholder="https://…?q={q}" />
            <button class="icon-btn" data-kw-del>${icon("close")}</button></div>`
          )
          .join("")}
        <div class="list-add"><button class="ghost" data-kw-add>${icon("plus")} ${t("Add a keyword")}</button><button class="ghost" data-kw-reset>${icon("reset")} ${t("Default keywords")}</button></div>
      </div>
    </div>
    <h3>${t("Speed and memory")}</h3>
    <div class="card">
      ${row(t("Keep it ready"), toggle("palette.keepReady"), t("Opens at once, for about 20 MB of memory. Turned off, it starts when asked for (a little slower) and frees the memory when closed."))}
      ${row(t("What it learned"), `<button class="ghost" data-launcher-forget>${icon("trash")} ${t("Forget")}</button>`, t("Which results you pick, kept on this computer only."))}
    </div>
    </div>`;
}

/* ---------- YouTube audio ---------- */

let yt = null; // the player's state, from Rust

function youtubePage() {
  const y = yt || {};
  const tl = y.tools || {};
  const on = config.youtube.enabled;
  const light = config.youtube.engine !== "official";
  let tools;
  if (tl.busy) tools = t("Getting {what} ready… {percent}%", { what: tl.step === "deno" ? "Deno" : "yt-dlp", percent: tl.percent || 0 });
  else if (tl.error) tools = t("Couldn't get the helpers: {error}", { error: tl.error });
  else if (tl.installed) tools = tl.version ? t("Ready (yt-dlp {version})", { version: tl.version }) : t("Ready");
  else tools = t("Not downloaded yet. The first link downloads them.");
  const signed = y.signedIn == null ? t("Unknown until something plays") : y.signedIn ? t("Signed in") : t("Not signed in: YouTube may play ads");
  return `<h2>${t("YouTube audio")}</h2>
    <p class="lead">${t("Podcasts, talks and stand-up as sound only: paste a YouTube link into the YouTube widget and it plays from the dock, with no browser tab. Pause, skip and seek from the dock or with your keyboard's media keys.")}</p>
    <div class="card">
      ${row(t("YouTube audio"), toggle("youtube.enabled"), t("Add the YouTube audio widget to a bar in Bars & widgets."))}
    </div>
    <div class="cat-opts${on ? "" : " is-off"}">
    <h3>${t("How it plays")}</h3>
    <div class="card">
      ${row(t("Engine"), select("youtube.engine", { light: "Light (recommended)", official: "Official (YouTube player)" }), light ? t("yt-dlp finds the video's sound and Windows' own player plays it: about 20 MB while playing, nothing while idle. No ads, since ads come with YouTube's player.") : t("YouTube's own player in a hidden window, signed in with your account: Premium, history and Watch Later work as usual. Uses 200–400 MB while playing."))}
      ${row(t("Continue where I left off"), toggle("youtube.resume"), t("Each video remembers where it stopped, on this computer only."))}
      ${row(t("Speed"), select("youtube.rate", { 0.75: "0.75×", 1: "1×", 1.25: "1.25×", 1.5: "1.5×", 1.75: "1.75×", 2: "2×" }))}
    </div>
    ${
      light
        ? `<h3>${t("Helpers")}</h3>
    <div class="card">
      ${row("yt-dlp + Deno", `<span class="row-hint">${escapeHtml(tools)}</span>`, t("Open source programs from their official GitHub pages, checked against their published checksums. yt-dlp updates itself once a day, since YouTube changes often."))}
      <div class="bar-tools">
        <button class="ghost" data-yt-install ${tl.busy || !inTauri ? "disabled" : ""}>${icon("download")} ${tl.installed ? t("Check again") : t("Download now")}</button>
        <button class="ghost is-danger" data-yt-remove ${!tl.installed || tl.busy ? "disabled" : ""}>${icon("trash")} ${t("Remove them")}</button>
      </div>
    </div>
    <h3>${t("When YouTube asks if you're a bot")}</h3>
    <div class="card">
      ${row(
        t("Sign in with"),
        select("youtube.cookies", { official: "My sign-in in the dock (recommended)", firefox: "Firefox", none: "Nothing" }),
        t("Usually no sign-in is needed. When YouTube asks to confirm you're not a bot, the dock first tries again without one; only if that fails it uses this sign-in, for that one link.")
      )}
      ${
        config.youtube.cookies === "official"
          ? `${row(t("Sign in to YouTube"), `<button class="ghost" data-yt-signin ${inTauri ? "" : "disabled"}>${t("Sign in")}</button>`, t("Opens Google's sign-in page in a window of its own. Close it when you're done; the sign-in is kept for the YouTube window only."))}`
          : config.youtube.cookies === "firefox"
            ? `<p class="row-hint">${t("Firefox must be signed in to YouTube. Chrome and Edge keep their sign-ins locked, so they can't be used.")}</p>`
            : ""
      }
    </div>`
        : `<h3>${t("Your YouTube account")}</h3>
    <div class="card">
      ${row(t("Sign in to YouTube"), `<button class="ghost" data-yt-signin ${inTauri ? "" : "disabled"}>${t("Sign in")}</button>`, t("Opens Google's sign-in page in a window of its own. Close it when you're done; the sign-in is kept for the YouTube window only."))}
      ${row(t("Account"), `<span class="row-hint">${escapeHtml(signed)}</span>`)}
    </div>`
    }
    <h3>${t("Good to know")}</h3>
    <div class="card">
      <p class="row-hint">${t("YouTube's terms ask that videos are watched in YouTube's own player. The light engine plays the sound outside it, so use it for your own listening, and keep YouTube Premium if you can: it supports the creators and allows listening in the background. The official engine is YouTube's player itself.")}</p>
    </div>
    </div>`;
}

function islandPage() {
  const i = config.island;
  return `<h2>${t("Live Island")}</h2>
    <p class="lead">${t("A small black capsule on the dock that changes shape with what's going on. Click it and it grows to show its buttons.")}</p>
    <div class="card">
      ${row(t("Use Live Island"), toggle("island.enabled"), t("While it is off the dock stays exactly as it is and nothing of it runs."))}
      ${
        i.enabled && !hasIsland(config)
          ? row(t("It isn't on any bar"), `<button class="ghost" data-place-island>${icon("plus")} ${t("Put it on the dock")}</button>`)
          : row(t("Place"), `<button class="ghost" data-section="bars">${icon("layers")} ${t("Bars & widgets")}</button>`, t("It's a widget: move it to any bar and part. At the start of the right part it grows without moving your icons."))
      }
    </div>
    <div class="cat-opts${i.enabled ? "" : " is-off"}">
    <h3>${t("What it shows")}</h3>
    <div class="card">
      ${row(t("Music and YouTube audio"), toggle("island.media"))}
      ${row(t("Timers"), toggle("island.timer"))}
      ${row(t("Stopwatches"), toggle("island.stopwatch"))}
      ${row(t("Hide widgets that show the same thing"), toggle("island.hideDuplicates"), t("While the island shows a song, Now playing and YouTube audio on the same bar step aside. They come back by themselves."))}
    </div>
    <h3>${t("Looks")}</h3>
    <div class="card">
      ${row(t("With nothing going on"), select("island.idle", { dot: "A small dot", hide: "Hidden" }))}
      ${row(t("Coloured glow"), toggle("island.glow"))}
    </div>
    </div>`;
}

function experimentalPage() {
  const e = config.experimental;
  const widget = (name) => t("Then add the {name} widget to a bar in Bars & widgets.", { name: t(name) });
  return `<h2>${t("Experimental")}</h2>
    <p class="lead">${t("New features that are still being tried out. Each one is off until you turn it on, and while it is off nothing of it runs. None of them reads or changes the clipboard.")}</p>
    <h3>${t("Microphone and camera")}</h3>
    <div class="card">
      ${row(t("Show apps using the microphone or camera"), toggle("experimental.privacy"), `${t("An orange dot while an app uses the microphone, a green one for the camera. Read from the list Windows keeps for its privacy settings, which isn't an official interface, so an app can be missed or shown a little late.")} ${widget("Microphone and camera")}`)}
    </div>
    <h3>${t("Volume, Caps Lock and language pill")}</h3>
    <div class="card">
      ${row(t("Show a pill over the dock"), toggle("experimental.hud"), t("For a moment when the volume changes, Caps Lock, Num Lock or Scroll Lock goes on or off, or the keyboard language changes."))}
      <div class="cat-opts${e.hud ? "" : " is-off"}">
        ${row(t("Volume"), toggle("experimental.hudVolume"))}
        ${row(t("Lock keys (Caps, Num, Scroll)"), toggle("experimental.hudCaps"), t("Checked five times a second; the dock doesn't watch the keyboard. For a lasting sign, add the Lock keys widget."))}
        ${row(t("Keyboard language"), toggle("experimental.hudLang"))}
        ${row(t("Where"), select("experimental.hudPosition", { center: "Over the middle of the dock", volume: "Over the Volume widget" }))}
        ${row(t("On which screens"), select("experimental.hudScreens", { primary: "Main screen only", all: "Every screen with a dock" }), t("Which screens have a dock is set in General > Screens."))}
      </div>
      ${row(t("Hide Windows' own volume display"), toggle("experimental.hideWindowsVolume"), t("So only the dock's pill shows when you press the volume keys. Windows has no setting for this, so the dock moves Windows' display out of sight; it comes back when you turn this off or close the dock. It may stay visible the very first time after Windows starts, and brightness or media flyouts that share it may be hidden too."))}
    </div>
    <h3>${t("Bluetooth devices")}</h3>
    <div class="card">
      ${row(t("Show Bluetooth devices and batteries"), toggle("experimental.bluetooth"), `${t("Mice, keyboards, game pads and headphones, with the battery when the device tells Windows. A pill when one connects or disconnects, and one warning when a battery drops below 15%.")} ${widget("Bluetooth")}`)}
    </div>
    <h3>${t("File shelf")}</h3>
    <div class="card">
      ${row(t("File shelf"), toggle("experimental.shelf"), `${t("Drop files or folders on the Shelf widget, drag them out again later. It can zip them or make a smaller copy of a picture; your original files are never changed.")} ${widget("Shelf")}`)}
    </div>`;
}

function hotkeys() {
  return `<h2>${t("Shortcuts")}</h2>
    <p class="lead">${t("Work anywhere in Windows. Click a box and press the keys you want; Backspace clears it.")}</p>
    <div class="card">
      ${hk("hotkeys.nextBar", t("Next bar"))}
      ${hk("hotkeys.previousBar", t("Previous bar"))}
      ${hk("hotkeys.bar1", t("First bar"))}
      ${hk("hotkeys.bar2", t("Second bar"))}
      ${hk("hotkeys.bar3", t("Third bar"))}
      ${hk("hotkeys.toggleDock", t("Hide or show the dock"))}
      ${hk("hotkeys.toggleCat", t("Hide or show the cat"))}
      ${hk("hotkeys.toggleFps", t("Start or stop the FPS counter"))}
      ${hk("hotkeys.toggleFpsOverlay", t("Show or hide the FPS counter on the screen"))}
      ${hk("hotkeys.openLauncher", t("Open Dynamic Launcher"))}
    </div>`;
}

let update = { status: "idle", version: "" };
function updates() {
  const s = update;
  const status = {
    idle: "",
    checking: t("Checking…"),
    latest: t("You're on the latest version."),
    available: t("Version {version} is available.", { version: s.next }),
    installing: t("Downloading… {percent}%", { percent: s.progress }),
    error: t("Couldn't check for updates: {error}", { error: s.error }),
  }[s.status];
  return `<h2>${t("Updates & about")}</h2>
    <div class="card">
      ${row(t("Version"), `<b>${escapeHtml(s.version || "…")}</b><button class="ghost" data-whats-new ${inTauri ? "" : "disabled"}>${t("What's new")}</button>`)}
      ${row(t("Check for updates at start-up"), toggle("updates.auto"))}
      <div class="update-line"><span>${escapeHtml(status || "")}${s.error && s.status === "available" ? `<br><small>${escapeHtml(s.error)}</small>` : ""}</span>
        ${s.status === "available" ? `<button class="primary" data-install>${t("Install and restart")}</button>` : `<button class="ghost" data-check ${s.status === "checking" || !inTauri ? "disabled" : ""}>${t("Check now")}</button>`}</div>
      ${inTauri ? "" : `<p class="row-hint">${t("Updates work in the desktop app only.")}</p>`}
    </div>
    <h3>${t("Your settings")}</h3>
    <div class="card">
      <div class="bar-tools">
        <button class="ghost" data-export>${icon("download")} ${t("Export to a file")}</button>
        <button class="ghost" data-import>${icon("file")} ${t("Import from a file")}</button>
        <button class="ghost is-danger" data-reset-all>${icon("reset")} ${t("Reset everything")}</button>
      </div>
    </div>
    <h3>${t("If something goes wrong")}</h3>
    <div class="card">
      ${row(t("Show the Windows taskbar for now"), `<button class="ghost" data-pause>${t("Show it")}</button>`, t("Until the dock restarts. The tray icon has the same switch."))}
      ${row(t("Quit Dynamic Dock"), `<button class="ghost is-danger" data-quit>${t("Quit")}</button>`, t("The Windows taskbar comes back right away."))}
    </div>
    <p class="about">Dynamic Dock · ${t("Open source, MIT or Apache-2.0")} · <a href="https://github.com/cyrionp/dynamic-dock" target="_blank">github.com/cyrionp/dynamic-dock</a></p>`;
}

/* ---------- page ---------- */

const PAGES = { general, look, motion, background: backgroundPage, effects: effectsPage, cat, bars, island: islandPage, launcher, youtube: youtubePage, hotkeys, experimental: experimentalPage, updates };

function render() {
  const scroll = document.querySelector(".content")?.scrollTop ?? 0;
  const typing = document.activeElement?.matches("[data-search]") ? document.activeElement.selectionStart : null;
  const body = query ? resultsHtml() : PAGES[section]();
  app.innerHTML = `<nav class="side">
      <div class="brand"><span class="logo"></span><div><b>Dynamic Dock</b><small>${t("Settings")}</small></div></div>
      <div class="find ${query ? "is-on" : ""}">${icon("search")}<input class="input" type="text" data-search value="${escapeHtml(query)}" placeholder="${t("Search settings")}" aria-label="${t("Search settings")}" spellcheck="false" autocomplete="off" /><kbd>Ctrl F</kbd><button class="icon-btn" data-search-clear title="${t("Clear")}">${icon("close")}</button></div>
      ${SECTIONS.map(([id, ic, label]) => `<button class="nav ${id === section && !query ? "is-on" : ""}" data-section="${id}">${icon(ic)}<span>${t(label)}</span></button>`).join("")}
      <span class="saved">${icon("check")} ${t("Saved")}</span>
    </nav>
    <main class="content">${body}</main>`;
  const content = document.querySelector(".content");
  content.scrollTop = scroll;
  if (typing != null) {
    const box = document.querySelector("[data-search]");
    box.focus();
    box.setSelectionRange(typing, typing);
  }
  if (section === "background" && !query) {
    paintPreview();
    paintThumbs();
  }
}

/* ---------- search ---------- */

let query = "";
let index = null; // built when a search starts, dropped when it ends
let hits = [];
let picked = 0;

/** Settings that only show after another one is changed: they are found too. */
function hiddenSteps() {
  const bg = `background.${bgKey()}`;
  return [
    ...["particles", "neon", "weather", "load"].map((k) => ["effects", `effects.${k}`, true]),
    ["background", "background.scope", config.background.scope === "each" ? "all" : "each"],
    get(`${bg}.image`) ? ["background", `${bg}.tint`, "#7c9cff"] : ["background", `${bg}.image`, `b:${BUILTINS[0].id}`, "Pictures"],
    ["youtube", "youtube.engine", config.youtube.engine === "official" ? "light" : "official"],
    ["youtube", "youtube.cookies", "official"],
  ];
}

/** A page's entries, with their English names beside them. */
function readPage(id) {
  const read = () => {
    const box = document.createElement("template");
    box.innerHTML = PAGES[id]();
    return scan(box.content, id);
  };
  const own = read();
  if (getLang() === "en") return own.map((e) => prepare(e));
  setLang("en");
  try {
    const en = read();
    return own.map((e, i) => prepare(e, en[i]));
  } finally {
    setLang(config.lang);
  }
}

function buildIndex() {
  const all = new Map();
  const add = (e) => !all.has(e.id) && all.set(e.id, e);
  for (const [id] of SECTIONS) readPage(id).forEach(add);

  const real = config;
  for (const [id, path, value, heading] of hiddenSteps()) {
    const label = heading ? t(heading) : "";
    try {
      config = structuredClone(real);
      set(path, value);
      for (const e of readPage(id)) add({ ...e, needs: { path, label } });
    } finally {
      config = real;
    }
  }

  for (const [type, m] of Object.entries(CATALOG)) {
    if (!itemAllowed(config, type)) continue;
    const entry = (tr) => ({
      id: `widget|${type}`,
      section: "bars",
      kind: "widget",
      type,
      page: tr("Bars & widgets"),
      group: tr("Widget"),
      label: tr(m.label),
      hint: tr(m.blurb),
      options: Object.values(m.options ?? {}).map((o) => tr(o.label)),
    });
    add(prepare(entry(t), entry((s) => s)));
  }
  return [...all.values()];
}

/** Where a widget is: the open bar first, then the others. */
function placedWidget(type) {
  const order = [openBar, ...config.bars.keys()];
  for (const i of order) {
    const item = ZONES.flatMap((z) => config.bars[i]?.items[z] ?? []).find((x) => x.type === type);
    if (item) return { bar: i, item };
  }
  return null;
}

function hitHtml(e, i) {
  const ic = e.kind === "widget" ? CATALOG[e.type].icon : SECTIONS.find(([id]) => id === e.section)[1];
  let where = [e.kind === "page" ? "" : e.page, e.group].filter(Boolean).join(" › ");
  if (e.kind === "widget") {
    const at = placedWidget(e.type);
    where = `${e.page} › ${at ? config.bars[at.bar].name : t("Add to the bar")}`;
  }
  const row = e.needs?.label || (e.needs && textOfRow(e));
  return `<button class="hit ${i === picked ? "is-on" : ""}" data-hit="${i}">
      <span class="hit-ic">${icon(ic)}</span>
      <span class="hit-text"><b>${markLabel(e.label, query)}</b>${e.hint ? `<small>${escapeHtml(e.hint)}</small>` : ""}${row ? `<small class="hit-needs">${escapeHtml(t("Shows up once you change “{name}”.", { name: row }))}</small>` : ""}</span>
      ${where ? `<span class="hit-where">${escapeHtml(where)}</span>` : ""}</button>`;
}

/** The name of the setting that brings a hidden one up. */
const textOfRow = (e) => index.find((x) => x.path === e.needs.path && !x.needs)?.label ?? "";

function resultsHtml() {
  index ??= buildIndex();
  hits = find(index, query);
  picked = Math.min(picked, Math.max(0, hits.length - 1));
  if (!hits.length) return `<h2>${t("Search results")}</h2><div class="card no-hits">${icon("search")}<b>${escapeHtml(t("Nothing found for “{q}”", { q: query.trim() }))}</b><p class="row-hint">${t("Try a shorter or a different word.")}</p></div>`;
  return `<h2>${t("Search results")}</h2><div class="card hits">${hits.map(hitHtml).join("")}</div>`;
}

function setQuery(value) {
  const was = query;
  query = value.trim() ? value : "";
  picked = 0;
  if (!query) index = null;
  if (!query && !was) return;
  if (!query || !was) {
    render();
    // render() draws the kept query; the box shows what is being typed.
    const box = document.querySelector("[data-search]");
    if (box.value !== value) box.value = value;
  } else document.querySelector(".content").innerHTML = resultsHtml();
  document.querySelector(".content").scrollTop = 0;
}

function pickHit(i) {
  if (!hits.length) return;
  picked = (i + hits.length) % hits.length;
  document.querySelectorAll(".hit").forEach((el, n) => {
    el.classList.toggle("is-on", n === picked);
    if (n === picked) el.scrollIntoView({ block: "nearest" });
  });
}

/** Opens the page of a result and shows where it is. */
function openHit(e) {
  if (!e) return;
  query = "";
  index = null;
  section = e.section;
  const at = e.kind === "widget" ? placedWidget(e.type) : null;
  if (at) {
    openBar = at.bar;
    if (Object.keys(CATALOG[e.type].options ?? {}).length) expanded.add(at.item.uid);
  }
  document.activeElement?.blur();
  render();
  const content = document.querySelector(".content");
  content.scrollTop = 0;
  if (e.kind === "page") return;
  if (e.kind === "widget" && !at) {
    catalogPicker("right");
    const box = document.querySelector(".modal-wrap:last-child .cat-search");
    box.value = e.label;
    box.dispatchEvent(new Event("input", { bubbles: true }));
    return;
  }
  const live = scan(content, section);
  const el = at
    ? content.querySelector(`[data-uid="${at.item.uid}"]`)
    : (live.find((x) => x.id === e.id)?.el ??
      content.querySelector(`[data-path="${e.needs?.path}"]`)?.closest(".row") ??
      live.find((x) => x.kind === "group" && x.label === e.needs?.label)?.el);
  if (!el) return;
  el.scrollIntoView({ block: "center" });
  el.classList.add("is-found");
}

document.addEventListener("keydown", (e) => {
  const box = document.querySelector("[data-search]");
  if (!box || e.defaultPrevented || document.querySelector(".modal-wrap")) return;
  if (e.ctrlKey && !e.altKey && !e.shiftKey && e.code === "KeyF") {
    e.preventDefault();
    box.focus();
    return box.select();
  }
  if (e.target !== box || e.isComposing) return;
  if (e.key === "Escape") setQuery("");
  else if (!query) return;
  else if (e.key === "ArrowDown") pickHit(picked + 1);
  else if (e.key === "ArrowUp") pickHit(picked - 1);
  else if (e.key === "Enter") openHit(hits[picked]);
  else return;
  e.preventDefault();
});

/* ---------- finding widgets ---------- */

function findItem(uid) {
  for (const bar of config.bars) for (const z of ZONES) {
    const i = bar.items[z].findIndex((x) => x.uid === uid);
    if (i >= 0) return { bar, zone: z, index: i, item: bar.items[z][i] };
  }
  return null;
}

/** A widget option's default ("@uid.key"), so a number stays a number. */
function itemDefault(path) {
  const [uid, key] = path.slice(1).split(".");
  const found = findItem(uid);
  return found ? CATALOG[found.item.type]?.options?.[key]?.default : undefined;
}

function setByPath(path, value) {
  if (path.startsWith("@")) {
    const [uid, key] = path.slice(1).split(".");
    const found = findItem(uid);
    if (found) found.item.opts[key] = value;
  } else set(path, value);
}

/* ---------- pickers (modal) ---------- */

function modal(title, bodyHtml, onClick, onInput) {
  const wrap = document.createElement("div");
  wrap.className = "modal-wrap";
  wrap.innerHTML = `<div class="modal"><div class="modal-head"><b>${title}</b><button class="icon-btn" data-close>${icon("close")}</button></div><div class="modal-body">${bodyHtml}</div></div>`;
  document.body.append(wrap);
  requestAnimationFrame(() => wrap.classList.add("is-on"));
  const close = () => {
    wrap.classList.remove("is-on");
    setTimeout(() => wrap.remove(), 200);
  };
  wrap.addEventListener("click", (e) => {
    if (e.target === wrap || e.target.closest("[data-close]")) return close();
    onClick?.(e, close, wrap);
  });
  wrap.addEventListener("input", (e) => onInput?.(e, wrap));
  return wrap;
}

function catalogPicker(zone) {
  const bar = config.bars[openBar];
  const groups = Object.entries(GROUPS)
    .map(([g, label]) => {
      const items = Object.entries(CATALOG).filter(([id, m]) => m.group === g && itemAllowed(config, id));
      return `<div class="cat-group"><div class="cat-title">${t(label)}</div><div class="cat-grid">${items
        .map(([id, m]) => {
          const taken = m.single && ZONES.some((z) => bar.items[z].some((x) => x.type === id));
          return `<button class="cat" data-type="${id}" ${taken ? "disabled" : ""}>${icon(m.icon)}<b>${escapeHtml(t(m.label))}</b><small>${escapeHtml(t(m.blurb))}</small></button>`;
        })
        .join("")}</div></div>`;
    })
    .join("");
  modal(t("Add to the bar"), `<input class="input cat-search" placeholder="${t("Search widgets…")}" />${groups}`, (e, close) => {
    const c = e.target.closest("[data-type]");
    if (!c) return;
    const item = makeItem(c.dataset.type);
    bar.items[zone].push(item);
    expanded.add(item.uid);
    close();
    changed({ rerender: true });
  }, (e, wrap) => {
    if (!e.target.matches(".cat-search")) return;
    const q = e.target.value.toLowerCase();
    wrap.querySelectorAll(".cat").forEach((c) => (c.hidden = q && !c.textContent.toLowerCase().includes(q)));
  });
  setTimeout(() => document.querySelector(".cat-search")?.focus(), 50);
}

async function appPicker(onPick) {
  const wrap = modal(t("Installed apps"), `<input class="input cat-search" placeholder="${t("Search apps…")}" /><div class="app-list"><p class="row-hint">${t("Loading…")}</p></div>`, (e, close) => {
    const b = e.target.closest("[data-app]");
    if (!b) return;
    onPick(list[Number(b.dataset.app)]);
    close();
  }, (e, w) => {
    const q = e.target.value.toLowerCase();
    w.querySelectorAll("[data-app]").forEach((c) => (c.hidden = q && !c.textContent.toLowerCase().includes(q)));
  });
  let list = [];
  try {
    list = inTauri ? await call("installed_apps") : demo.apps;
  } catch {
    list = [];
  }
  wrap.querySelector(".app-list").innerHTML = list.length
    ? list.map((a, i) => `<button class="app-row" data-app="${i}"><b>${escapeHtml(a.name)}</b><small>${escapeHtml(a.path || a.id)}</small></button>`).join("")
    : `<p class="row-hint">${t("No apps found.")}</p>`;
  setTimeout(() => wrap.querySelector(".cat-search")?.focus(), 50);
}

function pathPrompt(title, onDone) {
  modal(title, `<form class="path-form"><input class="input" name="p" placeholder="C:\\Program Files\\App\\app.exe" /><button class="primary">${t("Add")}</button></form>`);
  const form = document.querySelector(".path-form");
  form.p.focus();
  form.addEventListener("submit", (e) => {
    e.preventDefault();
    const v = form.p.value.trim().replace(/^"|"$/g, "");
    document.querySelector(".modal-wrap [data-close]")?.click();
    if (v) onDone(v);
  });
}

/* ---------- events ---------- */

app.addEventListener("click", async (e) => {
  const del = e.target.closest("[data-bg-del]");
  if (del) {
    const id = del.dataset.bgDel;
    const bg = config.background;
    bg.library = bg.library.filter((x) => x.id !== id);
    for (const k of ["all", "left", "center", "right"]) if (bg[k].image === `u:${id}`) bg[k].image = "";
    prunePictures(bg.library);
    return changed({ rerender: true });
  }
  const el = e.target.closest("button, [data-theme]");
  if (!el) return;
  const d = el.dataset;
  if (d.hit) return openHit(hits[Number(d.hit)]);
  if ("searchClear" in d) {
    setQuery("");
    return document.querySelector("[data-search]").focus();
  }
  if (d.section) {
    query = "";
    index = null;
    section = d.section;
    try {
      localStorage.setItem("dd.settings.section", section);
    } catch {
      // ignore
    }
    return render();
  }
  if ("ytInstall" in d) return call("youtube_install").catch(() => {});
  if ("ytSignin" in d) return call("youtube_sign_in").catch(() => {});
  if ("ytRemove" in d) {
    if (await confirmBox(t("Remove yt-dlp and Deno from this computer? They are downloaded again when needed."), t("Remove them"))) call("youtube_remove_tools").catch(() => {});
    return;
  }
  if ("catMeow" in d) {
    const { meow } = await import("../dock/cat-sound.js");
    return meow("meow", config.cat.volume);
  }
  if (d.fxPreset) {
    const p = FX_PRESETS.find((x) => x.id === d.fxPreset);
    Object.assign(config.effects, p ? presetEffects(p) : EFFECTS_OFF, { enabled: true });
    if (p?.theme) config.look.theme = p.theme;
    return changed({ rerender: true });
  }
  if ("placeIsland" in d) {
    placeIsland(config);
    return changed({ rerender: true });
  }
  if (d.bgPick != null) {
    pickBackground(d.bgPick);
    return changed({ rerender: true });
  }
  if (d.bgPart) {
    bgPart = d.bgPart;
    return render();
  }
  if ("bgCopy" in d) {
    for (const z of Object.keys(PARTS)) if (z !== bgPart) config.background[z] = structuredClone(config.background[bgPart]);
    return changed({ rerender: true });
  }
  if ("bgReset" in d) {
    const key = bgKey();
    config.background[key] = { ...layerDefaults(), image: config.background[key].image };
    const b = builtinById(config.background[key].image.slice(2));
    if (b) config.background[key].fit = b.fit;
    return changed({ rerender: true });
  }
  if ("bgAdd" in d) {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/*";
    input.multiple = true;
    input.addEventListener("change", () => addBackgroundFiles(input.files));
    return input.click();
  }
  if ("bgWall" in d) {
    try {
      const w = await call("wallpaper_image", { since: "" });
      if (!w?.data) return alertBox(t("Your wallpaper isn't a picture (or is too big to read)."));
      const blob = await (await fetch(w.data)).blob();
      return addBackgroundFiles([new File([blob], t("Wallpaper"), { type: blob.type || "image/jpeg" })]);
    } catch {
      return alertBox(t("Your wallpaper couldn't be read."));
    }
  }
  if (d.theme) {
    config.look.theme = d.theme;
    return changed({ rerender: true });
  }
  if (d.reset) {
    setByPath(d.reset, "");
    return changed({ rerender: true });
  }

  /* bars */
  const bar = config.bars[openBar];
  if (d.barTab != null) {
    openBar = Number(d.barTab);
    return render();
  }
  if ("barAdd" in d) {
    config.bars.push({ id: newUid(), name: t("Bar {n}", { n: config.bars.length + 1 }), items: { left: [], center: [makeItem("clock")], right: [] } });
    openBar = config.bars.length - 1;
    return changed({ rerender: true });
  }
  if ("barDup" in d) {
    const copy = structuredClone(bar);
    copy.id = newUid();
    copy.name = `${bar.name} 2`;
    for (const z of ZONES) copy.items[z] = copy.items[z].filter((x) => x.type !== "apps").map((x) => ({ ...x, uid: newUid() }));
    config.bars.splice(openBar + 1, 0, copy);
    openBar += 1;
    return changed({ rerender: true });
  }
  if ("barDel" in d) {
    const rest = config.bars.filter((_, i) => i !== openBar);
    if (!hasApps(rest)) return alertBox(t("This bar shows the open apps. Move them to another bar first."));
    config.bars = rest;
    openBar = Math.max(0, openBar - 1);
    return changed({ rerender: true });
  }
  if (d.barMove) {
    const to = openBar + Number(d.barMove);
    const [b] = config.bars.splice(openBar, 1);
    config.bars.splice(to, 0, b);
    openBar = to;
    return changed({ rerender: true });
  }
  if (d.addTo) return catalogPicker(d.addTo);

  const itemEl = el.closest("[data-uid]");
  if (itemEl) {
    const found = findItem(itemEl.dataset.uid);
    if (!found) return;
    const list = found.bar.items[found.zone];
    if (d.move) {
      const to = found.index + Number(d.move);
      list.splice(found.index, 1);
      list.splice(to, 0, found.item);
      return changed({ rerender: true });
    }
    if ("expand" in d) {
      if (expanded.has(found.item.uid)) expanded.delete(found.item.uid);
      else expanded.add(found.item.uid);
      return render();
    }
    if ("remove" in d) {
      list.splice(found.index, 1);
      if (!hasApps(config.bars)) {
        list.splice(found.index, 0, found.item);
        return alertBox(t("One bar must always show the open apps."));
      }
      return changed({ rerender: true });
    }
    if (d.pinMove || "pinDel" in d) {
      const i = Number(el.closest("[data-pin]").dataset.pin);
      const pins = found.item.opts.pinned;
      if ("pinDel" in d) pins.splice(i, 1);
      else {
        const [p] = pins.splice(i, 1);
        pins.splice(i + Number(d.pinMove), 0, p);
      }
      return changed({ rerender: true });
    }
    if (d.pickApp) {
      return appPicker((a) => {
        found.item.opts.pinned.push({ kind: "app", id: a.id, path: a.path, name: a.name });
        changed({ rerender: true });
      });
    }
    if (d.pinPath) {
      return pathPrompt(t("Add a program by path"), (p) => {
        found.item.opts.pinned.push({ kind: "file", id: p, path: p, name: baseName(p) });
        changed({ rerender: true });
      });
    }
    if (d.entryAdd) {
      found.item.opts.entries.push({ name: "", target: "", args: "" });
      return changed({ rerender: true });
    }
    if (d.pickAppLauncher) {
      return appPicker((a) => {
        found.item.opts.entries.push({ name: a.name, target: a.path || `shell:AppsFolder\\${a.id}`, args: "" });
        changed({ rerender: true });
      });
    }
    if ("entryDel" in d) {
      found.item.opts.entries.splice(Number(el.closest("[data-entry]").dataset.entry), 1);
      return changed({ rerender: true });
    }
  }

  /* launcher */
  if (d.launcherKey) {
    config.hotkeys.openLauncher = d.launcherKey;
    return changed({ rerender: true });
  }
  if ("folderAdd" in d) {
    return pathPrompt(t("Add a folder"), (p) => {
      if (!config.palette.files.folders.includes(p)) config.palette.files.folders.push(p);
      changed({ rerender: true });
    });
  }
  if ("folderDel" in d) {
    config.palette.files.folders.splice(Number(el.closest("[data-folder]").dataset.folder), 1);
    return changed({ rerender: true });
  }
  if ("scriptAdd" in d) {
    config.palette.scripts.push({ name: "", command: "", shell: "powershell", keepOpen: true });
    return changed({ rerender: true });
  }
  if ("scriptDel" in d) {
    config.palette.scripts.splice(Number(el.closest("[data-script]").dataset.script), 1);
    return changed({ rerender: true });
  }
  if ("kwAdd" in d) {
    config.palette.keywords.push({ key: "", name: "", url: "" });
    return changed({ rerender: true });
  }
  if ("kwDel" in d) {
    config.palette.keywords.splice(Number(el.closest("[data-kw]").dataset.kw), 1);
    return changed({ rerender: true });
  }
  if ("kwReset" in d) {
    config.palette.keywords = defaults().palette.keywords;
    return changed({ rerender: true });
  }
  if ("launcherForget" in d) {
    if (!(await confirmBox(t("Forget which results you picked? The launcher starts learning again from scratch.")))) return;
    await call("palette_forget_all").catch(() => {});
    return flash();
  }

  /* hotkeys */
  if (d.hkClear) {
    set(d.hkClear, "");
    return changed({ rerender: true });
  }

  /* updates & about */
  if ("check" in d) return checkForUpdates();
  if ("whatsNew" in d) return call("whats_new_open", { title: t("What's new") });
  if ("install" in d) return installUpdate();
  if ("export" in d) return exportConfig();
  if ("import" in d) return importConfig();
  if ("resetAll" in d) {
    if (!(await confirmBox(t("Reset every setting to its default? Pinned apps and bars are reset too.")))) return;
    config = defaults();
    return changed({ rerender: true });
  }
  if ("pause" in d) return call("set_taskbar_paused", { paused: true }).catch(() => {});
  if ("quit" in d) return call("quit_app").catch(() => {});
});

app.addEventListener("input", (e) => {
  const el = e.target;
  if ("search" in el.dataset) {
    el.closest(".find").classList.toggle("is-on", !!el.value);
    return setQuery(el.value);
  }
  if (el.dataset.path && el.type === "range") {
    const v = Number(el.value);
    setByPath(el.dataset.path, v);
    const out = el.parentElement.querySelector("output");
    if (out) out.textContent = `${fmt(v, Number(el.step))}${out.textContent.replace(/^[\d.,-]+/, "")}`;
    if (el.dataset.path.startsWith("background.")) paintPreview();
    return changed();
  }
  if (el.dataset.path && (el.tagName === "TEXTAREA" || el.type === "text" || el.classList.contains("input"))) {
    setByPath(el.dataset.path, el.value);
    return changed();
  }
  if (el.dataset.path && el.type === "color") {
    setByPath(el.dataset.path, el.value);
    el.parentElement.querySelector("[data-reset]")?.classList.remove("is-hidden");
    if (el.dataset.path.startsWith("background.")) {
      // The tint strength row shows up with the first tint.
      if (el.dataset.path.endsWith(".tint") && !document.querySelector('[data-path$=".tintAmount"]')) return changed({ rerender: true });
      paintPreview();
    }
    return changed();
  }
  if ("barName" in el.dataset) {
    config.bars[openBar].name = el.value;
    document.querySelector(`[data-bar-tab="${openBar}"]`).textContent = el.value;
    return changed();
  }
  if (el.dataset.scriptField && el.type !== "checkbox" && el.tagName !== "SELECT") {
    config.palette.scripts[Number(el.closest("[data-script]").dataset.script)][el.dataset.scriptField] = el.value;
    return changed();
  }
  if (el.dataset.kwField) {
    config.palette.keywords[Number(el.closest("[data-kw]").dataset.kw)][el.dataset.kwField] = el.value.trim();
    return changed();
  }
  if (el.dataset.entryField) {
    const found = findItem(el.closest("[data-uid]").dataset.uid);
    const i = Number(el.closest("[data-entry]").dataset.entry);
    found.item.opts.entries[i][el.dataset.entryField] = el.value;
    return changed();
  }
});

app.addEventListener("change", async (e) => {
  const el = e.target;
  if ("autostart" in el.dataset) {
    try {
      const a = await import("@tauri-apps/plugin-autostart");
      if (el.checked) await a.enable();
      else await a.disable();
      autostart = await a.isEnabled();
    } catch {
      // keep the box as the system says
    }
    return render();
  }
  if (el.dataset.scriptField) {
    config.palette.scripts[Number(el.closest("[data-script]").dataset.script)][el.dataset.scriptField] = el.type === "checkbox" ? el.checked : el.value;
    return changed();
  }
  if (!el.dataset.path) return;
  if (el.dataset.path === "youtube.enabled" && el.checked) {
    const ok = await confirmBox(
      t("YouTube audio plays YouTube videos as sound only, from the dock. YouTube's terms ask that videos are watched in YouTube's own player, so this is meant for your own listening. The light engine downloads two open source helpers (yt-dlp and Deno) the first time. Turn it on?"),
      t("Turn on"),
      false
    );
    if (!ok) {
      el.checked = false;
      return;
    }
  }
  if (el.type === "checkbox") {
    setByPath(el.dataset.path, el.checked);
    if (el.dataset.path === "island.enabled" && el.checked) placeIsland(config);
    return changed({ rerender: el.dataset.path.startsWith("@") || el.dataset.path === "cat.enabled" || el.dataset.path === "palette.enabled" || el.dataset.path.startsWith("youtube.") || el.dataset.path.startsWith("experimental.") || el.dataset.path === "island.enabled" || el.dataset.path.startsWith("effects.") || el.dataset.path.startsWith("background.") });
  }
  if (el.tagName === "SELECT") {
    // Number settings stay numbers ("How many to keep").
    const cur = el.dataset.path.startsWith("@") ? itemDefault(el.dataset.path) : get(el.dataset.path);
    setByPath(el.dataset.path, typeof cur === "number" ? Number(el.value) : el.value);
    if (el.dataset.path === "lang") setLang(el.value);
    // First time apart: every part starts from the whole dock's picture.
    const bg = config.background;
    if (el.dataset.path === "background.scope" && el.value === "each" && !["left", "center", "right"].some((z) => bg[z].image)) {
      for (const z of ["left", "center", "right"]) bg[z] = structuredClone(bg.all);
    }
    return changed({ rerender: true });
  }
});

/* Hotkey recording. */
app.addEventListener("keydown", (e) => {
  const el = e.target;
  if (!el.dataset?.hotkey) return;
  e.preventDefault();
  if (e.key === "Backspace" || e.key === "Delete") {
    set(el.dataset.hotkey, "");
    el.value = "";
    return changed();
  }
  if (["Control", "Alt", "Shift", "Meta"].includes(e.key)) return;
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean);
  if (!mods.length) return; // a hotkey needs a modifier
  const key = e.code.replace(/^Key/, "").replace(/^Digit/, "").replace(/^Arrow/, "");
  const value = [...mods, key].join("+");
  set(el.dataset.hotkey, value);
  el.value = value;
  changed();
});

/* Drag items between zones. */
let dragUid = null;
app.addEventListener("dragstart", (e) => {
  const it = e.target.closest?.("[data-uid]");
  if (!it) return;
  dragUid = it.dataset.uid;
  it.classList.add("is-dragging");
  e.dataTransfer.effectAllowed = "move";
});
app.addEventListener("dragend", () => {
  dragUid = null;
  document.querySelectorAll(".is-dragging, .is-drop").forEach((x) => x.classList.remove("is-dragging", "is-drop"));
});
// Picture files dropped on the Background page.
const hasFiles = (e) => [...(e.dataTransfer?.types ?? [])].includes("Files");
app.addEventListener("dragover", (e) => {
  if (section !== "background" || !hasFiles(e)) return;
  e.preventDefault();
  document.querySelector("[data-bg-drop]")?.classList.add("is-drop");
});
app.addEventListener("dragleave", (e) => {
  if (section === "background" && !e.relatedTarget) document.querySelector("[data-bg-drop]")?.classList.remove("is-drop");
});
app.addEventListener("drop", (e) => {
  if (section !== "background" || !hasFiles(e)) return;
  e.preventDefault();
  document.querySelector("[data-bg-drop]")?.classList.remove("is-drop");
  addBackgroundFiles(e.dataTransfer.files);
});
app.addEventListener("dragover", (e) => {
  const col = e.target.closest?.("[data-drop]");
  if (!col || !dragUid) return;
  e.preventDefault();
  document.querySelectorAll(".is-drop").forEach((x) => x !== col && x.classList.remove("is-drop"));
  col.classList.add("is-drop");
});
app.addEventListener("drop", (e) => {
  const col = e.target.closest?.("[data-drop]");
  if (!col || !dragUid) return;
  e.preventDefault();
  const found = findItem(dragUid);
  if (!found) return;
  found.bar.items[found.zone].splice(found.index, 1);
  const target = config.bars[openBar].items[col.dataset.drop];
  // Before the item it was dropped on, or at the end.
  const over = e.target.closest("[data-uid]");
  const at = over ? target.findIndex((x) => x.uid === over.dataset.uid) : -1;
  target.splice(at < 0 ? target.length : at, 0, found.item);
  changed({ rerender: true });
});

/* ---------- small dialogs ---------- */

function alertBox(message) {
  modal(t("Dynamic Dock"), `<p>${escapeHtml(message)}</p><div class="modal-btns"><button class="primary" data-close>${t("OK")}</button></div>`);
}

function confirmBox(message, okLabel = t("Reset"), danger = true) {
  return new Promise((resolve) => {
    modal(t("Dynamic Dock"), `<p>${escapeHtml(message)}</p><div class="modal-btns"><button class="ghost" data-close>${t("Cancel")}</button><button class="primary ${danger ? "is-danger" : ""}" data-ok>${escapeHtml(okLabel)}</button></div>`, (e, close) => {
      if (e.target.closest("[data-ok]")) {
        close();
        resolve(true);
      }
    });
    // Closing any other way says no.
    const wrap = document.querySelector(".modal-wrap:last-child");
    new MutationObserver((_, obs) => {
      if (!document.body.contains(wrap)) {
        obs.disconnect();
        resolve(false);
      }
    }).observe(document.body, { childList: true });
  });
}

function exportConfig() {
  const blob = new Blob([JSON.stringify(config, null, 2)], { type: "application/json" });
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = "dynamic-dock-settings.json";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

function importConfig() {
  const input = document.createElement("input");
  input.type = "file";
  input.accept = ".json,application/json";
  input.addEventListener("change", async () => {
    try {
      const text = await input.files[0].text();
      config = normalise(JSON.parse(text));
      changed({ rerender: true });
    } catch {
      alertBox(t("That file couldn't be read as Dynamic Dock settings."));
    }
  });
  input.click();
}

/* ---------- start ---------- */

async function boot() {
  config = await loadConfig();
  setLang(config.lang);
  try {
    section = location.hash.slice(1) || localStorage.getItem("dd.settings.section") || "general";
    localStorage.removeItem("dd.settings.section");
  } catch {
    // ignore
  }
  if (!SECTIONS.some(([id]) => id === section)) section = "general";
  if (inTauri) {
    try {
      const a = await import("@tauri-apps/plugin-autostart");
      autostart = await a.isEnabled();
    } catch {
      autostart = null;
    }
  }
  render();
  window.addEventListener("hashchange", () => {
    const next = location.hash.slice(1);
    if (SECTIONS.some(([id]) => id === next)) {
      query = "";
      index = null;
      section = next;
      render();
    }
  });
  onUpdate((s) => {
    update = s;
    if (section === "updates") render();
  });
  if (inTauri) {
    paletteStatus = await call("palette_status").catch(() => null);
    on("palette://status", (st) => {
      paletteStatus = st;
      if (section === "launcher") render();
    });
    if (section === "launcher") render();
    yt = await call("youtube_state").catch(() => null);
    on("youtube://state", (st) => {
      yt = st;
      if (section === "youtube") render();
    });
    if (section === "youtube") render();
  }
  readVersion().catch(() => {});
  onConfigChange((next) => {
    // Changes made from the dock itself (pinning, a city…).
    if (JSON.stringify(next) === JSON.stringify(config)) return;
    config = next;
    render();
  });
  if (inTauri) call("settings_ready").catch(() => {});
}

boot();
