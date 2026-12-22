// Live Island (Settings > Live Island, off by default): a black capsule on
// the bar that takes the shape of what is going on: music, YouTube audio,
// timers and stopwatches. Two things at once share it, the second as a
// small bubble. A click grows it into a panel with their buttons.
//
// It only listens to data the other widgets already use. Its one timer
// ticks once a second, and only while a timer or stopwatch runs.

import { call } from "../../lib/tauri.js";
import { icon } from "../../lib/icons.js";
import { t } from "../../lib/i18n.js";
import { escapeHtml, formatDuration, formatElapsed } from "../../lib/util.js";
import { media as mediaSource, youtube as youtubeSource } from "../data.js";
import { isOpen, openAnchor, onLayerChange } from "../popup.js";
import { position as mediaPosition, prettySource, wheelVolume } from "./media.js";
import { position as youtubePosition, openPanel as openYoutubePanel } from "./youtube.js";
import { timers, stopwatches, remaining, elapsed, ticker, startTimer, startStopwatch, silenceTimers } from "./productivity.js";

/** The room kept for it where growing would move the icons beside it. */
const FIXED_WIDTH = 200;
/** As the width's transition in dock.css. */
const GROW_MS = 460;

const run = (cmd, args) => call(cmd, args).catch(() => {});

/* ---------- what is going on ---------- */

const same = (a, b) => Boolean(a) && String(a).trim().toLowerCase() === String(b || "").trim().toLowerCase();

/** The song or video to show. YouTube audio also reports itself to Windows
 * as a player, so the two are told apart here and shown once. */
function currentMedia() {
  const y = youtubeSource.value;
  const m = mediaSource.value;
  const yt = y.track && {
    from: "youtube",
    title: y.track.title || t("Loading…"),
    artist: y.track.channel || "",
    thumb: y.track.thumbnail || "",
    playing: Boolean(y.timeline?.playing || y.loading),
    duration: y.track.live ? 0 : y.timeline?.durationMs || y.track.durationMs || 0,
    position: () => youtubePosition(youtubeSource.value),
    next: (y.queue || []).length > 0,
  };
  const echo = yt && (same(y.track.title, m.title) || /dynamic.?dock/i.test(m.source || ""));
  const other = m.hasSession &&
    !echo &&
    (m.title || m.artist || m.source) && {
      from: "media",
      title: m.title || prettySource(m.source),
      artist: m.artist || "",
      thumb: m.thumbnail || "",
      playing: Boolean(m.playing),
      duration: m.timeline?.durationMs || 0,
      position: () => mediaPosition(mediaSource.value),
      next: true,
    };
  if (yt && (yt.playing || !other?.playing)) return yt;
  return other || null;
}

/** Everything going on, the most important first. */
function activities(cfg) {
  const list = [];
  const ringing = cfg.timer && timers.items.find((x) => x.ringing);
  if (ringing) list.push({ kind: "ring", timer: ringing });
  const m = cfg.media && currentMedia();
  if (m?.playing) list.push({ kind: "media", media: m });
  const next = cfg.timer && timers.items.filter((x) => x.running).sort((a, b) => a.endsAt - b.endsAt)[0];
  if (next) list.push({ kind: "timer", timer: next });
  const watch = cfg.stopwatch && stopwatches.items.filter((s) => s.running).sort((a, b) => elapsed(b) - elapsed(a))[0];
  if (watch) list.push({ kind: "stopwatch", watch });
  if (m && !m.playing) list.push({ kind: "media", media: m });
  return list;
}

/* ---------- pieces ---------- */

const art = (m) =>
  m.thumb
    ? `<img class="isl-art" src="${escapeHtml(m.thumb)}" alt="" draggable="false" />`
    : `<span class="isl-art is-empty">${icon(m.from === "youtube" ? "youtube" : "music")}</span>`;

