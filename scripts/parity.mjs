// Parity proof: runs FlashCal v1.3's own layout.js (read from the v1.3 folder, untouched) on the
// same cache, settings and simulated times as the Rust build, and diffs every result.
// usage: node parity.mjs <v1.3 wwwroot> <cache.json> <rust-dump.json> <report.json>
import fs from "node:fs";
import vm from "node:vm";

const [www, cachePath, dumpPath, reportPath] = process.argv.slice(2);
const strip = (s) => s.replace(/^\uFEFF/, "");
const cache = JSON.parse(strip(fs.readFileSync(cachePath, "utf8")));
const dump = JSON.parse(fs.readFileSync(dumpPath, "utf8"));

let fakeNow = Date.now();
const RealDate = Date;
class FakeDate extends RealDate {
  constructor(...a) { if (a.length === 0) super(fakeNow); else super(...a); }
  static now() { return fakeNow; }
}
const ctx = { window: {}, Date: FakeDate, Intl, Math, Number, String, Set, Boolean, Array, Object, JSON, console };
vm.createContext(ctx);
for (const f of ["i18n.js", "layout.js"]) {
  const p = `${www}/js/${f}`;
  if (fs.existsSync(p)) vm.runInContext(fs.readFileSync(p, "utf8"), ctx, { filename: f });
}
const L = ctx.window.FlashCal.layout;
const I = ctx.window.FlashCal.I18N || {};
const trFor = (lang) => (I.strings ? I.strings[lang] : I[lang]) || (typeof I.get === "function" ? I.get(lang) : null) || { noFreeSlots: lang === "fr" ? "Aucun créneau libre sur cette période." : "No free slots in this period." };

