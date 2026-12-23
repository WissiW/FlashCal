//! UI strings and dates in the five languages of v1.3 (generated tables in i18n_gen.rs).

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

pub const LANGS: [&str; 5] = ["fr", "en", "es", "nl", "pt"];

/// "fr-FR", "fr", "auto"... -> one of LANGS ("auto" = Windows UI language)
pub fn norm(lang: &str) -> &'static str {
    let l = lang.to_ascii_lowercase();
    let l = if l.is_empty() || l == "auto" { sys_lang() } else { l };
    LANGS.iter().copied().find(|k| l.starts_with(k)).unwrap_or("en")
}

fn sys_lang() -> String {
    use windows::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize]).to_ascii_lowercase()
}

pub fn tr(lang: &str) -> Tr {
    let lang = norm(lang);
    let (s, dates) = i18n_gen::get(lang);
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
        x: extra(lang),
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
    pub fn availability_head(&self, tz: &str) -> String {
        match self.lang {
            "fr" => format!("Disponibilités ({tz}) :"),
            "es" => format!("Disponibilidad ({tz}):"),
            "nl" => format!("Beschikbaarheid ({tz}):"),
            "pt" => format!("Disponibilidade ({tz}):"),
            _ => format!("Availability ({tz}):"),
        }
    }
    pub fn availability_line(&self, day: &str, slots: &str) -> String {
        if self.fr { format!("- {day} : {slots}") } else { format!("- {day}: {slots}") }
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
}

pub fn extra(lang: &str) -> &'static X {
    match lang {
        "fr" => &X { data_from: "Données du {}", incomplete: "incomplètes", sync_failed: "dernière synchro en échec", quit_tray: "Quitter FlashCal",
            ics_bad_url: "Lien invalide : https:// ou webcal:// public uniquement", ics_duplicate: "Ce flux ICS est déjà ajouté", ics_not_calendar: "Ce lien ne renvoie pas de calendrier .ics",
            ics_too_big: "Flux trop volumineux (10 Mo max)", ics_too_complex: "Flux trop complexe : une partie n'a pas été lue", reminder_off: "Désactivé", sync_incomplete: "Synchronisation incomplète", ics_unreachable: "Impossible de joindre {}", ics_http: "Erreur HTTP {}", finding_link: "Recherche du lien…", workiq_failed: "Synchro Microsoft 365 en échec", workiq_partial: "Microsoft 365 : certaines semaines n'ont pas pu être lues", not_synced: "Pas encore synchronisé pour le {} : actualisez", copy_failed: "Copie impossible", open_failed: "Impossible d'ouvrir le lien", save_failed: "Impossible d'enregistrer les réglages", rsvp_cancelled: "Réponse non envoyée : la réunion a été annulée", rsvp_moved: "Réponse non envoyée : la réunion a changé d'heure", rsvp_still_waiting: "Pas encore de réponse d'Outlook, toujours en attente", rsvp_gone: "Réponse non envoyée : la réunion a peut-être été déplacée ou supprimée", rsvp_unchecked: "Réponse non envoyée : agenda non vérifié, actualisez et réessayez", rsvp_expired: "Réponse non envoyée : attente trop longue, réessayez", rsvp_no_start: "Réponse non envoyée : Microsoft 365 injoignable, réessayez", rsvp_unconfirmed: "Réponse non confirmée : vérifiez la réunion dans Outlook", rsvp_sent: "Réponse envoyée" },
        "es" => &X { data_from: "Datos de las {}", incomplete: "incompletos", sync_failed: "falló la última sincronización", quit_tray: "Salir de FlashCal",
            ics_bad_url: "Enlace no válido: solo https:// o webcal:// públicos", ics_duplicate: "Este calendario ICS ya está añadido", ics_not_calendar: "Este enlace no devuelve un calendario .ics",
            ics_too_big: "Calendario demasiado grande (máx. 10 MB)", ics_too_complex: "Calendario demasiado complejo: una parte no se leyó", reminder_off: "Desactivado", sync_incomplete: "Sincronización incompleta", ics_unreachable: "No se puede conectar con {}", ics_http: "Error HTTP {}", finding_link: "Buscando el enlace…", workiq_failed: "Falló la sincronización de Microsoft 365", workiq_partial: "Microsoft 365: no se pudieron leer algunas semanas", not_synced: "Aún sin sincronizar para el {}: actualiza", copy_failed: "No se pudo copiar", open_failed: "No se pudo abrir el enlace", save_failed: "No se pudo guardar la configuración", rsvp_cancelled: "Respuesta no enviada: la reunión se canceló", rsvp_moved: "Respuesta no enviada: la reunión cambió de hora", rsvp_still_waiting: "Outlook aún no ha respondido, seguimos esperando", rsvp_gone: "Respuesta no enviada: quizá la reunión se movió o se eliminó", rsvp_unchecked: "Respuesta no enviada: no se pudo comprobar el calendario, actualiza y reintenta", rsvp_expired: "Respuesta no enviada: esperó demasiado, reintenta", rsvp_no_start: "Respuesta no enviada: sin conexión con Microsoft 365, reintenta", rsvp_unconfirmed: "Respuesta sin confirmar: revisa la reunión en Outlook", rsvp_sent: "Respuesta enviada" },
        "nl" => &X { data_from: "Gegevens van {}", incomplete: "onvolledig", sync_failed: "laatste synchronisatie mislukt", quit_tray: "FlashCal afsluiten",
            ics_bad_url: "Ongeldige link: alleen openbare https:// of webcal://", ics_duplicate: "Deze ICS-agenda is al toegevoegd", ics_not_calendar: "Deze link geeft geen .ics-agenda terug",
            ics_too_big: "Agenda te groot (max. 10 MB)", ics_too_complex: "Agenda te complex: een deel is niet gelezen", reminder_off: "Uit", sync_incomplete: "Synchronisatie onvolledig", ics_unreachable: "Kan {} niet bereiken", ics_http: "HTTP-fout {}", finding_link: "Link zoeken…", workiq_failed: "Synchronisatie met Microsoft 365 mislukt", workiq_partial: "Microsoft 365: sommige weken konden niet worden gelezen", not_synced: "Nog niet gesynchroniseerd voor {}: vernieuw", copy_failed: "Kopiëren mislukt", open_failed: "Kan de link niet openen", save_failed: "Instellingen konden niet worden opgeslagen", rsvp_cancelled: "Antwoord niet verzonden: de vergadering is geannuleerd", rsvp_moved: "Antwoord niet verzonden: het tijdstip van de vergadering is gewijzigd", rsvp_still_waiting: "Nog geen antwoord van Outlook, we wachten nog", rsvp_gone: "Antwoord niet verzonden: vergadering mogelijk verplaatst of verwijderd", rsvp_unchecked: "Antwoord niet verzonden: agenda niet gecontroleerd, vernieuw en probeer opnieuw", rsvp_expired: "Antwoord niet verzonden: te lang gewacht, probeer het opnieuw", rsvp_no_start: "Antwoord niet verzonden: Microsoft 365 niet bereikbaar, probeer opnieuw", rsvp_unconfirmed: "Antwoord niet bevestigd: controleer de vergadering in Outlook", rsvp_sent: "Antwoord verzonden" },
        "pt" => &X { data_from: "Dados das {}", incomplete: "incompletos", sync_failed: "a última sincronização falhou", quit_tray: "Sair do FlashCal",
            ics_bad_url: "Link inválido: apenas https:// ou webcal:// públicos", ics_duplicate: "Este calendário ICS já foi adicionado", ics_not_calendar: "Este link não devolve um calendário .ics",
            ics_too_big: "Calendário demasiado grande (máx. 10 MB)", ics_too_complex: "Calendário demasiado complexo: uma parte não foi lida", reminder_off: "Desativado", sync_incomplete: "Sincronização incompleta", ics_unreachable: "Não foi possível contactar {}", ics_http: "Erro HTTP {}", finding_link: "A procurar o link…", workiq_failed: "A sincronização do Microsoft 365 falhou", workiq_partial: "Microsoft 365: não foi possível ler algumas semanas", not_synced: "Ainda não sincronizado para {}: atualize", copy_failed: "Não foi possível copiar", open_failed: "Não foi possível abrir o link", save_failed: "Não foi possível guardar as definições", rsvp_cancelled: "Resposta não enviada: a reunião foi cancelada", rsvp_moved: "Resposta não enviada: a reunião mudou de hora", rsvp_still_waiting: "O Outlook ainda não respondeu, ainda à espera", rsvp_gone: "Resposta não enviada: a reunião pode ter mudado de data ou sido removida", rsvp_unchecked: "Resposta não enviada: calendário não verificado, atualize e tente de novo", rsvp_expired: "Resposta não enviada: esperou demasiado, tente de novo", rsvp_no_start: "Resposta não enviada: sem ligação ao Microsoft 365, tente de novo", rsvp_unconfirmed: "Resposta não confirmada: verifique a reunião no Outlook", rsvp_sent: "Resposta enviada" },
        _ => &X { data_from: "Data from {}", incomplete: "incomplete", sync_failed: "last sync failed", quit_tray: "Quit FlashCal",
            ics_bad_url: "Invalid link: public https:// or webcal:// only", ics_duplicate: "This ICS calendar is already added", ics_not_calendar: "This link does not return an .ics calendar",
            ics_too_big: "Calendar too large (10 MB max)", ics_too_complex: "Calendar too complex: part of it was not read", reminder_off: "Off", sync_incomplete: "Sync incomplete", ics_unreachable: "Cannot reach {}", ics_http: "HTTP error {}", finding_link: "Looking for the link…", workiq_failed: "Microsoft 365 sync failed", workiq_partial: "Microsoft 365: some weeks could not be read", not_synced: "Not synced yet for {}: refresh", copy_failed: "Could not copy", open_failed: "Could not open the link", save_failed: "Settings could not be saved", rsvp_cancelled: "Answer not sent: the meeting was cancelled", rsvp_moved: "Answer not sent: the meeting time has changed", rsvp_still_waiting: "No reply from Outlook yet, still waiting", rsvp_gone: "Answer not sent: the meeting may have moved or been removed", rsvp_unchecked: "Answer not sent: calendar could not be checked, refresh and try again", rsvp_expired: "Answer not sent in time, try again", rsvp_no_start: "Answer not sent: Microsoft 365 could not be reached, try again", rsvp_unconfirmed: "Answer not confirmed: check the meeting in Outlook", rsvp_sent: "Answer sent" },
    }
}
