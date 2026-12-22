// Search in the settings window. The index is read from the pages themselves
// (their rows, headings, buttons and cards), so a new setting or page can be
// found without being listed anywhere.

import { escapeHtml } from "../lib/util.js";

/* ---------- comparing words ---------- */

// One letter in, one letter out, so a match can be marked in the original.
// "ğ" and "g" count as "k": Turkish endings turn "opaklık" into "opaklığı".
const foldChar = (c) => {
  const f = c.toLowerCase().normalize("NFD").charAt(0);
  return f === "ı" ? "i" : f === "g" ? "k" : /[\p{L}\p{N}]/u.test(f) ? f : " ";
};
const fold = (s) => Array.from(String(s ?? ""), (c) => (c.length > 1 ? "  " : foldChar(c))).join("");
const wordsOf = (s) => fold(s).split(" ").filter(Boolean);

// Different words for the same thing, in both languages.
const SAME = [
  ["opaklık", "saydamlık", "şeffaflık", "opacity", "transparency"],
  ["tema", "görünüm", "theme", "appearance"],
  ["kısayol", "shortcut", "hotkey"],
  ["güncelleme", "sürüm", "versiyon", "update", "version"],
  ["yedek", "yedekle", "backup", "export", "import"],
  ["ekran", "monitör", "screen", "monitor", "display"],
  ["yazı", "metin", "font", "text"],
  ["animasyon", "hareket", "animation", "motion"],
  ["pil", "batarya", "şarj", "battery"],
  ["simge", "ikon", "icon"],
  ["çubuk", "bar", "dock"],
  ["resim", "fotoğraf", "görsel", "picture", "image", "photo"],
  ["başlangıç", "açılış", "startup", "autostart", "boot"],
  ["boyut", "büyüklük", "size"],
].map((group) => group.map(fold));

/** The typed word, without a plural ending, and its other names. */
function formsOf(word) {
  const own = [word];
  const stem = word.replace(/(ler|lar)$/, "");
  if (stem !== word && stem.length >= 3) own.push(stem);
  const others = SAME.filter((g) => g.some((w) => own.includes(w) || (word.length >= 4 && w.startsWith(word)))).flat();
  return { own, others: others.filter((w) => !own.includes(w)) };
}

const starts = (words, form) => words.some((w) => w.startsWith(form));

function wordScore(e, { own, others }) {
  if (own.some((f) => e.f.label.startsWith(f))) return 100;
  if (own.some((f) => starts(e.f.labelWords, f))) return 80;
  if (own.some((f) => f.length >= 3 && e.f.label.includes(f))) return 50;
  if (own.some((f) => starts(e.f.alt, f))) return 45;
  if (others.some((f) => starts(e.f.labelWords, f) || starts(e.f.alt, f))) return 40;
  if (own.some((f) => starts(e.f.options, f))) return 30;
  if (own.some((f) => starts(e.f.hint, f))) return 20;
  return 0;
}

/** Entries that hold every typed word, best first. */
export function find(index, query, limit = 40) {
  const forms = wordsOf(query).map(formsOf);
  if (!forms.length) return [];
  const hits = [];
  index.forEach((e, i) => {
    let score = 0;
    let own = false;
    for (const form of forms) {
      const s = wordScore(e, form);
      if (s) own = true;
      // "cat volume": a word may also name the page or the heading.
      else if (!form.own.some((f) => starts(e.f.place, f))) return;
      score += s || 10;
    }
    if (own) hits.push({ e, i, score: score + (e.kind === "page" ? 15 : e.kind === "row" ? 5 : 0) - (e.needs ? 10 : 0) });
  });
  return hits.sort((a, b) => b.score - a.score || a.i - b.i).slice(0, limit).map((h) => h.e);
}

/** The label with the typed words marked. */
export function markLabel(label, query) {
  const chars = [...label];
  const folded = chars.map((c) => (c.length > 1 ? " " : foldChar(c))).join("");
  const on = new Array(chars.length).fill(false);
  for (const word of wordsOf(query)) {
    const at = folded.startsWith(word) ? 0 : folded.indexOf(` ${word}`) + 1 || (word.length >= 3 ? folded.indexOf(word) : -1);
    if (at >= 0) on.fill(true, at, at + word.length);
  }
  let out = "";
  chars.forEach((c, i) => {
    if (on[i] && !on[i - 1]) out += "<mark>";
    out += escapeHtml(c);
    if (on[i] && !on[i + 1]) out += "</mark>";
  });
  return out;
}

/* ---------- reading a page ---------- */

const textOf = (el) => (el?.textContent ?? "").replace(/\s+/g, " ").trim();

/** Everything on a page that can be searched for, in order. */
export function scan(root, section) {
  const out = [];
  let page = "";
  let group = "";
  const add = (kind, el, label, hint = "", options = []) => {
    if (label) out.push({ id: [section, kind === "page" ? "" : group, kind, label].join("|"), section, kind, page, group: kind === "page" || kind === "group" ? "" : group, label, hint, options, path: el.querySelector("[data-path]")?.dataset.path, el });
  };
  for (const el of root.querySelectorAll("h2, h3, .row, .list-editor > .row-label, .theme, .bg-card, .bar-tools .ghost, .list-add .ghost, .update-line button")) {
    if (el.closest(".zones")) continue; // widgets have entries of their own
    if (el.matches("h2")) {
      page = textOf(el);
      add("page", el, page, textOf(root.querySelector(".lead")));
    } else if (el.matches("h3")) {
      group = textOf(el);
      add("group", el, group, textOf(el.nextElementSibling?.querySelector("p.row-hint")));
    } else if (el.matches(".row")) {
      add("row", el, textOf(el.querySelector(".row-label")), textOf(el.querySelector(".row-text .row-hint")), [...el.querySelectorAll("option")].map(textOf));
    } else if (el.matches(".theme")) {
      add("card", el, textOf(el.querySelector("b")), textOf(el.querySelector("small")));
    } else if (el.matches(".bg-card")) {
      // Your own pictures and "None" stay out.
      if (!("bgPick" in el.dataset) || el.dataset.bgPick.startsWith("b:")) add("card", el, textOf(el.querySelector("small")));
    } else add(el.matches(".row-label") ? "row" : "button", el, textOf(el));
  }
  return out;
}

/** Prepares an entry for find(). `alt` is the same entry in English. */
export function prepare(e, alt) {
  const { el, ...rest } = e;
  const label = fold(e.label);
  return {
    ...rest,
    f: {
      label,
      labelWords: label.split(" ").filter(Boolean),
      alt: wordsOf(alt?.label),
      options: wordsOf([...e.options, ...(alt?.options ?? [])].join(" ")),
      hint: wordsOf(`${e.hint} ${alt?.hint ?? ""}`),
      place: wordsOf(`${e.page} ${e.group} ${alt?.page ?? ""} ${alt?.group ?? ""}`),
    },
  };
}
