using System.Collections.Concurrent;
using System.Net;
using System.Net.Http.Headers;
using System.Security.Cryptography;
using System.Text;
using FlashCal.Core.Models;
using FlashCal.Core.Services;
using FlashCal.Core.Storage;
using Ical.Net;
using Ical.Net.DataTypes;
using IcalCalendar = Ical.Net.Calendar;
using IcalEvent = Ical.Net.CalendarComponents.CalendarEvent;

namespace FlashCal.Core.Providers;

public sealed class IcsCalendarProvider : ICalendarProvider, IDisposable
{
    public const string CalendarIdPrefix = "ics:";
    private const int MaxFeedBytes = 10 * 1024 * 1024; // 10 MB safety cap
    private const int MaxOccurrencesPerFeed = 1000;

    private sealed record CachedFeedEntry(
        string UrlHash,
        string? ETag,
        DateTimeOffset? LastModified,
        string RawContent);

    private readonly Func<IReadOnlyList<IcsFeedConfig>> _feedConfigResolver;
    private readonly Func<IcsFeedConfig, string?> _urlUnprotector;
    private readonly HttpClient _httpClient;
    private readonly bool _ownsHttpClient;
    private readonly ConcurrentDictionary<string, CachedFeedEntry> _httpCache = new(StringComparer.Ordinal);
    private readonly ConcurrentDictionary<string, string> _feedErrors = new(StringComparer.Ordinal);

    public string ProviderId => "ics";
    public string DisplayName => "ICS";
    public bool SupportsWrite => false;

    public IReadOnlyDictionary<string, string> FeedErrors => _feedErrors;

    public IcsCalendarProvider(
        Func<IReadOnlyList<IcsFeedConfig>> feedConfigResolver,
        Func<IcsFeedConfig, string?> urlUnprotector,
        HttpClient? httpClient = null)
    {
        _feedConfigResolver = feedConfigResolver ?? throw new ArgumentNullException(nameof(feedConfigResolver));
        _urlUnprotector = urlUnprotector ?? throw new ArgumentNullException(nameof(urlUnprotector));

        if (httpClient is not null)
        {
            _httpClient = httpClient;
            _ownsHttpClient = false;
        }
        else
        {
            var handler = new SocketsHttpHandler
            {
                AutomaticDecompression = DecompressionMethods.All,
                PooledConnectionLifetime = TimeSpan.FromMinutes(5),
                AllowAutoRedirect = false
            };
            _httpClient = new HttpClient(handler, disposeHandler: true)
            {
                Timeout = TimeSpan.FromSeconds(20)
            };
            _httpClient.DefaultRequestHeaders.UserAgent.ParseAdd("FlashCal/1.2");
            _httpClient.DefaultRequestHeaders.Accept.ParseAdd("text/calendar, text/plain;q=0.9, */*;q=0.1");
            _ownsHttpClient = true;
        }
    }

    public static bool IsIcsCalendarId(string? calendarId) =>
        !string.IsNullOrWhiteSpace(calendarId)
        && calendarId.StartsWith(CalendarIdPrefix, StringComparison.Ordinal);

    public static string? NormalizeFeedUrl(string? rawUrl)
    {
        if (string.IsNullOrWhiteSpace(rawUrl))
        {
            return null;
        }

        var trimmed = rawUrl.Trim();
        if (trimmed.Length > 4096)
        {
            return null;
        }

        if (trimmed.StartsWith("webcals://", StringComparison.OrdinalIgnoreCase))
        {
            trimmed = "https://" + trimmed["webcals://".Length..];
        }
        else if (trimmed.StartsWith("webcal://", StringComparison.OrdinalIgnoreCase))
        {
            trimmed = "https://" + trimmed["webcal://".Length..];
        }

        if (!Uri.TryCreate(trimmed, UriKind.Absolute, out var uri))
        {
            return null;
        }

        if (!string.Equals(uri.Scheme, Uri.UriSchemeHttps, StringComparison.OrdinalIgnoreCase))
        {
            return null;
        }

        if (string.IsNullOrWhiteSpace(uri.Host) || !string.IsNullOrEmpty(uri.UserInfo))
        {
            return null;
        }

        if (IsDisallowedPrivateOrLoopbackHost(uri))
        {
            return null;
        }

        return uri.AbsoluteUri;
    }