const ring = () =>
  `<svg class="isl-ring" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9"/><circle class="isl-left" cx="12" cy="12" r="9" pathLength="100" stroke-dasharray="100"/></svg>`;

const shortElapsed = (s) => formatElapsed(elapsed(s)).replace(/\.\d$/, "");

function capsuleHtml(a) {
  switch (a.kind) {
    case "ring":
      return `<span class="isl-ic">${icon("bell")}</span><b>${t("Done!")}</b><span class="isl-title is-dim">${escapeHtml(a.timer.name)}</span>`;
    case "media":
      return `${art(a.media)}<span class="isl-title">${escapeHtml(a.media.title)}</span>${
        a.media.playing ? `<span class="isl-eq"><i></i><i></i><i></i><i></i></span>` : `<span class="isl-ic is-dim">${icon("pause")}</span>`
      }`;
    case "timer":
      return `${ring()}<b class="isl-num" data-timer></b>`;
    default:
      return `<span class="isl-ic">${icon("stopwatch")}</span><b class="isl-num" data-watch></b>`;
  }
}

function bubbleHtml(a) {
  const inner = a.kind === "media" ? art(a.media) : a.kind === "timer" ? ring() : `<span class="isl-ic">${icon("stopwatch")}</span>`;
  return `<span class="isl-bubble is-${a.kind}">${inner}</span>`;
}

/** What makes a capsule look different, apart from the running numbers. */
const lookOf = (a) => (a.kind === "media" ? ["media", a.media.from, a.media.title, a.media.thumb.length, a.media.playing] : a.kind === "ring" ? ["ring", a.timer.id] : [a.kind]);

function paintNumbers(root, list) {
  let changed = false;
  const write = (sel, text) => {
    const n = root.querySelector(sel);
    if (!n || n.textContent === text) return;
    changed ||= n.textContent.length !== text.length;
    n.textContent = text;
  };
  const timer = list.find((a) => a.kind === "timer")?.timer;
  const watch = list.find((a) => a.kind === "stopwatch")?.watch;
  if (timer) {
    write("[data-timer]", formatDuration(remaining(timer)));
    const left = root.querySelector(".isl-left");
    if (left) left.style.strokeDashoffset = String(100 - (timer.duration ? remaining(timer) / timer.duration : 0) * 100);
  }
  if (watch) write("[data-watch]", shortElapsed(watch));
  return changed;
}

/* ---------- the widget ---------- */

