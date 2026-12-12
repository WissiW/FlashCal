(() => {
  "use strict";
  const FC = (window.FlashCal = window.FlashCal || {});

  FC.loadPreviewData = (state, dom) => {
    const { toDateKey, fromDateKey, addDays } = FC.layout;
    document.body.classList.add("preview-host");
    dom.previewTag.hidden = false;

    const now = new Date();
    const today = toDateKey(now);
    const tomorrow = toDateKey(addDays(now, 1));
    const at = (dayKey, h, m = 0) => {
      const d = fromDateKey(dayKey);
      d.setHours(h, m, 0, 0);
      return d.toISOString();
    };
    const plusMin = (delta) => new Date(now.getTime() + delta * 60000).toISOString();

    state.providerName = "Work IQ + ICS";
    state.canWrite = true;
    state.appVersion = "1.2.0";
    state.icsFeeds = [
      {
        id: "ics:preview-google",
        name: "Personal (Google)",
        colorPreset: "preset4",
        enabled: true,
        hostHint: "calendar.google.com",
        lastError: null
      }
    ];
    state.calendars = [
      { id: "cal-primary", name: "Calendar", isDefault: true, canEdit: true, providerId: "workiq" },
      { id: "cal-birthdays", name: "Birthdays", isDefault: false, canEdit: false, providerId: "workiq" },
      { id: "cal-holidays", name: "Ireland holidays", isDefault: false, canEdit: false, providerId: "workiq" },
      { id: "ics:preview-google", name: "Personal (Google)", isDefault: false, canEdit: false, colorToken: "preset4", providerId: "ics" }
    ];
    state.enabledCalendarIds = ["cal-primary", "ics:preview-google"];
    state.syncedAtUtc = now.toISOString();

    state.events = [
      {
        id: "demo-allday",
        calendarId: "cal-holidays",
        title: "St. Stephen's Day (Ireland)",
        startUtc: `${today}T00:00:00Z`,
        endUtc: `${tomorrow}T00:00:00Z`,
        isAllDay: true,
        isCancelled: false,
        isRecurring: false,
        showAs: "free",
        responseStatus: "none",
        location: "",
        organizerName: "Ireland holidays",
        attendees: [],
        categories: [],
        colorPreset: "preset4",
        joinUrl: null,
        webLink: "https://outlook.office.com/calendar"
      },
      {
        id: "demo-1",
        calendarId: "cal-primary",
        title: "Executive briefing - Contoso University",
        startUtc: at(today, 9, 0),
        endUtc: at(today, 10, 0),
        isAllDay: false,
        isCancelled: false,
        isRecurring: false,
        showAs: "busy",
        responseStatus: "accepted",
        location: "Microsoft Teams Meeting",
        organizerName: "Claire Moreau",
        attendees: [
          { name: "Claire Moreau", email: "claire@contoso.example", response: "organizer" },
          { name: "David O'Connor", email: "david@contoso.example", response: "accepted" },
          { name: "Priya Nair", email: "priya@contoso.example", response: "tentativelyAccepted" }
        ],
        categories: ["Customer"],
        colorPreset: "preset0",
        joinUrl: "https://teams.microsoft.com/l/meetup-join/demo1",
        teamsDeepLink: "msteams:/l/meetup-join/demo1",
        isOnlineMeeting: true,
        webLink: "https://outlook.office.com/calendar"
      },
      {
        id: "demo-2",
        calendarId: "cal-primary",
        title: "AI Workforce weekly sync",
        startUtc: at(today, 9, 30),
        endUtc: at(today, 10, 30),
        isAllDay: false,
        isCancelled: false,
        isRecurring: true,
        showAs: "tentative",
        responseStatus: "tentativelyAccepted",
        location: "Microsoft Teams Meeting",
        organizerName: "Liam Murphy",
        attendees: [
          { name: "Liam Murphy", email: "liam@contoso.example", response: "organizer" },
          { name: "Hannah Brooks", email: "hannah@contoso.example", response: "accepted" }
        ],
        categories: ["Team"],
        colorPreset: "preset7",
        joinUrl: "https://teams.microsoft.com/l/meetup-join/demo2",
        teamsDeepLink: "msteams:/l/meetup-join/demo2",
        isOnlineMeeting: true,
        webLink: "https://outlook.office.com/calendar"
      },
      {
        id: "demo-soon",
        calendarId: "cal-primary",
        title: "Copilot Studio agent architecture review",
        startUtc: plusMin(6),
        endUtc: plusMin(51),
        isAllDay: false,
        isCancelled: false,
        isRecurring: false,
        showAs: "busy",
        responseStatus: "notResponded",
        location: "Microsoft Teams Meeting",
        organizerName: "Sophie Laurent",
        attendees: [
          { name: "Sophie Laurent", email: "sophie@contoso.example", response: "organizer" },
          { name: "Marcus Bell", email: "marcus@contoso.example", response: "accepted" }
        ],
        categories: ["Demo Build"],
        colorPreset: "preset8",
        joinUrl: "https://teams.microsoft.com/l/meetup-join/demo3",
        teamsDeepLink: "msteams:/l/meetup-join/demo3",
        isOnlineMeeting: true,
        webLink: "https://outlook.office.com/calendar"
      },
      {
        id: "demo-focus",
        calendarId: "cal-primary",
        title: "Focus block - Demo prep",
        startUtc: at(today, 14, 0),
        endUtc: at(today, 15, 30),
        isAllDay: false,
        isCancelled: false,
        isRecurring: true,
        showAs: "busy",
        responseStatus: "organizer",
        location: "",
        organizerName: "You",
        attendees: [],
        categories: ["Focus"],
        colorPreset: "preset4",
        joinUrl: null,
        webLink: "https://outlook.office.com/calendar"
      },
      {
        id: "demo-declined",
        calendarId: "cal-primary",
        title: "Optional EMEA broadcast",
        startUtc: at(today, 16, 0),
        endUtc: at(today, 16, 45),
        isAllDay: false,
        isCancelled: false,
        isRecurring: true,
        showAs: "free",
        responseStatus: "declined",
        location: "Microsoft Teams",
        organizerName: "Readiness Events",
        attendees: [],
        categories: [],
        colorPreset: "default",
        joinUrl: "https://teams.microsoft.com/l/meetup-join/demo4",
        webLink: "https://outlook.office.com/calendar"
      },
      {
        id: "demo-ics-1",
        calendarId: "ics:preview-google",
        title: "Dentist appointment",
        startUtc: at(today, 12, 30),
        endUtc: at(today, 13, 15),
        isAllDay: false,
        isCancelled: false,
        isRecurring: false,
        showAs: "busy",
        responseStatus: "none",
        location: "Dublin City Dental",
        organizerName: "",
        attendees: [],
        categories: [],
        colorPreset: "preset4",
        joinUrl: null,
        webLink: null
      },
      {
        id: "demo-ics-2",
        calendarId: "ics:preview-google",
        title: "Family call",
        startUtc: at(today, 18, 0),
        endUtc: at(today, 18, 45),
        isAllDay: false,
        isCancelled: false,
        isRecurring: true,
        showAs: "busy",
        responseStatus: "none",
        location: "Google Meet",
        organizerName: "",
        attendees: [],
        categories: [],
        colorPreset: "preset4",
        joinUrl: "https://meet.google.com/abc-defg-hij",
        teamsDeepLink: null,
        isOnlineMeeting: true,
        webLink: null
      },
      {
        id: "demo-tmr",
        calendarId: "cal-primary",
        title: "UK&I Nonprofit discovery workshop",
        startUtc: at(tomorrow, 10, 30),
        endUtc: at(tomorrow, 11, 30),
        isAllDay: false,
        isCancelled: false,
        isRecurring: false,
        showAs: "busy",
        responseStatus: "accepted",
        location: "Microsoft Teams Meeting",
        organizerName: "Rachel Green",
        attendees: [],
        categories: ["Customer"],
        colorPreset: "preset1",
        joinUrl: "https://teams.microsoft.com/l/meetup-join/demo5",
        teamsDeepLink: "msteams:/l/meetup-join/demo5",
        isOnlineMeeting: true,
        webLink: "https://outlook.office.com/calendar"
      }
    ];
  };

  FC.handlePreviewAction = (type, payload, ctx) => {
    const { state, render, renderSyncChrome, showToast, handleHostMessage, t } = ctx;
    if (type === "sync") {
      state.isSyncing = true;
      renderSyncChrome();
      setTimeout(() => {
        state.isSyncing = false;
        state.syncedAtUtc = new Date().toISOString();
        renderSyncChrome();
      }, 550);
    } else if (type === "joinMeeting") {
      showToast(`Join: ${payload.deepLink || payload.fallbackUrl}`);
    } else if (type === "openExternal" || type === "openRelease") {
      showToast(`Open: ${payload.url}`);
    } else if (type === "createEvent") {
      setTimeout(() => {
        state.events.push({
          id: "preview-" + Date.now(),
          calendarId: "cal-primary",
          title: payload.title,
          startUtc: payload.startUtc,
          endUtc: payload.endUtc,
          isAllDay: payload.isAllDay,
          isCancelled: false,
          isRecurring: false,
          showAs: "busy",
          responseStatus: "organizer",
          location: payload.location || (payload.isOnlineMeeting ? "Microsoft Teams Meeting" : ""),
          organizerName: "You",
          attendees: (payload.attendeeEmails || []).map((em) => ({ name: em, email: em, response: "notResponded" })),
          categories: [],
          colorPreset: "default",
          joinUrl: payload.isOnlineMeeting ? "https://teams.microsoft.com/l/meetup-join/new" : null,
          teamsDeepLink: payload.isOnlineMeeting ? "msteams:/l/meetup-join/new" : null,
          isOnlineMeeting: payload.isOnlineMeeting,
          webLink: "https://outlook.office.com/calendar"
        });
        handleHostMessage({ type: "createResult", ok: true });
        render();
      }, 300);
    } else if (type === "addIcsFeed") {
      setTimeout(() => {
        const raw = (payload.url || "").trim();
        const normalized = raw.replace(/^webcals?:\/\//i, "https://");
        let parsedUrl;
        try {
          parsedUrl = new URL(normalized);
        } catch {
          parsedUrl = null;
        }
        if (!parsedUrl || parsedUrl.protocol !== "https:" || !parsedUrl.hostname || parsedUrl.hostname === "localhost") {
          handleHostMessage({ type: "icsFeedResult", action: "add", ok: false, error: "Enter a valid https:// or webcal:// calendar URL." });
          return;
        }
        const host = parsedUrl.hostname.toLowerCase();
        const id = "ics:preview-" + Date.now();
        const name = payload.name || host;
        const colorPreset = payload.colorPreset || "preset4";
        const feed = { id, name, colorPreset, enabled: true, hostHint: host, lastError: null };
        state.icsFeeds.push(feed);
        state.calendars.push({ id, name, isDefault: false, canEdit: false, colorToken: colorPreset, providerId: "ics" });
        state.enabledCalendarIds.push(id);
        handleHostMessage({ type: "icsFeedResult", action: "add", ok: true, feed, eventCount: 4 });
        render();
      }, 250);
    } else if (type === "updateIcsFeed") {
      const f = state.icsFeeds.find((x) => x.id === payload.id);
      const c = state.calendars.find((x) => x.id === payload.id);
      if (f && payload.colorPreset) {
        f.colorPreset = payload.colorPreset;
        if (c) c.colorToken = payload.colorPreset;
        for (const ev of state.events) {
          if (ev.calendarId === payload.id) ev.colorPreset = payload.colorPreset;
        }
      }
      render();
    } else if (type === "removeIcsFeed") {
      state.icsFeeds = state.icsFeeds.filter((x) => x.id !== payload.id);
      state.calendars = state.calendars.filter((x) => x.id !== payload.id);
      state.enabledCalendarIds = state.enabledCalendarIds.filter((x) => x !== payload.id);
      state.events = state.events.filter((x) => x.calendarId !== payload.id);
      render();
    } else if (type === "updateHotkey") {
      const parts = [];
      if (payload.modifiers & 2) parts.push("Ctrl");
      if (payload.modifiers & 1) parts.push("Alt");
      if (payload.modifiers & 4) parts.push("Shift");
      if (payload.modifiers & 8) parts.push("Win");
      parts.push(String(payload.key || "C").toUpperCase());
      handleHostMessage({ type: "hotkeyResult", ok: true, hotkeyDisplay: parts.join("+") });
    } else if (type === "copyFreeSlots") {
      const preview = FC.layout.computeFreeSlotsPreview(state, payload.mode || "day", t());
      if (preview.slotCount > 0) {
        navigator.clipboard?.writeText(preview.text).catch(() => {});
      }
      handleHostMessage({ type: "freeSlotsResult", ok: preview.slotCount > 0, slotCount: preview.slotCount, text: preview.text });
    } else if (type === "checkUpdates") {
      setTimeout(() => {
        handleHostMessage({ type: "updateResult", ok: true, updateAvailable: false, currentVersion: state.appVersion, latestVersion: state.appVersion });
      }, 300);
    }
  };
})();
