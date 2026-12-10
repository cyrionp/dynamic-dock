// Experimental widgets (Settings > Experimental): microphone and camera
// in use, Bluetooth devices, and the file shelf. Each draws nothing while
// its switch is off, so a bar that still lists it stays as it was.

import { call, inTauri } from "../../lib/tauri.js";
import { icon } from "../../lib/icons.js";
import { t } from "../../lib/i18n.js";
import { escapeHtml, formatBytes } from "../../lib/util.js";
import { privacy as privacySource, bluetooth as bluetoothSource, paintIcon, getIcon } from "../data.js";
import { demo } from "../demo.js";

const off = (el) => {
  el.hidden = true;
  return {};
};

/* ---------- microphone and camera ---------- */

function appRows(list) {
  return list
    .map(
      (a, i) => `<div class="pv-app"><img class="pv-app-ic" data-pv="${i}" hidden alt="" /><span>${escapeHtml(a.name)}</span></div>`
    )
    .join("");
}

export const privacyWidget = {
  render(el, item, ctx) {
    if (!ctx.experimental?.privacy) return off(el);
    el.innerHTML = `<button class="btn pv" data-mag><span class="pv-ic is-mic">${icon("mic")}</span><span class="pv-ic is-cam">${icon("camera")}</span></button>`;
    const b = el.firstChild;
    const unsub = privacySource.subscribe((s) => {
      const mic = s.microphone?.length > 0;
      const cam = s.camera?.length > 0;
      el.hidden = !mic && !cam;
      b.querySelector(".is-mic").hidden = !mic;
      b.querySelector(".is-cam").hidden = !cam;
      const names = [...new Set([...(s.microphone || []), ...(s.camera || [])].map((a) => a.name))].join(", ");
      b._tip = mic && cam ? t("Microphone and camera in use: {apps}", { apps: names }) : mic ? t("Microphone in use: {apps}", { apps: names }) : t("Camera in use: {apps}", { apps: names });
      ctx.layoutChanged();
    });
    b.addEventListener("pointerenter", () => ctx.showTip(b, b._tip));
    b.addEventListener("pointerleave", () => ctx.hideTip());
    b.addEventListener("click", () => {
      ctx.openPopup(b, {
        width: 300,
        className: "pv-pop",
        build(body) {
          return privacySource.subscribe((s) => {
            const part = (title, cls, list) =>
              list?.length ? `<div class="pop-sub"><i class="pv-dot ${cls}"></i>${title}</div><div class="pv-list" data-list="${cls}">${appRows(list)}</div>` : "";
            body.innerHTML = `<div class="pop-title">${t("Microphone and camera")}</div>
              ${part(t("Microphone"), "is-mic", s.microphone)}${part(t("Camera"), "is-cam", s.camera)}
              ${!s.microphone?.length && !s.camera?.length ? `<p class="hint">${t("Nothing uses them right now.")}</p>` : ""}`;
            for (const [cls, list] of [["is-mic", s.microphone], ["is-cam", s.camera]]) {
              body.querySelectorAll(`[data-list="${cls}"] [data-pv]`).forEach((img) => {
                const a = list[Number(img.dataset.pv)];
                if (a?.path) paintIcon(img, a.path, icon(cls === "is-mic" ? "mic" : "camera"));
                else img.replaceWith(Object.assign(document.createElement("span"), { innerHTML: icon(cls === "is-mic" ? "mic" : "camera"), className: "pv-app-ic" }));
              });
            }
            ctx.repositionPopup();
          });
        },
      });
    });
    return { destroy: unsub };
  },
};

/* ---------- Bluetooth ---------- */

const KIND_ICON = { headphones: "headphones", mouse: "mouse", keyboard: "keyboard", gamepad: "gamepad", phone: "phone" };
export const btIcon = (kind) => KIND_ICON[kind] || "bluetooth";

