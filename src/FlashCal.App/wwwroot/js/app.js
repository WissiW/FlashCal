(() => {
  "use strict";
  const FC = window.FlashCal;
  const {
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
  } = FC.layout;

  const isNativeHost = Boolean(window.chrome && window.chrome.webview);

  const state = {
    theme: "dark",
    resolvedTheme: "dark",
    lang: "en",
    view: "day",
    selectedDate: toDateKey(new Date()),
    monthCursor: new Date(new Date().getFullYear(), new Date().getMonth(), 1),
    searchQuery: "",
    isPinned: false,
    autoStart: true,
    reminderLeadMinutes: 10,
    workdayStartHour: 9,
    workdayEndHour: 18,
    minFreeSlotMinutes: 30,
    slotMode: "day",
    showDeclined: true,
    hotkeyDisplay: "Ctrl+Alt+C",
    capturingHotkey: false,
    providerName: "Work IQ CLI",
    canWrite: true,
    appVersion: "1.2.1",
    updateStatus: "idle", // idle | checking | upToDate | available | error
    latestVersion: null,
    releaseUrl: null,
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
    freeSlotsBtn: $("freeSlotsBtn"),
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
    freeSlotsPopover: $("freeSlotsPopover"),
    freeSlotsTitle: $("freeSlotsTitle"),
    slotModeDayBtn: $("slotModeDayBtn"),
    slotModeWeekBtn: $("slotModeWeekBtn"),
    workHoursLabel: $("workHoursLabel"),
    workStartSelect: $("workStartSelect"),
    workEndSelect: $("workEndSelect"),
    freeSlotsPreview: $("freeSlotsPreview"),
    copyFreeSlotsBtn: $("copyFreeSlotsBtn"),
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
    themeAutoBtn: $("themeAutoBtn"),
    themeDarkBtn: $("themeDarkBtn"),
    themeLightBtn: $("themeLightBtn"),
    langSettingLabel: $("langSettingLabel"),
    langEnBtn: $("langEnBtn"),
    langFrBtn: $("langFrBtn"),
    langEsBtn: $("langEsBtn"),
    reminderSettingLabel: $("reminderSettingLabel"),
    reminderLeadSelect: $("reminderLeadSelect"),
    icsSettingLabel: $("icsSettingLabel"),
    manageIcsBtn: $("manageIcsBtn"),
    autoStartCheckbox: $("autoStartCheckbox"),
    autoStartLabel: $("autoStartLabel"),
    shortcutMetaLabel: $("shortcutMetaLabel"),
    shortcutKeycapBtn: $("shortcutKeycapBtn"),
    providerMetaLabel: $("providerMetaLabel"),
    providerMetaVal: $("providerMetaVal"),
    versionMetaLabel: $("versionMetaLabel"),
    checkUpdateBtn: $("checkUpdateBtn"),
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
    return FC.I18N[state.lang] || FC.I18N.en;
  }

  function locale() {
    if (state.lang === "fr") return "fr-FR";
    if (state.lang === "es") return "es-ES";
    return "en-GB";
  }

  function resolveThemePreference(pref) {
    if (pref === "light") return "light";
    if (pref === "dark") return "dark";
    if (window.matchMedia && window.matchMedia("(prefers-color-scheme: light)").matches) {
      return "light";
    }
    return "dark";
  }

  function postHost(type, payload = {}) {
    if (isNativeHost) {
      window.chrome.webview.postMessage({ type, ...payload });
    } else {
      FC.handlePreviewAction(type, payload, { state, render, renderSyncChrome, showToast, handleHostMessage, t });
    }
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
    document.documentElement.dataset.theme = state.resolvedTheme;

    dom.searchInput.placeholder = tr.searchPlaceholder;
    dom.todayBtn.textContent = tr.today;
    dom.viewDayBtn.textContent = tr.day;
    dom.viewAgendaBtn.textContent = tr.agenda;
    dom.addEventBtn.title = tr.addEvent;
    dom.addEventBtn.setAttribute("aria-label", tr.addEvent);
    dom.addEventBtn.hidden = !state.canWrite;
    dom.freeSlotsBtn.title = tr.freeSlotsTitle;
    dom.freeSlotsBtn.setAttribute("aria-label", tr.freeSlotsTitle);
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

    dom.freeSlotsTitle.textContent = tr.freeSlots;
    dom.slotModeDayBtn.textContent = tr.slotModeDay;
    dom.slotModeWeekBtn.textContent = tr.slotModeWeek;
    dom.workHoursLabel.textContent = tr.workHours;
    dom.copyFreeSlotsBtn.textContent = tr.copySlots;
    dom.workStartSelect.value = String(state.workdayStartHour);
    dom.workEndSelect.value = String(state.workdayEndHour);

    dom.calendarsPopoverTitle.textContent = tr.calendars;
    dom.showDeclinedLabel.textContent = tr.showDeclined;
    dom.openIcsFromCalLabel.textContent = tr.addIcsLink;
    dom.settingsTitle.textContent = tr.settings;
    dom.themeSettingLabel.textContent = tr.theme;
    dom.themeAutoBtn.textContent = tr.auto;
    dom.themeDarkBtn.textContent = tr.dark;
    dom.themeLightBtn.textContent = tr.light;
    dom.langSettingLabel.textContent = tr.language;
    dom.reminderSettingLabel.textContent = tr.reminders;
    dom.icsSettingLabel.textContent = tr.icsFeeds;
    dom.manageIcsBtn.textContent = tr.manageIcs(state.icsFeeds.length);
    dom.autoStartLabel.textContent = tr.autoStart;
    dom.shortcutMetaLabel.textContent = tr.shortcut;
    dom.providerMetaLabel.textContent = tr.provider;
    dom.versionMetaLabel.textContent = `v${state.appVersion}`;
    dom.quitAppBtn.textContent = tr.quit;

    dom.icsSheetHeading.textContent = tr.icsFeeds;
    dom.icsUrlInput.placeholder = tr.icsUrlPlaceholder;
    dom.icsNameInput.placeholder = tr.icsNamePlaceholder;
    dom.icsColorLabel.textContent = tr.icsColor;
    dom.icsPrivacyText.textContent = tr.icsPrivacy;
    if (dom.icsPrivacyText.parentElement) {
      dom.icsPrivacyText.parentElement.title = tr.icsPrivacyTip;
    }
    if (!dom.icsSubmitBtn.disabled) {
      dom.icsSubmitBtn.textContent = tr.icsAdd;
    }

    if (dom.detailSheet.hidden) {
      dom.detailJoinLabel.textContent = tr.joinTeams;
    }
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

    dom.themeAutoBtn.classList.toggle("active", state.theme === "system");
    dom.themeDarkBtn.classList.toggle("active", state.theme === "dark");
    dom.themeLightBtn.classList.toggle("active", state.theme === "light");
    dom.langEnBtn.classList.toggle("active", state.lang === "en");
    dom.langFrBtn.classList.toggle("active", state.lang === "fr");
    dom.langEsBtn.classList.toggle("active", state.lang === "es");
    dom.reminderLeadSelect.value = String(state.reminderLeadMinutes);
    dom.autoStartCheckbox.checked = Boolean(state.autoStart);
    dom.showDeclinedCheckbox.checked = Boolean(state.showDeclined);
    dom.shortcutKeycapBtn.textContent = state.capturingHotkey ? tr.shortcutPress : state.hotkeyDisplay;
    dom.shortcutKeycapBtn.classList.toggle("capturing", state.capturingHotkey);
    dom.shortcutKeycapBtn.title = tr.shortcutHint;
    dom.providerMetaVal.textContent = state.providerName;
    dom.pinBtn.setAttribute("aria-pressed", String(state.isPinned));
    dom.dragHandle.classList.toggle("draggable", state.isPinned);

    renderUpdateButton();
  }

  function renderUpdateButton() {
    const tr = t();
    dom.checkUpdateBtn.classList.remove("has-update", "is-ok");
    dom.checkUpdateBtn.disabled = state.updateStatus === "checking";
    if (state.updateStatus === "checking") {
      dom.checkUpdateBtn.textContent = tr.checkingUpdate;
    } else if (state.updateStatus === "available" && state.latestVersion) {
      dom.checkUpdateBtn.textContent = tr.updateAvailable(state.latestVersion);
      dom.checkUpdateBtn.classList.add("has-update");
    } else if (state.updateStatus === "upToDate") {
      dom.checkUpdateBtn.textContent = tr.upToDate;
      dom.checkUpdateBtn.classList.add("is-ok");
    } else if (state.updateStatus === "error") {
      dom.checkUpdateBtn.textContent = tr.updateCheckFailed;
    } else {
      dom.checkUpdateBtn.textContent = tr.checkUpdate;
    }
  }

  function render() {
    applyStaticCopy();
    const visible = getVisibleEvents(state);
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
    if (!dom.freeSlotsPopover.hidden) {
      renderFreeSlotsPopover();
    }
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
      dom.footerStatus.textContent = tr.syncedAt(formatTime(new Date(state.syncedAtUtc)));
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
    const fmt = new Intl.DateTimeFormat(locale(), { weekday: "long", day: "numeric", month: "long" });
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

    if (allDay.length > 0) {
      dom.allDayStrip.hidden = false;
      dom.allDayStrip.innerHTML = "";
      for (const ev of allDay) {
        const chip = document.createElement("button");
        chip.type = "button";
        chip.className = "allday-chip";
        FC.applyEventColorVars(chip, ev.colorPreset, state.resolvedTheme);
        chip.innerHTML = `<span class="allday-chip-bar"></span><span class="allday-chip-text"></span>`;
        chip.querySelector(".allday-chip-text").textContent = ev.title;
        chip.addEventListener("click", () => openDetailSheet(ev));
        dom.allDayStrip.appendChild(chip);
      }
    } else {
      dom.allDayStrip.hidden = true;
      dom.allDayStrip.innerHTML = "";
    }

    dom.eventsLayer.innerHTML = "";
    const widthGap = 4;

    for (const item of positioned) {
      const ev = item.ev;
      const card = document.createElement("div");
      card.className = "event-card";
      card.setAttribute("role", "button");
      card.setAttribute("tabindex", "0");
      FC.applyEventColorVars(card, ev.colorPreset, state.resolvedTheme);

      const resp = (ev.responseStatus || "").toLowerCase();
      const showAs = (ev.showAs || "").toLowerCase();
      if (resp === "declined") card.classList.add("is-declined");
      else if (showAs === "tentative" || resp === "tentativelyaccepted") card.classList.add("is-tentative");
      else if (showAs === "free") card.classList.add("is-free");
      if (item.height >= 54) card.classList.add("is-tall");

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
        const joinLabel = FC.getJoinLabel(ev.joinUrl, tr);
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

      if (badges.childNodes.length > 0) head.appendChild(badges);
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
    dom.nowLine.hidden = false;
    dom.nowLine.style.top = `${now.getHours() * 60 + now.getMinutes()}px`;
    if (dom.nowTime) dom.nowTime.textContent = formatTime(now);
  }

  function scrollTimelineToFocus() {
    const now = new Date();
    const isToday = state.selectedDate === toDateKey(now);
    dom.mainContent.scrollTop = isToday ? Math.max(0, (now.getHours() - 1) * 60) : 8 * 60;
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
      for (const ev of dayEvents) sec.appendChild(buildAgendaRow(ev));
      dom.agendaWrap.appendChild(sec);
    }

    if (count === 0) {
      const empty = document.createElement("div");
      empty.className = "empty-state";
      empty.textContent = tr.noEventsAgenda;
      dom.agendaWrap.appendChild(empty);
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
      const empty = document.createElement("div");
      empty.className = "empty-state";
      empty.textContent = tr.noSearchResults;
      dom.searchWrap.appendChild(empty);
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
      for (const ev of items) sec.appendChild(buildAgendaRow(ev));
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
    FC.applyEventColorVars(row, ev.colorPreset, state.resolvedTheme);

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
      const joinLabel = FC.getJoinLabel(ev.joinUrl, tr);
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

  function renderFreeSlotsPopover() {
    const tr = t();
    dom.slotModeDayBtn.classList.toggle("active", state.slotMode === "day");
    dom.slotModeWeekBtn.classList.toggle("active", state.slotMode === "week");
    const res = computeFreeSlotsPreview(state, state.slotMode, tr);
    dom.freeSlotsPreview.textContent = res.text;
    dom.copyFreeSlotsBtn.disabled = res.slotCount === 0;
  }

  function renderCalendarsList() {
    const tr = t();
    dom.calendarsList.innerHTML = "";
    const enabled = new Set(state.enabledCalendarIds);
    const defaultCal = state.calendars.find((c) => c.isDefault);
    if (enabled.size === 0 && defaultCal) enabled.add(defaultCal.id);

    for (const cal of state.calendars) {
      const label = document.createElement("label");
      label.className = "toggle-row";

      const cb = document.createElement("input");
      cb.type = "checkbox";
      cb.checked = enabled.has(cal.id);
      cb.addEventListener("change", () => {
        const next = new Set(enabled);
        if (cb.checked) next.add(cal.id);
        else if (next.size > 1) next.delete(cal.id);
        else { cb.checked = true; return; }
        state.enabledCalendarIds = Array.from(next);
        postHost("setEnabledCalendars", { calendarIds: state.enabledCalendarIds });
        render();
      });

      const dot = document.createElement("span");
      dot.className = "cal-dot";
      dot.style.background = FC.getCalendarAccent(cal, state.resolvedTheme);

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

    const gridStart = startOfWeekMonday(new Date(y, m, 1));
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
    const c = FC.getEventColors(ev.colorPreset, state.resolvedTheme);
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
      dom.detailJoinLabel.textContent = FC.getJoinLabel(ev.joinUrl, tr);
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
    const totalAttendees = Math.max(Number(ev.totalAttendeeCount || 0), attendees.length);
    dom.attendeesSection.hidden = totalAttendees === 0;
    if (totalAttendees > 0) {
      dom.attendeesHeading.textContent = `${tr.attendees} (${totalAttendees})`;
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

    dom.createTitleInput.value = "";
    dom.createDateInput.value = dateKey;
    dom.createStartInput.value = `${String(h).padStart(2, "0")}:00`;
    dom.createEndInput.value = `${String(endH).padStart(2, "0")}:30`;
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
    return FC.ICS_COLOR_PRESETS.find((p) => !used.has(p))
      || FC.ICS_COLOR_PRESETS[state.icsFeeds.length % FC.ICS_COLOR_PRESETS.length];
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
        dotBtn.style.background = FC.getEventColors(feed.colorPreset, state.resolvedTheme).accent;
        dotBtn.title = tr.icsChangeColor;
        dotBtn.setAttribute("aria-label", `${tr.icsChangeColor}: ${feed.name}`);
        dotBtn.addEventListener("click", () => {
          const idx = FC.ICS_COLOR_PRESETS.indexOf(feed.colorPreset);
          const nextPreset = FC.ICS_COLOR_PRESETS[(idx + 1) % FC.ICS_COLOR_PRESETS.length];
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
    for (const preset of FC.ICS_COLOR_PRESETS) {
      const colorName = (tr.colorNames && tr.colorNames[preset]) || preset;
      const sw = document.createElement("button");
      sw.type = "button";
      sw.className = "color-swatch" + (state.selectedIcsColor === preset ? " active" : "");
      sw.style.background = FC.getEventColors(preset, state.resolvedTheme).accent;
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
    state.capturingHotkey = false;
    dom.scrim.hidden = true;
    dom.monthPopover.hidden = true;
    dom.freeSlotsPopover.hidden = true;
    dom.calendarsPopover.hidden = true;
    dom.settingsPopover.hidden = true;
    dom.detailSheet.hidden = true;
    dom.createSheet.hidden = true;
    dom.icsSheet.hidden = true;
    dom.datePickerBtn.setAttribute("aria-expanded", "false");
    dom.freeSlotsBtn.setAttribute("aria-expanded", "false");
    dom.calendarsBtn.setAttribute("aria-expanded", "false");
    dom.settingsBtn.setAttribute("aria-expanded", "false");
  }

  function togglePopover(el, trigger) {
    const willOpen = el.hidden;
    dom.toast.hidden = true;
    closeOverlays();
    if (willOpen) {
      dom.scrim.hidden = false;
      el.hidden = false;
      trigger.setAttribute("aria-expanded", "true");
      if (el === dom.monthPopover) {
        const sel = fromDateKey(state.selectedDate);
        state.monthCursor = new Date(sel.getFullYear(), sel.getMonth(), 1);
        renderMonthPopover();
      } else if (el === dom.freeSlotsPopover) {
        renderFreeSlotsPopover();
      }
    }
  }

  function selectDate(dateKey) {
    state.selectedDate = dateKey;
    render();
    if (state.view === "day") scrollTimelineToFocus();
  }

  function joinEvent(ev) {
    postHost("joinMeeting", { deepLink: ev.teamsDeepLink || "", fallbackUrl: ev.joinUrl || "" });
  }

  function showToast(msg) {
    dom.toast.textContent = msg;
    dom.toast.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { dom.toast.hidden = true; }, 2400);
  }

  function mapDomKeyToWinFormsKey(e) {
    // Prefer logical letter key so AZERTY / QWERTZ layouts bind the key the user actually pressed
    if (e.key && /^[a-zA-Z]$/.test(e.key)) return e.key.toUpperCase();
    if (e.key && /^[0-9]$/.test(e.key)) return "D" + e.key;
    if (e.key && /^F([1-9]|1[0-2])$/i.test(e.key)) return e.key.toUpperCase();
    // Fall back to physical key code when AltGr/Ctrl+Alt produces a composed/dead character
    if (e.code && e.code.startsWith("Key") && e.code.length === 4) return e.code.slice(3).toUpperCase();
    if (e.code && e.code.startsWith("Digit") && e.code.length === 6) return "D" + e.code.slice(5);
    return null;
  }

  function wireEvents() {
    dom.scrim.addEventListener("click", closeOverlays);
    dom.closeDetailBtn.addEventListener("click", closeOverlays);
    dom.closeCreateBtn.addEventListener("click", closeOverlays);
    dom.createCancelBtn.addEventListener("click", closeOverlays);
    dom.closeIcsBtn.addEventListener("click", closeOverlays);
    dom.openIcsFromCalBtn.addEventListener("click", openIcsSheet);
    dom.manageIcsBtn.addEventListener("click", openIcsSheet);

    dom.datePickerBtn.addEventListener("click", () => togglePopover(dom.monthPopover, dom.datePickerBtn));
    dom.freeSlotsBtn.addEventListener("click", () => togglePopover(dom.freeSlotsPopover, dom.freeSlotsBtn));
    dom.calendarsBtn.addEventListener("click", () => togglePopover(dom.calendarsPopover, dom.calendarsBtn));
    dom.settingsBtn.addEventListener("click", () => togglePopover(dom.settingsPopover, dom.settingsBtn));

    // Free slots popover interactions
    dom.slotModeDayBtn.addEventListener("click", () => { state.slotMode = "day"; renderFreeSlotsPopover(); });
    dom.slotModeWeekBtn.addEventListener("click", () => { state.slotMode = "week"; renderFreeSlotsPopover(); });
    dom.workStartSelect.addEventListener("change", () => {
      state.workdayStartHour = Number(dom.workStartSelect.value);
      if (state.workdayEndHour <= state.workdayStartHour) {
        state.workdayEndHour = Math.min(23, state.workdayStartHour + 1);
        dom.workEndSelect.value = String(state.workdayEndHour);
      }
      postHost("updateSettings", { workdayStartHour: state.workdayStartHour, workdayEndHour: state.workdayEndHour });
      renderFreeSlotsPopover();
    });
    dom.workEndSelect.addEventListener("change", () => {
      state.workdayEndHour = Number(dom.workEndSelect.value);
      postHost("updateSettings", { workdayEndHour: state.workdayEndHour });
      renderFreeSlotsPopover();
    });
    dom.copyFreeSlotsBtn.addEventListener("click", () => {
      postHost("copyFreeSlots", { mode: state.slotMode, dateKey: state.selectedDate });
    });

    // ICS form
    dom.icsAddForm.addEventListener("submit", (e) => {
      e.preventDefault();
      const url = dom.icsUrlInput.value.trim();
      if (!url) return;
      dom.icsError.hidden = true;
      dom.icsSubmitBtn.disabled = true;
      dom.icsSubmitBtn.textContent = t().icsValidating;
      postHost("addIcsFeed", { url, name: dom.icsNameInput.value.trim(), colorPreset: state.selectedIcsColor });
    });

    // Month & week nav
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

    dom.viewDayBtn.addEventListener("click", () => { state.view = "day"; render(); scrollTimelineToFocus(); });
    dom.viewAgendaBtn.addEventListener("click", () => { state.view = "agenda"; render(); });
    dom.addEventBtn.addEventListener("click", () => openCreateDrawer(state.selectedDate));
    dom.refreshBtn.addEventListener("click", () => {
      if (!state.isSyncing) {
        state.isSyncing = true;
        renderSyncChrome();
      }
      postHost("sync");
    });

    dom.pinBtn.addEventListener("click", () => {
      state.isPinned = !state.isPinned;
      postHost("setPinned", { isPinned: state.isPinned });
      render();
    });
    dom.dragHandle.addEventListener("mousedown", (e) => {
      if (e.button === 0 && state.isPinned) postHost("beginDrag");
    });

    dom.searchInput.addEventListener("input", () => { state.searchQuery = dom.searchInput.value; render(); });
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

    // Settings
    const setTheme = (pref) => {
      state.theme = pref;
      state.resolvedTheme = resolveThemePreference(pref);
      postHost("updateSettings", { theme: pref });
      render();
    };
    dom.themeAutoBtn.addEventListener("click", () => setTheme("system"));
    dom.themeDarkBtn.addEventListener("click", () => setTheme("dark"));
    dom.themeLightBtn.addEventListener("click", () => setTheme("light"));

    const setLang = (lang) => {
      state.lang = lang;
      dom.toast.hidden = true;
      postHost("updateSettings", { language: lang });
      render();
    };
    dom.langEnBtn.addEventListener("click", () => setLang("en"));
    dom.langFrBtn.addEventListener("click", () => setLang("fr"));
    dom.langEsBtn.addEventListener("click", () => setLang("es"));
    dom.reminderLeadSelect.addEventListener("change", () => {
      state.reminderLeadMinutes = Number(dom.reminderLeadSelect.value);
      postHost("updateSettings", { reminderLeadMinutes: state.reminderLeadMinutes });
    });
    dom.autoStartCheckbox.addEventListener("change", () => {
      state.autoStart = dom.autoStartCheckbox.checked;
      postHost("updateSettings", { autoStart: state.autoStart });
    });

    // Editable global shortcut capture
    dom.shortcutKeycapBtn.addEventListener("click", () => {
      state.capturingHotkey = !state.capturingHotkey;
      applyStaticCopy();
    });

    // Manual update checker
    dom.checkUpdateBtn.addEventListener("click", () => {
      if (state.updateStatus === "available" && state.releaseUrl) {
        postHost("openRelease", { url: state.releaseUrl });
        return;
      }
      state.updateStatus = "checking";
      renderUpdateButton();
      postHost("checkUpdates");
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
      if (state.capturingHotkey) {
        e.preventDefault();
        e.stopPropagation();
        if (e.key === "Escape") {
          state.capturingHotkey = false;
          applyStaticCopy();
          return;
        }
        const mods = (e.altKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.shiftKey ? 4 : 0) | (e.metaKey ? 8 : 0);
        const key = mapDomKeyToWinFormsKey(e);
        if (mods > 0 && key) {
          state.capturingHotkey = false;
          postHost("updateHotkey", { modifiers: mods, key });
          applyStaticCopy();
        }
        return;
      }

      if (e.key === "Escape") {
        if (!dom.scrim.hidden) closeOverlays();
        else if (state.searchQuery) { dom.searchInput.value = ""; state.searchQuery = ""; render(); }
        else postHost("hide");
      } else if (e.key === "ArrowLeft" && document.activeElement === document.body) {
        selectDate(toDateKey(addDays(fromDateKey(state.selectedDate), -1)));
      } else if (e.key === "ArrowRight" && document.activeElement === document.body) {
        selectDate(toDateKey(addDays(fromDateKey(state.selectedDate), 1)));
      }
    });

    if (window.matchMedia) {
      window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
        if (state.theme === "system") {
          state.resolvedTheme = resolveThemePreference("system");
          render();
        }
      });
    }
  }

  function handleHostMessage(msg) {
    if (!msg || typeof msg !== "object") return;

    if (msg.type === "state") {
      if (msg.palette) FC.setPaletteFromHost(msg.palette);
      if (msg.settings) {
        state.theme = msg.settings.theme || "dark";
        state.resolvedTheme = msg.settings.resolvedTheme || resolveThemePreference(state.theme);
        state.lang = msg.settings.language || "en";
        state.isPinned = Boolean(msg.settings.isPinned);
        state.autoStart = Boolean(msg.settings.autoStart);
        state.reminderLeadMinutes = Number(msg.settings.reminderLeadMinutes ?? 10);
        state.workdayStartHour = Number(msg.settings.workdayStartHour ?? 9);
        state.workdayEndHour = Number(msg.settings.workdayEndHour ?? 18);
        state.minFreeSlotMinutes = Number(msg.settings.minFreeSlotMinutes ?? 30);
        state.showDeclined = msg.settings.showDeclined !== false;
        state.enabledCalendarIds = Array.isArray(msg.settings.enabledCalendarIds) ? msg.settings.enabledCalendarIds : [];
        if (msg.hotkeyDisplay) state.hotkeyDisplay = msg.hotkeyDisplay;
      }
      if (msg.providerName) state.providerName = msg.providerName;
      if (msg.appVersion) state.appVersion = msg.appVersion;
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
    } else if (msg.type === "hotkeyResult") {
      state.capturingHotkey = false;
      if (msg.hotkeyDisplay) state.hotkeyDisplay = msg.hotkeyDisplay;
      applyStaticCopy();
      showToast(msg.ok ? t().shortcutSaved(state.hotkeyDisplay) : t().shortcutConflict);
    } else if (msg.type === "freeSlotsResult") {
      if (msg.ok) {
        closeOverlays();
        showToast(t().slotsCopied);
      } else {
        showToast(t().noFreeSlots);
      }
    } else if (msg.type === "updateResult") {
      if (!msg.ok) {
        state.updateStatus = "error";
      } else if (msg.updateAvailable) {
        state.updateStatus = "available";
        state.latestVersion = msg.latestVersion;
        state.releaseUrl = msg.releaseUrl;
      } else {
        state.updateStatus = "upToDate";
      }
      renderUpdateButton();
    } else if (msg.type === "syncResult") {
      if (msg.alreadyRunning) {
        showToast(t().syncAlreadyRunning);
      } else if (msg.ok) {
        showToast(t().syncDone);
      } else if (msg.error) {
        showToast(msg.error);
      }
    } else if (msg.type === "toast") {
      showToast(msg.message || "");
    } else if (msg.type === "windowShown") {
      if (typeof msg.isSyncing === "boolean") {
        state.isSyncing = msg.isSyncing;
      }
      if (msg.syncedAtUtc && !String(msg.syncedAtUtc).startsWith("0001")) {
        state.syncedAtUtc = msg.syncedAtUtc;
      }
      if (msg.lastError !== undefined) {
        state.lastError = msg.lastError;
      }
      renderSyncChrome();
      updateNowLine();
      renderNextMeetingPill(getVisibleEvents(state));
    }
  }

  initStaticGrid();
  wireEvents();

  if (isNativeHost) {
    window.chrome.webview.addEventListener("message", (event) => handleHostMessage(event.data));
    postHost("ready");
  } else {
    FC.loadPreviewData(state, dom);
    render();
  }

  setInterval(() => {
    updateNowLine();
    renderNextMeetingPill(getVisibleEvents(state));
  }, 30000);
})();