    private static bool IsDisallowedPrivateOrLoopbackHost(Uri uri)
    {
        if (uri.IsLoopback)
        {
            return true;
        }

        var host = uri.Host.Trim('[', ']');
        if (string.Equals(host, "localhost", StringComparison.OrdinalIgnoreCase)
            || host.EndsWith(".localhost", StringComparison.OrdinalIgnoreCase)
            || host.EndsWith(".local", StringComparison.OrdinalIgnoreCase))
        {
            return true;
        }

        if (IPAddress.TryParse(host, out var ip))
        {
            if (IPAddress.IsLoopback(ip) || ip.IsIPv6LinkLocal || ip.IsIPv6SiteLocal || ip.IsIPv6Multicast)
            {
                return true;
            }

            if (ip.IsIPv4MappedToIPv6)
            {
                ip = ip.MapToIPv4();
            }

            if (ip.AddressFamily == System.Net.Sockets.AddressFamily.InterNetwork)
            {
                var b = ip.GetAddressBytes();
                if (b[0] == 10
                    || b[0] == 127
                    || b[0] == 0
                    || (b[0] == 169 && b[1] == 254)
                    || (b[0] == 172 && b[1] >= 16 && b[1] <= 31)
                    || (b[0] == 192 && b[1] == 168))
                {
                    return true;
                }
            }
            else if (ip.AddressFamily == System.Net.Sockets.AddressFamily.InterNetworkV6)
            {
                var b = ip.GetAddressBytes();
                // Unique local IPv6 (fc00::/7)
                if ((b[0] & 0xFE) == 0xFC)
                {
                    return true;
                }
            }
        }

        return false;
    }

    public Task<bool> IsAvailableAsync(CancellationToken ct = default)
    {
        var feeds = _feedConfigResolver();
        var hasAny = feeds.Any(f => f.Enabled && !string.IsNullOrWhiteSpace(f.Id));
        return Task.FromResult(hasAny);
    }

    public Task<IReadOnlyList<CalendarSourceInfo>> GetCalendarsAsync(CancellationToken ct = default)
    {
        var feeds = _feedConfigResolver();
        var list = new List<CalendarSourceInfo>(feeds.Count);

        foreach (var feed in feeds)
        {
            if (!feed.Enabled || string.IsNullOrWhiteSpace(feed.Id))
            {
                continue;
            }

            var preset = string.IsNullOrWhiteSpace(feed.ColorPreset) ? "preset4" : feed.ColorPreset;
            var name = string.IsNullOrWhiteSpace(feed.Name) ? "ICS Calendar" : feed.Name.Trim();
            list.Add(new CalendarSourceInfo(
                Id: feed.Id,
                Name: name,
                IsDefault: false,
                CanEdit: false,
                ColorToken: preset,
                ProviderId: ProviderId));
        }

        return Task.FromResult<IReadOnlyList<CalendarSourceInfo>>(list);
    }

    public Task<IReadOnlyList<CalendarCategory>> GetCategoriesAsync(CancellationToken ct = default) =>
        Task.FromResult<IReadOnlyList<CalendarCategory>>([]);

    public async Task<IReadOnlyList<CalendarEvent>> GetEventsAsync(
        DateTimeOffset startUtc,
        DateTimeOffset endUtc,
        IReadOnlyCollection<string>? calendarIds = null,
        IReadOnlyDictionary<string, string>? categoryPresetMap = null,
        CancellationToken ct = default)
    {
        var configured = _feedConfigResolver()
            .Where(f => f.Enabled && !string.IsNullOrWhiteSpace(f.Id))
            .ToList();

        // Prune errors for feeds that no longer exist
        var activeIds = configured.Select(f => f.Id).ToHashSet(StringComparer.Ordinal);
        foreach (var staleId in _feedErrors.Keys)
        {
            if (!activeIds.Contains(staleId))
            {
                _feedErrors.TryRemove(staleId, out _);
                _httpCache.TryRemove(staleId, out _);
            }
        }

        var targets = calendarIds is { Count: > 0 }
            ? configured.Where(f => calendarIds.Contains(f.Id)).ToList()
            : configured;

        if (targets.Count == 0)
        {
            return [];
        }

        var tasks = targets.Select(feed => FetchAndParseFeedSafeAsync(feed, startUtc, endUtc, ct)).ToArray();
        var perFeedResults = await Task.WhenAll(tasks).ConfigureAwait(false);

        var all = new List<CalendarEvent>();
        foreach (var batch in perFeedResults)
        {
            all.AddRange(batch);
        }

        return all
            .OrderBy(e => e.StartUtc)
            .ThenBy(e => e.EndUtc)
            .ToList();
    }

