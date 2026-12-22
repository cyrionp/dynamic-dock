// What's new: a small window that opens once after an update (and from
// Settings > Updates & about). The texts live in src/lib/release-notes.js.

import "./whatsnew.css";
import { call, inTauri } from "../lib/tauri.js";
import { loadConfig } from "../lib/config.js";
import { NOTES, notesToShow } from "../lib/release-notes.js";
import { setLang, t } from "../lib/i18n.js";
import { icon } from "../lib/icons.js";
import { escapeHtml } from "../lib/util.js";

const app = document.getElementById("app");

function render(state) {
  const notes = notesToShow(state);
  const list = notes.length
    ? notes.map((n) => `<li>${icon(n.icon)}<div><b>${escapeHtml(t(n.title))}</b><p>${escapeHtml(t(n.text))}</p></div></li>`).join("")
    : `<li>${icon("check")}<div><b>${t("Small fixes and improvements")}</b><p>${t("Nothing new to learn this time.")}</p></div></li>`;
  app.innerHTML = `<header><span class="logo"></span><div><h1>${t("What's new")}</h1>
      <small>${t("Version {version}", { version: escapeHtml(state.version) })}</small></div></header>
    <ul>${list}</ul>
    <footer><button class="primary" data-close>${t("Got it")}</button></footer>`;
  app.querySelector("[data-close]").focus({ preventScroll: true });
}

const close = () => call("whats_new_close").catch(() => {});

app.addEventListener("click", (e) => {
  if (e.target.closest("[data-close]")) close();
});
window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") close();
});

/** The height at which nothing needs to scroll; Rust caps it. */
function wantedHeight() {
  const list = app.querySelector("ul");
  const notes = list.lastElementChild.getBoundingClientRect().bottom - list.getBoundingClientRect().top;
  return Math.ceil(app.querySelector("header").offsetHeight + notes + app.querySelector("footer").offsetHeight + 8);
}

async function boot() {
  setLang((await loadConfig()).lang);
  const state = inTauri ? await call("whats_new_state") : { version: "dev", lastVersion: "", seen: [], freshInstall: false };
  render(state);
  // Shown only now, painted and in its final size. From here on these
  // notes count as seen.
  await call("whats_new_ready", { seen: NOTES.map((n) => n.id), height: wantedHeight() });
}

boot().catch((err) => call("log_message", { message: `what's new: ${err?.stack || err}` }).catch(() => {}));
