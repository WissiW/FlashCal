//! UI strings and dates in the five languages of v1.3 (generated tables in i18n_gen.rs), and
//! Simplified Chinese since 2.0.12 (i18n_zh.rs, reviewed by a native speaker in 2.0.13).

use crate::i18n_gen::{self, DateFmt, P, S};
use chrono::{Datelike, NaiveDate};

pub struct Tr {
    pub lang: &'static str,
    pub fr: bool,
    pub s: &'static S,
    dates: &'static [DateFmt; 4],
    pub search: &'static str,
    pub today: &'static str,
    pub day: &'static str,
    pub agenda: &'static str,
    pub free_slots: &'static str,
    pub work_hours: &'static str,
    pub slot_day: &'static str,
    pub slot_week: &'static str,
    pub copy_slots: &'static str,
    pub slots_copied: &'static str,
    pub no_free_slots: &'static str,
    pub open_outlook: &'static str,
    pub open_in_outlook: &'static str,
    pub join_teams: &'static str,
    pub join_short: &'static str,
    pub link_copied: &'static str,
    pub response: &'static str,
    pub accept: &'static str,
    pub tentative: &'static str,
    pub decline: &'static str,
    pub organizer: &'static str,
    pub when: &'static str,
    pub location: &'static str,
    pub category: &'static str,
    pub calendar: &'static str,
    pub status: &'static str,
    pub attendees: &'static str,
    pub all_day: &'static str,
    pub recurring: &'static str,
    pub live_now: &'static str,
    pub no_events_day: &'static str,
    pub no_events_agenda: &'static str,
    pub no_results: &'static str,
    pub syncing: &'static str,
    pub weekdays_short: [&'static str; 7],
    /// strings added in 2.0.0 (not in v1.3's i18n.js)
    pub x: &'static X,
}

/// The UI languages, in the order of the Settings list (ui::LANG_NAMES)
pub const LANGS: [&str; 6] = ["fr", "en", "es", "nl", "pt", ZH];
/// Simplified Chinese (2.0.12; Beta label removed in 2.0.14)
pub const ZH: &str = "zh-Hans";
/// The languages Settings lists as Beta (none since 2.0.14). A future language goes here until
/// a native speaker reviews it
#[cfg(test)]
const BETA: [&str; 0] = [];
#[cfg(test)]
pub fn is_beta(lang: &str) -> bool { BETA.contains(&lang) }

/// Simplified Chinese locale names (zh-CN, zh-SG, zh-Hans, zh-Hans-*, bare zh, and zh-CHS, the
/// legacy Windows name) -> Some(ZH).
/// Traditional ones (zh-TW, zh-HK, zh-MO, zh-Hant, zh-Hant-*) -> None: never Simplified
fn zh_hans(l: &str) -> Option<&'static str> {
    let l = l.to_ascii_lowercase().replace('_', "-");
    let mut p = l.split('-');
    if p.next() != Some("zh") { return None; }
    match p.next() {
        None | Some("cn") | Some("sg") | Some("hans") | Some("chs") => Some(ZH),
        _ => None,
    }
}

/// "fr-FR", "fr", "zh-CN", "auto"... -> one of LANGS ("auto" = Windows)
pub fn norm(lang: &str) -> &'static str {
    let l = lang.to_ascii_lowercase();
    if l.is_empty() || l == "auto" { return pick_auto(&sys_lang(), &sys_ui_lang()); }
    if l.starts_with("zh") { return zh_hans(&l).unwrap_or("en"); }
    LANGS.iter().copied().find(|k| l.starts_with(k)).unwrap_or("en")
}

/// "auto": Chinese when the Windows display language is Simplified Chinese; the five languages
/// of before follow the regional format, as they did
pub fn pick_auto(locale: &str, ui: &str) -> &'static str {
    if let Some(z) = zh_hans(ui) { return z; }
    let l = locale.to_ascii_lowercase();
    if l.starts_with("zh") { return "en"; }
    LANGS.iter().copied().find(|k| l.starts_with(k)).unwrap_or("en")
}

/// The language of new settings: Simplified Chinese on a Windows displayed in it, else English
/// (as before)
pub fn default_language_for_ui(ui: &str) -> &'static str { zh_hans(ui).unwrap_or("en") }
/// default_language_for_ui of this Windows
pub fn default_language() -> String { default_language_for_ui(&sys_ui_lang()).to_string() }

fn sys_lang() -> String {
    use windows::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize]).to_ascii_lowercase()
}

/// The Windows display language of this user ("zh-CN", "en-US"...)
fn sys_ui_lang() -> String {
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
    let mut buf = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(GetUserDefaultUILanguage() as u32, Some(&mut buf), 0) };
    if n <= 1 { return String::new(); }
    String::from_utf16_lossy(&buf[..(n - 1) as usize]).to_ascii_lowercase()
}

/// The languages whose text sent to other people (copied free slots) a native speaker approved:
/// all six since 2.0.13 (Simplified Chinese rows 14 to 16 of issue #2). A future beta language
/// stays out of this list until its own review, and its copy falls back to English
pub const OUTBOUND: [&str; 6] = ["fr", "en", "es", "nl", "pt", ZH];
/// The language of text sent to other people (copied free slots)
pub fn tr_outbound(lang: &str) -> Tr { let l = norm(lang); tr(if OUTBOUND.contains(&l) { l } else { "en" }) }
/// The free-slot text given to the Command Palette extension: the five languages of before, else
/// English (its contract, unchanged by the Chinese review)
pub fn tr_extension(lang: &str) -> Tr { let l = norm(lang); tr(if l == ZH { "en" } else { l }) }

