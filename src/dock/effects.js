// Live effects on the dock: moving backgrounds, glowing edges, icons that
// float or bounce, and colours that follow the music, the time, the weather,
// the processor, the wallpaper or the app in front.
//
// Kept cheap on purpose:
// - Only the effects that are on get any elements or data at all.
// - Everything that moves is a CSS animation of `transform` or `opacity`,
//   which the GPU compositor runs without waking the page's script.
// - Everything stops (paused, no timers, no data) while the dock is hidden,
//   a full-screen app is in front, the window isn't visible, or motion is
//   reduced. With "only on hover" they also stop when the pointer leaves.
// - Data comes from sources other parts already share (data.js), and is
//   only read every few seconds or minutes.

import "./effects.css";
import { call, inTauri } from "../lib/tauri.js";
import { ZONES } from "../lib/config.js";
import { tasks, media, subscribeStats, getIcon } from "./data.js";
import { fetchWeather } from "./widgets/clock.js";

const PARTICLES = { dust: 10, stars: 14, snow: 14, leaves: 8, rain: 22, flakes: 16 };

// Background and edge layers, inside each pill, in drawing order.
const LAYERS = [
  ["wallpaper", `<i class="fx-wall"></i>`],
  ["timeOfDay", `<i class="fx-tod"></i>`],
  ["gradient", `<i class="fx-grad"></i>`],
  ["aurora", `<i class="fx-aurora"><b></b><b></b><b></b></i>`],
  ["particles", `<i class="fx-parts" data-kind></i>`],
  ["weather", `<i class="fx-weather"><i class="fx-sun"></i><i class="fx-cloud"></i><i class="fx-cloud"></i><i class="fx-parts" data-kind></i><i class="fx-flash"></i></i>`],
  ["music", `<i class="fx-eq"></i>`],
  ["shimmer", `<i class="fx-shine"></i>`],
  ["glitch", `<i class="fx-glitch"><b></b><b></b><b></b></i>`],
  ["neon", `<i class="fx-ring"><b class="fx-ring-spin"></b></i>`],
  ["appColor", `<i class="fx-edge fx-app"></i>`],
  ["load", `<i class="fx-edge fx-load"></i>`],
];

// Glows outside the pill sit under its background.
const HALOS = [["breathe", `<i class="fx-breathe"></i>`]];

const rand = (a, b) => a + Math.random() * (b - a);
const clamp = (v, a, b) => Math.min(b, Math.max(a, v));

