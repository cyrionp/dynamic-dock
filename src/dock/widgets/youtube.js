// YouTube audio: a YouTube link plays as sound only, right from the dock.
// One click on the idle button plays the YouTube link on the clipboard;
// the panel takes a pasted link, shows where you are, the chapters and
// the videos you listened to lately (each continues where it stopped).
// The sound itself is played by Rust (see src-tauri/src/youtube).

import { call, inTauri } from "../../lib/tauri.js";
import { icon } from "../../lib/icons.js";
import { t } from "../../lib/i18n.js";
import { escapeHtml, formatDuration } from "../../lib/util.js";
import { youtube as source } from "../data.js";

const RATES = [0.75, 1, 1.25, 1.5, 1.75, 2];

const run = (cmd, args) => call(cmd, args).catch(() => {});

/** Where the video is now; while playing it moves on by itself. */
function position(y) {
  const { positionMs = 0, durationMs = 0, playing = false } = y.timeline ?? {};
  const now = positionMs + (playing ? (Date.now() - (y.at || Date.now())) * (y.rate || 1) : 0);
  return durationMs ? Math.min(now, durationMs) : now;
}

const isPlaying = (y) => Boolean(y.timeline?.playing);
const hasTrack = (y) => Boolean(y.track);

/** A round arrow with the number of seconds in it (as in the media widget). */
const skipIcon = (seconds, forward) =>
  `<svg class="ic ic-skip" viewBox="0 0 24 24" aria-hidden="true">${
    forward ? '<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.6 3.6v3.6H16"/>' : '<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3"/><path d="M4.4 3.6v3.6H8"/>'
  }<text x="12" y="15.2" text-anchor="middle">${seconds}</text></svg>`;

const skipButton = (seconds, forward) =>
  `<button class="icon-btn" data-skip="${forward ? seconds : -seconds}" aria-label="${escapeHtml(
    forward ? t("Forward {n} seconds", { n: seconds }) : t("Back {n} seconds", { n: seconds })
  )}">${skipIcon(seconds, forward)}</button>`;

const art = (thumb, cls) =>
  thumb ? `<img class="${cls}" src="${escapeHtml(thumb)}" alt="" draggable="false" />` : `<span class="${cls} is-empty">${icon("youtube")}</span>`;

const title = (y) => y.track?.title || (y.loading ? t("Loading…") : "YouTube");

/** The one-click play: the YouTube link on the clipboard, else the panel. */
async function clickIdle(anchor, ctx, opts) {
  const y = source.value;
  if (y.enabled && inTauri) {
    const link = await call("youtube_clipboard_link").catch(() => null);
    if (link) return run("youtube_play", { url: link });
  }
  openPanel(anchor, ctx, opts);
}

export const youtubeWidget = {
  render(el, item, ctx) {
    const o = item.opts;
    const seconds = Number(o.skipSeconds) || 10;
    let y = source.value;
    let key = "";
    const paint = () => {
      const k = JSON.stringify([y.enabled, hasTrack(y), y.track?.title, y.track?.thumbnail, isPlaying(y), y.loading, Boolean(y.error), y.tools?.busy]);
      if (k === key) return;
      key = k;
      el.hidden = Boolean(o.hideIdle && !hasTrack(y));
      if (!hasTrack(y)) {
        const busy = y.loading || y.tools?.busy;
        el.innerHTML = `<button class="btn yt-idle ${busy ? "is-busy" : ""} ${y.error ? "has-error" : ""}" data-mag>${icon("youtube")}</button>`;
        const b = el.firstChild;
        b.addEventListener("pointerenter", () =>
          ctx.showTip(b, y.enabled ? t("YouTube audio: click to play the link you copied") : t("YouTube audio is off"))
        );
        b.addEventListener("pointerleave", () => ctx.hideTip());
        ctx.layoutChanged();
        return;
      }
      el.innerHTML = `<div class="media yt ${isPlaying(y) ? "is-playing" : ""} ${y.loading ? "is-loading" : ""}">
          <button class="media-cover" data-open>${art(y.track.thumbnail, "media-art yt-art")}${
            isPlaying(y) ? '<span class="eq"><i></i><i></i><i></i></span>' : y.loading ? '<span class="yt-spin"></span>' : ""
          }</button>
          ${o.title ? `<button class="media-title" data-open style="max-width:${o.width}px"><span class="marquee"><span>${escapeHtml(title(y))}</span></span></button>` : ""}
          <span class="media-ctl">
            ${skipButton(seconds, false)}
            <button class="icon-btn is-main" data-act="toggle" aria-label="${isPlaying(y) ? t("Pause") : t("Play")}">${icon(isPlaying(y) ? "pause" : "play")}</button>
            ${skipButton(seconds, true)}
          </span>
        </div>`;
      const mq = el.querySelector(".marquee");
      if (mq) {
        requestAnimationFrame(() => {
          const over = mq.firstChild.scrollWidth - mq.clientWidth;
          mq.classList.toggle("is-long", over > 2);
          mq.style.setProperty("--over", `${-over - 8}px`);
          mq.style.setProperty("--dur", `${Math.max(4, over / 25)}s`);
        });
      }
      ctx.layoutChanged();
    };
    const off = source.subscribe((v) => {
      y = v;
      paint();
    });
    el.addEventListener("click", (e) => {
      const act = e.target.closest("[data-act]");
      if (act) return run("youtube_control", { action: act.dataset.act });
      const jump = e.target.closest("[data-skip]");
      if (jump) return run("youtube_skip", { seconds: Number(jump.dataset.skip) });
      if (e.target.closest(".yt-idle")) return clickIdle(e.target.closest(".yt-idle"), ctx, o);
      const open = e.target.closest("[data-open]");
      if (open) openPanel(open, ctx, o);
    });
    // Middle click stops and frees the player.
    el.addEventListener("auxclick", (e) => {
      if (e.button === 1 && hasTrack(y)) run("youtube_control", { action: "stop" });
    });
    paint();
    return { destroy: off };
  },
};

