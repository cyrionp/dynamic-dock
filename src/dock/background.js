// The background picture in each pill (lib/backgrounds.js has the pictures
// and the maths). It sits over the theme's colour and under the live
// effects and the icons. Nothing here runs on its own: the picture is set
// once per bar, and only the "one picture across the three islands" layout
// is adjusted when a pill moves or changes size.

import "./background.css";
import { layerFor, imageUrl, imageStyle, tintStyle, releaseUnused, usedIds } from "../lib/backgrounds.js";

export function createBackground({ root, dock }) {
  let bg = null; // config.background
  let style = "split";
  let urls = new Map(); // image → URL, for the current settings
  let version = 0;

  // Pills grow and move as apps open and close; only matters when one
  // picture runs across the islands. Watched only then.
  let queued = false;
  const ro = new ResizeObserver(() => {
    if (queued) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      const bar = dock.querySelector(".bar.is-current");
      if (bar && spanning()) fit(bar);
    });
  });

  const spanning = () => bg?.enabled && bg.scope === "all" && bg.span && style === "split";

  /** Reads the pictures the settings use, then draws them on the bar. */
  async function update(config) {
    bg = config.background;
    style = config.look.style;
    const v = ++version;
    releaseUnused(bg.enabled ? usedIds(bg) : new Set());
    const next = new Map();
    if (bg.enabled) {
      const images = new Set(["all", "left", "center", "right"].map((k) => bg[k].image).filter(Boolean));
      await Promise.all([...images].map(async (img) => next.set(img, await imageUrl(img))));
    }
    if (v !== version) return;
    const same = next.size === urls.size && [...next].every(([k, u]) => urls.get(k) === u);
    urls = next;
    root.dataset.bgi = String(Boolean(bg.enabled && [...urls.values()].some(Boolean)));
    // The bar was built before the pictures were read: draw them now.
    if (!same) {
      const bar = dock.querySelector(".bar.is-current");
      if (bar) {
        for (const el of bar.querySelectorAll(".pill > .bgi")) el.remove();
        decorate(bar);
      }
    }
  }

  /** Adds the picture to the pills of a freshly built bar. Call after the
   * live effects, so the picture goes under them. */
  function decorate(barEl) {
    ro.disconnect();
    if (!bg?.enabled) return;
    const split = style === "split";
    let any = false;
    for (const pill of barEl.querySelectorAll(".pill")) {
      const zone = split ? ["left", "center", "right"].find((z) => pill.classList.contains(`zone-${z}`)) : null;
      const layer = layerFor(bg, zone, split);
      const url = layer && urls.get(layer.image);
      if (!url) continue;
      const box = document.createElement("span");
      box.className = "bgi";
      box.setAttribute("aria-hidden", "true");
      const img = document.createElement("i");
      img.className = "bgi-img";
      img.style.cssText = imageStyle(layer, url);
      box.append(img);
      const tint = tintStyle(layer);
      if (tint) {
        const el = document.createElement("i");
        el.className = "bgi-tint";
        el.style.cssText = tint;
        box.append(el);
      }
      pill.prepend(box);
      any = true;
      if (spanning()) ro.observe(pill);
    }
    if (any && spanning()) requestAnimationFrame(() => fit(barEl));
  }

  /** One picture across the three islands: each pill shows its own slice
   * of a picture as wide as the bar. */
  function fit(barEl) {
    const box = barEl.getBoundingClientRect();
    if (!box.width) return;
    // Layout pixels, even while the bar is scaled by a switch animation.
    const k = barEl.offsetWidth / box.width;
    for (const pill of barEl.querySelectorAll(".pill")) {
      const img = pill.querySelector(":scope > .bgi > .bgi-img");
      if (!img) continue;
      const r = pill.getBoundingClientRect();
      img.style.setProperty("--bgi-left", `${((box.left - r.left) * k).toFixed(1)}px`);
      img.style.setProperty("--bgi-width", `${barEl.offsetWidth}px`);
      img.classList.add("is-span");
    }
  }

  return { update, decorate };
}