export const island = {
  render(el, item, ctx) {
    const cfg = ctx.island;
    if (!cfg?.enabled) {
      el.hidden = true;
      return {};
    }
    el.innerHTML = `<button class="isl ${cfg.glow ? "has-glow" : ""}" aria-label="${t("Live Island")}"></button>`;
    const b = el.firstChild;
    const bar = el.closest(".bar");
    // In the middle, or in one floating pill, growing would push the icons
    // next to it around: there it moves inside a fixed room.
    const fixed = ctx.style === "floating" || Boolean(el.closest(".zone-center"));
    if (fixed) {
      el.classList.add("is-fixed");
      el.style.setProperty("--isl-room", `${FIXED_WIDTH}px`);
    }

    let list = [];
    let key = null;
    let ready = false; // on the page and measured
    let hideTimer = 0;

    function resize() {
      if (!ready) return;
      const face = b.querySelector(".isl-face:not(.is-out)");
      b.style.width = `${face?.offsetWidth ?? 0}px`;
      ctx.layoutChanged();
    }

    /** Now playing and YouTube audio step aside while the island shows
     * the same; not while a pop-up is open, which may be theirs. */
    function stepAside() {
      if (!bar || (isOpen() && openAnchor() !== b)) return;
      const shown = cfg.hideDuplicates && list.some((a) => a.kind === "media");
      const yt = shown && Boolean(youtubeSource.value.track);
      bar.classList.toggle("isl-has-media", Boolean(shown));
      bar.classList.toggle("isl-has-youtube", yt);
      ctx.layoutChanged();
    }

    function paint() {
      list = activities(cfg);
      const [first, second] = list;
      const nextKey = JSON.stringify([first && lookOf(first), second && lookOf(second)]);
      if (nextKey !== key) {
        key = nextKey;
        const gone = !first && cfg.idle === "hide";
        clearTimeout(hideTimer);
        if (el.hidden && !gone) {
          el.hidden = false;
          void b.offsetWidth; // grow from nothing
        }
        for (const old of b.querySelectorAll(".isl-face")) {
          if (!ready || old.classList.contains("is-out")) old.remove();
          else {
            old.classList.add("is-out");
            setTimeout(() => old.remove(), 180);
          }
        }
        b.dataset.kind = first?.kind ?? "idle";
        b.classList.toggle("is-gone", gone);
        if (!gone) {
          const face = document.createElement("span");
          face.className = "isl-face";
          face.innerHTML = first ? `${capsuleHtml(first)}${second ? bubbleHtml(second) : ""}` : `<i class="isl-dot"></i>`;
          b.append(face);
          paintNumbers(face, list);
        } else if (ready) {
          hideTimer = setTimeout(() => {
            el.hidden = true;
            ctx.layoutChanged();
          }, GROW_MS);
        } else el.hidden = true;
        resize();
        stepAside();
      }
      tick.run();
    }

    const tick = ticker(
      () => {
        const face = b.querySelector(".isl-face:not(.is-out)");
        if (face && paintNumbers(face, list)) resize();
      },
      1000,
      () => list.some((a) => a.kind === "timer" || a.kind === "stopwatch")
    );

    const offs = [onLayerChange(stepAside)];
    if (cfg.media) offs.push(mediaSource.subscribe(paint), youtubeSource.subscribe(paint));
    if (cfg.timer) offs.push(timers.subscribe(paint));
    if (cfg.stopwatch) offs.push(stopwatches.subscribe(paint));
    paint();

    // The bar joins the page after its widgets are made: measure then, with
    // no animation, so saving a setting doesn't replay it.
    const firstFrame = requestAnimationFrame(() => {
      b.classList.add("is-still");
      ready = true;
      resize();
      void b.offsetWidth;
      b.classList.remove("is-still");
      b.classList.add("is-ready");
    });

    wheelVolume(b);
    b.addEventListener("pointerenter", () => {
      const a = list[0];
      if (a?.kind === "media") ctx.showTip(b, [a.media.title, a.media.artist].filter(Boolean).join(" · "));
      else ctx.showTip(b, t("Live Island"));
    });
    b.addEventListener("pointerleave", () => ctx.hideTip());
    b.addEventListener("auxclick", (e) => {
      const m = cfg.media && currentMedia();
      if (e.button === 1 && m) mediaAction(m, "toggle");
    });
    b.addEventListener("contextmenu", () =>
      ctx.openMenu(b, [
        { header: t("Live Island") },
        { label: t("Live Island settings"), icon: "sliders", action: () => ctx.openSettings("island") },
      ])
    );
    b.addEventListener("click", () => {
      ctx.hideTip();
      if (cfg.timer && timers.items.some((x) => x.ringing)) return silenceTimers();
      openPanel(b, ctx, cfg);
    });

    return {
      destroy() {
        cancelAnimationFrame(firstFrame);
        clearTimeout(hideTimer);
        tick.stop();
        for (const off of offs) off();
      },
    };
  },
};

function mediaAction(m, action) {
  run(m.from === "youtube" ? "youtube_control" : "media_control", { action });
}

/* ---------- the open island ---------- */