function openPanel(anchor, ctx, opts) {
  const seconds = Number(opts.skipSeconds) || 10;
  ctx.openPopup(anchor, {
    width: 380,
    className: "yt-pop media-pop",
    focus: true,
    build(body) {
      let y = source.value;
      let timer = 0;
      let dragging = false;
      let last = "";

      const offHtml = () => `<div class="empty">${icon("youtube")}<p>${t("YouTube audio is off")}</p>
          <p class="hint">${t("Turn it on in Settings → YouTube audio. Links then play as sound only, right from the dock.")}</p>
          <button class="btn-primary" data-settings>${t("Open settings")}</button></div>`;

      const toolsHtml = () => {
        const tl = y.tools || {};
        if (y.engine === "official") return "";
        if (tl.busy) {
          const what = tl.step === "deno" ? "Deno" : "yt-dlp";
          return `<p class="hint">${escapeHtml(t("Getting {what} ready… {percent}%", { what, percent: tl.percent || 0 }))}</p>
            <div class="yt-bar"><i style="width:${tl.percent || 0}%"></i></div>`;
        }
        if (tl.error) return `<p class="hint is-error">${escapeHtml(t("Couldn't get the helpers: {error}", { error: tl.error }))}</p>`;
        if (!tl.installed) return `<p class="hint">${t("The first link downloads yt-dlp and Deno (about 60 MB, once).")}</p>`;
        return "";
      };

      const nowHtml = () => {
        if (!hasTrack(y)) return "";
        const tr = y.track;
        const dur = y.timeline?.durationMs || tr.durationMs || 0;
        const chapters = (tr.chapters || []).length > 1 ? tr.chapters : [];
        return `<div class="mp-top">
            ${art(tr.thumbnail, "mp-art yt-cover")}
            <div class="mp-meta"><div class="mp-title" title="${escapeHtml(title(y))}">${escapeHtml(title(y))}</div>
            <div class="mp-artist">${escapeHtml(tr.channel || "")}</div>
            <div class="mp-src">${y.ad ? `<b class="yt-ad">${t("Ad playing")}</b>` : y.loading ? t("Loading…") : tr.live ? t("Live") : "YouTube"}</div></div>
          </div>
          ${dur && !tr.live ? `<div class="mp-seek"><span class="mp-pos">0:00</span><input class="range" type="range" min="0" max="${dur}" step="1000" value="0" /><span>${formatDuration(dur)}</span></div>` : ""}
          <div class="mp-ctl">
            <button class="icon-btn" data-act="stop" aria-label="${t("Stop")}">${icon("stop")}</button>
            ${skipButton(seconds, false)}
            <button class="icon-btn is-big" data-act="toggle" aria-label="${isPlaying(y) ? t("Pause") : t("Play")}">${icon(isPlaying(y) ? "pause" : "play")}</button>
            ${skipButton(seconds, true)}
            <select class="yt-rate" aria-label="${t("Speed")}">${RATES.map((r) => `<option value="${r}" ${Math.abs(r - (y.rate || 1)) < 0.01 ? "selected" : ""}>${r}×</option>`).join("")}</select>
          </div>
          ${
            chapters.length
              ? `<div class="pop-sub">${t("Chapters")}</div><div class="yt-list yt-chapters">${chapters
                  .map((c) => `<button class="yt-chapter" data-seek="${c.startMs}"><em>${formatDuration(c.startMs)}</em><span>${escapeHtml(c.title)}</span></button>`)
                  .join("")}</div>`
              : ""
          }`;
      };

      const recentHtml = () => {
        const list = (y.recent || []).filter((r) => r.id !== y.track?.id).slice(0, 8);
        if (!list.length) return "";
        return `<div class="pop-sub">${t("Listened lately")}</div><div class="yt-list">${list
          .map((r) => {
            const pct = r.durationMs ? Math.min(100, (r.positionMs / r.durationMs) * 100) : 0;
            return `<div class="yt-recent" data-play="${escapeHtml(r.id)}">
              ${art(r.thumbnail, "yt-thumb")}
              <span class="yt-recent-text"><b>${escapeHtml(r.title || r.id)}</b><small>${escapeHtml(r.channel || "")}${
                r.durationMs ? ` · ${formatDuration(r.positionMs)} / ${formatDuration(r.durationMs)}` : ""
              }</small><span class="yt-progress"><i style="width:${pct}%"></i></span></span>
              <button class="icon-btn" data-forget="${escapeHtml(r.id)}" aria-label="${t("Remove")}">${icon("close")}</button>
            </div>`;
          })
          .join("")}</div>`;
      };

      const paint = () => {
        if (!y.enabled) {
          body.innerHTML = offHtml();
          return;
        }
        const keep = body.querySelector(".yt-link")?.value ?? "";
        body.innerHTML = `<div class="pop-title"><span>${t("YouTube audio")}</span><small class="yt-engine">${
          y.engine === "official" ? t("Official (YouTube player)") : t("Light")
        }</small></div>
          <form class="row-form yt-form"><input class="input yt-link" placeholder="${t("Paste a YouTube link")}" spellcheck="false" />
          <button class="btn-primary" type="submit">${icon("play")}</button></form>
          ${
            y.error
              ? `<div class="yt-error"><p class="hint is-error">${escapeHtml(t(y.error))}</p><button class="chip-btn" data-copy-error>${icon("clipboard")} ${t("Copy")}</button></div>`
              : ""
          }
          ${toolsHtml()}
          ${nowHtml()}
          ${recentHtml()}`;
        const input = body.querySelector(".yt-link");
        input.value = keep;
        if (!hasTrack(y)) requestAnimationFrame(() => input.focus());
        tick();
      };

      const tick = () => {
        clearTimeout(timer);
        const range = body.querySelector(".range");
        if (range && !dragging) {
          const p = position(y);
          range.value = String(p);
          range.style.setProperty("--fill", `${(p / Number(range.max)) * 100}%`);
          body.querySelector(".mp-pos").textContent = formatDuration(p);
        }
        if (isPlaying(y)) timer = setTimeout(tick, 500);
      };

      const off = source.subscribe((v) => {
        y = v;
        const k = JSON.stringify([
          y.enabled,
          y.engine,
          y.error,
          y.loading,
          y.ad,
          y.rate,
          isPlaying(y),
          y.track,
          y.tools,
          (y.recent || []).map((r) => r.id + r.positionMs),
          y.timeline?.durationMs,
        ]);
        if (k !== last) {
          last = k;
          paint();
        } else tick();
      });

      body.addEventListener("submit", (e) => {
        e.preventDefault();
        const url = body.querySelector(".yt-link").value.trim();
        if (url) run("youtube_play", { url }).then(() => (body.querySelector(".yt-link").value = ""));
      });
      body.addEventListener("click", (e) => {
        if (e.target.closest("[data-settings]")) return run("open_settings");
        const copy = e.target.closest("[data-copy-error]");
        if (copy) {
          navigator.clipboard?.writeText(y.error).then(() => (copy.lastChild.textContent = ` ${t("Copied")}`)).catch(() => {});
          return;
        }
        const act = e.target.closest("[data-act]");
        if (act) return run("youtube_control", { action: act.dataset.act });
        const jump = e.target.closest("[data-skip]");
        if (jump) return run("youtube_skip", { seconds: Number(jump.dataset.skip) });
        const seek = e.target.closest("[data-seek]");
        if (seek) return run("youtube_seek", { positionMs: Number(seek.dataset.seek) });
        const forget = e.target.closest("[data-forget]");
        if (forget) return run("youtube_forget", { id: forget.dataset.forget });
        const play = e.target.closest("[data-play]");
        if (play) return run("youtube_play", { url: play.dataset.play });
      });
      body.addEventListener("change", (e) => {
        if (e.target.matches(".yt-rate")) return run("youtube_rate", { rate: Number(e.target.value) });
        if (!e.target.matches(".range")) return;
        dragging = false;
        run("youtube_seek", { positionMs: Number(e.target.value) });
      });
      body.addEventListener("input", (e) => {
        if (!e.target.matches(".range")) return;
        dragging = true;
        e.target.style.setProperty("--fill", `${(Number(e.target.value) / Number(e.target.max)) * 100}%`);
        body.querySelector(".mp-pos").textContent = formatDuration(Number(e.target.value));
      });
      paint();
      return () => {
        off();
        clearTimeout(timer);
      };
    },
  });
}