const state = {
  events: cache.events,
  calendars: cache.calendars || [],
  enabledCalendarIds: dump.state.enabledCalendarIds,
  showDeclined: dump.state.showDeclined,
  workdayStartHour: dump.state.workdayStartHour,
  workdayEndHour: dump.state.workdayEndHour,
  minFreeSlotMinutes: dump.state.minFreeSlotMinutes,
};
const vis = L.getVisibleEvents(state);
const diffs = [];
let checks = 0;
const near = (a, b) => Math.abs(a - b) < 0.02;
for (const day of dump.days) {
  const { allDay, positioned } = L.buildDayLayout(day.date, vis);
  checks++;
  const jsAll = allDay.map((e) => e.id);
  if (JSON.stringify(jsAll) !== JSON.stringify(day.allDay)) diffs.push({ date: day.date, kind: "allDay", js: jsAll, rust: day.allDay });
  const jsP = positioned.map((p) => ({ id: p.ev.id, top: p.top, height: p.height, lane: p.lane, lanes: p.laneCount, span: p.laneSpan }));
  checks++;
  if (jsP.length !== day.placed.length) diffs.push({ date: day.date, kind: "placedCount", js: jsP.length, rust: day.placed.length });
  else jsP.forEach((p, i) => {
    const r = day.placed[i];
    if (p.id !== r.id || !near(p.top, r.top) || !near(p.height, r.height) || p.lane !== r.lane || p.lanes !== r.lanes || p.span !== r.span)
      diffs.push({ date: day.date, kind: "placed", i, js: p, rust: r });
  });
  for (const n of day.next) {
    const [h, m] = n.at.split(":").map(Number);
    const [Y, M, D] = day.date.split("-").map(Number);
    fakeNow = new RealDate(Y, M - 1, D, h, m, 0, 0).getTime();
    const r = L.findNextContextualMeeting(vis);
    checks++;
    const js = { id: r ? r.event.id : null, live: r ? r.isLive : null, mins: r ? r.minsUntil : null };
    if (js.id !== n.id || js.live !== n.live || js.mins !== n.mins) diffs.push({ date: day.date, at: n.at, kind: "next", js, rust: { id: n.id, live: n.live, mins: n.mins } });
  }
  for (const s of day.slots) {
    const [h, m] = s.at.split(":").map(Number);
    const [Y, M, D] = day.date.split("-").map(Number);
    fakeNow = new RealDate(Y, M - 1, D, h, m, 0, 0).getTime();
    const r = L.computeFreeSlotsPreview({ ...state, selectedDate: day.date, lang: s.lang }, s.mode, trFor(s.lang));
    checks++;
    if (r.slotCount !== s.count || r.text !== s.text) diffs.push({ date: day.date, at: s.at, lang: s.lang, mode: s.mode, kind: "slots", js: r, rust: { slotCount: s.count, text: s.text } });
  }
}
// agenda and search: same code as app.js renderAgenda / renderSearchResults (lines 662-740)
const locales = { fr: "fr-FR", en: "en-GB", es: "es-ES", nl: "nl-NL", pt: "pt-PT" };
const cap = (t) => t.charAt(0).toUpperCase() + t.slice(1);
for (const day of dump.days) {
  const start = L.fromDateKey(day.date);
  const groups = [];
  for (let i = 0; i < 14; i++) {
    const d = L.addDays(start, i);
    const key = L.toDateKey(d);
    const evs = vis.filter((ev) => L.eventOnDate(ev, key)).sort((a, b) => Number(b.isAllDay) - Number(a.isAllDay) || new Date(a.startUtc) - new Date(b.startUtc));
    if (evs.length) groups.push({ date: key, ids: evs.map((e) => e.id) });
  }
  checks++;
  if (JSON.stringify(groups) !== JSON.stringify(day.agenda)) diffs.push({ date: day.date, kind: "agenda", js: groups.length, rust: day.agenda.length });
  const d = L.fromDateKey(day.date);
  for (const [lang, rs] of Object.entries(day.dates)) {
    const loc = locales[lang];
    const f = (o) => new Intl.DateTimeFormat(loc, o).format(d);
    const js = [
      cap(f({ weekday: "long", day: "numeric", month: "long" })),
      cap(f({ weekday: "long", day: "numeric", month: "short" })),
      cap(f({ weekday: "short", day: "numeric", month: "short" })),
      f({ weekday: "short", day: "numeric", month: "short" }),
      cap(f({ month: "long", year: "numeric" })),
      cap(f({ weekday: "short", day: "numeric", month: "short" }).replace(/\./g, "")),
    ];
    js.forEach((v, i) => { checks++; if (v !== rs[i]) diffs.push({ date: day.date, lang, kind: "dateText", i, js: v, rust: rs[i] }); });
  }
}
for (const s of dump.searches) {
  const q = s.q.trim().toLowerCase();
  const hits = vis.filter((ev) => (ev.title || "").toLowerCase().includes(q) || (ev.organizerName || "").toLowerCase().includes(q) || (ev.location || "").toLowerCase().includes(q)
    || (ev.attendees || []).some((a) => (a.name || "").toLowerCase().includes(q) || (a.email || "").toLowerCase().includes(q)))
    .sort((a, b) => new Date(a.startUtc) - new Date(b.startUtc)).slice(0, 60);
  const groups = new Map();
  for (const ev of hits) { const k = L.toDateKey(new Date(ev.startUtc)); if (!groups.has(k)) groups.set(k, []); groups.get(k).push(ev.id); }
  const js = [...groups].map(([date, ids]) => ({ date, ids }));
  checks++;
  if (JSON.stringify(js) !== JSON.stringify(s.groups)) diffs.push({ q: s.q, kind: "search", js, rust: s.groups });
}
{
  const js = [...dump.titlesSorted].sort((a, b) => a.localeCompare(b));
  checks++;
  const bad = js.map((t, i) => [t, dump.titlesSorted[i]]).filter(([a, b]) => a !== b);
  if (bad.length) diffs.push({ kind: "titleOrder", count: bad.length, firstJs: bad.slice(0, 5).map((x) => x[0]), firstRust: bad.slice(0, 5).map((x) => x[1]) });
}
const kinds = {};
for (const d of diffs) kinds[d.kind] = (kinds[d.kind] || 0) + 1;
fs.writeFileSync(reportPath, JSON.stringify({ days: dump.days.length, checks, diffCount: diffs.length, kinds, diffs: diffs.slice(0, 60) }, null, 2));
console.log(`days ${dump.days.length}, checks ${checks}, differences ${diffs.length}`, kinds);
if (diffs.length > 0) process.exitCode = 1;