export const bluetoothWidget = {
  render(el, item, ctx) {
    if (!ctx.experimental?.bluetooth) return off(el);
    el.innerHTML = `<button class="btn bt" data-mag>${icon("bluetooth")}<span class="bt-n"></span></button>`;
    const b = el.firstChild;
    const unsub = bluetoothSource.subscribe((s) => {
      el.hidden = !s.available;
      const n = s.devices?.length || 0;
      const low = (s.devices || []).some((d) => d.battery != null && d.battery < 15);
      b.classList.toggle("is-low", low);
      b.classList.toggle("is-none", !n);
      b.querySelector(".bt-n").textContent = item.opts.count && n ? String(n) : "";
      b._tip = n ? t("Bluetooth: {n} connected", { n }) : t("Bluetooth: nothing connected");
      ctx.layoutChanged();
    });
    b.addEventListener("pointerenter", () => ctx.showTip(b, b._tip));
    b.addEventListener("pointerleave", () => ctx.hideTip());
    b.addEventListener("click", () => {
      ctx.openPopup(b, {
        width: 300,
        className: "bt-pop",
        build(body) {
          const unsubPop = bluetoothSource.subscribe((s) => {
            const list = (s.devices || [])
              .map(
                (d) => `<div class="dev bt-dev ${d.battery != null && d.battery < 15 ? "is-low" : ""}">${icon(btIcon(d.kind))}<span>${escapeHtml(d.name)}</span>${
                  d.battery != null ? `<em>${d.battery}%</em>` : ""
                }</div>`
              )
              .join("");
            body.innerHTML = `<div class="pop-title">${t("Bluetooth")}</div>
              <div class="devs">${list || `<p class="hint">${t("No Bluetooth devices connected")}</p>`}</div>
              <p class="hint">${t("The battery shows when the device tells Windows.")}</p>
              <div class="update-btns"><button class="chip-btn" data-bt-settings>${icon("gear")} ${t("Bluetooth settings")}</button></div>`;
            ctx.repositionPopup();
          });
          body.addEventListener("click", (e) => {
            if (e.target.closest("[data-bt-settings]")) call("launch", { target: "ms-settings:bluetooth" }).catch(() => {});
          });
          return unsubPop;
        },
      });
    });
    return { destroy: unsub };
  },
};

/* ---------- file shelf ---------- */

let shelfItems = [];
const shelfSubs = new Set();
function setShelf(list) {
  shelfItems = Array.isArray(list) ? list : [];
  for (const fn of shelfSubs) fn(shelfItems);
}
async function shelfCall(cmd, args) {
  if (!inTauri) {
    // In a browser: sample items, and the jobs only pretend.
    if (cmd === "shelf_list") return structuredClone(demo.shelf);
    if (cmd === "shelf_remove") return shelfItems.filter((i) => !args.paths.includes(i.path));
    if (cmd === "shelf_add") return [...args.paths.map((p) => ({ path: p, name: p.split(/[\\/]/).pop(), exists: true, dir: false, size: 0, image: false })), ...shelfItems];
    return shelfItems;
  }
  return call(cmd, args);
}
async function refreshShelf() {
  setShelf(await shelfCall("shelf_list").catch(() => shelfItems));
}

/** A small picture for the item being dragged out: its icon when there is
 * one, else a plain file shape. */
let fallbackDragIcon = "";
function dragIconFor(path) {
  return getIcon(path).then((src) => {
    if (src?.startsWith("data:image/png;base64,")) return src;
    if (!fallbackDragIcon) {
      const c = document.createElement("canvas");
      c.width = c.height = 48;
      const g = c.getContext("2d");
      g.fillStyle = "#4f8cff";
      g.beginPath();
      g.roundRect(8, 4, 32, 40, 6);
      g.fill();
      fallbackDragIcon = c.toDataURL("image/png");
    }
    return fallbackDragIcon;
  });
}

// Loaded when the shelf opens, so a drag starts while the button is still
// held down.
let dragModule = null;
const loadDrag = () => (dragModule ??= inTauri ? import("@crabnebula/tauri-plugin-drag") : Promise.resolve(null));

async function dragOut(paths) {
  if (!inTauri || !paths.length) return;
  const { startDrag } = await loadDrag();
  // Copy only: whatever the drop target, the file on the shelf stays put.
  await startDrag({ item: paths, icon: await dragIconFor(paths[0]), mode: "copy" }).catch((e) => call("log_message", { message: `shelf drag: ${e}` }));
}