export function createEffects({ root, dock }) {
  let fx = null; // config.effects
  let reduced = false;
  let state = { hidden: false, fullscreen: false, hovering: false };
  let running = false;
  let weatherKind = "";
  let offs = []; // data subscriptions, only while running
  let timers = [];

  const on = (key) => Boolean(fx?.enabled && !reduced && fx[key] && fx[key] !== "off");

  /* ---------- the layers in each pill ---------- */

  function particles(host, kind) {
    host.dataset.kind = kind;
    const pill = host.closest(".pill");
    const w = pill?.offsetWidth || 300;
    // More on a wider pill, scaled by the amount setting, at most 40.
    const n = Math.round(clamp(((PARTICLES[kind] ?? 10) * (w / 320)) * (fx.amount || 1), 3, 40));
    let html = "";
    for (let i = 0; i < n; i++) {
      const d = rand(kind === "rain" ? 0.7 : 5, kind === "rain" ? 1.3 : kind === "stars" ? 5 : 11);
      html += `<b style="--x:${rand(0, 100).toFixed(1)}%;--y:${rand(5, 90).toFixed(1)}%;--d:${d.toFixed(2)}s;--delay:${(-rand(0, d)).toFixed(2)}s;--z:${rand(0.6, 1.4).toFixed(2)};--dx:${rand(-14, 14).toFixed(0)}px;--r:${rand(-180, 180).toFixed(0)}deg;--h:${rand(0, 1).toFixed(2)}"></b>`;
    }
    host.innerHTML = html;
  }

  function eq(host) {
    const pill = host.closest(".pill");
    const n = Math.round(clamp((pill?.offsetWidth || 300) / 14, 8, 64));
    let html = "";
    for (let i = 0; i < n; i++) html += `<b style="--d:${rand(0.45, 1.1).toFixed(2)}s;--delay:${(-rand(0, 1)).toFixed(2)}s;--h:${rand(0.35, 1).toFixed(2)}"></b>`;
    host.innerHTML = html;
  }

  function ring(host) {
    // The spinning square just covers the pill, whatever its shape.
    const pill = host.closest(".pill");
    const d = Math.ceil(Math.hypot(pill?.offsetWidth || 100, pill?.offsetHeight || 50)) + 4;
    host.style.setProperty("--fx-diag", `${d}px`);
  }

  /** Adds the layers to the pills of a freshly built bar. */
  function decorate(barEl) {
    if (!fx?.enabled || reduced) return;
    const layers = LAYERS.filter(([k]) => on(k));
    const halos = HALOS.filter(([k]) => on(k));
    if (!layers.length && !halos.length) return;
    for (const pill of barEl.querySelectorAll(".pill")) {
      if (halos.length) pill.insertAdjacentHTML("afterbegin", `<span class="fx-halo" aria-hidden="true">${halos.map(([, h]) => h).join("")}</span>`);
      if (layers.length) pill.insertAdjacentHTML("afterbegin", `<span class="fx" aria-hidden="true">${layers.map(([, h]) => h).join("")}</span>`);
    }
    // Sizes are known once the bar is laid out.
    requestAnimationFrame(() => fill(barEl));
  }

  function fill(barEl) {
    for (const host of barEl.querySelectorAll(".fx > .fx-parts")) particles(host, fx.particleKind);
    for (const host of barEl.querySelectorAll(".fx-weather > .fx-parts")) paintWeather(host);
    for (const host of barEl.querySelectorAll(".fx-eq")) eq(host);
    for (const host of barEl.querySelectorAll(".fx-ring")) ring(host);
  }

  /** Pills change size (apps open and close): refit what depends on it. */
  const refit = () => {
    for (const host of dock.querySelectorAll(".bar.is-current .fx-ring")) ring(host);
  };
  new ResizeObserver(() => requestAnimationFrame(refit)).observe(dock);

  /* ---------- weather ---------- */

  // WMO code → what falls or shines.
  function kindOf(code, isDay) {
    if ([95, 96, 99].includes(code)) return "storm";
    if ([71, 73, 75, 77, 85, 86].includes(code)) return "snow";
    if ([51, 53, 55, 56, 57, 61, 63, 65, 66, 67, 80, 81, 82].includes(code)) return "rain";
    if ([45, 48].includes(code)) return "fog";
    if ([2, 3].includes(code)) return "cloud";
    return isDay ? "sun" : "night";
  }

  function paintWeather(host) {
    const box = host.parentElement;
    box.dataset.kind = weatherKind;
    const falling = { rain: "rain", storm: "rain", snow: "flakes", night: "stars" }[weatherKind];
    if (falling) particles(host, falling);
    else host.innerHTML = "";
  }

  function setWeather(kind) {
    if (kind === weatherKind) return;
    weatherKind = kind;
    root.dataset.fxWeather = kind;
    for (const host of dock.querySelectorAll(".fx-weather > .fx-parts")) paintWeather(host);
  }

  let weatherCfg = { city: "", unit: "c" };
  async function readWeather() {
    if (!weatherCfg.city) return setWeather("");
    try {
      const data = await fetchWeather(weatherCfg.city, weatherCfg.unit);
      const c = data.current;
      setWeather(kindOf(c.weather_code, c.is_day ?? (new Date().getHours() >= 7 && new Date().getHours() < 19)));
    } catch {
      setWeather("");
    }
  }

  /* ---------- colours from the computer ---------- */

  // Average colour of a picture, leaning to its most colourful pixels.
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 16;
  const ctx2d = canvas.getContext("2d", { willReadFrequently: true });
  function averageColor(src) {
    return new Promise((resolve) => {
      const img = new Image();
      img.decoding = "async";
      img.onload = () => {
        try {
          ctx2d.clearRect(0, 0, 16, 16);
          ctx2d.drawImage(img, 0, 0, 16, 16);
          const px = ctx2d.getImageData(0, 0, 16, 16).data;
          let r = 0, g = 0, b = 0, wsum = 0;
          for (let i = 0; i < px.length; i += 4) {
            const a = px[i + 3] / 255;
            if (a < 0.4) continue;
            const max = Math.max(px[i], px[i + 1], px[i + 2]);
            const min = Math.min(px[i], px[i + 1], px[i + 2]);
            const w = a * (0.15 + (max - min) / 255) * (max > 30 ? 1 : 0.2);
            r += px[i] * w;
            g += px[i + 1] * w;
            b += px[i + 2] * w;
            wsum += w;
          }
          if (!wsum) return resolve(null);
          resolve(`rgb(${Math.round(r / wsum)} ${Math.round(g / wsum)} ${Math.round(b / wsum)})`);
        } catch {
          resolve(null);
        }
        img.src = "";
      };
      img.onerror = () => resolve(null);
      img.src = src;
    });
  }

  // The app in front: its icon's colour.
  const appColors = new Map();
  let activeKey = "";
  function onTasks(list) {
    const w = (list || []).find((x) => x.active);
    const key = w?.icon || "";
    if (key === activeKey) return;
    activeKey = key;
    if (!key) return root.style.removeProperty("--fx-app");
    if (appColors.has(key)) return root.style.setProperty("--fx-app", appColors.get(key));
    getIcon(key).then(async (src) => {
      const color = (src && (await averageColor(src))) || "var(--accent)";
      appColors.set(key, color);
      if (appColors.size > 64) appColors.delete(appColors.keys().next().value);
      if (activeKey === key) root.style.setProperty("--fx-app", color);
    });
  }

  // The wallpaper: asked again every few minutes, sent only when it changed.
  let wallStamp = "";
  async function readWallpaper() {
    if (!inTauri) return root.style.setProperty("--fx-wall", "#4f6bdc");
    const w = await call("wallpaper_image", { since: wallStamp }).catch(() => null);
    if (!w || w.stamp === wallStamp) return;
    wallStamp = w.stamp;
    const color = w.color || (w.data && (await averageColor(w.data)));
    if (color) root.style.setProperty("--fx-wall", color);
  }

  // Morning, day, sunset and night colours.
  function timeOfDay() {
    const h = new Date().getHours() + new Date().getMinutes() / 60;
    const phase = h >= 5 && h < 8 ? "dawn" : h >= 8 && h < 17 ? "day" : h >= 17 && h < 20.5 ? "dusk" : "night";
    root.dataset.fxTod = phase;
  }

  // Processor or memory load: calm green to hot red on the edge.
  function onStats(s) {
    if (!s) return;
    const src = fx.loadSource;
    const v = src === "ram" ? s.memory : src === "both" ? Math.max(s.cpu, s.memory) : s.cpu;
    const k = clamp((v - 25) / 65, 0, 1);
    root.style.setProperty("--fx-load", `hsl(${Math.round(140 - 140 * k)} 90% 55%)`);
    root.style.setProperty("--fx-load-a", (0.3 + 0.7 * k).toFixed(2));
    root.dataset.fxHot = String(v >= 90);
  }

  function onMedia(m) {
    root.dataset.fxPlaying = String(Boolean(m?.hasSession && m.playing));
  }

  /* ---------- running and pausing ---------- */

  function start() {
    if (on("appColor")) offs.push(tasks.subscribe(onTasks));
    if (on("music")) offs.push(media.subscribe(onMedia));
    if (on("load")) offs.push(subscribeStats(onStats, 3000));
    if (on("timeOfDay")) {
      timeOfDay();
      timers.push(setInterval(timeOfDay, 5 * 60_000));
    }
    if (on("wallpaper")) {
      readWallpaper();
      timers.push(setInterval(readWallpaper, 10 * 60_000));
    }
    if (on("weather")) {
      readWeather();
      timers.push(setInterval(readWeather, 15 * 60_000));
    }
  }

  function stop() {
    for (const off of offs) off();
    for (const t of timers) clearInterval(t);
    offs = [];
    timers = [];
    activeKey = "";
  }

  function refresh() {
    const want = Boolean(fx?.enabled) && !reduced && !state.hidden && !state.fullscreen && !document.hidden && (fx.when !== "hover" || state.hovering);
    root.dataset.fxPaused = String(!want);
    if (want === running) return;
    running = want;
    if (want) start();
    else stop();
  }

  document.addEventListener("visibilitychange", refresh);

  /* ---------- icons: a wave from the pointer ---------- */

  let wavePill = null;
  let waveAt = 0;
  dock.addEventListener("pointerover", (e) => {
    if (!on("wave") || !running) return;
    const pill = e.target.closest(".pill");
    if (!pill || pill === wavePill) return;
    wavePill = pill;
    const now = performance.now();
    if (now - waveAt < 900) return;
    waveAt = now;
    let last = 0;
    for (const c of pill.querySelectorAll("[data-mag]")) {
      const r = c.getBoundingClientRect();
      const delay = Math.abs(e.clientX - (r.left + r.width / 2)) / 900;
      last = Math.max(last, delay);
      c.style.setProperty("--fx-wd", `${delay.toFixed(3)}s`);
      c.classList.remove("fx-wave");
      void c.offsetWidth;
      c.classList.add("fx-wave");
    }
    setTimeout(() => {
      for (const c of pill.querySelectorAll(".fx-wave")) c.classList.remove("fx-wave");
    }, (last + 0.8) * 1000);
  });
  dock.addEventListener("pointerleave", () => {
    wavePill = null;
  });

  /* ---------- settings ---------- */

  function update(config, isReduced) {
    stop();
    running = false;
    fx = config.effects;
    reduced = isReduced;
    const live = fx.enabled && !reduced;
    root.dataset.fx = String(live);
    root.style.setProperty("--fx-speed", String(1 / clamp(fx.speed || 1, 0.25, 4)));
    root.style.setProperty("--fx-strength", String(clamp(fx.strength ?? 1, 0, 2)));
    for (const key of ["float", "pulse", "glitch", "music", "neon"]) root.dataset[`fx${key[0].toUpperCase()}${key.slice(1)}`] = String(live && on(key));
    root.dataset.fxNotify = live ? fx.notify : "off";
    root.dataset.fxNeonColors = fx.neonColors;
    // The weather effect's city: its own, or the Weather widget's.
    const widget = config.bars.flatMap((b) => ZONES.flatMap((z) => b.items[z])).find((x) => x.type === "weather" && x.opts.city);
    const city = fx.weatherCity.trim() || widget?.opts.city || "";
    if (city !== weatherCfg.city) weatherKind = "";
    weatherCfg = { city, unit: widget?.opts.unit || "c" };
    if (!on("timeOfDay")) delete root.dataset.fxTod;
    if (!on("music")) delete root.dataset.fxPlaying;
    refresh();
  }

  function setState(next) {
    state = { ...state, ...next };
    refresh();
  }

  return { update, decorate, setState };
}
