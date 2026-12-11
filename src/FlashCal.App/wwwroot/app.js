(() => {
  "use strict";

  const I18N = {
    fr: {
      searchPlaceholder: "Rechercher un RDV, lieu, participant",
      today: "Aujourd'hui",
      day: "Jour",
      agenda: "Agenda",
      addEvent: "Nouvel événement",
      calendars: "Calendriers",
      showDeclined: "Afficher les refusés",
      settings: "Paramètres",
      theme: "Thème",
      dark: "Sombre",
      light: "Clair",
      language: "Langue",
      reminders: "Rappels",
      autoStart: "Lancer avec Windows",
      shortcut: "Raccourci global",
      provider: "Source",
      quit: "Quitter FlashCal",
      openOutlook: "Ouvrir Outlook",
      joinTeams: "Rejoindre Teams",
      joinMeet: "Rejoindre Meet",
      joinZoom: "Rejoindre Zoom",
      joinWebex: "Rejoindre Webex",
      joinShort: "Rejoindre",
      openInOutlook: "Ouvrir dans Outlook",
      copyLink: "Copier le lien",
      linkCopied: "Lien copié",
      response: "Votre réponse",
      accept: "Accepter",
      tentative: "Provisoire",
      decline: "Refuser",
      organizer: "Organisateur",
      when: "Horaire",
      location: "Lieu",
      calendar: "Calendrier",
      category: "Catégorie",
      status: "Statut",
      attendees: "Participants",
      allDay: "Journée entière",
      recurring: "Récurrent",
      liveNow: "En cours",
      inMinutes: (m) => `Dans ${m} min`,
      noEventsDay: "Aucun événement ce jour",
      noEventsAgenda: "Aucun événement à venir",
      noSearchResults: "Aucun résultat",
      syncedAt: (t) => `Synchronisé à ${t}`,
      syncing: "Synchronisation...",
      offlineCache: "Mode cache local",
      createHeading: "Nouvel événement",
      titlePlaceholder: "Titre de l'événement",
      attendeesPlaceholder: "Participants (emails séparés par virgule, optionnel)",
      locationPlaceholder: "Lieu (optionnel)",
      teamsMeeting: "Teams",
      moreInOutlook: "Plus d'options dans Outlook",
      cancel: "Annuler",
      create: "Créer",
      creating: "Création...",
      createdOk: "Événement créé dans Outlook",
      rsvpUpdated: "Réponse enregistrée",
      invalidRange: "L'heure de fin doit être après le début",
      defaultCal: "Principal",
      readOnly: "Lecture",
      icsFeeds: "Flux ICS",
      addIcsLink: "Ajouter un flux ICS",
      manageIcs: (n) => (n > 0 ? `Gérer (${n})` : "Ajouter"),
      icsEmpty: "Collez un lien d'abonnement .ics (Google, iCloud, Outlook perso, Proton) pour l'afficher en direct.",
      icsUrlPlaceholder: "https://... ou webcal://...",
      icsNamePlaceholder: "Nom (optionnel, détecté auto)",
      icsColor: "Couleur",
      icsPrivacy: "URLs chiffrées sur cet appareil",
      icsPrivacyTip: "Chiffrement Windows DPAPI (utilisateur courant uniquement)",
      colorNames: {
        preset4: "Vert",
        preset8: "Violet",
        preset1: "Orange",
        preset5: "Turquoise",
        preset9: "Framboise",
        preset3: "Jaune",
        preset7: "Bleu"
      },
      icsAdd: "Ajouter",
      icsValidating: "Vérification...",
      icsAdded: (n) => (n > 0 ? `Flux ICS ajouté (${n} événements)` : "Flux ICS ajouté"),
      icsRemoved: "Flux ICS supprimé",
      icsChangeColor: "Changer la couleur",
      icsDelete: "Supprimer ce flux",
      noSourceNotice: "Aucune source active. Ajoutez un flux ICS ou connectez Work IQ CLI.",
      pinTitle: "Épingler au premier plan",
      refreshTitle: "Actualiser maintenant",
      weekdaysShort: ["L", "M", "M", "J", "V", "S", "D"],
      showAsLabels: {
        busy: "Occupé",
        tentative: "Provisoire",
        free: "Libre",
        oof: "Absent",
        workingElsewhere: "Ailleurs"
      },
      respLabels: {
        organizer: "Organisateur",
        accepted: "Accepté",
        tentativelyAccepted: "Provisoire",
        declined: "Refusé",
        notResponded: "Sans réponse",
        none: ""
      }
    },
    en: {
      searchPlaceholder: "Search by event, organizer, or attendee",
      today: "Today",
      day: "Day",
      agenda: "Agenda",
      addEvent: "New event",
      calendars: "Calendars",
      showDeclined: "Show declined events",
      settings: "Settings",
      theme: "Theme",
      dark: "Dark",
      light: "Light",
      language: "Language",
      reminders: "Reminders",
      autoStart: "Start with Windows",
      shortcut: "Global shortcut",
      provider: "Source",
      quit: "Quit FlashCal",
      openOutlook: "Open Outlook",
      joinTeams: "Join Teams",
      joinMeet: "Join Meet",
      joinZoom: "Join Zoom",
      joinWebex: "Join Webex",
      joinShort: "Join",
      openInOutlook: "Open in Outlook",
      copyLink: "Copy link",
      linkCopied: "Link copied",
      response: "Your response",
      accept: "Accept",
      tentative: "Tentative",
      decline: "Decline",
      organizer: "Organizer",
      when: "Time",
      location: "Location",
      calendar: "Calendar",
      category: "Category",
      status: "Status",
      attendees: "Attendees",
      allDay: "All day",
      recurring: "Recurring",
      liveNow: "Live now",
      inMinutes: (m) => `In ${m} min`,
      noEventsDay: "No events on this day",
      noEventsAgenda: "No upcoming events",
      noSearchResults: "No matching events",
      syncedAt: (t) => `Synced at ${t}`,
      syncing: "Syncing...",
      offlineCache: "Local cache",
      createHeading: "New event",
      titlePlaceholder: "Event title",
      attendeesPlaceholder: "Attendees (comma-separated emails, optional)",
      locationPlaceholder: "Location (optional)",
      teamsMeeting: "Teams",
      moreInOutlook: "More options in Outlook",
      cancel: "Cancel",
      create: "Create",
      creating: "Creating...",
      createdOk: "Event created in Outlook",
      rsvpUpdated: "Response saved",
      invalidRange: "End time must be after start time",
      defaultCal: "Primary",
      readOnly: "Read-only",
      icsFeeds: "ICS feeds",
      addIcsLink: "Add ICS feed",
      manageIcs: (n) => (n > 0 ? `Manage (${n})` : "Add"),
      icsEmpty: "Paste a live .ics subscription URL (Google, iCloud, Outlook.com, Proton) to display it here.",
      icsUrlPlaceholder: "https://... or webcal://...",
      icsNamePlaceholder: "Name (optional, auto-detected)",
      icsColor: "Color",
      icsPrivacy: "URLs encrypted on this device",
      icsPrivacyTip: "Protected with Windows DPAPI (current user only)",
      colorNames: {
        preset4: "Green",
        preset8: "Purple",
        preset1: "Orange",
        preset5: "Teal",
        preset9: "Cranberry",
        preset3: "Yellow",
        preset7: "Blue"
      },
      icsAdd: "Add",
      icsValidating: "Validating...",
      icsAdded: (n) => (n > 0 ? `ICS feed added (${n} events)` : "ICS feed added"),
      icsRemoved: "ICS feed removed",
      icsChangeColor: "Change color",
      icsDelete: "Remove feed",
      noSourceNotice: "No active calendar source. Add an ICS feed or sign in to Work IQ CLI.",
      pinTitle: "Pin always on top",
      refreshTitle: "Refresh now",
      weekdaysShort: ["M", "T", "W", "T", "F", "S", "S"],
      showAsLabels: {
        busy: "Busy",
        tentative: "Tentative",
        free: "Free",
        oof: "Out of office",
        workingElsewhere: "Working elsewhere"
      },
      respLabels: {
        organizer: "Organizer",
        accepted: "Accepted",
        tentativelyAccepted: "Tentative",
        declined: "Declined",
        notResponded: "Pending",
        none: ""
      }
    }
  };

  // Official Outlook preset palette fallback (mirrors OutlookCategoryPalette.cs)
  const PALETTE = {
    default: { dark: ["#1B3858", "#2B5B8E", "#4DA3FF", "#EEF5FC", "#B8D3F0"], light: ["#EBF3FC", "#BDD8F4", "#0F6CBD", "#13293F", "#3B5B7A"] },
    preset0: { dark: ["#4D2024", "#7D343A", "#F26B72", "#FDEEEF", "#E8B7BA"], light: ["#FDECEF", "#F4C2C7", "#C4314B", "#42131B", "#7A3440"] },
    preset1: { dark: ["#4D2C16", "#844B24", "#F48D44", "#FDF2EA", "#E9C3A8"], light: ["#FDF1E8", "#F4CBAF", "#CA5010", "#421E08", "#7A4524"] },
    preset2: { dark: ["#422D1E", "#6F4C33", "#C78E65", "#FAF2EC", "#D8BFB0"], light: ["#F7EFEA", "#E3C9B8", "#8E562E", "#382012", "#6A4834"] },
    preset3: { dark: ["#473B12", "#7A641E", "#E6BC3C", "#FBF6E6", "#DFD09D"], light: ["#FCF7E3", "#EBDC9B", "#9A7400", "#3D2F05", "#6E5A1E"] },
    preset4: { dark: ["#1B3E28", "#2E6A44", "#4EC978", "#ECF9F0", "#B2DCBF"], light: ["#EBF7EE", "#BBE3C6", "#107C10", "#12381A", "#35643F"] },
    preset5: { dark: ["#153C40", "#24666D", "#3DC1CC", "#EBF9FA", "#AFDCE0"], light: ["#E8F6F7", "#B3DFE3", "#038387", "#0F3438", "#2F6166"] },
    preset6: { dark: ["#323D1B", "#56692E", "#99BA4D", "#F4F8EA", "#CAD8A9"], light: ["#F2F6E8", "#D3E0B2", "#5A7317", "#27330C", "#4E5F27"] },
    preset7: { dark: ["#1B3858", "#2B5B8E", "#4DA3FF", "#EEF5FC", "#B8D3F0"], light: ["#EBF3FC", "#BDD8F4", "#0F6CBD", "#13293F", "#3B5B7A"] },
    preset8: { dark: ["#372452", "#5D3E8A", "#A87BF2", "#F3EEFC", "#CEBBE9"], light: ["#F3EEFB", "#D6C2F2", "#744DA9", "#2C1847", "#593E7D"] },
    preset9: { dark: ["#4B1F36", "#7E335A", "#E86AA8", "#FCEEF5", "#E5B5CE"], light: ["#FCEBF4", "#F0BED8", "#B4009E", "#42112B", "#783257"] },
    preset10: { dark: ["#283542", "#43596E", "#7FA3C4", "#EEF3F7", "#BAC9D6"], light: ["#EEF2F6", "#C8D5E2", "#4E6A85", "#1E2B38", "#485C6F"] },
    preset11: { dark: ["#222B36", "#3A495C", "#6C89AB", "#ECF1F6", "#B3C1D1"], light: ["#EAEFF4", "#BFCBD9", "#3B4F66", "#1A232E", "#425366"] },
    preset12: { dark: ["#323336", "#54565B", "#9A9DA3", "#F1F2F3", "#C2C4C8"], light: ["#F1F2F3", "#D2D4D8", "#61646B", "#24262A", "#52555C"] },
    preset13: { dark: ["#2A2B2E", "#484A4F", "#84878E", "#ECEEEF", "#B9BBC0"], light: ["#ECEEEF", "#C8CBCF", "#4C4F55", "#1F2124", "#4A4D53"] },
    preset14: { dark: ["#242426", "#45454A", "#7A7A82", "#F2F2F4", "#B8B8C0"], light: ["#EAEAEF", "#C4C4CC", "#323130", "#18181A", "#48484D"] },
    preset15: { dark: ["#471A1E", "#732930", "#D9535E", "#FCECED", "#E0B0B5"], light: ["#FAE9EB", "#EBB8BD", "#A4262C", "#3D1014", "#702C32"] },
    preset16: { dark: ["#472614", "#783F21", "#DE7B3A", "#FCF0E8", "#E0BC9F"], light: ["#FAEEE6", "#ECC4A8", "#A8430D", "#3B1A08", "#6E3F24"] },
    preset17: { dark: ["#3A2518", "#613E29", "#B07B54", "#F8F0EA", "#D1B8A6"], light: ["#F4ECE6", "#DAC1AF", "#734422", "#301B0E", "#5E3F2B"] },
    preset18: { dark: ["#3F3411", "#6B581C", "#CFA832", "#FAF5E4", "#D8C996"], light: ["#F9F3DF", "#E4D392", "#836200", "#332704", "#63511B"] },
    preset19: { dark: ["#173623", "#26593A", "#3EAD65", "#EAF7EE", "#AED4BA"], light: ["#E8F4EB", "#B4DABF", "#0B6A0B", "#0F2F15", "#2F5938"] },
    preset20: { dark: ["#133338", "#1F565E", "#32A8B3", "#E9F7F8", "#AAD4D9"], light: ["#E6F3F5", "#ADD7DC", "#00696E", "#0D2C30", "#2A565C"] },
    preset21: { dark: ["#2B3517", "#495927", "#85A342", "#F2F6E8", "#C2D1A1"], light: ["#EFF3E5", "#CBD8AA", "#4B6113", "#222B0A", "#455422"] },
    preset22: { dark: ["#182E4C", "#274D7E", "#4B8CE0", "#ECF3FB", "#B2C9E8"], light: ["#E8F0FA", "#B6CEF0", "#004E8C", "#10233B", "#345075"] },
    preset23: { dark: ["#2E1D47", "#4E3278", "#9468DB", "#F2ECFB", "#C7B5E3"], light: ["#F0EBF9", "#CEB9EC", "#5C2D91", "#25143D", "#4F3673"] },
    preset24: { dark: ["#421A2F", "#702B4F", "#D45896", "#FBEBF3", "#DFB0C8"], light: ["#FAE9F2", "#EBB6D2", "#881798", "#3B0E26", "#6D2B4E"] }
  };

  const ICS_COLOR_PRESETS = ["preset4", "preset8", "preset1", "preset5", "preset9", "preset3", "preset7"];

  const isNativeHost = Boolean(window.chrome && window.chrome.webview);

  const state = {
    theme: "dark",
    lang: "fr",
    view: "day",
    selectedDate: toDateKey(new Date()),
    monthCursor: new Date(new Date().getFullYear(), new Date().getMonth(), 1),
    searchQuery: "",
    isPinned: false,
    autoStart: true,
    reminderLeadMinutes: 10,
    showDeclined: true,
    hotkeyDisplay: "Ctrl+Alt+C",
    providerName: "Work IQ CLI",
    canWrite: true,
    isSyncing: false,
    syncedAtUtc: null,
    lastError: null,
    calendars: [],
    icsFeeds: [],
    selectedIcsColor: "preset4",
    enabledCalendarIds: [],
    events: [],
    selectedEventId: null,
    didInitialScroll: false
  };

  const $ = (id) => document.getElementById(id);

  const dom = {
    dragHandle: $("dragHandle"),
    syncDot: $("syncDot"),
    previewTag: $("previewTag"),
    calendarsBtn: $("calendarsBtn"),
    calendarCountBadge: $("calendarCountBadge"),
    refreshBtn: $("refreshBtn"),
    pinBtn: $("pinBtn"),
    settingsBtn: $("settingsBtn"),
    searchInput: $("searchInput"),
    searchClearBtn: $("searchClearBtn"),
    datePickerBtn: $("datePickerBtn"),
    dateLabel: $("dateLabel"),
    todayBtn: $("todayBtn"),
    viewDayBtn: $("viewDayBtn"),
    viewAgendaBtn: $("viewAgendaBtn"),
    addEventBtn: $("addEventBtn"),
    prevWeekBtn: $("prevWeekBtn"),
    nextWeekBtn: $("nextWeekBtn"),
    weekDays: $("weekDays"),
    nextPill: $("nextPill"),
    nextPillInfo: $("nextPillInfo"),
    nextPillBadge: $("nextPillBadge"),
    nextPillTitle: $("nextPillTitle"),
    nextPillJoinBtn: $("nextPillJoinBtn"),
    noticeBar: $("noticeBar"),
    allDayStrip: $("allDayStrip"),
    mainContent: $("mainContent"),
    timelineWrap: $("timelineWrap"),
    timeGutter: $("timeGutter"),
    hourLines: $("hourLines"),
    eventsLayer: $("eventsLayer"),
    nowLine: $("nowLine"),
    nowTime: $("nowTime"),
    agendaWrap: $("agendaWrap"),
    searchWrap: $("searchWrap"),
    footerStatus: $("footerStatus"),
    openOutlookBtn: $("openOutlookBtn"),
    scrim: $("scrim"),
    monthPopover: $("monthPopover"),
    prevMonthBtn: $("prevMonthBtn"),
    nextMonthBtn: $("nextMonthBtn"),
    monthTitle: $("monthTitle"),
    monthWeekdays: $("monthWeekdays"),
    monthGrid: $("monthGrid"),
    calendarsPopover: $("calendarsPopover"),
    calendarsPopoverTitle: $("calendarsPopoverTitle"),
    calendarsList: $("calendarsList"),
    showDeclinedCheckbox: $("showDeclinedCheckbox"),
    showDeclinedLabel: $("showDeclinedLabel"),
    openIcsFromCalBtn: $("openIcsFromCalBtn"),
    openIcsFromCalLabel: $("openIcsFromCalLabel"),
    settingsPopover: $("settingsPopover"),
    settingsTitle: $("settingsTitle"),
    themeSettingLabel: $("themeSettingLabel"),
    themeDarkBtn: $("themeDarkBtn"),
    themeLightBtn: $("themeLightBtn"),
    langSettingLabel: $("langSettingLabel"),
    langFrBtn: $("langFrBtn"),
    langEnBtn: $("langEnBtn"),
    reminderSettingLabel: $("reminderSettingLabel"),
    reminderLeadSelect: $("reminderLeadSelect"),
    icsSettingLabel: $("icsSettingLabel"),
    manageIcsBtn: $("manageIcsBtn"),
    autoStartCheckbox: $("autoStartCheckbox"),
    autoStartLabel: $("autoStartLabel"),
    shortcutMetaLabel: $("shortcutMetaLabel"),
    shortcutKeycap: $("shortcutKeycap"),
    providerMetaLabel: $("providerMetaLabel"),
    providerMetaVal: $("providerMetaVal"),
    quitAppBtn: $("quitAppBtn"),
    detailSheet: $("detailSheet"),
    detailDot: $("detailDot"),
    detailTitle: $("detailTitle"),
    closeDetailBtn: $("closeDetailBtn"),
    detailMeta: $("detailMeta"),
    detailJoinBtn: $("detailJoinBtn"),
    detailJoinLabel: $("detailJoinLabel"),
    detailCopyLinkBtn: $("detailCopyLinkBtn"),
    detailOutlookBtn: $("detailOutlookBtn"),
    rsvpSection: $("rsvpSection"),
    rsvpHeading: $("rsvpHeading"),
    rsvpAcceptBtn: $("rsvpAcceptBtn"),
    rsvpTentativeBtn: $("rsvpTentativeBtn"),
    rsvpDeclineBtn: $("rsvpDeclineBtn"),
    attendeesSection: $("attendeesSection"),
    attendeesHeading: $("attendeesHeading"),
    attendeesList: $("attendeesList"),
    createSheet: $("createSheet"),
    createTitleHeading: $("createTitleHeading"),
    closeCreateBtn: $("closeCreateBtn"),
    createForm: $("createForm"),
    createTitleInput: $("createTitleInput"),
    createDateInput: $("createDateInput"),
    createStartInput: $("createStartInput"),
    createEndInput: $("createEndInput"),
    createAllDayInput: $("createAllDayInput"),
    createAllDayLabel: $("createAllDayLabel"),
    createTeamsInput: $("createTeamsInput"),
    createTeamsLabel: $("createTeamsLabel"),
    createAttendeesInput: $("createAttendeesInput"),
    createLocationInput: $("createLocationInput"),
    createError: $("createError"),
    createOutlookFallbackBtn: $("createOutlookFallbackBtn"),
    createCancelBtn: $("createCancelBtn"),
    createSubmitBtn: $("createSubmitBtn"),
    icsSheet: $("icsSheet"),
    icsSheetHeading: $("icsSheetHeading"),
    closeIcsBtn: $("closeIcsBtn"),
    icsFeedsList: $("icsFeedsList"),
    icsAddForm: $("icsAddForm"),
    icsUrlInput: $("icsUrlInput"),
    icsNameInput: $("icsNameInput"),
    icsColorLabel: $("icsColorLabel"),
    icsColorSwatches: $("icsColorSwatches"),
    icsError: $("icsError"),
    icsPrivacyText: $("icsPrivacyText"),
    icsSubmitBtn: $("icsSubmitBtn"),
    toast: $("toast")
  };

  let toastTimer = null;

  function t() {
    return I18N[state.lang] || I18N.fr;
  }

  function locale() {
    return state.lang === "fr" ? "fr-FR" : "en-GB";
  }

  function postHost(type, payload = {}) {
    if (isNativeHost) {
      window.chrome.webview.postMessage({ type, ...payload });
    } else {
      handlePreviewAction(type, payload);
    }
  }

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

  function getEventColors(preset) {
    const entry = PALETTE[(preset || "default").toLowerCase()] || PALETTE.default;
    const arr = state.theme === "light" ? entry.light : entry.dark;
    return {
      surface: arr[0],
      border: arr[1],
      accent: arr[2],
      text: arr[3],
      muted: arr[4]
    };
  }

  function applyEventColorVars(el, preset) {
    const c = getEventColors(preset);
    el.style.setProperty("--ev-surface", c.surface);
    el.style.setProperty("--ev-border", c.border);
    el.style.setProperty("--ev-accent", c.accent);
    el.style.setProperty("--ev-text", c.text);
    el.style.setProperty("--ev-muted", c.muted);
  }

  function getJoinLabel(joinUrl, tr) {
    if (!joinUrl) return tr.joinShort;
    try {
      const host = new URL(joinUrl).hostname.toLowerCase();
      if (host.includes("teams.")) return tr.joinTeams;
      if (host === "meet.google.com") return tr.joinMeet;
      if (host === "zoom.us" || host.endsWith(".zoom.us")) return tr.joinZoom;
      if (host === "webex.com" || host.endsWith(".webex.com")) return tr.joinWebex;
    } catch {
      // Fall through to generic label
    }
    return tr.joinShort;
  }

  function getCalendarAccent(cal) {
    if (!cal) return getEventColors("default").accent;
    if (cal.colorToken && PALETTE[cal.colorToken.toLowerCase()]) {
      return getEventColors(cal.colorToken).accent;
    }
    if (cal.colorToken && /^#[0-9a-f]{3,8}$/i.test(cal.colorToken)) {
      return cal.colorToken;
    }
    return getEventColors("default").accent;
  }

  function getVisibleEvents() {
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
    const dayStart = fromDateKey(dateKey);
    const dayEnd = addDays(dayStart, 1);

    if (ev.isAllDay) {
      const s = new Date(ev.startUtc);
      const e = new Date(ev.endUtc);
      const sKey = ev.startUtc.endsWith("T00:00:00Z") || ev.startUtc.includes("T00:00:00+00:00")
        ? ev.startUtc.slice(0, 10)
        : toDateKey(s);
      const eKey = ev.endUtc.endsWith("T00:00:00Z") || ev.endUtc.includes("T00:00:00+00:00")
        ? ev.endUtc.slice(0, 10)
        : toDateKey(e);
      return dateKey >= sKey && dateKey < eKey;
    }

    const s = new Date(ev.startUtc);
    const e = new Date(ev.endUtc);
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

    allDay.sort((a, b) => a.title.localeCompare(b.title));
    timed.sort((a, b) => a.top - b.top || b.actualDur - a.actualDur || a.ev.title.localeCompare(b.ev.title));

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

  function initStaticGrid() {
    dom.timeGutter.innerHTML = "";
    dom.hourLines.innerHTML = "";
    for (let h = 0; h < 24; h++) {
      if (h > 0) {
        const lbl = document.createElement("span");
        lbl.className = "hour-label";
        lbl.style.top = `${h * 60}px`;
        lbl.textContent = `${String(h).padStart(2, "0")}:00`;
        dom.timeGutter.appendChild(lbl);
      }

      const slot = document.createElement("div");
      slot.className = "hour-slot";
      slot.style.top = `${h * 60}px`;
      slot.dataset.hour = String(h);
      slot.addEventListener("dblclick", () => {
        if (state.canWrite) openCreateDrawer(state.selectedDate, h);
      });
      dom.hourLines.appendChild(slot);
    }
  }

  function applyStaticCopy() {
    const tr = t();
    document.documentElement.lang = state.lang;
    document.documentElement.dataset.theme = state.theme;

    dom.searchInput.placeholder = tr.searchPlaceholder;
    dom.todayBtn.textContent = tr.today;
    dom.viewDayBtn.textContent = tr.day;
    dom.viewAgendaBtn.textContent = tr.agenda;
    dom.addEventBtn.title = tr.addEvent;
    dom.addEventBtn.setAttribute("aria-label", tr.addEvent);
    dom.addEventBtn.hidden = !state.canWrite;
    dom.calendarsBtn.title = tr.calendars;
    dom.calendarsBtn.setAttribute("aria-label", tr.calendars);
    dom.refreshBtn.title = tr.refreshTitle;
    dom.refreshBtn.setAttribute("aria-label", tr.refreshTitle);
    dom.pinBtn.title = tr.pinTitle;
    dom.pinBtn.setAttribute("aria-label", tr.pinTitle);
    dom.settingsBtn.title = tr.settings;
    dom.settingsBtn.setAttribute("aria-label", tr.settings);
    dom.openOutlookBtn.textContent = tr.openOutlook;
    const hasWorkIq = state.canWrite || state.calendars.some((c) => (c.providerId || "workiq") !== "ics");
    dom.openOutlookBtn.hidden = !hasWorkIq;

    dom.calendarsPopoverTitle.textContent = tr.calendars;
    dom.showDeclinedLabel.textContent = tr.showDeclined;
    dom.openIcsFromCalLabel.textContent = tr.addIcsLink;
    dom.settingsTitle.textContent = tr.settings;
    dom.themeSettingLabel.textContent = tr.theme;
    dom.themeDarkBtn.textContent = tr.dark;
    dom.themeLightBtn.textContent = tr.light;
    dom.langSettingLabel.textContent = tr.language;
    dom.reminderSettingLabel.textContent = tr.reminders;
    dom.icsSettingLabel.textContent = tr.icsFeeds;
    dom.manageIcsBtn.textContent = tr.manageIcs(state.icsFeeds.length);
    dom.autoStartLabel.textContent = tr.autoStart;
    dom.shortcutMetaLabel.textContent = tr.shortcut;
    dom.providerMetaLabel.textContent = tr.provider;
    dom.quitAppBtn.textContent = tr.quit;

    dom.icsSheetHeading.textContent = tr.icsFeeds;
    dom.icsUrlInput.placeholder = tr.icsUrlPlaceholder;
    dom.icsNameInput.placeholder = tr.icsNamePlaceholder;
    dom.icsColorLabel.textContent = tr.icsColor;
    dom.icsPrivacyText.textContent = tr.icsPrivacy;
    dom.icsPrivacyText.parentElement.title = tr.icsPrivacyTip;
    if (!dom.icsSubmitBtn.disabled) {
      dom.icsSubmitBtn.textContent = tr.icsAdd;
    }

    dom.detailJoinLabel.textContent = tr.joinTeams;
    dom.detailCopyLinkBtn.title = tr.copyLink;
    dom.detailCopyLinkBtn.setAttribute("aria-label", tr.copyLink);
    dom.detailOutlookBtn.textContent = tr.openInOutlook;
    dom.rsvpHeading.textContent = tr.response;
    dom.rsvpAcceptBtn.textContent = tr.accept;
    dom.rsvpTentativeBtn.textContent = tr.tentative;
    dom.rsvpDeclineBtn.textContent = tr.decline;

    dom.createTitleHeading.textContent = tr.createHeading;
    dom.createTitleInput.placeholder = tr.titlePlaceholder;
    dom.createAttendeesInput.placeholder = tr.attendeesPlaceholder;
    dom.createLocationInput.placeholder = tr.locationPlaceholder;
    dom.createAllDayLabel.textContent = tr.allDay;
    dom.createTeamsLabel.textContent = tr.teamsMeeting;
    dom.createOutlookFallbackBtn.textContent = tr.moreInOutlook;
    dom.createCancelBtn.textContent = tr.cancel;
    dom.createSubmitBtn.textContent = tr.create;

    dom.themeDarkBtn.classList.toggle("active", state.theme === "dark");
    dom.themeLightBtn.classList.toggle("active", state.theme === "light");
    dom.langFrBtn.classList.toggle("active", state.lang === "fr");
    dom.langEnBtn.classList.toggle("active", state.lang === "en");
    dom.reminderLeadSelect.value = String(state.reminderLeadMinutes);
    dom.autoStartCheckbox.checked = Boolean(state.autoStart);
    dom.showDeclinedCheckbox.checked = Boolean(state.showDeclined);
    dom.shortcutKeycap.textContent = state.hotkeyDisplay;
    dom.providerMetaVal.textContent = state.providerName;
    dom.pinBtn.setAttribute("aria-pressed", String(state.isPinned));
    dom.dragHandle.classList.toggle("draggable", state.isPinned);
  }

  function render() {
    applyStaticCopy();
    const visible = getVisibleEvents();
    renderSyncChrome();
    renderDateHeader();
    renderWeekStrip(visible);
    renderNextMeetingPill(visible);

    const hasSearch = state.searchQuery.trim().length > 0;
    dom.searchClearBtn.hidden = !hasSearch;

    if (hasSearch) {
      dom.allDayStrip.hidden = true;
      dom.timelineWrap.hidden = true;
      dom.agendaWrap.hidden = true;
      dom.searchWrap.hidden = false;
      renderSearchResults(visible);
    } else if (state.view === "agenda") {
      dom.allDayStrip.hidden = true;
      dom.timelineWrap.hidden = true;
      dom.searchWrap.hidden = true;
      dom.agendaWrap.hidden = false;
      renderAgenda(visible);
    } else {
      dom.searchWrap.hidden = true;
      dom.agendaWrap.hidden = true;
      dom.timelineWrap.hidden = false;
      renderDayTimeline(visible);
    }

    renderCalendarsList();
    if (!dom.icsSheet.hidden) {
      renderIcsSheet();
    }
    if (!dom.monthPopover.hidden) {
      renderMonthPopover();
    }
    if (!dom.detailSheet.hidden && state.selectedEventId) {
      const updated = state.events.find((e) => e.id === state.selectedEventId);
      if (updated) {
        populateDetailSheet(updated);
      } else {
        closeOverlays();
      }
    }
  }

  function renderSyncChrome() {
    const tr = t();
    dom.refreshBtn.classList.toggle("spinning", state.isSyncing);
    dom.syncDot.className = "sync-dot";

    if (state.isSyncing) {
      dom.syncDot.classList.add("syncing");
      dom.footerStatus.textContent = tr.syncing;
    } else if (state.lastError) {
      dom.syncDot.classList.add("error");
      dom.footerStatus.textContent = tr.offlineCache;
    } else if (state.syncedAtUtc) {
      const dt = new Date(state.syncedAtUtc);
      dom.footerStatus.textContent = tr.syncedAt(formatTime(dt));
    } else {
      dom.footerStatus.textContent = tr.offlineCache;
    }

    dom.syncDot.title = dom.footerStatus.textContent;

    if (state.lastError) {
      dom.noticeBar.hidden = false;
      dom.noticeBar.textContent = state.lastError;
    } else if (!state.isSyncing && state.calendars.length === 0 && state.icsFeeds.length === 0 && state.syncedAtUtc) {
      dom.noticeBar.hidden = false;
      dom.noticeBar.innerHTML = "";
      const msg = document.createElement("span");
      msg.textContent = tr.noSourceNotice;
      const cta = document.createElement("button");
      cta.type = "button";
      cta.className = "notice-cta";
      cta.textContent = tr.addIcsLink;
      cta.addEventListener("click", openIcsSheet);
      dom.noticeBar.appendChild(msg);
      dom.noticeBar.appendChild(cta);
    } else {
      dom.noticeBar.hidden = true;
    }

    const activeCount = state.enabledCalendarIds.length;
    if (activeCount > 1) {
      dom.calendarCountBadge.hidden = false;
      dom.calendarCountBadge.textContent = String(activeCount);
    } else {
      dom.calendarCountBadge.hidden = true;
    }
  }

  function renderDateHeader() {
    const d = fromDateKey(state.selectedDate);
    const fmt = new Intl.DateTimeFormat(locale(), {
      weekday: "long",
      day: "numeric",
      month: "long"
    });
    const text = fmt.format(d);
    dom.dateLabel.textContent = text.charAt(0).toUpperCase() + text.slice(1);
    dom.todayBtn.hidden = state.selectedDate === toDateKey(new Date());

    dom.viewDayBtn.classList.toggle("active", state.view === "day");
    dom.viewDayBtn.setAttribute("aria-selected", String(state.view === "day"));
    dom.viewAgendaBtn.classList.toggle("active", state.view === "agenda");
    dom.viewAgendaBtn.setAttribute("aria-selected", String(state.view === "agenda"));
  }

  function renderWeekStrip(visible) {
    const tr = t();
    const todayKey = toDateKey(new Date());
    const weekStart = startOfWeekMonday(fromDateKey(state.selectedDate));
    dom.weekDays.innerHTML = "";

    for (let i = 0; i < 7; i++) {
      const d = addDays(weekStart, i);
      const key = toDateKey(d);
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "day-pill";
      if (key === todayKey) btn.classList.add("is-today");
      if (key === state.selectedDate) btn.classList.add("is-selected");
      if (visible.some((ev) => eventOnDate(ev, key))) btn.classList.add("has-events");

      btn.innerHTML = `
        <span class="day-dow">${tr.weekdaysShort[i]}</span>
        <span class="day-num">${d.getDate()}</span>
        <span class="day-dot" aria-hidden="true"></span>
      `;
      btn.addEventListener("click", () => selectDate(key));
      dom.weekDays.appendChild(btn);
    }
  }

  function renderNextMeetingPill(visible) {
    const tr = t();
    const next = findNextContextualMeeting(visible);
    if (!next) {
      dom.nextPill.hidden = true;
      dom.nextPill.dataset.eventId = "";
      return;
    }

    dom.nextPill.hidden = false;
    dom.nextPill.classList.toggle("is-live", next.isLive);
    dom.nextPill.dataset.eventId = next.event.id;
    dom.nextPillBadge.textContent = next.isLive ? tr.liveNow : tr.inMinutes(next.minsUntil);
    dom.nextPillTitle.textContent = next.event.title;

    if (next.event.joinUrl) {
      dom.nextPillJoinBtn.hidden = false;
      dom.nextPillJoinBtn.textContent = tr.joinShort;
      dom.nextPillJoinBtn.onclick = (e) => {
        e.stopPropagation();
        joinEvent(next.event);
      };
    } else {
      dom.nextPillJoinBtn.hidden = true;
      dom.nextPillJoinBtn.onclick = null;
    }

    dom.nextPillInfo.onclick = () => openDetailSheet(next.event);
  }

  function renderDayTimeline(visible) {
    const tr = t();
    const { allDay, positioned } = buildDayLayout(state.selectedDate, visible);

    // All-day strip
    if (allDay.length > 0) {
      dom.allDayStrip.hidden = false;
      dom.allDayStrip.innerHTML = "";
      for (const ev of allDay) {
        const chip = document.createElement("button");
        chip.type = "button";
        chip.className = "allday-chip";
        applyEventColorVars(chip, ev.colorPreset);
        chip.innerHTML = `<span class="allday-chip-bar"></span><span class="allday-chip-text"></span>`;
        chip.querySelector(".allday-chip-text").textContent = ev.title;
        chip.addEventListener("click", () => openDetailSheet(ev));
        dom.allDayStrip.appendChild(chip);
      }
    } else {
      dom.allDayStrip.hidden = true;
      dom.allDayStrip.innerHTML = "";
    }

    // Timed events
    dom.eventsLayer.innerHTML = "";
    const widthGap = 4;

    for (const item of positioned) {
      const ev = item.ev;
      const card = document.createElement("div");
      card.className = "event-card";
      card.setAttribute("role", "button");
      card.setAttribute("tabindex", "0");
      applyEventColorVars(card, ev.colorPreset);

      const resp = (ev.responseStatus || "").toLowerCase();
      const showAs = (ev.showAs || "").toLowerCase();

      if (resp === "declined") {
        card.classList.add("is-declined");
      } else if (showAs === "tentative" || resp === "tentativelyaccepted") {
        card.classList.add("is-tentative");
      } else if (showAs === "free") {
        card.classList.add("is-free");
      }

      if (item.height >= 54) {
        card.classList.add("is-tall");
      }

      const laneWidthPct = (item.laneSpan / item.laneCount) * 100;
      const leftPct = (item.lane / item.laneCount) * 100;

      card.style.top = `${item.top + 1}px`;
      card.style.height = `${Math.max(22, item.height - 2)}px`;
      card.style.left = `calc(${leftPct}% + 2px)`;
      card.style.width = `calc(${laneWidthPct}% - ${widthGap}px)`;

      const head = document.createElement("div");
      head.className = "event-head";

      const title = document.createElement("div");
      title.className = "event-title";
      title.textContent = ev.title;
      head.appendChild(title);

      const badges = document.createElement("div");
      badges.className = "event-badges";

      if (ev.isRecurring) {
        const rec = document.createElement("span");
        rec.className = "recur-icon";
        rec.title = tr.recurring;
        rec.innerHTML = `<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M17 2l4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/><path d="M7 22l-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/></svg>`;
        badges.appendChild(rec);
      }

      if (ev.joinUrl && resp !== "declined") {
        const joinLabel = getJoinLabel(ev.joinUrl, tr);
        const jbtn = document.createElement("button");
        jbtn.type = "button";
        jbtn.className = "card-join-btn";
        jbtn.title = joinLabel;
        jbtn.setAttribute("aria-label", `${joinLabel}: ${ev.title}`);
        jbtn.innerHTML = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="6" width="14" height="12" rx="2"/><path d="M16 10l6-3v10l-6-3z"/></svg>`;
        jbtn.addEventListener("click", (e) => {
          e.stopPropagation();
          joinEvent(ev);
        });
        badges.appendChild(jbtn);
      }

      if (badges.childNodes.length > 0) {
        head.appendChild(badges);
      }
      card.appendChild(head);

      if (item.height >= 38) {
        const subText = ev.location || ev.organizerName;
        if (subText) {
          const sub = document.createElement("div");
          sub.className = "event-sub";
          sub.textContent = subText;
          card.appendChild(sub);
        }
      }

      const sTime = formatTime(new Date(ev.startUtc));
      const eTime = formatTime(new Date(ev.endUtc));
      card.title = `${ev.title} (${sTime} - ${eTime})${ev.location ? " - " + ev.location : ""}`;

      card.addEventListener("click", () => openDetailSheet(ev));
      card.addEventListener("keydown", (e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          openDetailSheet(ev);
        }
      });

      dom.eventsLayer.appendChild(card);
    }

    updateNowLine();

    if (!state.didInitialScroll) {
      state.didInitialScroll = true;
      scrollTimelineToFocus();
    }
  }

  function updateNowLine() {
    const todayKey = toDateKey(new Date());
    if (state.selectedDate !== todayKey) {
      dom.nowLine.hidden = true;
      return;
    }

    const now = new Date();
    const mins = now.getHours() * 60 + now.getMinutes();
    dom.nowLine.hidden = false;
    dom.nowLine.style.top = `${mins}px`;
    if (dom.nowTime) {
      dom.nowTime.textContent = formatTime(now);
    }
  }

  function scrollTimelineToFocus() {
    const now = new Date();
    const isToday = state.selectedDate === toDateKey(now);
    const targetMin = isToday ? Math.max(0, (now.getHours() - 1) * 60) : 8 * 60;
    dom.mainContent.scrollTop = targetMin;
  }

  function renderAgenda(visible) {
    const tr = t();
    const start = fromDateKey(state.selectedDate);
    const todayKey = toDateKey(new Date());
    dom.agendaWrap.innerHTML = "";
    let count = 0;

    for (let i = 0; i < 14; i++) {
      const d = addDays(start, i);
      const key = toDateKey(d);
      const dayEvents = visible
        .filter((ev) => eventOnDate(ev, key))
        .sort((a, b) => Number(b.isAllDay) - Number(a.isAllDay) || new Date(a.startUtc) - new Date(b.startUtc));

      if (!dayEvents.length) continue;
      count += dayEvents.length;

      const sec = document.createElement("section");
      sec.className = "agenda-day";
      const h = document.createElement("h3");
      h.className = "agenda-day-head" + (key === todayKey ? " is-today" : "");
      const fmt = new Intl.DateTimeFormat(locale(), { weekday: "long", day: "numeric", month: "short" });
      const text = fmt.format(d);
      h.textContent = text.charAt(0).toUpperCase() + text.slice(1);
      sec.appendChild(h);

      for (const ev of dayEvents) {
        sec.appendChild(buildAgendaRow(ev));
      }
      dom.agendaWrap.appendChild(sec);
    }

    if (count === 0) {
      dom.agendaWrap.innerHTML = `<div class="empty-state">${tr.noEventsAgenda}</div>`;
    }
  }

  function renderSearchResults(visible) {
    const tr = t();
    const q = state.searchQuery.trim().toLowerCase();
    const hits = visible
      .filter((ev) => {
        if ((ev.title || "").toLowerCase().includes(q)) return true;
        if ((ev.organizerName || "").toLowerCase().includes(q)) return true;
        if ((ev.location || "").toLowerCase().includes(q)) return true;
        if ((ev.attendees || []).some((a) => (a.name || "").toLowerCase().includes(q) || (a.email || "").toLowerCase().includes(q))) return true;
        return false;
      })
      .sort((a, b) => new Date(a.startUtc) - new Date(b.startUtc))
      .slice(0, 60);

    dom.searchWrap.innerHTML = "";
    if (!hits.length) {
      dom.searchWrap.innerHTML = `<div class="empty-state">${tr.noSearchResults}</div>`;
      return;
    }

    const groups = new Map();
    for (const ev of hits) {
      const k = toDateKey(new Date(ev.startUtc));
      if (!groups.has(k)) groups.set(k, []);
      groups.get(k).push(ev);
    }

    for (const [k, items] of groups) {
      const sec = document.createElement("section");
      sec.className = "agenda-day";
      const h = document.createElement("h3");
      h.className = "agenda-day-head";
      const fmt = new Intl.DateTimeFormat(locale(), { weekday: "short", day: "numeric", month: "short" });
      const text = fmt.format(fromDateKey(k));
      h.textContent = text.charAt(0).toUpperCase() + text.slice(1);
      sec.appendChild(h);
      for (const ev of items) {
        sec.appendChild(buildAgendaRow(ev));
      }
      dom.searchWrap.appendChild(sec);
    }
  }

  function buildAgendaRow(ev) {
    const tr = t();
    const row = document.createElement("div");
    row.className = "agenda-item";
    row.setAttribute("role", "button");
    row.setAttribute("tabindex", "0");
    if ((ev.responseStatus || "").toLowerCase() === "declined") row.classList.add("is-declined");
    applyEventColorVars(row, ev.colorPreset);

    const timeText = ev.isAllDay
      ? tr.allDay
      : `${formatTime(new Date(ev.startUtc))} - ${formatTime(new Date(ev.endUtc))}`;

    const bar = document.createElement("span");
    bar.className = "agenda-bar";
    row.appendChild(bar);

    const timeEl = document.createElement("span");
    timeEl.className = "agenda-time";
    timeEl.textContent = timeText;
    row.appendChild(timeEl);

    const body = document.createElement("div");
    body.className = "agenda-body";
    const title = document.createElement("div");
    title.className = "agenda-title";
    title.textContent = ev.title;
    body.appendChild(title);

    const subText = ev.location || ev.organizerName;
    if (subText) {
      const sub = document.createElement("div");
      sub.className = "agenda-sub";
      sub.textContent = subText;
      body.appendChild(sub);
    }
    row.appendChild(body);

    if (ev.joinUrl && (ev.responseStatus || "").toLowerCase() !== "declined") {
      const joinLabel = getJoinLabel(ev.joinUrl, tr);
      const jbtn = document.createElement("button");
      jbtn.type = "button";
      jbtn.className = "card-join-btn";
      jbtn.title = joinLabel;
      jbtn.setAttribute("aria-label", `${joinLabel}: ${ev.title}`);
      jbtn.innerHTML = `<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="6" width="14" height="12" rx="2"/><path d="M16 10l6-3v10l-6-3z"/></svg>`;
      jbtn.addEventListener("click", (e) => {
        e.stopPropagation();
        joinEvent(ev);
      });
      row.appendChild(jbtn);
    }

    row.addEventListener("click", () => openDetailSheet(ev));
    row.addEventListener("keydown", (e) => {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        openDetailSheet(ev);
      }
    });
    return row;
  }

  function renderCalendarsList() {
    const tr = t();
    dom.calendarsList.innerHTML = "";
    const enabled = new Set(state.enabledCalendarIds);
    const defaultCal = state.calendars.find((c) => c.isDefault);
    if (enabled.size === 0 && defaultCal) {
      enabled.add(defaultCal.id);
    }

    for (const cal of state.calendars) {
      const label = document.createElement("label");
      label.className = "toggle-row";

      const cb = document.createElement("input");
      cb.type = "checkbox";
      cb.checked = enabled.has(cal.id);
      cb.addEventListener("change", () => {
        const next = new Set(enabled);
        if (cb.checked) {
          next.add(cal.id);
        } else if (next.size > 1) {
          next.delete(cal.id);
        } else {
          cb.checked = true;
          return;
        }
        state.enabledCalendarIds = Array.from(next);
        postHost("setEnabledCalendars", { calendarIds: state.enabledCalendarIds });
        render();
      });

      const dot = document.createElement("span");
      dot.className = "cal-dot";
      dot.style.background = getCalendarAccent(cal);

      const name = document.createElement("span");
      name.className = "cal-name";
      name.textContent = cal.name;

      const isIcs = (cal.providerId || "") === "ics" || (cal.id || "").startsWith("ics:");
      const badge = document.createElement("span");
      badge.className = "cal-badge";
      badge.textContent = cal.isDefault ? tr.defaultCal : (isIcs ? "ICS" : (cal.canEdit ? "" : tr.readOnly));

      label.appendChild(cb);
      label.appendChild(dot);
      label.appendChild(name);
      if (badge.textContent) label.appendChild(badge);
      dom.calendarsList.appendChild(label);
    }
  }

  function renderMonthPopover() {
    const tr = t();
    const y = state.monthCursor.getFullYear();
    const m = state.monthCursor.getMonth();
    const fmt = new Intl.DateTimeFormat(locale(), { month: "long", year: "numeric" });
    dom.monthTitle.textContent = fmt.format(state.monthCursor);

    dom.monthWeekdays.innerHTML = tr.weekdaysShort.map((w) => `<span>${w}</span>`).join("");
    dom.monthGrid.innerHTML = "";

    const first = new Date(y, m, 1);
    const gridStart = startOfWeekMonday(first);
    const todayKey = toDateKey(new Date());

    for (let i = 0; i < 42; i++) {
      const d = addDays(gridStart, i);
      const key = toDateKey(d);
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "month-day";
      if (d.getMonth() !== m) btn.classList.add("outside");
      if (key === todayKey) btn.classList.add("is-today");
      if (key === state.selectedDate) btn.classList.add("is-selected");
      btn.textContent = String(d.getDate());
      btn.addEventListener("click", () => {
        selectDate(key);
        closeOverlays();
      });
      dom.monthGrid.appendChild(btn);
    }
  }

  function openDetailSheet(ev) {
    closeOverlays();
    state.selectedEventId = ev.id;
    populateDetailSheet(ev);
    dom.scrim.hidden = false;
    dom.detailSheet.hidden = false;
  }

  function populateDetailSheet(ev) {
    const tr = t();
    const c = getEventColors(ev.colorPreset);
    dom.detailDot.style.background = c.accent;
    dom.detailTitle.textContent = ev.title;

    const s = new Date(ev.startUtc);
    const e = new Date(ev.endUtc);
    const dateFmt = new Intl.DateTimeFormat(locale(), { weekday: "short", day: "numeric", month: "short" });
    const timeText = ev.isAllDay
      ? `${dateFmt.format(s)} (${tr.allDay})`
      : `${dateFmt.format(s)}, ${formatTime(s)} - ${formatTime(e)}`;

    const rows = [[tr.when, timeText]];
    const cal = state.calendars.find((item) => item.id === ev.calendarId);
    if (cal && state.calendars.length > 1) {
      const isIcs = (cal.providerId || "") === "ics" || (cal.id || "").startsWith("ics:");
      rows.push([tr.calendar, isIcs ? `${cal.name} · ICS` : cal.name]);
    }
    if (ev.location) rows.push([tr.location, ev.location]);
    if (ev.organizerName) rows.push([tr.organizer, ev.organizerName]);
    if (ev.categories && ev.categories.length) rows.push([tr.category, ev.categories.join(", ")]);

    const showAsText = tr.showAsLabels[(ev.showAs || "").toLowerCase()] || ev.showAs;
    if (showAsText) rows.push([tr.status, ev.isRecurring ? `${showAsText} (${tr.recurring})` : showAsText]);

    dom.detailMeta.innerHTML = "";
    for (const [k, v] of rows) {
      const line = document.createElement("div");
      line.className = "meta-line";
      const keyEl = document.createElement("span");
      keyEl.className = "meta-key";
      keyEl.textContent = k;
      const valEl = document.createElement("span");
      valEl.className = "meta-text";
      valEl.textContent = v;
      line.appendChild(keyEl);
      line.appendChild(valEl);
      dom.detailMeta.appendChild(line);
    }

    if (ev.joinUrl) {
      dom.detailJoinLabel.textContent = getJoinLabel(ev.joinUrl, tr);
      dom.detailJoinBtn.hidden = false;
      dom.detailJoinBtn.onclick = () => joinEvent(ev);
      dom.detailCopyLinkBtn.hidden = false;
      dom.detailCopyLinkBtn.onclick = () => {
        navigator.clipboard?.writeText(ev.joinUrl).catch(() => {});
        postHost("copyText", { text: ev.joinUrl });
        showToast(tr.linkCopied);
      };
    } else {
      dom.detailJoinBtn.hidden = true;
      dom.detailCopyLinkBtn.hidden = true;
    }

    if (ev.webLink) {
      dom.detailOutlookBtn.hidden = false;
      dom.detailOutlookBtn.onclick = () => postHost("openExternal", { url: ev.webLink });
    } else {
      dom.detailOutlookBtn.hidden = true;
    }

    const resp = (ev.responseStatus || "").toLowerCase();
    const isReadOnlyEvent = (ev.calendarId || "").startsWith("ics:") || (cal && cal.canEdit === false);
    const canRsvp = !isReadOnlyEvent && state.canWrite && resp !== "organizer" && resp !== "none" && Boolean(ev.id);
    dom.rsvpSection.hidden = !canRsvp;
    if (canRsvp) {
      dom.rsvpAcceptBtn.className = "rsvp-btn" + (resp === "accepted" ? " active-accept" : "");
      dom.rsvpTentativeBtn.className = "rsvp-btn" + (resp === "tentativelyaccepted" ? " active-tentative" : "");
      dom.rsvpDeclineBtn.className = "rsvp-btn" + (resp === "declined" ? " active-decline" : "");
    }

    const attendees = ev.attendees || [];
    dom.attendeesSection.hidden = attendees.length === 0;
    if (attendees.length > 0) {
      dom.attendeesHeading.textContent = `${tr.attendees} (${attendees.length})`;
      dom.attendeesList.innerHTML = "";
      for (const a of attendees.slice(0, 20)) {
        const row = document.createElement("div");
        row.className = "attendee-row";
        const n = document.createElement("span");
        n.className = "attendee-name";
        n.textContent = a.name || a.email;
        const r = document.createElement("span");
        r.className = "attendee-resp";
        r.textContent = tr.respLabels[(a.response || "").toLowerCase()] || "";
        row.appendChild(n);
        row.appendChild(r);
        dom.attendeesList.appendChild(row);
      }
    }
  }

  function openCreateDrawer(dateKey = state.selectedDate, startHour = null) {
    closeOverlays();
    const now = new Date();
    const h = startHour !== null ? startHour : Math.min(22, now.getHours() + 1);
    const endH = Math.min(23, h);
    const endMin = startHour !== null ? 30 : 30;

    dom.createTitleInput.value = "";
    dom.createDateInput.value = dateKey;
    dom.createStartInput.value = `${String(h).padStart(2, "0")}:00`;
    dom.createEndInput.value = `${String(endH).padStart(2, "0")}:${String(endMin).padStart(2, "0")}`;
    dom.createAllDayInput.checked = false;
    dom.createStartInput.disabled = false;
    dom.createEndInput.disabled = false;
    dom.createTeamsInput.checked = true;
    dom.createAttendeesInput.value = "";
    dom.createLocationInput.value = "";
    dom.createError.hidden = true;
    dom.createSubmitBtn.disabled = false;
    dom.createSubmitBtn.textContent = t().create;

    dom.scrim.hidden = false;
    dom.createSheet.hidden = false;
    setTimeout(() => dom.createTitleInput.focus(), 40);
  }

  function pickUnusedIcsColor() {
    const used = new Set(state.icsFeeds.map((f) => f.colorPreset));
    return ICS_COLOR_PRESETS.find((p) => !used.has(p)) || ICS_COLOR_PRESETS[state.icsFeeds.length % ICS_COLOR_PRESETS.length];
  }

  function openIcsSheet() {
    closeOverlays();
    dom.icsUrlInput.value = "";
    dom.icsNameInput.value = "";
    dom.icsError.hidden = true;
    dom.icsSubmitBtn.disabled = false;
    dom.icsSubmitBtn.textContent = t().icsAdd;
    state.selectedIcsColor = pickUnusedIcsColor();
    renderIcsSheet();
    dom.scrim.hidden = false;
    dom.icsSheet.hidden = false;
    setTimeout(() => dom.icsUrlInput.focus(), 40);
  }

  function renderIcsSheet() {
    const tr = t();
    dom.icsFeedsList.innerHTML = "";

    if (!state.icsFeeds.length) {
      const empty = document.createElement("div");
      empty.className = "ics-empty";
      empty.textContent = tr.icsEmpty;
      dom.icsFeedsList.appendChild(empty);
    } else {
      for (const feed of state.icsFeeds) {
        const row = document.createElement("div");
        row.className = "ics-row";

        const dotBtn = document.createElement("button");
        dotBtn.type = "button";
        dotBtn.className = "ics-dot-btn";
        dotBtn.style.background = getEventColors(feed.colorPreset).accent;
        dotBtn.title = tr.icsChangeColor;
        dotBtn.setAttribute("aria-label", `${tr.icsChangeColor}: ${feed.name}`);
        dotBtn.addEventListener("click", () => {
          const idx = ICS_COLOR_PRESETS.indexOf(feed.colorPreset);
          const nextPreset = ICS_COLOR_PRESETS[(idx + 1) % ICS_COLOR_PRESETS.length];
          feed.colorPreset = nextPreset;
          renderIcsSheet();
          postHost("updateIcsFeed", { id: feed.id, colorPreset: nextPreset });
        });

        const info = document.createElement("div");
        info.className = "ics-info";

        const nameEl = document.createElement("div");
        nameEl.className = "ics-name";
        nameEl.textContent = feed.name;
        info.appendChild(nameEl);

        const hostEl = document.createElement("div");
        hostEl.className = "ics-host" + (feed.lastError ? " is-error" : "");
        hostEl.textContent = feed.lastError || feed.hostHint || "ICS";
        hostEl.title = feed.lastError || feed.hostHint || "";
        info.appendChild(hostEl);

        const delBtn = document.createElement("button");
        delBtn.type = "button";
        delBtn.className = "ics-del-btn";
        delBtn.title = tr.icsDelete;
        delBtn.setAttribute("aria-label", `${tr.icsDelete}: ${feed.name}`);
        delBtn.innerHTML = `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18"/><path d="M8 6V4h8v2"/><path d="M19 6l-1 14H6L5 6"/></svg>`;
        delBtn.addEventListener("click", () => {
          postHost("removeIcsFeed", { id: feed.id });
          showToast(tr.icsRemoved);
        });

        row.appendChild(dotBtn);
        row.appendChild(info);
        row.appendChild(delBtn);
        dom.icsFeedsList.appendChild(row);
      }
    }

    dom.icsColorSwatches.innerHTML = "";
    for (const preset of ICS_COLOR_PRESETS) {
      const colorName = (tr.colorNames && tr.colorNames[preset]) || preset;
      const sw = document.createElement("button");
      sw.type = "button";
      sw.className = "color-swatch" + (state.selectedIcsColor === preset ? " active" : "");
      sw.style.background = getEventColors(preset).accent;
      sw.title = colorName;
      sw.setAttribute("role", "radio");
      sw.setAttribute("aria-checked", String(state.selectedIcsColor === preset));
      sw.setAttribute("aria-label", colorName);
      sw.addEventListener("click", () => {
        state.selectedIcsColor = preset;
        renderIcsSheet();
      });
      dom.icsColorSwatches.appendChild(sw);
    }
  }

  function closeOverlays() {
    dom.scrim.hidden = true;
    dom.monthPopover.hidden = true;
    dom.calendarsPopover.hidden = true;
    dom.settingsPopover.hidden = true;
    dom.detailSheet.hidden = true;
    dom.createSheet.hidden = true;
    dom.icsSheet.hidden = true;
    dom.datePickerBtn.setAttribute("aria-expanded", "false");
    dom.calendarsBtn.setAttribute("aria-expanded", "false");
    dom.settingsBtn.setAttribute("aria-expanded", "false");
  }

  function togglePopover(el, trigger) {
    const willOpen = el.hidden;
    closeOverlays();
    if (willOpen) {
      dom.scrim.hidden = false;
      el.hidden = false;
      trigger.setAttribute("aria-expanded", "true");
      if (el === dom.monthPopover) {
        const sel = fromDateKey(state.selectedDate);
        state.monthCursor = new Date(sel.getFullYear(), sel.getMonth(), 1);
        renderMonthPopover();
      }
    }
  }

  function selectDate(dateKey) {
    state.selectedDate = dateKey;
    render();
    if (state.view === "day") {
      scrollTimelineToFocus();
    }
  }

  function joinEvent(ev) {
    postHost("joinMeeting", {
      deepLink: ev.teamsDeepLink || "",
      fallbackUrl: ev.joinUrl || ""
    });
  }

  function showToast(msg) {
    dom.toast.textContent = msg;
    dom.toast.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      dom.toast.hidden = true;
    }, 2400);
  }

  // Wire UI interactions
  function wireEvents() {
    dom.scrim.addEventListener("click", closeOverlays);
    dom.closeDetailBtn.addEventListener("click", closeOverlays);
    dom.closeCreateBtn.addEventListener("click", closeOverlays);
    dom.createCancelBtn.addEventListener("click", closeOverlays);
    dom.closeIcsBtn.addEventListener("click", closeOverlays);
    dom.openIcsFromCalBtn.addEventListener("click", openIcsSheet);
    dom.manageIcsBtn.addEventListener("click", openIcsSheet);

    dom.icsAddForm.addEventListener("submit", (e) => {
      e.preventDefault();
      const url = dom.icsUrlInput.value.trim();
      if (!url) return;

      dom.icsError.hidden = true;
      dom.icsSubmitBtn.disabled = true;
      dom.icsSubmitBtn.textContent = t().icsValidating;

      postHost("addIcsFeed", {
        url,
        name: dom.icsNameInput.value.trim(),
        colorPreset: state.selectedIcsColor
      });
    });

    dom.datePickerBtn.addEventListener("click", () => togglePopover(dom.monthPopover, dom.datePickerBtn));
    dom.calendarsBtn.addEventListener("click", () => togglePopover(dom.calendarsPopover, dom.calendarsBtn));
    dom.settingsBtn.addEventListener("click", () => togglePopover(dom.settingsPopover, dom.settingsBtn));

    dom.prevMonthBtn.addEventListener("click", () => {
      state.monthCursor = new Date(state.monthCursor.getFullYear(), state.monthCursor.getMonth() - 1, 1);
      renderMonthPopover();
    });
    dom.nextMonthBtn.addEventListener("click", () => {
      state.monthCursor = new Date(state.monthCursor.getFullYear(), state.monthCursor.getMonth() + 1, 1);
      renderMonthPopover();
    });

    dom.todayBtn.addEventListener("click", () => selectDate(toDateKey(new Date())));
    dom.prevWeekBtn.addEventListener("click", () => selectDate(toDateKey(addDays(fromDateKey(state.selectedDate), -7))));
    dom.nextWeekBtn.addEventListener("click", () => selectDate(toDateKey(addDays(fromDateKey(state.selectedDate), 7))));

    dom.viewDayBtn.addEventListener("click", () => {
      state.view = "day";
      render();
      scrollTimelineToFocus();
    });
    dom.viewAgendaBtn.addEventListener("click", () => {
      state.view = "agenda";
      render();
    });

    dom.addEventBtn.addEventListener("click", () => openCreateDrawer(state.selectedDate));
    dom.refreshBtn.addEventListener("click", () => postHost("sync"));

    dom.pinBtn.addEventListener("click", () => {
      state.isPinned = !state.isPinned;
      postHost("setPinned", { isPinned: state.isPinned });
      render();
    });

    dom.dragHandle.addEventListener("mousedown", (e) => {
      if (e.button === 0 && state.isPinned) {
        postHost("beginDrag");
      }
    });

    dom.searchInput.addEventListener("input", () => {
      state.searchQuery = dom.searchInput.value;
      render();
    });
    dom.searchClearBtn.addEventListener("click", () => {
      dom.searchInput.value = "";
      state.searchQuery = "";
      render();
      dom.searchInput.focus();
    });

    dom.showDeclinedCheckbox.addEventListener("change", () => {
      state.showDeclined = dom.showDeclinedCheckbox.checked;
      postHost("updateSettings", { showDeclined: state.showDeclined });
      render();
    });

    dom.themeDarkBtn.addEventListener("click", () => {
      state.theme = "dark";
      postHost("updateSettings", { theme: "dark" });
      render();
    });
    dom.themeLightBtn.addEventListener("click", () => {
      state.theme = "light";
      postHost("updateSettings", { theme: "light" });
      render();
    });
    dom.langFrBtn.addEventListener("click", () => {
      state.lang = "fr";
      dom.toast.hidden = true;
      postHost("updateSettings", { language: "fr" });
      render();
    });
    dom.langEnBtn.addEventListener("click", () => {
      state.lang = "en";
      dom.toast.hidden = true;
      postHost("updateSettings", { language: "en" });
      render();
    });
    dom.reminderLeadSelect.addEventListener("change", () => {
      state.reminderLeadMinutes = Number(dom.reminderLeadSelect.value);
      postHost("updateSettings", { reminderLeadMinutes: state.reminderLeadMinutes });
    });
    dom.autoStartCheckbox.addEventListener("change", () => {
      state.autoStart = dom.autoStartCheckbox.checked;
      postHost("updateSettings", { autoStart: state.autoStart });
    });

    dom.quitAppBtn.addEventListener("click", () => postHost("quit"));
    dom.openOutlookBtn.addEventListener("click", () => postHost("openExternal", { url: "https://outlook.office.com/calendar/view/day" }));
    dom.createOutlookFallbackBtn.addEventListener("click", () => {
      postHost("openExternal", { url: "https://outlook.office.com/calendar/deeplink/compose" });
      closeOverlays();
    });

    for (const btn of [dom.rsvpAcceptBtn, dom.rsvpTentativeBtn, dom.rsvpDeclineBtn]) {
      btn.addEventListener("click", () => {
        if (!state.selectedEventId) return;
        const action = btn.dataset.rsvp;
        const ev = state.events.find((x) => x.id === state.selectedEventId);
        if (ev) {
          ev.responseStatus = action === "accept" ? "accepted" : action === "tentative" ? "tentativelyAccepted" : "declined";
          populateDetailSheet(ev);
          render();
        }
        postHost("rsvp", { eventId: state.selectedEventId, action });
        showToast(t().rsvpUpdated);
      });
    }

    dom.createAllDayInput.addEventListener("change", () => {
      const checked = dom.createAllDayInput.checked;
      dom.createStartInput.disabled = checked;
      dom.createEndInput.disabled = checked;
    });

    document.querySelectorAll(".chip-btn[data-dur]").forEach((chip) => {
      chip.addEventListener("click", () => {
        const mins = Number(chip.dataset.dur);
        const [sh, sm] = (dom.createStartInput.value || "09:00").split(":").map(Number);
        const total = Math.min(23 * 60 + 55, sh * 60 + sm + mins);
        dom.createEndInput.value = `${String(Math.floor(total / 60)).padStart(2, "0")}:${String(total % 60).padStart(2, "0")}`;
      });
    });

    dom.createForm.addEventListener("submit", (e) => {
      e.preventDefault();
      const title = dom.createTitleInput.value.trim();
      if (!title) return;

      const dateVal = dom.createDateInput.value;
      const isAllDay = dom.createAllDayInput.checked;
      let startDt;
      let endDt;

      if (isAllDay) {
        startDt = new Date(`${dateVal}T00:00:00Z`);
        endDt = new Date(startDt.getTime() + 86400000);
      } else {
        startDt = new Date(`${dateVal}T${dom.createStartInput.value}:00`);
        endDt = new Date(`${dateVal}T${dom.createEndInput.value}:00`);
        if (endDt <= startDt) {
          dom.createError.hidden = false;
          dom.createError.textContent = t().invalidRange;
          return;
        }
      }

      dom.createError.hidden = true;
      dom.createSubmitBtn.disabled = true;
      dom.createSubmitBtn.textContent = t().creating;

      const attendees = dom.createAttendeesInput.value
        .split(/[,;\s]+/)
        .map((x) => x.trim())
        .filter((x) => x.includes("@"));

      postHost("createEvent", {
        title,
        startUtc: startDt.toISOString(),
        endUtc: endDt.toISOString(),
        isAllDay,
        isOnlineMeeting: dom.createTeamsInput.checked,
        location: dom.createLocationInput.value.trim(),
        attendeeEmails: attendees
      });
    });

    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape") {
        if (!dom.scrim.hidden) {
          closeOverlays();
        } else if (state.searchQuery) {
          dom.searchInput.value = "";
          state.searchQuery = "";
          render();
        } else {
          postHost("hide");
        }
      } else if (e.key === "ArrowLeft" && document.activeElement === document.body) {
        selectDate(toDateKey(addDays(fromDateKey(state.selectedDate), -1)));
      } else if (e.key === "ArrowRight" && document.activeElement === document.body) {
        selectDate(toDateKey(addDays(fromDateKey(state.selectedDate), 1)));
      }
    });
  }

  // Native WebView2 bridge receiver
  function handleHostMessage(msg) {
    if (!msg || typeof msg !== "object") return;

    if (msg.type === "state") {
      if (msg.settings) {
        state.theme = msg.settings.theme || "dark";
        state.lang = msg.settings.language || "fr";
        state.isPinned = Boolean(msg.settings.isPinned);
        state.autoStart = Boolean(msg.settings.autoStart);
        state.reminderLeadMinutes = Number(msg.settings.reminderLeadMinutes ?? 10);
        state.showDeclined = msg.settings.showDeclined !== false;
        state.enabledCalendarIds = Array.isArray(msg.settings.enabledCalendarIds) ? msg.settings.enabledCalendarIds : [];
        if (msg.hotkeyDisplay) state.hotkeyDisplay = msg.hotkeyDisplay;
      }
      if (msg.providerName) state.providerName = msg.providerName;
      if (typeof msg.canWrite === "boolean") state.canWrite = msg.canWrite;
      if (Array.isArray(msg.icsFeeds)) state.icsFeeds = msg.icsFeeds;
      state.isSyncing = Boolean(msg.isSyncing);
      if (msg.snapshot) {
        state.syncedAtUtc = msg.snapshot.syncedAtUtc && !msg.snapshot.syncedAtUtc.startsWith("0001")
          ? msg.snapshot.syncedAtUtc
          : null;
        state.calendars = msg.snapshot.calendars || [];
        state.events = msg.snapshot.events || [];
        state.lastError = msg.snapshot.lastError || null;
      }
      render();
    } else if (msg.type === "syncStatus") {
      state.isSyncing = Boolean(msg.isSyncing);
      if (msg.error !== undefined) state.lastError = msg.error;
      renderSyncChrome();
    } else if (msg.type === "createResult") {
      dom.createSubmitBtn.disabled = false;
      dom.createSubmitBtn.textContent = t().create;
      if (msg.ok) {
        closeOverlays();
        showToast(t().createdOk);
      } else {
        dom.createError.hidden = false;
        dom.createError.textContent = msg.error || "Error";
      }
    } else if (msg.type === "icsFeedResult") {
      dom.icsSubmitBtn.disabled = false;
      dom.icsSubmitBtn.textContent = t().icsAdd;
      if (msg.ok) {
        dom.icsUrlInput.value = "";
        dom.icsNameInput.value = "";
        dom.icsError.hidden = true;
        state.selectedIcsColor = pickUnusedIcsColor();
        showToast(t().icsAdded(Number(msg.eventCount || 0)));
        renderIcsSheet();
      } else {
        dom.icsError.hidden = false;
        dom.icsError.textContent = msg.error || "Error";
      }
    } else if (msg.type === "toast") {
      showToast(msg.message || "");
    } else if (msg.type === "windowShown") {
      updateNowLine();
      renderNextMeetingPill(getVisibleEvents());
    }
  }

  // Synthetic preview dataset when opened standalone in a browser
  function loadPreviewData() {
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
        id: "demo-bday",
        calendarId: "cal-birthdays",
        title: "Alex's Birthday",
        startUtc: `${today}T00:00:00Z`,
        endUtc: `${tomorrow}T00:00:00Z`,
        isAllDay: true,
        isCancelled: false,
        isRecurring: true,
        showAs: "free",
        responseStatus: "none",
        location: "",
        organizerName: "Birthdays",
        attendees: [],
        categories: [],
        colorPreset: "preset3",
        joinUrl: null,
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
  }

  function handlePreviewAction(type, payload) {
    if (type === "sync") {
      state.isSyncing = true;
      renderSyncChrome();
      setTimeout(() => {
        state.isSyncing = false;
        state.syncedAtUtc = new Date().toISOString();
        renderSyncChrome();
      }, 550);
    } else if (type === "joinMeeting") {
      showToast(`Teams: ${payload.deepLink || payload.fallbackUrl}`);
    } else if (type === "openExternal") {
      showToast(`Outlook: ${payload.url}`);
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
        if (!/^https:\/\/[^\s]+$/i.test(normalized)) {
          handleHostMessage({ type: "icsFeedResult", action: "add", ok: false, error: "Enter a valid https:// or webcal:// calendar URL." });
          return;
        }
        const host = new URL(normalized).hostname.toLowerCase();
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
    }
  }

  // Bootstrap
  initStaticGrid();
  wireEvents();

  if (isNativeHost) {
    window.chrome.webview.addEventListener("message", (event) => handleHostMessage(event.data));
    postHost("ready");
  } else {
    loadPreviewData();
    render();
  }

  setInterval(() => {
    updateNowLine();
    renderNextMeetingPill(getVisibleEvents());
  }, 30000);
})();