function shelfPanel(anchor, ctx) {
  const selected = new Set();
  let busy = "";
  let message = "";
  let resizing = null; // the picture whose shrink options are open

  ctx.openPopup(anchor, {
    width: 360,
    className: "shelf-pop",
    build(body, close) {
      const paint = () => {
        for (const p of [...selected]) if (!shelfItems.some((i) => i.path === p)) selected.delete(p);
        const chosen = shelfItems.filter((i) => selected.has(i.path) && i.exists);
        const rows = shelfItems
          .map(
            (it, i) => `<div class="sh-row ${it.exists ? "" : "is-gone"} ${selected.has(it.path) ? "is-sel" : ""}" data-i="${i}" title="${escapeHtml(it.path)}">
              <button class="sh-check" data-sel aria-label="${t("Select")}">${selected.has(it.path) ? icon("check") : ""}</button>
              <img class="sh-ic" alt="" hidden /><span class="sh-name">${escapeHtml(it.name)}<small>${
                !it.exists ? t("Moved or deleted") : it.dir ? t("Folder") : formatBytes(it.size)
              }</small></span>
              <span class="sh-btns">
                ${it.image && it.exists ? `<button class="icon-btn" data-resize title="${t("Make a smaller copy")}">${icon("image")}</button>` : ""}
                <button class="icon-btn" data-open ${it.exists ? "" : "disabled"} title="${t("Open")}">${icon(it.dir ? "folder" : "file")}</button>
                <button class="icon-btn" data-reveal ${it.exists ? "" : "disabled"} title="${t("Show in folder")}">${icon("search")}</button>
                <button class="icon-btn" data-remove title="${t("Take off the shelf")}">${icon("close")}</button>
              </span></div>${
                resizing === it.path
                  ? `<div class="sh-resize"><span>${t("Longest side")}</span>
                  <select class="select" data-size>${[3840, 2560, 1920, 1280, 800].map((n) => `<option value="${n}" ${n === 1920 ? "selected" : ""}>${n} px</option>`).join("")}</select>
                  <select class="select" data-format><option value="jpg">JPG</option><option value="png">PNG</option></select>
                  <button class="btn-primary" data-resize-go>${t("Make a copy")}</button></div>`
                  : ""
              }`
          )
          .join("");
        body.innerHTML = `<div class="pop-title"><span>${t("Shelf")}</span><em class="sh-count">${shelfItems.length}/50</em></div>
          ${
            shelfItems.length
              ? `<div class="sh-list">${rows}</div>
            <p class="hint">${t("Drag an item out to drop it anywhere; it's copied, the original stays where it is.")}</p>
            <div class="update-btns">
              <button class="chip-btn" data-zip ${busy || !(chosen.length || shelfItems.some((i) => i.exists)) ? "disabled" : ""}>${icon("archive")} ${chosen.length ? t("Zip {n} selected", { n: chosen.length }) : t("Zip all")}</button>
              <button class="chip-btn" data-clear ${busy ? "disabled" : ""}>${t("Empty the shelf")}</button>
            </div>`
              : `<p class="hint sh-empty">${icon("inbox")}<br>${t("Drop files or folders on the Shelf button to keep them here.")}</p>`
          }
          ${busy ? `<p class="hint">${escapeHtml(busy)}</p>` : message ? `<p class="hint ${message.startsWith("!") ? "is-error" : ""}">${escapeHtml(message.replace(/^!/, ""))}</p>` : ""}`;
        body.querySelectorAll(".sh-row").forEach((row) => {
          const it = shelfItems[Number(row.dataset.i)];
          if (it?.exists) paintIcon(row.querySelector(".sh-ic"), it.path, icon(it.dir ? "folder" : "file"));
          else row.querySelector(".sh-ic").replaceWith(Object.assign(document.createElement("span"), { className: "sh-ic", innerHTML: icon("file") }));
        });
        ctx.repositionPopup();
      };

      const job = async (label, cmd, args) => {
        busy = label;
        message = "";
        paint();
        try {
          setShelf(await shelfCall(cmd, args));
          message = t("Done: the new file is at the top of the shelf.");
        } catch (e) {
          message = `!${t("Couldn't do it: {error}", { error: String(e) })}`;
        }
        busy = "";
        paint();
      };

      body.addEventListener("click", async (e) => {
        const row = e.target.closest(".sh-row");
        const it = row ? shelfItems[Number(row.dataset.i)] : null;
        if (e.target.closest("[data-sel]") && it) {
          if (selected.has(it.path)) selected.delete(it.path);
          else selected.add(it.path);
          return paint();
        }
        if (e.target.closest("[data-open]") && it) return shelfCall("shelf_open", { path: it.path }).catch(() => {});
        if (e.target.closest("[data-reveal]") && it) return shelfCall("shelf_reveal", { path: it.path }).catch(() => {});
        if (e.target.closest("[data-remove]") && it) {
          selected.delete(it.path);
          setShelf(await shelfCall("shelf_remove", { paths: [it.path] }).catch(() => shelfItems));
          return;
        }
        if (e.target.closest("[data-resize]") && it) {
          resizing = resizing === it.path ? null : it.path;
          return paint();
        }
        if (e.target.closest("[data-resize-go]") && resizing) {
          const box = e.target.closest(".sh-resize");
          const path = resizing;
          resizing = null;
          return job(t("Making a smaller copy…"), "shelf_resize", { path, max: Number(box.querySelector("[data-size]").value), format: box.querySelector("[data-format]").value });
        }
        if (e.target.closest("[data-zip]")) {
          const chosen = shelfItems.filter((i) => selected.has(i.path) && i.exists);
          const paths = (chosen.length ? chosen : shelfItems.filter((i) => i.exists)).map((i) => i.path);
          selected.clear();
          return job(t("Zipping…"), "shelf_zip", { paths });
        }
        if (e.target.closest("[data-clear]")) {
          selected.clear();
          setShelf(await shelfCall("shelf_remove", { paths: shelfItems.map((i) => i.path) }).catch(() => shelfItems));
        }
      });

      // Dragging a row out of the dock: the selected items if this row is
      // one of them, else just this one.
      let press = null;
      body.addEventListener("pointerdown", (e) => {
        const row = e.target.closest(".sh-row");
        if (!row || e.button !== 0 || e.target.closest("button, select")) return;
        press = { x: e.clientX, y: e.clientY, row };
      });
      body.addEventListener("pointermove", (e) => {
        if (!press || Math.hypot(e.clientX - press.x, e.clientY - press.y) < 6) return;
        const it = shelfItems[Number(press.row.dataset.i)];
        press = null;
        if (!it?.exists) return;
        const paths = selected.has(it.path) ? shelfItems.filter((i) => selected.has(i.path) && i.exists).map((i) => i.path) : [it.path];
        dragOut(paths);
      });
      body.addEventListener("pointerup", () => (press = null));

      loadDrag().catch(() => {});
      shelfSubs.add(paint);
      paint();
      return () => shelfSubs.delete(paint);
    },
  });
}

