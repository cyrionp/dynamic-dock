// Experimental: the pill over the dock that says the volume changed, Caps
// Lock went on or off, the keyboard language changed, or a Bluetooth
// device came or went (Rust: exp/hud.rs and exp/bluetooth.rs).
//
// It takes no clicks (it isn't in the hit areas), stays away while a
// pop-up is open or a full-screen app is in front, and animates with
// transform and opacity only.

import { icon } from "../lib/icons.js";
import { t } from "../lib/i18n.js";
import { escapeHtml } from "../lib/util.js";
import { btIcon } from "./widgets/experimental.js";

const SHOW_MS = 1500;

/**
 * `anchor()` gives the rectangle to centre over (the bar, or the Volume
 * widget); `quiet()` is true while the pill must not show; `top()` while
 * the dock is at the top of the screen.
 */
export function createHud({ layer, anchor, quiet, top }) {
  const el = document.createElement("div");
  el.className = "hud";
  el.setAttribute("aria-live", "polite");
  layer.append(el);
  let timer = 0;

  function place() {
    const r = anchor();
    if (!r) return false;
    const w = el.offsetWidth;
    const x = Math.max(8, Math.min(window.innerWidth - w - 8, r.left + r.width / 2 - w / 2));
    el.style.left = `${x}px`;
    if (top()) {
      el.style.top = `${r.bottom + 12}px`;
      el.style.bottom = "";
    } else {
      el.style.bottom = `${window.innerHeight - r.top + 12}px`;
      el.style.top = "";
    }
    el.classList.toggle("from-top", top());
    return true;
  }

  function show(html, { level = null, kind = "" } = {}) {
    if (quiet()) return;
    el.dataset.kind = kind;
    el.innerHTML = `${html}${level == null ? "" : `<span class="hud-track"><i style="transform:scaleX(${Math.max(0, Math.min(1, level))})"></i></span>`}`;
    if (!place()) return;
    el.classList.add("is-on");
    clearTimeout(timer);
    timer = setTimeout(() => el.classList.remove("is-on"), SHOW_MS);
  }

  return {
    /** An event from Rust's HUD worker. */
    handle(h) {
      if (!h) return;
      if (h.kind === "volume") {
        const pct = Math.round(h.level * 100);
        const ic = h.muted || pct === 0 ? "mute" : pct < 40 ? "volumeLow" : "volume";
        show(`${icon(ic)}<b>${h.muted ? t("Muted") : `${pct}%`}</b>`, { level: h.muted ? 0 : h.level, kind: "volume" });
      } else if (h.kind === "caps") {
        show(`${icon("capslock")}<b>${h.on ? t("CAPS ON") : t("Caps off")}</b>`, { kind: "caps" });
      } else if (h.kind === "lang") {
        show(`${icon("keyboard")}<b>${escapeHtml(h.code)}</b>`, { kind: "lang" });
      }
    },
    /** A Bluetooth device connected, disconnected or ran low. */
    bluetooth(c) {
      if (!c) return;
      const battery = c.battery != null ? ` · ${c.battery}%` : "";
      const text =
        c.change === "connected"
          ? t("{name} connected", { name: c.name })
          : c.change === "disconnected"
            ? t("{name} disconnected", { name: c.name })
            : t("{name} battery low", { name: c.name });
      show(`${icon(btIcon(c.kind))}<b>${escapeHtml(text)}${c.change === "disconnected" ? "" : battery}</b>`, { kind: c.change === "low" ? "low" : "bt" });
    },
    hide() {
      clearTimeout(timer);
      el.classList.remove("is-on");
    },
  };
}
