(() => {
  "use strict";
  const FC = (window.FlashCal = window.FlashCal || {});

  function toDateKey(d) {
    const y = d.getFullYear();
    const m = String(d.getMonth() + 1).padStart(2, "0");
    const day = String(d.getDate()).padStart(2, "0");
    return `${y}-${m}-${day}`;
  }

  function fromDateKey(key) {
    const [y, m, d] = key.split("-").map(Number);
    return new Date(y, m - 1, d);
  }

  function addDays(dateObj, delta) {
    const copy = new Date(dateObj.getFullYear(), dateObj.getMonth(), dateObj.getDate());
    copy.setDate(copy.getDate() + delta);
    return copy;
  }

  function startOfWeekMonday(dateObj) {
    const dow = (dateObj.getDay() + 6) % 7;
    return addDays(dateObj, -dow);
  }

  function formatTime(d) {
    return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  }

  function getVisibleEvents(state) {
    const enabled = new Set(state.enabledCalendarIds);
    const defaultCal = state.calendars.find((c) => c.isDefault);
    if (enabled.size === 0 && defaultCal) {
      enabled.add(defaultCal.id);
      enabled.add("default");
    }

    return state.events.filter((ev) => {
      if (ev.isCancelled) return false;
      if (!state.showDeclined && (ev.responseStatus || "").toLowerCase() === "declined") return false;
      if (enabled.size > 0 && ev.calendarId && !enabled.has(ev.calendarId)) return false;
      return true;
    });
  }

  function eventOnDate(ev, dateKey) {
    if (!ev || !ev.startUtc || !ev.endUtc) return false;
    const dayStart = fromDateKey(dateKey);
    const dayEnd = addDays(dayStart, 1);

    if (ev.isAllDay) {
      const startStr = String(ev.startUtc);
      const endStr = String(ev.endUtc);
      const s = new Date(startStr);
      const e = new Date(endStr);
      if (Number.isNaN(s.getTime()) || Number.isNaN(e.getTime())) return false;
      const sKey = startStr.endsWith("T00:00:00Z") || startStr.includes("T00:00:00+00:00")
        ? startStr.slice(0, 10)
        : toDateKey(s);
      const eKey = endStr.endsWith("T00:00:00Z") || endStr.includes("T00:00:00+00:00")
        ? endStr.slice(0, 10)
        : toDateKey(e);
      return dateKey >= sKey && dateKey < eKey;
    }

    const s = new Date(ev.startUtc);
    const e = new Date(ev.endUtc);
    if (Number.isNaN(s.getTime()) || Number.isNaN(e.getTime())) return false;
    return e > dayStart && s < dayEnd;
  }

  function buildDayLayout(dateKey, visibleEvents) {
    const dayStart = fromDateKey(dateKey);
    const dayEnd = addDays(dayStart, 1);
    const allDay = [];
    const timed = [];

    for (const ev of visibleEvents) {
      if (!eventOnDate(ev, dateKey)) continue;
      if (ev.isAllDay) {
        allDay.push(ev);
        continue;
      }

      const s = new Date(ev.startUtc);
      const e = new Date(ev.endUtc);
      const clampedStart = s < dayStart ? dayStart : s;
      const clampedEnd = e > dayEnd ? dayEnd : e;
      const top = (clampedStart - dayStart) / 60000;
      const actualDur = Math.max(1, (clampedEnd - clampedStart) / 60000);
      const visualDur = Math.min(1440 - top, Math.max(actualDur, 24));
      timed.push({ ev, top, endVisual: top + visualDur, actualDur });
    }

    allDay.sort((a, b) => (a.title || "").localeCompare(b.title || ""));
    timed.sort((a, b) => a.top - b.top || b.actualDur - a.actualDur || (a.ev.title || "").localeCompare(b.ev.title || ""));

    const positioned = [];
    let cluster = [];
    let clusterMaxEnd = -1;

    function flush() {
      if (!cluster.length) return;
      const laneEnds = [];
      const assigned = [];
      for (const item of cluster) {
        let lane = laneEnds.findIndex((end) => end <= item.top + 0.01);
        if (lane === -1) {
          lane = laneEnds.length;
          laneEnds.push(item.endVisual);
        } else {
          laneEnds[lane] = item.endVisual;
        }
        assigned.push({ ...item, lane });
      }
      const totalLanes = laneEnds.length;
      for (const item of assigned) {
        let span = 1;
        for (let next = item.lane + 1; next < totalLanes; next++) {
          const blocked = assigned.some(
            (o) => o.lane === next && o.top < item.endVisual - 0.01 && o.endVisual > item.top + 0.01
          );
          if (blocked) break;
          span++;
        }
        positioned.push({
          ev: item.ev,
          top: item.top,
          height: Math.max(24, item.endVisual - item.top),
          lane: item.lane,
          laneCount: totalLanes,
          laneSpan: span
        });
      }
      cluster = [];
      clusterMaxEnd = -1;
    }

    for (const item of timed) {
      if (!cluster.length || item.top < clusterMaxEnd - 0.01) {
        cluster.push(item);
        if (item.endVisual > clusterMaxEnd) clusterMaxEnd = item.endVisual;
      } else {
        flush();
        cluster.push(item);
        clusterMaxEnd = item.endVisual;
      }
    }
    flush();

    return { allDay, positioned };
  }

  function findNextContextualMeeting(visibleEvents) {
    const now = Date.now();
    const eligible = visibleEvents.filter((e) => {
      if (e.isCancelled || e.isAllDay) return false;
      if ((e.responseStatus || "").toLowerCase() === "declined") return false;
      return new Date(e.endUtc).getTime() > now;
    });

    const live = eligible
      .filter((e) => new Date(e.startUtc).getTime() <= now)
      .sort((a, b) => Number(Boolean(b.joinUrl)) - Number(Boolean(a.joinUrl)) || new Date(a.endUtc) - new Date(b.endUtc))[0];

    const upcoming = eligible
      .filter((e) => {
        const diff = (new Date(e.startUtc).getTime() - now) / 60000;
        return diff > 0 && diff <= 15;
      })
      .sort((a, b) => new Date(a.startUtc) - new Date(b.startUtc) || Number(Boolean(b.joinUrl)) - Number(Boolean(a.joinUrl)))[0];

    if (upcoming && (!live || (new Date(upcoming.startUtc).getTime() - now) / 60000 <= 5)) {
      const mins = Math.max(1, Math.ceil((new Date(upcoming.startUtc).getTime() - now) / 60000));
      return { event: upcoming, isLive: false, minsUntil: mins };
    }
    if (live) {
      return { event: live, isLive: true, minsUntil: 0 };
    }
    return null;
  }

  function computeFreeSlotsPreview(state, mode, tr) {
    const dayCount = mode === "week" ? 3 : 1;
    const startHour = Math.max(5, Math.min(14, Number(state.workdayStartHour ?? 9)));
    const endHour = Math.max(startHour + 1, Math.min(23, Number(state.workdayEndHour ?? 18)));
    const minMins = Math.max(15, Number(state.minFreeSlotMinutes ?? 30));

    const enabled = new Set(state.enabledCalendarIds);
    const busyEvents = state.events.filter((e) => {
      if (e.isCancelled) return false;
      if ((e.responseStatus || "").toLowerCase() === "declined") return false;
      const showAs = (e.showAs || "").toLowerCase();
      if (showAs === "free" || showAs === "workingelsewhere") return false;
      if (enabled.size > 0 && e.calendarId && !enabled.has(e.calendarId)) return false;
      return true;
    });

    const now = new Date();
    const todayKey = toDateKey(now);
    const mod = now.getMinutes() % 15;
    const roundedNow = new Date(now.getFullYear(), now.getMonth(), now.getDate(), now.getHours(), now.getMinutes(), 0, 0);
    if (mod !== 0 || now.getSeconds() > 0) {
      roundedNow.setMinutes(roundedNow.getMinutes() + (15 - mod));
    }

    const dates = [];
    let cursor = fromDateKey(state.selectedDate);
    if (dayCount > 1 && toDateKey(cursor) === todayKey) {
      const todayEnd = new Date(cursor.getFullYear(), cursor.getMonth(), cursor.getDate(), endHour, 0, 0, 0);
      if (roundedNow >= todayEnd) {
        cursor = addDays(cursor, 1);
      }
    }
    while (dates.length < dayCount) {
      const dow = cursor.getDay();
      if (dayCount === 1 || (dow !== 0 && dow !== 6)) {
        dates.push(new Date(cursor.getTime()));
      }
      cursor = addDays(cursor, 1);
    }

    const lines = [];
    let totalSlots = 0;
    const locMap = { fr: "fr-FR", es: "es-ES", nl: "nl-NL", pt: "pt-PT" };
    const loc = locMap[state.lang] || "en-GB";
    const fmt = new Intl.DateTimeFormat(loc, { weekday: "short", day: "numeric", month: "short" });

    for (const d of dates) {
      const key = toDateKey(d);
      if (key < todayKey) continue;

      const workStart = new Date(d.getFullYear(), d.getMonth(), d.getDate(), startHour, 0, 0, 0);
      const workEnd = new Date(d.getFullYear(), d.getMonth(), d.getDate(), endHour, 0, 0, 0);
      const effStart = key === todayKey && roundedNow > workStart ? roundedNow : workStart;
      if (effStart >= workEnd) continue;

      const intervals = [];
      for (const ev of busyEvents) {
        if (ev.isAllDay) {
          if (eventOnDate(ev, key)) intervals.push([effStart.getTime(), workEnd.getTime()]);
          continue;
        }
        const s = new Date(ev.startUtc).getTime();
        const e = new Date(ev.endUtc).getTime();
        if (e <= effStart.getTime() || s >= workEnd.getTime()) continue;
        intervals.push([Math.max(s, effStart.getTime()), Math.min(e, workEnd.getTime())]);
      }

      intervals.sort((a, b) => a[0] - b[0]);
      const merged = [];
      for (const iv of intervals) {
        if (!merged.length || iv[0] > merged[merged.length - 1][1]) {
          merged.push([iv[0], iv[1]]);
        } else if (iv[1] > merged[merged.length - 1][1]) {
          merged[merged.length - 1][1] = iv[1];
        }
      }

      const slots = [];
      let freeStart = effStart.getTime();
      for (const [bs, be] of merged) {
        if (bs > freeStart && (bs - freeStart) / 60000 >= minMins) {
          slots.push(`${formatTime(new Date(freeStart))}-${formatTime(new Date(bs))}`);
        }
        if (be > freeStart) freeStart = be;
      }
      if (workEnd.getTime() > freeStart && (workEnd.getTime() - freeStart) / 60000 >= minMins) {
        slots.push(`${formatTime(new Date(freeStart))}-${formatTime(workEnd)}`);
      }

      if (slots.length) {
        totalSlots += slots.length;
        const lbl = fmt.format(d).replace(/\./g, "");
        const cap = lbl.charAt(0).toUpperCase() + lbl.slice(1);
        lines.push(state.lang === "fr" ? `- ${cap} : ${slots.join(", ")}` : `- ${cap}: ${slots.join(", ")}`);
      }
    }

    if (!lines.length) {
      return { slotCount: 0, text: tr.noFreeSlots };
    }

    const offsetMin = -now.getTimezoneOffset();
    const tzLabel = offsetMin === 0
      ? "GMT"
      : `UTC${offsetMin >= 0 ? "+" : "-"}${String(Math.floor(Math.abs(offsetMin) / 60)).padStart(2, "0")}:${String(Math.abs(offsetMin) % 60).padStart(2, "0")}`;
    const headMap = {
      fr: `Disponibilités (${tzLabel}) :`,
      es: `Disponibilidad (${tzLabel}):`,
      nl: `Beschikbaarheid (${tzLabel}):`,
      pt: `Disponibilidade (${tzLabel}):`
    };
    const head = headMap[state.lang] || `Availability (${tzLabel}):`;
    return { slotCount: totalSlots, text: `${head}\n${lines.join("\n")}` };
  }

  FC.layout = {
    toDateKey,
    fromDateKey,
    addDays,
    startOfWeekMonday,
    formatTime,
    getVisibleEvents,
    eventOnDate,
    buildDayLayout,
    findNextContextualMeeting,
    computeFreeSlotsPreview
  };
})();