    public Task RespondToEventAsync(
        string eventId,
        RsvpAction action,
        bool sendResponse = true,
        CancellationToken ct = default) =>
        throw new NotSupportedException("ICS subscriptions are read-only.");

    public Task<CalendarEvent?> CreateEventAsync(CreateEventRequest request, CancellationToken ct = default) =>
        throw new NotSupportedException("ICS subscriptions are read-only.");

    public async Task<IcsFeedValidationResult> ValidateFeedAsync(string rawUrl, CancellationToken ct = default)
    {
        var normalized = NormalizeFeedUrl(rawUrl);
        if (normalized is null)
        {
            return new IcsFeedValidationResult(
                Ok: false,
                NormalizedUrl: null,
                SuggestedName: null,
                HostHint: null,
                EventCount: 0,
                Error: "Enter a valid https:// or webcal:// calendar URL.");
        }

        var hostHint = LocalCacheStore.GetHostHint(normalized);

        try
        {
            var icsText = await DownloadIcsTextAsync(feedId: null, normalized, hostHint, ct).ConfigureAwait(false);
            var cal = ParseCalendar(icsText);
            var suggestedName = ExtractCalendarName(cal) ?? BuildFallbackName(hostHint);

            var nowUtc = DateTimeOffset.UtcNow;
            var windowStart = new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(-7), TimeSpan.Zero);
            var windowEnd = new DateTimeOffset(nowUtc.UtcDateTime.Date.AddDays(35), TimeSpan.Zero);
            var sampleEvents = ExpandCalendarEvents(cal, "ics:preview", "preset4", windowStart, windowEnd);

            return new IcsFeedValidationResult(
                Ok: true,
                NormalizedUrl: normalized,
                SuggestedName: suggestedName,
                HostHint: hostHint,
                EventCount: sampleEvents.Count,
                Error: null);
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
            throw;
        }
        catch (Exception ex)
        {
            return new IcsFeedValidationResult(
                Ok: false,
                NormalizedUrl: null,
                SuggestedName: null,
                HostHint: hostHint,
                EventCount: 0,
                Error: SanitizeErrorMessage(ex, hostHint));
        }
    }

    public void ClearFeedCache(string feedId)
    {
        _httpCache.TryRemove(feedId, out _);
        _feedErrors.TryRemove(feedId, out _);
    }

    private async Task<List<CalendarEvent>> FetchAndParseFeedSafeAsync(
        IcsFeedConfig feed,
        DateTimeOffset startUtc,
        DateTimeOffset endUtc,
        CancellationToken ct)
    {
        var displayName = string.IsNullOrWhiteSpace(feed.Name) ? "ICS" : feed.Name.Trim();
        var rawUrl = _urlUnprotector(feed);
        var normalized = NormalizeFeedUrl(rawUrl);
        if (normalized is null)
        {
            _feedErrors[feed.Id] = $"{displayName}: invalid or unreadable URL.";
            return [];
        }

        var hostHint = LocalCacheStore.GetHostHint(normalized);

        try
        {
            var icsText = await DownloadIcsTextAsync(feed.Id, normalized, hostHint, ct).ConfigureAwait(false);
            var cal = ParseCalendar(icsText);
            var preset = string.IsNullOrWhiteSpace(feed.ColorPreset) ? "preset4" : feed.ColorPreset;
            var events = ExpandCalendarEvents(cal, feed.Id, preset, startUtc, endUtc);
            _feedErrors.TryRemove(feed.Id, out _);
            return events;
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
            throw;
        }
        catch (Exception ex)
        {
            _feedErrors[feed.Id] = $"{displayName} ({hostHint}): {SanitizeErrorMessage(ex, hostHint)}";
            return [];
        }
    }

    private async Task<string> DownloadIcsTextAsync(
        string? feedId,
        string normalizedUrl,
        string hostHint,
        CancellationToken ct)
    {
        var urlHash = HashUrl(normalizedUrl);
        CachedFeedEntry? cached = null;
        if (!string.IsNullOrWhiteSpace(feedId)
            && _httpCache.TryGetValue(feedId, out var entry)
            && string.Equals(entry.UrlHash, urlHash, StringComparison.Ordinal))
        {
            cached = entry;
        }

        var currentUrl = normalizedUrl;
        HttpResponseMessage? resp = null;

        try
        {
            const int maxRedirects = 5;
            for (int hop = 0; hop <= maxRedirects; hop++)
            {
                using var req = new HttpRequestMessage(HttpMethod.Get, currentUrl);
                if (hop == 0 && cached is not null)
                {
                    if (!string.IsNullOrWhiteSpace(cached.ETag) && EntityTagHeaderValue.TryParse(cached.ETag, out var etag))
                    {
                        req.Headers.IfNoneMatch.Add(etag);
                    }

                    if (cached.LastModified.HasValue)
                    {
                        req.Headers.IfModifiedSince = cached.LastModified.Value;
                    }
                }

                resp = await _httpClient.SendAsync(req, HttpCompletionOption.ResponseHeadersRead, ct).ConfigureAwait(false);

                if (resp.StatusCode is HttpStatusCode.MovedPermanently
                    or HttpStatusCode.Found
                    or HttpStatusCode.SeeOther
                    or HttpStatusCode.TemporaryRedirect
                    or HttpStatusCode.PermanentRedirect)
                {
                    var loc = resp.Headers.Location;
                    resp.Dispose();
                    resp = null;

                    if (loc is null || hop == maxRedirects)
                    {
                        throw new InvalidOperationException($"Too many or invalid redirects from {hostHint}.");
                    }

                    var resolved = loc.IsAbsoluteUri
                        ? loc.AbsoluteUri
                        : new Uri(new Uri(currentUrl), loc).AbsoluteUri;
                    var safeNext = NormalizeFeedUrl(resolved);
                    if (safeNext is null)
                    {
                        throw new InvalidOperationException($"Blocked unsafe redirect from {hostHint}.");
                    }

                    currentUrl = safeNext;
                    continue;
                }

                break;
            }

            if (resp is null)
            {
                throw new InvalidOperationException($"No response received from {hostHint}.");
            }

            if (resp.StatusCode == HttpStatusCode.NotModified && cached is not null)
            {
                return cached.RawContent;
            }

            if (!resp.IsSuccessStatusCode)
            {
                throw new InvalidOperationException($"HTTP {(int)resp.StatusCode} ({resp.ReasonPhrase ?? "error"}) from {hostHint}.");
            }

            if (resp.Content.Headers.ContentLength is long declaredLen && declaredLen > MaxFeedBytes)
            {
                throw new InvalidOperationException("Calendar feed exceeds the 10 MB size limit.");
            }

            await using var stream = await resp.Content.ReadAsStreamAsync(ct).ConfigureAwait(false);
            using var ms = new MemoryStream();
            var buffer = new byte[16384];
            int total = 0;
            while (true)
            {
                var read = await stream.ReadAsync(buffer, ct).ConfigureAwait(false);
                if (read <= 0)
                {
                    break;
                }

                total += read;
                if (total > MaxFeedBytes)
                {
                    throw new InvalidOperationException("Calendar feed exceeds the 10 MB size limit.");
                }

                ms.Write(buffer, 0, read);
            }

            var encoding = ResolveCharset(resp.Content.Headers.ContentType?.CharSet);
            var text = encoding.GetString(ms.GetBuffer(), 0, (int)ms.Length);

            if (!text.Contains("BEGIN:VCALENDAR", StringComparison.OrdinalIgnoreCase))
            {
                throw new InvalidOperationException("URL did not return a valid iCalendar (.ics) feed.");
            }

            if (!string.IsNullOrWhiteSpace(feedId))
            {
                _httpCache[feedId] = new CachedFeedEntry(
                    urlHash,
                    resp.Headers.ETag?.ToString(),
                    resp.Content.Headers.LastModified,
                    text);
            }

            return text;
        }
        finally
        {
            resp?.Dispose();
        }
    }

    public static IcalCalendar ParseCalendar(string icsText)
    {
        if (string.IsNullOrWhiteSpace(icsText) || !icsText.Contains("BEGIN:VCALENDAR", StringComparison.OrdinalIgnoreCase))
        {
            throw new InvalidOperationException("Invalid iCalendar (.ics) content.");
        }

        var cal = IcalCalendar.Load(icsText);
        if (cal is null)
        {
            throw new InvalidOperationException("Could not parse iCalendar (.ics) feed.");
        }

        return cal;
    }

    public static string? ExtractCalendarName(IcalCalendar cal)
    {
        var raw = cal.Properties.Get<string>("X-WR-CALNAME")
            ?? cal.Properties.Get<string>("NAME");
        if (string.IsNullOrWhiteSpace(raw))
        {
            return null;
        }

        var clean = raw.Trim();
        return clean.Length > 60 ? clean[..60].Trim() : clean;
    }

    public static List<CalendarEvent> ExpandCalendarEvents(
        IcalCalendar calendar,
        string calendarId,
        string colorPreset,
        DateTimeOffset startUtc,
        DateTimeOffset endUtc)
    {
        var evalStart = new CalDateTime(startUtc.AddDays(-1).UtcDateTime, "UTC");
        var evalEnd = new CalDateTime(endUtc.AddDays(1).UtcDateTime, "UTC");

        var results = new List<CalendarEvent>();
        var seen = new HashSet<string>(StringComparer.Ordinal);
        var count = 0;

        foreach (var occ in calendar.GetOccurrences<IcalEvent>(evalStart).TakeWhileBefore(evalEnd))
        {
            if (count >= MaxOccurrencesPerFeed)
            {
                break;
            }

            if (occ.Source is not IcalEvent src || occ.Period?.StartTime is null)
            {
                continue;
            }

            var isAllDay = src.IsAllDay || !occ.Period.StartTime.HasTime;
            DateTimeOffset occStartUtc;
            DateTimeOffset occEndUtc;

            if (isAllDay)
            {
                var sDate = occ.Period.StartTime.Date;
                var endCal = occ.Period.EffectiveEndTime ?? occ.Period.EndTime;
                var eDate = endCal is not null ? endCal.Date : sDate.AddDays(1);
                if (eDate <= sDate)
                {
                    eDate = sDate.AddDays(1);
                }

                occStartUtc = new DateTimeOffset(sDate.Year, sDate.Month, sDate.Day, 0, 0, 0, TimeSpan.Zero);
                occEndUtc = new DateTimeOffset(eDate.Year, eDate.Month, eDate.Day, 0, 0, 0, TimeSpan.Zero);
            }
            else
            {
                occStartUtc = ToUtcOffset(occ.Period.StartTime);
                var endCal = occ.Period.EffectiveEndTime ?? occ.Period.EndTime;
                occEndUtc = endCal is not null ? ToUtcOffset(endCal) : occStartUtc.AddMinutes(30);
                if (occEndUtc <= occStartUtc)
                {
                    occEndUtc = occStartUtc.AddMinutes(30);
                }
            }

            if (occEndUtc <= startUtc || occStartUtc >= endUtc)
            {
                continue;
            }

            var uid = string.IsNullOrWhiteSpace(src.Uid)
                ? HashUrl($"{src.Summary}|{occStartUtc:O}")
                : src.Uid.Trim();

            var eventId = $"{calendarId}::{uid}::{occStartUtc.UtcDateTime:yyyyMMddTHHmmssZ}";
            if (!seen.Add(eventId))
            {
                continue;
            }

            var mapped = MapEvent(src, eventId, calendarId, uid, colorPreset, occStartUtc, occEndUtc, isAllDay);
            results.Add(mapped);
            count++;
        }

        return results;
    }

    private static CalendarEvent MapEvent(
        IcalEvent src,
        string eventId,
        string calendarId,
        string uid,
        string colorPreset,
        DateTimeOffset startUtc,
        DateTimeOffset endUtc,
        bool isAllDay)
    {
        var isCancelled = string.Equals(src.Status, "CANCELLED", StringComparison.OrdinalIgnoreCase);
        var isRecurring = src.RecurrenceRule is not null
            || src.RecurrenceDates.GetAllPeriods().Any()
            || src.RecurrenceIdentifier is not null;

        var showAs = ResolveShowAs(src);

        var organizerName = src.Organizer?.CommonName?.Trim() ?? string.Empty;
        var organizerEmail = StripMailto(src.Organizer?.Value?.ToString());
        if (string.IsNullOrWhiteSpace(organizerName) && !string.IsNullOrWhiteSpace(organizerEmail))
        {
            organizerName = organizerEmail;
        }

        const int maxStoredAttendees = 25;
        var attendees = new List<CalendarAttendee>();
        int totalAttendeeCount = 0;
        if (src.Attendees is { Count: > 0 })
        {
            foreach (var a in src.Attendees)
            {
                var email = StripMailto(a.Value?.ToString());
                var name = a.CommonName?.Trim() ?? string.Empty;
                if (string.IsNullOrWhiteSpace(name) && string.IsNullOrWhiteSpace(email))
                {
                    continue;
                }

                totalAttendeeCount++;
                if (attendees.Count >= maxStoredAttendees)
                {
                    continue;
                }

                var resp = MapPartStat(a.ParticipationStatus);
                var type = string.Equals(a.Role, "OPT-PARTICIPANT", StringComparison.OrdinalIgnoreCase)
                    ? "optional"
                    : "required";
                attendees.Add(new CalendarAttendee(name, email, resp, type));
            }
        }

        var categories = (src.Categories ?? [])
            .Where(c => !string.IsNullOrWhiteSpace(c))
            .Select(c => c.Trim())
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToList();

        var googleConf = src.Properties.Get<string>("X-GOOGLE-CONFERENCE");
        var teamsProp = src.Properties.Get<string>("X-MICROSOFT-SKYPETEAMSMEETINGURL");
        var rawUrl = src.Url?.ToString();

        var joinUrl = MeetingLinkResolver.ExtractFirstMeetingUrl(
            googleConf,
            teamsProp,
            rawUrl,
            src.Location,
            src.Description);

        var teamsDeepLink = MeetingLinkResolver.ToTeamsDeepLink(joinUrl);
        var webLink = MeetingLinkResolver.SanitizeHttpsUrl(rawUrl);

        var title = string.IsNullOrWhiteSpace(src.Summary) ? "(No title)" : src.Summary.Trim();

        return new CalendarEvent(
            Id: eventId,
            CalendarId: calendarId,
            SeriesMasterId: isRecurring ? uid : null,
            Title: title,
            StartUtc: startUtc,
            EndUtc: endUtc,
            IsAllDay: isAllDay,
            IsCancelled: isCancelled,
            IsRecurring: isRecurring,
            ShowAs: showAs,
            ResponseStatus: "none",
            Location: src.Location?.Trim() ?? string.Empty,
            OrganizerName: organizerName,
            OrganizerEmail: organizerEmail,
            Attendees: attendees,
            Categories: categories,
            ColorPreset: colorPreset,
            JoinUrl: joinUrl,
            TeamsDeepLink: teamsDeepLink,
            IsOnlineMeeting: joinUrl is not null,
            WebLink: webLink,
            TotalAttendeeCount: totalAttendeeCount);
    }

    private static DateTimeOffset ToUtcOffset(CalDateTime dt)
    {
        if (dt.IsUtc || !string.IsNullOrWhiteSpace(dt.TzId))
        {
            return new DateTimeOffset(DateTime.SpecifyKind(dt.AsUtc, DateTimeKind.Utc));
        }

        // RFC 5545 floating datetime uses the user's local system timezone
        var local = DateTime.SpecifyKind(dt.Value, DateTimeKind.Unspecified);
        var offset = TimeZoneInfo.Local.GetUtcOffset(local);
        return new DateTimeOffset(local, offset).ToUniversalTime();
    }

    private static string ResolveShowAs(IcalEvent src)
    {
        var msBusy = src.Properties.Get<string>("X-MICROSOFT-CDO-BUSYSTATUS")?.Trim();
        if (!string.IsNullOrWhiteSpace(msBusy))
        {
            return msBusy.ToUpperInvariant() switch
            {
                "FREE" => "free",
                "TENTATIVE" => "tentative",
                "OOF" => "oof",
                "WORKINGELSEWHERE" => "workingElsewhere",
                _ => "busy"
            };
        }

        if (string.Equals(src.Status, "TENTATIVE", StringComparison.OrdinalIgnoreCase))
        {
            return "tentative";
        }

        if (string.Equals(src.Transparency, "TRANSPARENT", StringComparison.OrdinalIgnoreCase))
        {
            return "free";
        }

        return "busy";
    }

    private static string MapPartStat(string? partStat) =>
        (partStat ?? string.Empty).Trim().ToUpperInvariant() switch
        {
            "ACCEPTED" => "accepted",
            "TENTATIVE" => "tentativelyAccepted",
            "DECLINED" => "declined",
            "NEEDS-ACTION" => "notResponded",
            _ => "none"
        };

    private static string StripMailto(string? raw)
    {
        if (string.IsNullOrWhiteSpace(raw))
        {
            return string.Empty;
        }

        var trimmed = raw.Trim();
        if (trimmed.StartsWith("mailto:", StringComparison.OrdinalIgnoreCase))
        {
            return trimmed["mailto:".Length..].Trim();
        }

        return trimmed;
    }

    private static Encoding ResolveCharset(string? charset)
    {
        if (string.IsNullOrWhiteSpace(charset))
        {
            return Encoding.UTF8;
        }

        try
        {
            return Encoding.GetEncoding(charset.Trim().Trim('"'));
        }
        catch
        {
            return Encoding.UTF8;
        }
    }

    private static string BuildFallbackName(string hostHint)
    {
        if (hostHint.Contains("google", StringComparison.OrdinalIgnoreCase)) return "Google Calendar";
        if (hostHint.Contains("icloud", StringComparison.OrdinalIgnoreCase)) return "iCloud Calendar";
        if (hostHint.Contains("outlook", StringComparison.OrdinalIgnoreCase) || hostHint.Contains("office365", StringComparison.OrdinalIgnoreCase)) return "Outlook ICS";
        if (hostHint.Contains("proton", StringComparison.OrdinalIgnoreCase)) return "Proton Calendar";
        return string.IsNullOrWhiteSpace(hostHint) ? "ICS Calendar" : hostHint;
    }

    private static string SanitizeErrorMessage(Exception ex, string hostHint)
    {
        if (ex is TaskCanceledException)
        {
            return $"Timed out connecting to {hostHint}.";
        }

        if (ex is HttpRequestException hre)
        {
            return hre.StatusCode.HasValue
                ? $"HTTP {(int)hre.StatusCode.Value} from {hostHint}."
                : $"Network error reaching {hostHint}.";
        }

        // Never leak secret URL path or query parameters in surfaced messages
        var msg = ex.Message;
        if (msg.Contains("https://", StringComparison.OrdinalIgnoreCase) || msg.Contains("webcal://", StringComparison.OrdinalIgnoreCase))
        {
            return $"Failed to load calendar from {hostHint}.";
        }

        return msg.Length > 160 ? msg[..160] : msg;
    }

    private static string HashUrl(string input)
    {
        var bytes = SHA256.HashData(Encoding.UTF8.GetBytes(input));
        return Convert.ToHexString(bytes)[..16];
    }

    public void Dispose()
    {
        if (_ownsHttpClient)
        {
            _httpClient.Dispose();
        }
    }
}