function openPanel(anchor, ctx, cfg) {
  const el = ctx.openPopup(anchor, {
    width: 340,
    className: "island-pop",
    build(body) {
      let key = "";
      let dragging = false;
      const inner = document.createElement("div");
      inner.className = "isl-panel";
      body.append(inner);

      const media = () => (cfg.media ? currentMedia() : null);
      const timerList = () => (cfg.timer ? timers.items.filter((x) => !x.done || x.ringing) : []);
      const watchList = () => (cfg.stopwatch ? stopwatches.items : []);

      const mediaHtml = (m) => `<section class="isl-media">
          <div class="mp-top">${art(m)}<div class="mp-meta"><div class="mp-title">${escapeHtml(m.title)}</div><div class="mp-artist">${escapeHtml(m.artist)}</div></div>
          ${m.from === "youtube" ? `<button class="icon-btn" data-youtube aria-label="${t("Queue and chapters")}" title="${t("Queue and chapters")}">${icon("dots")}</button>` : ""}</div>
          ${m.duration ? `<div class="mp-seek"><span class="mp-pos"></span><input class="range" type="range" min="0" max="${m.duration}" step="1000" value="0" aria-label="${t("Position")}" /><span>${formatDuration(m.duration)}</span></div>` : ""}
          <div class="mp-ctl">
            ${m.from === "youtube" ? "" : `<button class="icon-btn" data-act="previous" aria-label="${t("Previous")}">${icon("previous")}</button>`}
            <button class="icon-btn is-big" data-act="toggle" aria-label="${m.playing ? t("Pause") : t("Play")}">${icon(m.playing ? "pause" : "play")}</button>
            ${m.next ? `<button class="icon-btn" data-act="next" aria-label="${t("Next")}">${icon("next")}</button>` : ""}
          </div></section>`;

      const rowHtml = (x, kind) => `<div class="isl-row is-${kind}" data-kind="${kind}" data-id="${x.id}">
          <div><strong class="isl-num" data-time></strong><small>${escapeHtml(x.name)}</small></div>
          <span>${kind === "timer" && !x.done ? `<button class="chip-btn" data-more>+1 ${t("min")}</button>` : ""}
          ${x.done ? "" : `<button class="icon-btn is-main" data-toggle aria-label="${x.running ? t("Pause") : t("Play")}">${icon(x.running ? "pause" : "play")}</button>`}
          <button class="icon-btn" data-del aria-label="${t("Delete")}">${icon("close")}</button></span></div>`;

      const emptyHtml = () => `<div class="isl-empty"><p>${t("Nothing going on")}</p>
          ${cfg.timer || cfg.stopwatch ? `<div class="isl-quick">
            ${cfg.timer ? [5, 15, 25].map((m) => `<button class="chip-btn" data-min="${m}">${icon("timer")} ${m} ${t("min")}</button>`).join("") : ""}
            ${cfg.stopwatch ? `<button class="chip-btn" data-watch-start>${icon("stopwatch")} ${t("Stopwatch")}</button>` : ""}</div>` : ""}</div>`;

      function numbers() {
        const m = media();
        const range = inner.querySelector(".range");
        if (m && range && !dragging) {
          const p = m.position();
          range.value = String(p);
          range.style.setProperty("--fill", `${(p / m.duration) * 100}%`);
          inner.querySelector(".mp-pos").textContent = formatDuration(p);
        }
        for (const r of inner.querySelectorAll(".isl-row")) {
          const isTimer = r.dataset.kind === "timer";
          const x = (isTimer ? timers : stopwatches).items.find((y) => String(y.id) === r.dataset.id);
          if (x) r.querySelector("[data-time]").textContent = isTimer ? (x.done ? t("Done!") : formatDuration(remaining(x))) : shortElapsed(x);
        }
      }

      function paint() {
        const m = media();
        const tl = timerList();
        const wl = watchList();
        const rows = (list) => list.map((x) => [x.id, x.running, Boolean(x.done)]);
        const nextKey = JSON.stringify([m && [m.from, m.title, m.artist, m.thumb.length, m.playing, m.duration, m.next], rows(tl), rows(wl)]);
        if (nextKey !== key) {
          key = nextKey;
          dragging = false;
          const parts = [m ? mediaHtml(m) : "", ...tl.map((x) => rowHtml(x, "timer")), ...wl.map((x) => rowHtml(x, "stopwatch"))];
          inner.innerHTML = parts.join("") || emptyHtml();
          ctx.repositionPopup();
        }
        live.run();
      }

      const live = ticker(numbers, 1000, () => Boolean(media()?.playing) || timerList().some((x) => x.running) || watchList().some((x) => x.running));

      inner.addEventListener("click", (e) => {
        const act = e.target.closest("[data-act]");
        const m = media();
        if (act && m) return mediaAction(m, act.dataset.act);
        if (e.target.closest("[data-youtube]")) return openYoutubePanel(anchor, { ...ctx, openPopup: (a, o) => ctx.openPopup(a, { ...o, kind: "youtube" }) }, {});
        const min = e.target.closest("[data-min]");
        if (min) return startTimer(Number(min.dataset.min) * 60_000);
        if (e.target.closest("[data-watch-start]")) return startStopwatch();
        const r = e.target.closest(".isl-row");
        if (!r) return;
        const isTimer = r.dataset.kind === "timer";
        const from = isTimer ? timers : stopwatches;
        const x = from.items.find((y) => String(y.id) === r.dataset.id);
        if (!x) return;
        if (e.target.closest("[data-del]")) from.remove(x.id);
        else if (e.target.closest("[data-more]")) {
          timers.update(x.id, { duration: x.duration + 60_000, remainingMs: x.remainingMs + 60_000, ...(x.running ? { endsAt: x.endsAt + 60_000 } : {}) });
        } else if (e.target.closest("[data-toggle]")) {
          if (isTimer) timers.update(x.id, x.running ? { running: false, remainingMs: remaining(x) } : { running: true, endsAt: Date.now() + x.remainingMs });
          else stopwatches.update(x.id, x.running ? { running: false, accumulated: elapsed(x) } : { running: true, startedAt: Date.now() });
        }
      });
      inner.addEventListener("input", (e) => {
        if (!e.target.matches(".range")) return;
        dragging = true;
        e.target.style.setProperty("--fill", `${(Number(e.target.value) / Number(e.target.max)) * 100}%`);
        inner.querySelector(".mp-pos").textContent = formatDuration(Number(e.target.value));
      });
      inner.addEventListener("change", (e) => {
        if (!e.target.matches(".range")) return;
        dragging = false;
        run(media()?.from === "youtube" ? "youtube_seek" : "media_seek", { positionMs: Number(e.target.value) });
      });

      const offs = [];
      if (cfg.media) offs.push(mediaSource.subscribe(paint), youtubeSource.subscribe(paint));
      if (cfg.timer) offs.push(timers.subscribe(paint));
      if (cfg.stopwatch) offs.push(stopwatches.subscribe(paint));
      paint();
      return () => {
        live.stop();
        for (const off of offs) off();
      };
    },
  });
  if (el) growFrom(el, anchor);
}

/** Makes the panel start (and end) as the capsule: moved over it and scaled
 * to its size. The styles then animate that transform away. */
function growFrom(el, anchor) {
  const a = anchor.getBoundingClientRect();
  const w = el.offsetWidth;
  const h = el.offsetHeight;
  if (!a.width || !w || !h) return;
  const dx = a.left + a.width / 2 - (el.offsetLeft + w / 2);
  const dy = el.classList.contains("from-top") ? a.top - el.offsetTop : a.bottom - (el.offsetTop + h);
  // Take that place at once: its styles would animate towards it.
  el.style.transition = "none";
  el.style.setProperty("--isl-from", `translate(${dx}px, ${dy}px) scale(${a.width / w}, ${a.height / h})`);
  void el.offsetWidth;
  el.style.transition = "";
}