export const shelfWidget = {
  render(el, item, ctx) {
    if (!ctx.experimental?.shelf) return off(el);
    el.innerHTML = `<button class="btn shelf" data-mag>${icon("inbox")}<i class="sh-badge"></i></button>`;
    const b = el.firstChild;
    const paintButton = (list) => {
      const n = list.length;
      b.querySelector(".sh-badge").textContent = n ? String(n) : "";
      b._tip = n ? t("Shelf: {n} items", { n }) : t("Shelf: drop files here");
    };
    shelfSubs.add(paintButton);
    paintButton(shelfItems);
    refreshShelf();
    b.addEventListener("pointerenter", () => ctx.showTip(b, b._tip));
    b.addEventListener("pointerleave", () => ctx.hideTip());
    b.addEventListener("click", () => shelfPanel(b, ctx));

    // Files dragged from Explorer: Tauri reports where they are over the
    // dock window. Only a drop on this button counts; anywhere else on the
    // dock is ignored.
    let unlisten = null;
    let gone = false;
    const inside = (pos) => {
      if (!pos) return false;
      const r = b.getBoundingClientRect();
      const x = pos.x / devicePixelRatio;
      const y = pos.y / devicePixelRatio;
      return x >= r.left - 6 && x <= r.right + 6 && y >= r.top - 6 && y <= r.bottom + 6;
    };
    if (inTauri) {
      import("@tauri-apps/api/webview")
        .then(({ getCurrentWebview }) =>
          getCurrentWebview().onDragDropEvent(async (e) => {
            const p = e.payload;
            if (p.type === "enter" || p.type === "over") b.classList.toggle("is-drop", inside(p.position));
            else if (p.type === "leave") b.classList.remove("is-drop");
            else if (p.type === "drop") {
              const hit = inside(p.position);
              b.classList.remove("is-drop");
              if (hit && p.paths?.length) {
                setShelf(await shelfCall("shelf_add", { paths: p.paths }).catch(() => shelfItems));
                b.classList.add("is-took");
                setTimeout(() => b.classList.remove("is-took"), 500);
              }
            }
          })
        )
        .then((fn) => {
          if (gone) fn();
          else unlisten = fn;
        })
        .catch(() => {});
    }
    return {
      destroy() {
        gone = true;
        unlisten?.();
        shelfSubs.delete(paintButton);
      },
    };
  },
};