/// 2.0.12 pseudo-localisation, dev builds only (`--lang qps`): every string between ⟦ ⟧, about
/// 40 % longer, accented, with CJK filler, to find text left in the code and labels that clip
/// in a longer language. Placeholders and date formats stay as they are
#[cfg(any(test, feature = "proof"))]
pub const QPS: &str = "qps";
#[cfg(any(test, feature = "proof"))]
pub fn pseudo(s: &str) -> String {
    if s.is_empty() { return String::new(); }
    let mut out = String::from("⟦");
    let mut depth = 0;
    for c in s.chars() {
        match c { '{' => depth += 1, '}' => depth -= 1, _ => {} }
        out.push(if depth > 0 { c } else { match c { 'a' => 'á', 'e' => 'é', 'i' => 'í', 'o' => 'ö', 'u' => 'ü', 'c' => 'ç', 'n' => 'ñ', 's' => 'š', 'y' => 'ý', 'A' => 'Å', 'E' => 'É', 'O' => 'Ö', 'S' => 'Š', _ => c } });
    }
    let pad = (s.chars().count() * 2).div_ceil(5);
    out.extend("汉字宽".chars().cycle().take(pad));
    out.push('⟧');
    out
}
#[cfg(any(test, feature = "proof"))]
fn qps_tables() -> (&'static S, &'static X, &'static [DateFmt; 4]) {
    static T: std::sync::OnceLock<(&'static S, &'static X, &'static [DateFmt; 4])> = std::sync::OnceLock::new();
    *T.get_or_init(|| {
        let q = |s: &'static str| -> &'static str { Box::leak(pseudo(s).into_boxed_str()) };
        let mut s = crate::i18n_zh::qps_s(&q);
        s.weekdays_short = i18n_gen::EN.weekdays_short.map(q);
        let tbl = |t: &'static [(&'static str, &'static str)]| -> &'static [(&'static str, &'static str)] { Box::leak(t.iter().map(|(k, v)| (*k, q(v))).collect::<Vec<_>>().into_boxed_slice()) };
        s.color_names = tbl(i18n_gen::EN.color_names);
        s.show_as_labels = tbl(i18n_gen::EN.show_as_labels);
        s.resp_labels = tbl(i18n_gen::EN.resp_labels);
        let mut x = crate::i18n_zh::qps_x(&q);
        x.date_input = EN_X.date_input;
        let d = i18n_gen::EN_DATES.each_ref().map(|d| DateFmt { parts: d.parts, weekdays: d.weekdays.map(|w| if w.is_empty() { w } else { q(w) }), months: d.months.map(q) });
        (Box::leak(Box::new(s)), Box::leak(Box::new(x)), Box::leak(Box::new(d)))
    })
}

pub fn tr(lang: &str) -> Tr {
    #[cfg(any(test, feature = "proof"))]
    if lang == QPS { let (s, x, d) = qps_tables(); return build(QPS, s, d, x); }
    let lang = norm(lang);
    let (s, dates) = if lang == ZH { (&crate::i18n_zh::ZH, &crate::i18n_zh::ZH_DATES) } else { i18n_gen::get(lang) };
    build(lang, s, dates, extra(lang))
}

fn build(lang: &'static str, s: &'static S, dates: &'static [DateFmt; 4], x: &'static X) -> Tr {
    Tr {
        lang,
        fr: lang == "fr",
        s,
        dates,
        search: s.search_placeholder,
        today: s.today,
        day: s.day,
        agenda: s.agenda,
        free_slots: s.free_slots,
        work_hours: s.work_hours,
        slot_day: s.slot_mode_day,
        slot_week: s.slot_mode_week,
        copy_slots: s.copy_slots,
        slots_copied: s.slots_copied,
        no_free_slots: s.no_free_slots,
        open_outlook: s.open_outlook,
        open_in_outlook: s.open_in_outlook,
        join_teams: s.join_teams,
        join_short: s.join_short,
        link_copied: s.link_copied,
        response: s.response,
        accept: s.accept,
        tentative: s.tentative,
        decline: s.decline,
        organizer: s.organizer,
        when: s.when,
        location: s.location,
        category: s.category,
        calendar: s.calendar,
        status: s.status,
        attendees: s.attendees,
        all_day: s.all_day,
        recurring: s.recurring,
        live_now: s.live_now,
        no_events_day: s.no_events_day,
        no_events_agenda: s.no_events_agenda,
        no_results: s.no_search_results,
        syncing: s.syncing,
        weekdays_short: s.weekdays_short,
        x,
    }
}

fn cap(s: String) -> String {
    let mut c = s.chars();
    match c.next() { Some(f) => f.to_uppercase().collect::<String>() + c.as_str(), None => s }
}

fn lookup(map: &'static [(&'static str, &'static str)], k: &str) -> Option<&'static str> {
    map.iter().find(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, b)| *b)
}

impl Tr {
    pub fn fill(t: &str, v: impl std::fmt::Display) -> String { t.replacen("{}", &v.to_string(), 1) }
    pub fn calendars(&self) -> &'static str { self.s.calendars }
    pub fn in_minutes(&self, m: i64) -> String { Self::fill(self.s.in_minutes, m) }
    pub fn synced_at(&self, t: &str) -> String { Self::fill(self.s.synced_at, t) }
    pub fn show_as(&self, k: &str) -> Option<&'static str> { lookup(self.s.show_as_labels, k) }
    pub fn resp_label(&self, k: &str) -> &'static str { lookup(self.s.resp_labels, k).unwrap_or("") }

    /// Intl.DateTimeFormat(locale, format) as v1.3 uses it
    pub fn fmt(&self, which: usize, d: NaiveDate) -> String {
        let f = &self.dates[which];
        let mut out = String::new();
        for p in f.parts {
            match p {
                P::Lit(s) => out.push_str(s),
                P::Weekday => out.push_str(f.weekdays[d.weekday().num_days_from_monday() as usize]),
                P::Day => out.push_str(&d.day().to_string()),
                P::Month => out.push_str(f.months[d.month0() as usize]),
                P::Year => out.push_str(&d.year().to_string()),
            }
        }
        out
    }
    /// date header: weekday long, day, month long, capitalised
    pub fn date_long(&self, d: NaiveDate) -> String { cap(self.fmt(0, d)) }
    /// agenda day heads: weekday long, day, month short, capitalised
    pub fn date_agenda(&self, d: NaiveDate) -> String { cap(self.fmt(1, d)) }
    /// search group heads: weekday short, day, month short, capitalised
    pub fn date_search(&self, d: NaiveDate) -> String { cap(self.fmt(2, d)) }
    /// free-slot lines: same without dots, capitalised
    pub fn date_short(&self, d: NaiveDate) -> String { cap(self.fmt(2, d).replace('.', "")) }
    /// detail sheet: as Intl gives it
    pub fn date_detail(&self, d: NaiveDate) -> String { self.fmt(2, d) }
    /// mini month header: month long + year, capitalised
    pub fn month_year(&self, d: NaiveDate) -> String { cap(self.fmt(3, d)) }
    /// free-slots header and line, per language (layout.js headMap)
    /// a time range in running text: "14:15 - 15:03", in Chinese "14:15–15:03" (CLDR)
    pub fn range(&self, a: &str, b: &str) -> String { if self.lang == ZH { format!("{a}–{b}") } else { format!("{a} - {b}") } }
    /// the detail sheet's time: "Wed 16 Dec, 10:00 - 11:00", in Chinese "12月16日 周三 10:00–11:00"
    pub fn when(&self, date: &str, a: &str, b: &str) -> String { if self.lang == ZH { format!("{date} {}", self.range(a, b)) } else { format!("{date}, {}", self.range(a, b)) } }
    /// between two clauses of a note ("Data from 14:15, last sync failed")
    pub fn list_sep(&self) -> &'static str { if self.lang == ZH { "，" } else { ", " } }
    /// after a label ("Feed: message")
    pub fn colon(&self) -> &'static str { if self.lang == ZH { "：" } else { ": " } }
    /// the note under free slots: "Data from 14:15" and why it is doubtful
    pub fn data_note_text(&self, from: &str, failed: bool, partial: bool) -> String {
        let mut t = Self::fill(self.x.data_from, from);
        // Chinese puts the failure first (issue #2, row 16): 上次同步失败，数据截至 14:15
        if failed && self.lang == ZH { t = format!("{}{}{t}", self.x.sync_failed, self.list_sep()); }
        else if failed { t = format!("{t}{}{}", self.list_sep(), self.x.sync_failed); } else if partial { t = format!("{t}{}{}", self.list_sep(), self.x.incomplete); }
        t
    }
    pub fn availability_head(&self, tz: &str) -> String {
        match self.lang {
            // issue #2, row 14
            ZH => format!("有空 ({tz})："),
            "fr" => format!("Disponibilités ({tz}) :"),
            "es" => format!("Disponibilidad ({tz}):"),
            "nl" => format!("Beschikbaarheid ({tz}):"),
            "pt" => format!("Disponibilidade ({tz}):"),
            _ => format!("Availability ({tz}):"),
        }
    }
    pub fn availability_line(&self, day: &str, slots: &str) -> String {
        if self.fr { format!("- {day} : {slots}") } else if self.lang == ZH { format!("- {day}：{slots}") } else { format!("- {day}: {slots}") }
    }
}

/// Strings of 2.0.0 features, written per language (not translated word for word)
pub struct X {
    /// "{}" = time, or day + time when not today
    pub data_from: &'static str,
    pub incomplete: &'static str,
    pub sync_failed: &'static str,
    pub quit_tray: &'static str,
    pub ics_bad_url: &'static str,
    pub ics_duplicate: &'static str,
    pub ics_not_calendar: &'static str,
    pub ics_too_big: &'static str,
    pub ics_too_complex: &'static str,
    pub reminder_off: &'static str,
    pub sync_incomplete: &'static str,
    /// "{}" = host
    pub ics_unreachable: &'static str,
    /// "{}" = HTTP status
    pub ics_http: &'static str,
    /// detail sheet, while the invitation is read for its join link (2.0.3)
    pub finding_link: &'static str,
    /// 2.0.4: Work IQ errors as sentences (the codes stay in the log)
    pub workiq_failed: &'static str,
    pub workiq_partial: &'static str,
    /// free slots of a date outside the synced window; "{}" = date
    pub not_synced: &'static str,
    pub copy_failed: &'static str,
    pub open_failed: &'static str,
    /// settings.json could not be written (2.0.5)
    pub save_failed: &'static str,
    /// 2.0.8: an answer that waited behind a sync is not sent (the sync cancelled or moved its
    /// meeting)
    pub rsvp_cancelled: &'static str,
    pub rsvp_moved: &'static str,
    /// 2.0.8: an answer with no reply after 30 s (its buttons stay locked until the real result)
    pub rsvp_still_waiting: &'static str,
    /// 2.0.9: one plain toast per way an answer can end (codes in mcp.rs, the toast in
    /// main.rs on_rsvp_done): the meeting is not in the calendar after a clean sync (removed,
    /// or moved out of the synced days), or after a sync that missed weeks (unknown)
    pub rsvp_gone: &'static str,
    pub rsvp_unchecked: &'static str,
    /// it waited more than 3 minutes behind other work (mcp::RSVP_QUEUE_LIMIT)
    pub rsvp_expired: &'static str,
    /// Work IQ did not start (or the sync thread is gone): nothing was sent
    pub rsvp_no_start: &'static str,
    /// any other error, or no result in 10 minutes: it may have gone out
    pub rsvp_unconfirmed: &'static str,
    /// sent and confirmed (1.3 said "Response saved")
    pub rsvp_sent: &'static str,
    /// 2.0.12: text that was written in the code (the same in every language until then)
    /// the Teams chat button of the detail sheet
    pub chat: &'static str,
    /// a reminder lead time, "{}" = minutes
    pub minutes: &'static str,
    /// the quick durations of the new event form
    pub dur_30: &'static str,
    pub dur_60: &'static str,
    /// the date field of the new event form (chrono format)
    pub date_input: &'static str,
    /// tray tooltip: the meeting under way, nothing left today, "{}" = minutes to the next one
    pub tip_live: &'static str,
    pub tip_clear: &'static str,
    pub tip_next: &'static str,
    /// 2.0.13 (issue #2): the tooltip of the header, which moves the flyout
    pub move_hint: &'static str,
    /// the notification of the first hide: title, the ways back ("{}" = shortcut), the same
    /// without a working shortcut, the hidden-icon tip and its button
    pub reopen_title: &'static str,
    pub reopen_how: &'static str,
    pub reopen_how_no_key: &'static str,
    pub tray_tip: &'static str,
    pub taskbar_settings: &'static str,
    /// the shortcut taken by another app: title ("{}" = shortcut) and what to do
    pub hotkey_taken_title: &'static str,
    pub hotkey_taken_body: &'static str,
}

pub static EN_X: X = X { data_from: "Data from {}", incomplete: "incomplete", sync_failed: "last sync failed", quit_tray: "Quit FlashCal",
            ics_bad_url: "Invalid link: public https:// or webcal:// only", ics_duplicate: "This ICS calendar is already added", ics_not_calendar: "This link does not return an .ics calendar",
            ics_too_big: "Calendar too large (10 MB max)", ics_too_complex: "Calendar too complex: part of it was not read", reminder_off: "Off", sync_incomplete: "Sync incomplete", ics_unreachable: "Cannot reach {}", ics_http: "HTTP error {}", finding_link: "Looking for the link…", workiq_failed: "Microsoft 365 sync failed", workiq_partial: "Microsoft 365: some weeks could not be read", not_synced: "Not synced yet for {}: refresh", copy_failed: "Could not copy", open_failed: "Could not open the link", save_failed: "Settings could not be saved", rsvp_cancelled: "Answer not sent: the meeting was cancelled", rsvp_moved: "Answer not sent: the meeting time has changed", rsvp_still_waiting: "No reply from Outlook yet, still waiting", rsvp_gone: "Answer not sent: the meeting may have moved or been removed", rsvp_unchecked: "Answer not sent: calendar could not be checked, refresh and try again", rsvp_expired: "Answer not sent in time, try again", rsvp_no_start: "Answer not sent: Microsoft 365 could not be reached, try again", rsvp_unconfirmed: "Answer not confirmed: check the meeting in Outlook", rsvp_sent: "Answer sent", chat: "Chat", minutes: "{} min", dur_30: "30 min", dur_60: "1 h", date_input: "%d/%m/%Y", tip_live: "FlashCal · Live: ", tip_clear: "FlashCal · Clear for today", tip_next: "({}m)", move_hint: "Drag to move and keep it open", reopen_title: "FlashCal is still running", reopen_how: "Open it again from its icon near the clock, with {} or by starting FlashCal again.", reopen_how_no_key: "Open it again from its icon near the clock or by starting FlashCal again.", tray_tip: "Icon hidden under ^? Show it in the taskbar settings.", taskbar_settings: "Taskbar settings", hotkey_taken_title: "{} is used by another app", hotkey_taken_body: "Open FlashCal from its icon near the clock, or pick another shortcut in its settings." };

pub fn extra(lang: &str) -> &'static X {
    match lang {
        "fr" => &X { data_from: "Données du {}", incomplete: "incomplètes", sync_failed: "dernière synchro en échec", quit_tray: "Quitter FlashCal",
            ics_bad_url: "Lien invalide : https:// ou webcal:// public uniquement", ics_duplicate: "Ce flux ICS est déjà ajouté", ics_not_calendar: "Ce lien ne renvoie pas de calendrier .ics",
            ics_too_big: "Flux trop volumineux (10 Mo max)", ics_too_complex: "Flux trop complexe : une partie n'a pas été lue", reminder_off: "Désactivé", sync_incomplete: "Synchronisation incomplète", ics_unreachable: "Impossible de joindre {}", ics_http: "Erreur HTTP {}", finding_link: "Recherche du lien…", workiq_failed: "Synchro Microsoft 365 en échec", workiq_partial: "Microsoft 365 : certaines semaines n'ont pas pu être lues", not_synced: "Pas encore synchronisé pour le {} : actualisez", copy_failed: "Copie impossible", open_failed: "Impossible d'ouvrir le lien", save_failed: "Impossible d'enregistrer les réglages", rsvp_cancelled: "Réponse non envoyée : la réunion a été annulée", rsvp_moved: "Réponse non envoyée : la réunion a changé d'heure", rsvp_still_waiting: "Pas encore de réponse d'Outlook, toujours en attente", rsvp_gone: "Réponse non envoyée : la réunion a peut-être été déplacée ou supprimée", rsvp_unchecked: "Réponse non envoyée : agenda non vérifié, actualisez et réessayez", rsvp_expired: "Réponse non envoyée : attente trop longue, réessayez", rsvp_no_start: "Réponse non envoyée : Microsoft 365 injoignable, réessayez", rsvp_unconfirmed: "Réponse non confirmée : vérifiez la réunion dans Outlook", rsvp_sent: "Réponse envoyée", chat: "Chat", minutes: "{} min", dur_30: "30 min", dur_60: "1 h", date_input: "%d/%m/%Y", tip_live: "FlashCal · En cours: ", tip_clear: "FlashCal · Aucun autre RDV", tip_next: "({}m)", move_hint: "Glisser pour déplacer et garder ouvert", reopen_title: "FlashCal est toujours lancé", reopen_how: "Rouvrez-le depuis son icône près de l'horloge, avec {} ou en relançant FlashCal.", reopen_how_no_key: "Rouvrez-le depuis son icône près de l'horloge ou en relançant FlashCal.", tray_tip: "Icône cachée sous ^ ? Affichez-la dans les paramètres de la barre des tâches.", taskbar_settings: "Paramètres de la barre des tâches", hotkey_taken_title: "{} est déjà utilisé par une autre application", hotkey_taken_body: "Ouvrez FlashCal depuis son icône près de l'horloge, ou choisissez un autre raccourci dans ses réglages." },
        "es" => &X { data_from: "Datos de las {}", incomplete: "incompletos", sync_failed: "falló la última sincronización", quit_tray: "Salir de FlashCal",
            ics_bad_url: "Enlace no válido: solo https:// o webcal:// públicos", ics_duplicate: "Este calendario ICS ya está añadido", ics_not_calendar: "Este enlace no devuelve un calendario .ics",
            ics_too_big: "Calendario demasiado grande (máx. 10 MB)", ics_too_complex: "Calendario demasiado complejo: una parte no se leyó", reminder_off: "Desactivado", sync_incomplete: "Sincronización incompleta", ics_unreachable: "No se puede conectar con {}", ics_http: "Error HTTP {}", finding_link: "Buscando el enlace…", workiq_failed: "Falló la sincronización de Microsoft 365", workiq_partial: "Microsoft 365: no se pudieron leer algunas semanas", not_synced: "Aún sin sincronizar para el {}: actualiza", copy_failed: "No se pudo copiar", open_failed: "No se pudo abrir el enlace", save_failed: "No se pudo guardar la configuración", rsvp_cancelled: "Respuesta no enviada: la reunión se canceló", rsvp_moved: "Respuesta no enviada: la reunión cambió de hora", rsvp_still_waiting: "Outlook aún no ha respondido, seguimos esperando", rsvp_gone: "Respuesta no enviada: quizá la reunión se movió o se eliminó", rsvp_unchecked: "Respuesta no enviada: no se pudo comprobar el calendario, actualiza y reintenta", rsvp_expired: "Respuesta no enviada: esperó demasiado, reintenta", rsvp_no_start: "Respuesta no enviada: sin conexión con Microsoft 365, reintenta", rsvp_unconfirmed: "Respuesta sin confirmar: revisa la reunión en Outlook", rsvp_sent: "Respuesta enviada", chat: "Chat", minutes: "{} min", dur_30: "30 min", dur_60: "1 h", date_input: "%d/%m/%Y", tip_live: "FlashCal · En curso: ", tip_clear: "FlashCal · Sin más reuniones", tip_next: "({}m)", move_hint: "Arrastra para mover y mantener abierto", reopen_title: "FlashCal sigue abierto", reopen_how: "Vuelve a abrirlo desde su icono junto al reloj, con {} o iniciando FlashCal de nuevo.", reopen_how_no_key: "Vuelve a abrirlo desde su icono junto al reloj o iniciando FlashCal de nuevo.", tray_tip: "¿Icono oculto bajo ^? Muéstralo en la configuración de la barra de tareas.", taskbar_settings: "Configuración de la barra de tareas", hotkey_taken_title: "Otra aplicación ya usa {}", hotkey_taken_body: "Abre FlashCal desde su icono junto al reloj o elige otro atajo en su configuración." },
        "nl" => &X { data_from: "Gegevens van {}", incomplete: "onvolledig", sync_failed: "laatste synchronisatie mislukt", quit_tray: "FlashCal afsluiten",
            ics_bad_url: "Ongeldige link: alleen openbare https:// of webcal://", ics_duplicate: "Deze ICS-agenda is al toegevoegd", ics_not_calendar: "Deze link geeft geen .ics-agenda terug",
            ics_too_big: "Agenda te groot (max. 10 MB)", ics_too_complex: "Agenda te complex: een deel is niet gelezen", reminder_off: "Uit", sync_incomplete: "Synchronisatie onvolledig", ics_unreachable: "Kan {} niet bereiken", ics_http: "HTTP-fout {}", finding_link: "Link zoeken…", workiq_failed: "Synchronisatie met Microsoft 365 mislukt", workiq_partial: "Microsoft 365: sommige weken konden niet worden gelezen", not_synced: "Nog niet gesynchroniseerd voor {}: vernieuw", copy_failed: "Kopiëren mislukt", open_failed: "Kan de link niet openen", save_failed: "Instellingen konden niet worden opgeslagen", rsvp_cancelled: "Antwoord niet verzonden: de vergadering is geannuleerd", rsvp_moved: "Antwoord niet verzonden: het tijdstip van de vergadering is gewijzigd", rsvp_still_waiting: "Nog geen antwoord van Outlook, we wachten nog", rsvp_gone: "Antwoord niet verzonden: vergadering mogelijk verplaatst of verwijderd", rsvp_unchecked: "Antwoord niet verzonden: agenda niet gecontroleerd, vernieuw en probeer opnieuw", rsvp_expired: "Antwoord niet verzonden: te lang gewacht, probeer het opnieuw", rsvp_no_start: "Antwoord niet verzonden: Microsoft 365 niet bereikbaar, probeer opnieuw", rsvp_unconfirmed: "Antwoord niet bevestigd: controleer de vergadering in Outlook", rsvp_sent: "Antwoord verzonden", chat: "Chat", minutes: "{} min", dur_30: "30 min", dur_60: "1 h", date_input: "%d/%m/%Y", tip_live: "FlashCal · Bezig: ", tip_clear: "FlashCal · Geen afspraken meer", tip_next: "({}m)", move_hint: "Sleep om te verplaatsen en open te houden", reopen_title: "FlashCal draait nog", reopen_how: "Open het opnieuw via het pictogram bij de klok, met {} of door FlashCal opnieuw te starten.", reopen_how_no_key: "Open het opnieuw via het pictogram bij de klok of door FlashCal opnieuw te starten.", tray_tip: "Pictogram verborgen onder ^? Toon het via de taakbalkinstellingen.", taskbar_settings: "Taakbalkinstellingen", hotkey_taken_title: "{} wordt al door een andere app gebruikt", hotkey_taken_body: "Open FlashCal via het pictogram bij de klok of kies een andere sneltoets in de instellingen." },
        "pt" => &X { data_from: "Dados das {}", incomplete: "incompletos", sync_failed: "a última sincronização falhou", quit_tray: "Sair do FlashCal",
            ics_bad_url: "Link inválido: apenas https:// ou webcal:// públicos", ics_duplicate: "Este calendário ICS já foi adicionado", ics_not_calendar: "Este link não devolve um calendário .ics",
            ics_too_big: "Calendário demasiado grande (máx. 10 MB)", ics_too_complex: "Calendário demasiado complexo: uma parte não foi lida", reminder_off: "Desativado", sync_incomplete: "Sincronização incompleta", ics_unreachable: "Não foi possível contactar {}", ics_http: "Erro HTTP {}", finding_link: "A procurar o link…", workiq_failed: "A sincronização do Microsoft 365 falhou", workiq_partial: "Microsoft 365: não foi possível ler algumas semanas", not_synced: "Ainda não sincronizado para {}: atualize", copy_failed: "Não foi possível copiar", open_failed: "Não foi possível abrir o link", save_failed: "Não foi possível guardar as definições", rsvp_cancelled: "Resposta não enviada: a reunião foi cancelada", rsvp_moved: "Resposta não enviada: a reunião mudou de hora", rsvp_still_waiting: "O Outlook ainda não respondeu, ainda à espera", rsvp_gone: "Resposta não enviada: a reunião pode ter mudado de data ou sido removida", rsvp_unchecked: "Resposta não enviada: calendário não verificado, atualize e tente de novo", rsvp_expired: "Resposta não enviada: esperou demasiado, tente de novo", rsvp_no_start: "Resposta não enviada: sem ligação ao Microsoft 365, tente de novo", rsvp_unconfirmed: "Resposta não confirmada: verifique a reunião no Outlook", rsvp_sent: "Resposta enviada", chat: "Chat", minutes: "{} min", dur_30: "30 min", dur_60: "1 h", date_input: "%d/%m/%Y", tip_live: "FlashCal · Em curso: ", tip_clear: "FlashCal · Sem mais reuniões", tip_next: "({}m)", move_hint: "Arraste para mover e manter aberto", reopen_title: "O FlashCal continua aberto", reopen_how: "Volte a abri-lo pelo ícone junto ao relógio, com {} ou iniciando o FlashCal de novo.", reopen_how_no_key: "Volte a abri-lo pelo ícone junto ao relógio ou iniciando o FlashCal de novo.", tray_tip: "Ícone escondido em ^? Mostre-o nas definições da barra de tarefas.", taskbar_settings: "Definições da barra de tarefas", hotkey_taken_title: "{} já é usado por outra aplicação", hotkey_taken_body: "Abra o FlashCal pelo ícone junto ao relógio ou escolha outro atalho nas definições." },
        ZH => &crate::i18n_zh::ZH_X,
        _ => &EN_X,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn zh1_simplified_locales_map_to_zh_hans_and_traditional_ones_stay_english() {
        for l in ["zh-CN", "zh-cn", "zh-SG", "zh-Hans", "zh-hans", "zh-Hans-CN", "zh-Hans-SG", "zh-Hans-HK", "zh"] { assert_eq!(norm(l), "zh-Hans", "{l}"); }
        for l in ["zh-TW", "zh-HK", "zh-MO", "zh-Hant", "zh-Hant-TW", "zh-Hant-HK", "zh-hant-mo"] { assert_eq!(norm(l), "en", "{l} never gets Simplified Chinese"); }
        // the five languages of before are unchanged
        for (l, want) in [("fr-FR", "fr"), ("fr", "fr"), ("en-IE", "en"), ("es-ES", "es"), ("nl-NL", "nl"), ("pt-PT", "pt"), ("de-DE", "en"), ("ja-JP", "en")] { assert_eq!(norm(l), want, "{l}"); }
    }

    #[test]
    fn zh1_auto_picks_chinese_only_from_the_windows_display_language() {
        assert_eq!(pick_auto("zh-cn", "zh-cn"), "zh-Hans");
        assert_eq!(pick_auto("en-ie", "zh-cn"), "zh-Hans", "the display language decides for Chinese");
        assert_eq!(pick_auto("zh-cn", "en-us"), "en", "Chinese regional format on an English Windows: English");
        assert_eq!(pick_auto("zh-tw", "zh-tw"), "en");
        assert_eq!(pick_auto("fr-fr", "en-us"), "fr", "the other languages follow the regional format as before");
        assert_eq!(default_language_for_ui("zh-CN"), "zh-Hans");
        assert_eq!(default_language_for_ui("zh-Hans-SG"), "zh-Hans");
        assert_eq!(default_language_for_ui("zh-TW"), "en");
        assert_eq!(default_language_for_ui("en-US"), "en");
        assert_eq!(default_language_for_ui("fr-FR"), "en", "a new install stays English as before, Chinese apart");
    }

    #[test]
    fn zh2_the_language_list_shows_simplified_chinese_without_beta() {
        // 2.0.14: reviewed by a native speaker, as on the Store listing
        let i = LANGS.iter().position(|l| *l == "zh-Hans").expect("zh-Hans listed");
        assert_eq!(crate::ui::LANG_NAMES.len(), LANGS.len());
        assert_eq!(crate::ui::LANG_NAMES[i], "简体中文");
        assert!(!crate::ui::LANG_NAMES.iter().any(|n| n.contains("Beta")), "{:?}", crate::ui::LANG_NAMES);
        assert!(LANGS.iter().all(|l| !is_beta(l)), "no beta language");
    }

    #[test]
    fn zh15_the_legacy_windows_name_zh_chs_is_simplified_chinese() {
        for l in ["zh-CHS", "zh-chs", "zh_CHS"] { assert_eq!(norm(l), "zh-Hans", "{l}"); }
        assert_eq!(pick_auto("en-ie", "zh-chs"), "zh-Hans");
        assert_eq!(default_language_for_ui("zh-CHS"), "zh-Hans");
        // the legacy Traditional name and the Traditional regions stay English
        for l in ["zh-CHT", "zh-TW", "zh-HK", "zh-MO", "zh-Hant", "zh-Hant-TW"] { assert_eq!(norm(l), "en", "{l}"); assert_eq!(default_language_for_ui(l), "en", "{l}"); }
    }

    #[test]
    fn zh3_strings_dates_and_times_in_simplified_chinese() {
        let t = tr("zh-CN");
        assert_eq!(t.lang, "zh-Hans");
        assert_eq!((t.join_short, t.accept, t.tentative, t.decline, t.today, t.agenda), ("加入", "接受", "暂定", "拒绝", "今天", "日程"));
        assert_eq!(t.x.rsvp_sent, "回复已发送");
        assert_eq!(t.show_as("oof"), Some("外出"));
        assert_eq!(t.show_as("free"), Some("空闲"));
        assert_eq!(t.weekdays_short, ["一", "二", "三", "四", "五", "六", "日"]);
        let d = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        assert_eq!(t.date_long(d), "12月23日 星期三");
        assert_eq!(t.date_agenda(d), "12月23日 星期三");
        assert_eq!(t.date_search(d), "12月23日 周三");
        assert_eq!(t.date_detail(d), "12月23日 周三");
        assert_eq!(t.month_year(d), "2026年12月");
        assert_eq!(t.range("14:15", "15:03"), "14:15–15:03", "en dash, no spaces");
        assert_eq!(tr("en").range("14:15", "15:03"), "14:15 - 15:03", "the other languages unchanged");
        assert_eq!(t.in_minutes(5), "5 分钟后");
        assert_eq!(t.synced_at("14:15"), "上次同步：14:15");
        assert_eq!(t.x.date_input, "%Y/%m/%d");
        assert_eq!((t.x.chat, t.x.dur_30, t.x.dur_60), ("聊天", "30 分钟", "1 小时"));
        assert_eq!(Tr::fill(t.x.minutes, 10), "10 分钟");
        assert_eq!(t.list_sep(), "，");
    }

    #[test]
    fn zh3_strings_moved_out_of_the_code_keep_their_old_text_in_the_other_languages() {
        for l in ["fr", "en", "es", "nl", "pt"] {
            let x = tr(l).x;
            assert_eq!((x.chat, x.dur_30, x.dur_60, x.date_input, x.minutes, x.tip_next), ("Chat", "30 min", "1 h", "%d/%m/%Y", "{} min", "({}m)"), "{l}");
            assert_eq!(tr(l).list_sep(), ", ");
        }
        assert_eq!(tr("fr").x.tip_live, "FlashCal · En cours: ");
        assert_eq!(tr("en").x.tip_clear, "FlashCal · Clear for today");
    }

    #[test]
    fn zh4_no_chinese_string_is_stale() {
        let stale = crate::i18n_zh::stale();
        assert!(stale.is_empty(), "English changed since these Chinese strings were reviewed (they show in English until then). Re-check the Chinese, then set the new hash:\n{}", stale.join("\n"));
    }

    #[test]
    fn zh4_a_stale_string_falls_back_to_english() {
        use crate::i18n_zh::{fnv, z};
        assert_eq!(z("Join", fnv("Join"), "加入"), "加入");
        assert_eq!(z("Join now", fnv("Join"), "加入"), "Join now", "the English changed: English until re-reviewed");
    }

    #[test]
    fn zh5_placeholders_match_english() {
        let ph = |s: &str| { let mut v: Vec<String> = vec![]; let mut r = s; while let Some(i) = r.find('{') { let j = r[i..].find('}').map(|k| i + k + 1).unwrap_or(r.len()); v.push(r[i..j].to_string()); r = &r[j..]; } v.sort(); v };
        let pairs = crate::i18n_zh::pairs();
        assert!(pairs.len() >= 150, "{} strings", pairs.len());
        for (k, en, zh) in pairs { assert_eq!(ph(en), ph(zh), "{k}: {en} / {zh}"); }
    }

    #[test]
    fn zh6_copied_free_slots_are_offered_in_chinese_after_the_native_review() {
        // 2.0.13: rows 14, 15 and 16 of the native check approved (issue #2): the copy follows
        // the UI in all six languages
        assert_eq!(tr_outbound("zh-Hans").lang, "zh-Hans");
        assert_eq!(tr_outbound("zh-CN").lang, "zh-Hans");
        for l in ["fr", "en", "es", "nl", "pt"] { assert_eq!(tr_outbound(l).lang, l); }
        let t = tr("zh-Hans");
        assert_eq!(t.availability_head("GMT"), "有空 (GMT)：");
        assert_eq!(t.availability_line("12月23日 周三", "09:00–10:00、14:15–15:03"), "- 12月23日 周三：09:00–10:00、14:15–15:03");
        // the other languages, byte for byte as before
        assert_eq!([tr("fr"), tr("en"), tr("es"), tr("nl"), tr("pt")].map(|t| t.availability_head("GMT")), ["Disponibilités (GMT) :", "Availability (GMT):", "Disponibilidad (GMT):", "Beschikbaarheid (GMT):", "Disponibilidade (GMT):"]);
        assert_eq!(tr("fr").availability_line("Mer 23 déc", "09:00 - 10:00"), "- Mer 23 déc : 09:00 - 10:00");
        assert_eq!(tr("en").availability_line("Wed 23 Dec", "09:00 - 10:00"), "- Wed 23 Dec: 09:00 - 10:00");
    }

    #[test]
    fn zh6_the_command_palette_free_slots_stay_english_for_chinese() {
        // the extension's contract: its free-slot text stays English for a Chinese UI
        assert_eq!(tr_extension("zh-Hans").lang, "en");
        assert_eq!(tr_extension("zh-CN").lang, "en");
        for l in ["fr", "en", "es", "nl", "pt"] { assert_eq!(tr_extension(l).lang, l); }
    }

    #[test]
    fn zh8_native_review_of_issue_2_is_applied() {
        let t = tr("zh-Hans");
        let s = t.s;
        // 1: 日程 for events (the Agenda view is 日程 too, as asked)
        assert_eq!((s.add_event, s.create_heading, s.title_placeholder), ("新建日程", "新建日程", "日程标题"));
        assert_eq!((s.no_events_day, s.no_events_agenda, s.no_search_results), ("当天没有日程", "没有即将开始的日程", "没有匹配的日程"));
        assert_eq!((s.search_placeholder, s.show_declined, s.created_ok), ("按日程、组织者或参与者搜索", "显示已拒绝的日程", "已在 Outlook 中创建日程"));
        assert_eq!(s.ics_added, "已添加 ICS 订阅 ({} 个日程)");
        assert!(crate::i18n_zh::pairs().iter().all(|(_, _, zh)| !zh.contains("事件")), "no 事件 left");
        // 2, 4, 7, 10, 12, 13
        assert_eq!((t.day, t.agenda), ("日期", "日程"));
        assert_eq!(t.recurring, "重复");
        assert_eq!(s.default_cal, "默认");
        assert_eq!(s.color_names.iter().find(|(k, _)| *k == "preset9").map(|(_, v)| *v), Some("深红色"));
        assert_eq!(t.show_as("workingElsewhere"), Some("外出工作"));
        assert_eq!(t.resp_label("notResponded"), "未回复");
        // 16: the failed sync first
        assert_eq!(t.data_note_text("14:15", true, false), "上次同步失败，数据截至 14:15");
        // kept as they were: 3, 5, 8, 9, 11, 17
        assert_eq!((t.tentative, t.synced_at("14:15").as_str(), s.ics_feeds, t.x.reminder_off), ("暂定", "上次同步：14:15", "ICS 订阅", "关闭"));
        assert_eq!(s.color_names.iter().find(|(k, _)| *k == "preset5").map(|(_, v)| *v), Some("青色"));
        // the other languages keep their order
        assert_eq!(tr("en").data_note_text("14:15", true, false), "Data from 14:15, last sync failed");
        assert_eq!(tr("en").data_note_text("14:15", false, true), "Data from 14:15, incomplete");
        assert_eq!(tr("fr").data_note_text("14:15", false, false), "Données du 14:15");
        assert_eq!(t.data_note_text("14:15", false, true), "数据截至 14:15，不完整");
    }
}
