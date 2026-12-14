using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;
using System.Threading.Channels;
using FlashCal.Core.Models;
using FlashCal.Core.Services;
using FlashCal.Core.Storage;

namespace FlashCal.Core.Providers;

public sealed record ProcessRunResult(int ExitCode, string StandardOutput, string StandardError);

public interface IProcessRunner
{
    Task<ProcessRunResult> RunAsync(
        string fileName,
        IReadOnlyList<string> arguments,
        TimeSpan timeout,
        CancellationToken ct = default);
}

public sealed class SilentProcessRunner : IProcessRunner
{
    public async Task<ProcessRunResult> RunAsync(
        string fileName,
        IReadOnlyList<string> arguments,
        TimeSpan timeout,
        CancellationToken ct = default)
    {
        var psi = new ProcessStartInfo
        {
            FileName = fileName,
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            StandardOutputEncoding = Encoding.UTF8,
            StandardErrorEncoding = Encoding.UTF8
        };

        foreach (var arg in arguments)
        {
            psi.ArgumentList.Add(arg);
        }

        using var process = new Process { StartInfo = psi };
        process.Start();

        var stdoutTask = process.StandardOutput.ReadToEndAsync(ct);
        var stderrTask = process.StandardError.ReadToEndAsync(ct);

        using var timeoutCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
        timeoutCts.CancelAfter(timeout);

        try
        {
            await process.WaitForExitAsync(timeoutCts.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (!ct.IsCancellationRequested)
        {
            try
            {
                process.Kill(entireProcessTree: true);
            }
            catch
            {
                // Ignore best-effort cleanup
            }

            return new ProcessRunResult(-1, string.Empty, "Process timed out.");
        }

        var stdout = await stdoutTask.ConfigureAwait(false);
        var stderr = await stderrTask.ConfigureAwait(false);
        return new ProcessRunResult(process.ExitCode, stdout, stderr);
    }
}

public static class WorkIqLocator
{
    public static string? FindExecutable(string? configuredPath = null)
    {
        if (!string.IsNullOrWhiteSpace(configuredPath) && File.Exists(configuredPath))
        {
            return configuredPath;
        }

        var archDir = RuntimeInformation.ProcessArchitecture == Architecture.Arm64
            ? "win-arm64"
            : "win-x64";
        var altArchDir = archDir == "win-arm64" ? "win-x64" : "win-arm64";

        var appData = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
        var localAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
        var envOverride = Environment.GetEnvironmentVariable("FLASHCAL_WORKIQ_PATH");

        var candidates = new List<string>();

        if (!string.IsNullOrWhiteSpace(envOverride))
        {
            candidates.Add(envOverride);
        }

        if (!string.IsNullOrWhiteSpace(appData))
        {
            candidates.Add(Path.Combine(appData, "npm", "node_modules", "@microsoft", "workiq", "bin", archDir, "workiq.exe"));
            candidates.Add(Path.Combine(appData, "npm", "node_modules", "@microsoft", "workiq", "bin", altArchDir, "workiq.exe"));
            candidates.Add(Path.Combine(appData, "npm", "workiq.cmd"));
        }

        if (!string.IsNullOrWhiteSpace(localAppData))
        {
            candidates.Add(Path.Combine(localAppData, "FlashCal", "tools", "workiq.exe"));
        }

        foreach (var path in candidates)
        {
            if (File.Exists(path))
            {
                return path;
            }
        }

        var pathEnv = Environment.GetEnvironmentVariable("PATH") ?? string.Empty;
        foreach (var dir in pathEnv.Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries))
        {
            var trimmed = dir.Trim().Trim('"');
            if (string.IsNullOrWhiteSpace(trimmed))
            {
                continue;
            }

            foreach (var name in new[] { "workiq.exe", "workiq.cmd" })
            {
                var full = Path.Combine(trimmed, name);
                if (!File.Exists(full))
                {
                    continue;
                }

                if (name.Equals("workiq.cmd", StringComparison.OrdinalIgnoreCase))
                {
                    // Prefer native PE workiq.exe over .cmd wrapper to avoid cmd.exe metacharacter parsing
                    foreach (var ad in new[] { archDir, altArchDir })
                    {
                        var nativeExe = Path.Combine(trimmed, "node_modules", "@microsoft", "workiq", "bin", ad, "workiq.exe");
                        if (File.Exists(nativeExe))
                        {
                            return nativeExe;
                        }
                    }
                }

                return full;
            }
        }

        return null;
    }
}

public sealed partial class WorkIqCliProvider : ICalendarProvider, IDisposable
{
    private const string GraphPrefix = "https://graph.microsoft.com/v1.0";
    private const string CalendarsUrl = "/me/calendars?$select=id,name,color,hexColor,isDefaultCalendar,canEdit&$top=50";
    private const string CategoriesUrl = "/me/outlook/masterCategories";
    private const int MaxMcpConcurrency = 3; // Stay 1 slot below Exchange Online's MailboxConcurrency = 4 ceiling
    private const string EventSelectFields =
        "id,subject,start,end,isAllDay,isCancelled,showAs,responseStatus,categories,location,organizer,attendees,onlineMeeting,onlineMeetingUrl,isOnlineMeeting,webLink,type,seriesMasterId";

    private readonly IProcessRunner _runner;
    private readonly Func<string?> _executableResolver;
    private readonly Func<int, CancellationToken, Task> _delayAsync;
    private readonly TimeSpan _commandTimeout;
    private readonly IWorkIqMcpClient? _mcpClient;
    private readonly bool _ownsMcpClient;
    private readonly DiagnosticLog? _log;
    private volatile bool _mcpFallbackToCli;

    public string ProviderId => "workiq";
    public string DisplayName => _mcpClient is not null && !_mcpFallbackToCli ? "Work IQ MCP" : "Work IQ CLI";
    public bool SupportsWrite => true;

    public WorkIqCliProvider(
        IProcessRunner? runner = null,
        Func<string?>? executableResolver = null,
        Func<int, CancellationToken, Task>? delayAsync = null,
        TimeSpan? commandTimeout = null,
        IWorkIqMcpClient? mcpClient = null,
        bool usePersistentMcp = false,
        DiagnosticLog? log = null)
    {
        _runner = runner ?? new SilentProcessRunner();
        _executableResolver = executableResolver ?? (() => WorkIqLocator.FindExecutable());
        _delayAsync = delayAsync ?? ((ms, ct) => Task.Delay(ms, ct));
        _commandTimeout = commandTimeout ?? TimeSpan.FromSeconds(45);
        _log = log;

        if (mcpClient is not null)
        {
            _mcpClient = mcpClient;
            _ownsMcpClient = false;
        }
        else if (usePersistentMcp)
        {
            _mcpClient = new WorkIqMcpClient(_executableResolver, _log, _commandTimeout);
            _ownsMcpClient = true;
        }
    }

    private bool UseMcp => _mcpClient is not null && !_mcpFallbackToCli;

    public Task<bool> IsAvailableAsync(CancellationToken ct = default)
    {
        var exe = _executableResolver();
        return Task.FromResult(!string.IsNullOrWhiteSpace(exe) && File.Exists(exe));
    }

    public async Task<(IReadOnlyList<CalendarSourceInfo> Calendars, IReadOnlyList<CalendarCategory> Categories)> GetMetadataAsync(
        CancellationToken ct = default)
    {
        if (UseMcp)
        {
            try
            {
                // Single batched MCP fetch gets calendars + masterCategories in ~0.5s instead of ~7s
                var batch = await _mcpClient!.FetchAsync([CalendarsUrl, CategoriesUrl], ct).ConfigureAwait(false);
                if (batch.Count >= 2 && batch[0].StatusCode is >= 200 and < 300 && batch[0].Data is { } calPage)
                {
                    var calItems = await CollectPagedFromFirstPageMcpAsync(calPage, cap: 50, ct).ConfigureAwait(false);
                    var catItems = batch[1].StatusCode is >= 200 and < 300 && batch[1].Data is { } catPage
                        ? await CollectPagedFromFirstPageMcpAsync(catPage, cap: 100, ct).ConfigureAwait(false)
                        : [];
                    return (ParseCalendars(calItems), ParseCategories(catItems));
                }
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex) when (ShouldFallbackToCli(ex))
            {
                DisableMcpWithLog("GetMetadata", ex);
            }
        }

        var cals = await GetCalendarsAsync(ct).ConfigureAwait(false);
        var cats = await GetCategoriesAsync(ct).ConfigureAwait(false);
        return (cals, cats);
    }

    public async Task<IReadOnlyList<CalendarSourceInfo>> GetCalendarsAsync(CancellationToken ct = default)
    {
        if (UseMcp)
        {
            try
            {
                var items = await FetchPagedValuesMcpAsync(CalendarsUrl, cap: 50, ct).ConfigureAwait(false);
                return ParseCalendars(items);
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex) when (ShouldFallbackToCli(ex))
            {
                DisableMcpWithLog("GetCalendars", ex);
            }
        }

        var cliItems = await FetchPagedValuesAsync(CalendarsUrl, cap: 50, ct).ConfigureAwait(false);
        return ParseCalendars(cliItems);
    }

    public async Task<IReadOnlyList<CalendarCategory>> GetCategoriesAsync(CancellationToken ct = default)
    {
        if (UseMcp)
        {
            try
            {
                var items = await FetchPagedValuesMcpAsync(CategoriesUrl, cap: 100, ct).ConfigureAwait(false);
                return ParseCategories(items);
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex) when (ShouldFallbackToCli(ex))
            {
                DisableMcpWithLog("GetCategories", ex);
            }
        }

        var cliItems = await FetchPagedValuesAsync(CategoriesUrl, cap: 100, ct).ConfigureAwait(false);
        return ParseCategories(cliItems);
    }

    private static IReadOnlyList<CalendarSourceInfo> ParseCalendars(List<JsonElement> items)
    {
        var result = new List<CalendarSourceInfo>(items.Count);
        foreach (var el in items)
        {
            var id = GetString(el, "id");
            if (string.IsNullOrWhiteSpace(id))
            {
                continue;
            }

            result.Add(new CalendarSourceInfo(
                id,
                GetString(el, "name") ?? "Calendar",
                GetBool(el, "isDefaultCalendar"),
                GetBool(el, "canEdit"),
                GetString(el, "hexColor") is { Length: > 0 } hex ? hex : GetString(el, "color")));
        }

        return result
            .OrderByDescending(c => c.IsDefault)
            .ThenBy(c => c.Name, StringComparer.OrdinalIgnoreCase)
            .ToList();
    }

    private static IReadOnlyList<CalendarCategory> ParseCategories(List<JsonElement> items)
    {
        var result = new List<CalendarCategory>(items.Count);

        foreach (var el in items)
        {
            var name = GetString(el, "displayName");
            if (string.IsNullOrWhiteSpace(name))
            {
                continue;
            }

            var preset = GetString(el, "color") ?? "default";
            var (dark, light) = OutlookCategoryPalette.Resolve(preset);
            result.Add(new CalendarCategory(name, preset, dark, light));
        }

        return result;
    }

    public static IReadOnlyList<(DateTimeOffset StartUtc, DateTimeOffset EndUtc)> SliceWindow(
        DateTimeOffset startUtc,
        DateTimeOffset endUtc)
    {
        var totalDays = (endUtc - startUtc).TotalDays;
        if (totalDays <= 4.5)
        {
            return [(startUtc, endUtc)];
        }

        var chunkDays = totalDays > 10.5 ? 7 : 4;
        var slices = new List<(DateTimeOffset, DateTimeOffset)>();
        var cursor = startUtc;
        while (cursor < endUtc)
        {
            var next = cursor.AddDays(chunkDays);
            if (next > endUtc)
            {
                next = endUtc;
            }

            slices.Add((cursor, next));
            cursor = next;
        }

        return slices;
    }

    public async Task<IReadOnlyList<CalendarEvent>> GetEventsAsync(
        DateTimeOffset startUtc,
        DateTimeOffset endUtc,
        IReadOnlyCollection<string>? calendarIds = null,
        IReadOnlyDictionary<string, string>? categoryPresetMap = null,
        CancellationToken ct = default)
    {
        var calList = calendarIds is null || calendarIds.Count == 0
            ? ["default"]
            : calendarIds.Distinct(StringComparer.Ordinal).ToList();

        if (UseMcp)
        {
            try
            {
                return await FetchEventsPipelinedMcpAsync(startUtc, endUtc, calList, categoryPresetMap, ct)
                    .ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex) when (ShouldFallbackToCli(ex))
            {
                DisableMcpWithLog("GetEvents", ex);
            }
        }

        var startIso = startUtc.UtcDateTime.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'");
        var endIso = endUtc.UtcDateTime.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'");
        var query = $"startDateTime={Uri.EscapeDataString(startIso)}&endDateTime={Uri.EscapeDataString(endIso)}&$top=100&$select={EventSelectFields}";

        var targets = new List<(string CalendarId, string Url)>();
        foreach (var calId in calList)
        {
            var url = string.Equals(calId, "default", StringComparison.OrdinalIgnoreCase)
                ? $"/me/calendarView?{query}"
                : $"/me/calendars/{Uri.EscapeDataString(calId)}/calendarView?{query}";
            targets.Add((calId, url));
        }

        var all = new List<CalendarEvent>();
        var seen = new HashSet<string>(StringComparer.Ordinal);

        foreach (var (calId, url) in targets)
        {
            var rawItems = await FetchPagedValuesAsync(url, cap: 500, ct).ConfigureAwait(false);
            foreach (var el in rawItems)
            {
                var mapped = MapEvent(el, calId, categoryPresetMap);
                if (mapped is null)
                {
                    continue;
                }

                var dedupeKey = $"{calId}::{mapped.Id}";
                if (seen.Add(dedupeKey))
                {
                    all.Add(mapped);
                }
            }
        }

        return all
            .OrderBy(e => e.StartUtc)
            .ThenBy(e => e.EndUtc)
            .ToList();
    }

    private async Task<IReadOnlyList<CalendarEvent>> FetchEventsPipelinedMcpAsync(
        DateTimeOffset startUtc,
        DateTimeOffset endUtc,
        IReadOnlyList<string> calList,
        IReadOnlyDictionary<string, string>? categoryPresetMap,
        CancellationToken ct)
    {
        var slices = SliceWindow(startUtc, endUtc);
        var channel = Channel.CreateUnbounded<(string CalendarId, string Url, int Attempt)>();
        int pending = 0;

        foreach (var calId in calList)
        {
            foreach (var (sStart, sEnd) in slices)
            {
                var startIso = sStart.UtcDateTime.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'");
                var endIso = sEnd.UtcDateTime.ToString("yyyy-MM-dd'T'HH:mm:ss'Z'");
                var query = $"startDateTime={Uri.EscapeDataString(startIso)}&endDateTime={Uri.EscapeDataString(endIso)}&$top=100&$select={EventSelectFields}";
                var url = string.Equals(calId, "default", StringComparison.OrdinalIgnoreCase)
                    ? $"/me/calendarView?{query}"
                    : $"/me/calendars/{Uri.EscapeDataString(calId)}/calendarView?{query}";

                Interlocked.Increment(ref pending);
                channel.Writer.TryWrite((calId, url, 0));
            }
        }

        if (pending == 0)
        {
            return [];
        }

        var collectLock = new object();
        var all = new List<CalendarEvent>();
        var seen = new HashSet<string>(StringComparer.Ordinal);
        Exception? firstError = null;
        using var linkedCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
        var linkedToken = linkedCts.Token;

        var workerCount = Math.Min(MaxMcpConcurrency, pending);
        var workers = Enumerable.Range(0, workerCount).Select(_ => Task.Run(async () =>
        {
            try
            {
                await foreach (var job in channel.Reader.ReadAllAsync(linkedToken).ConfigureAwait(false))
                {
                    try
                    {
                        var batch = await _mcpClient!.FetchAsync([job.Url], linkedToken).ConfigureAwait(false);
                        if (batch.Count == 0)
                        {
                            continue;
                        }

                        var item = batch[0];
                        if (item.StatusCode == 429 && job.Attempt < 3)
                        {
                            var delayMs = item.RetryAfterSeconds.HasValue
                                ? item.RetryAfterSeconds.Value * 1000
                                : 1500 * (job.Attempt + 1);
                            _log?.Write("mcp", $"429 throttled on calendarView page; retrying in {delayMs}ms (attempt {job.Attempt + 1})");
                            await _delayAsync(delayMs, linkedToken).ConfigureAwait(false);
                            Interlocked.Increment(ref pending);
                            channel.Writer.TryWrite((job.CalendarId, job.Url, job.Attempt + 1));
                            continue;
                        }

                        if (item.StatusCode < 200 || item.StatusCode >= 300)
                        {
                            throw new InvalidOperationException(item.ErrorMessage ?? $"Work IQ fetch failed with HTTP {item.StatusCode}.");
                        }

                        if (!item.Data.HasValue)
                        {
                            continue;
                        }

                        var root = item.Data.Value;
                        if (root.TryGetProperty("value", out var valueArray) && valueArray.ValueKind == JsonValueKind.Array)
                        {
                            var pageMapped = new List<CalendarEvent>();
                            foreach (var el in valueArray.EnumerateArray())
                            {
                                var mapped = MapEvent(el, job.CalendarId, categoryPresetMap);
                                if (mapped is not null)
                                {
                                    pageMapped.Add(mapped);
                                }
                            }

                            lock (collectLock)
                            {
                                foreach (var ev in pageMapped)
                                {
                                    if (seen.Add($"{job.CalendarId}::{ev.Id}"))
                                    {
                                        all.Add(ev);
                                    }
                                }
                            }
                        }

                        if (root.TryGetProperty("@odata.nextLink", out var nextProp) && nextProp.ValueKind == JsonValueKind.String)
                        {
                            var nextUrl = NormalizeNextLink(nextProp.GetString());
                            if (!string.IsNullOrWhiteSpace(nextUrl))
                            {
                                Interlocked.Increment(ref pending);
                                channel.Writer.TryWrite((job.CalendarId, nextUrl, 0));
                            }
                        }
                    }
                    finally
                    {
                        if (Interlocked.Decrement(ref pending) == 0)
                        {
                            channel.Writer.TryComplete();
                        }
                    }
                }
            }
            catch (OperationCanceledException) when (linkedToken.IsCancellationRequested)
            {
                // Cancelled by caller or sibling failure
            }
            catch (Exception ex)
            {
                Interlocked.CompareExchange(ref firstError, ex, null);
                channel.Writer.TryComplete();
                try { linkedCts.Cancel(); } catch { }
            }
        }, CancellationToken.None)).ToArray();

        await Task.WhenAll(workers).ConfigureAwait(false);
        ct.ThrowIfCancellationRequested();

        if (firstError is not null)
        {
            throw firstError;
        }

        return all
            .OrderBy(e => e.StartUtc)
            .ThenBy(e => e.EndUtc)
            .ToList();
    }

    private async Task<List<JsonElement>> FetchPagedValuesMcpAsync(string initialRelativeUrl, int cap, CancellationToken ct)
    {
        var batch = await _mcpClient!.FetchAsync([initialRelativeUrl], ct).ConfigureAwait(false);
        if (batch.Count == 0)
        {
            return [];
        }

        var first = batch[0];
        if (first.StatusCode < 200 || first.StatusCode >= 300)
        {
            throw new InvalidOperationException(first.ErrorMessage ?? $"Work IQ fetch failed with HTTP {first.StatusCode}.");
        }

        if (!first.Data.HasValue)
        {
            return [];
        }

        return await CollectPagedFromFirstPageMcpAsync(first.Data.Value, cap, ct).ConfigureAwait(false);
    }

    private async Task<List<JsonElement>> CollectPagedFromFirstPageMcpAsync(JsonElement firstPage, int cap, CancellationToken ct)
    {
        var collected = new List<JsonElement>();
        JsonElement? current = firstPage;

        while (current.HasValue && collected.Count < cap)
        {
            var root = current.Value;
            if (root.TryGetProperty("value", out var valueArray) && valueArray.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in valueArray.EnumerateArray())
                {
                    collected.Add(item.Clone());
                    if (collected.Count >= cap)
                    {
                        break;
                    }
                }
            }

            string? nextUrl = null;
            if (collected.Count < cap
                && root.TryGetProperty("@odata.nextLink", out var nextProp)
                && nextProp.ValueKind == JsonValueKind.String)
            {
                nextUrl = NormalizeNextLink(nextProp.GetString());
            }

            if (string.IsNullOrWhiteSpace(nextUrl))
            {
                break;
            }

            var batch = await _mcpClient!.FetchAsync([nextUrl], ct).ConfigureAwait(false);
            if (batch.Count == 0 || batch[0].StatusCode < 200 || batch[0].StatusCode >= 300 || batch[0].Data is not { } nextPage)
            {
                break;
            }

            current = nextPage;
        }

        return collected;
    }

    private bool ShouldFallbackToCli(Exception ex) =>
        _ownsMcpClient && ex is IOException or TimeoutException;

    private void DisableMcpWithLog(string op, Exception ex)
    {
        _mcpFallbackToCli = true;
        _log?.Write("mcp", $"{op} falling back to CLI after {ex.GetType().Name}: {ex.Message}");
    }

    public void Dispose()
    {
        if (_ownsMcpClient)
        {
            _mcpClient?.Dispose();
        }
    }

    public async Task RespondToEventAsync(
        string eventId,
        RsvpAction action,
        bool sendResponse = true,
        CancellationToken ct = default)
    {
        if (string.IsNullOrWhiteSpace(eventId))
        {
            throw new ArgumentException("Event id is required.", nameof(eventId));
        }

        var verb = action switch
        {
            RsvpAction.Accept => "accept",
            RsvpAction.Tentative => "tentativelyAccept",
            RsvpAction.Decline => "decline",
            _ => throw new ArgumentOutOfRangeException(nameof(action))
        };

        var actionPath = $"/me/events/{Uri.EscapeDataString(eventId)}/{verb}";
        if (UseMcp)
        {
            try
            {
                _ = await _mcpClient!.DoActionAsync(actionPath, new { sendResponse }, ct).ConfigureAwait(false);
                return;
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex) when (ShouldFallbackToCli(ex))
            {
                DisableMcpWithLog("RespondToEvent", ex);
            }
        }

        var payload = JsonSerializer.Serialize(new { sendResponse });
        await InvokeWorkIqJsonAsync(
            ["do-action", "-u", actionPath, "-b", payload],
            allowEmptySuccess: true,
            ct).ConfigureAwait(false);
    }

    public async Task<CalendarEvent?> CreateEventAsync(CreateEventRequest request, CancellationToken ct = default)
    {
        if (string.IsNullOrWhiteSpace(request.Title))
        {
            throw new ArgumentException("Event title is required.", nameof(request));
        }

        if (request.EndUtc <= request.StartUtc)
        {
            throw new ArgumentException("Event end time must be after start time.", nameof(request));
        }

        var body = new Dictionary<string, object?>
        {
            ["subject"] = request.Title.Trim(),
            ["start"] = new
            {
                dateTime = request.StartUtc.UtcDateTime.ToString("yyyy-MM-dd'T'HH:mm:ss"),
                timeZone = "UTC"
            },
            ["end"] = new
            {
                dateTime = request.EndUtc.UtcDateTime.ToString("yyyy-MM-dd'T'HH:mm:ss"),
                timeZone = "UTC"
            },
            ["isAllDay"] = request.IsAllDay
        };

        if (!string.IsNullOrWhiteSpace(request.Location))
        {
            body["location"] = new { displayName = request.Location.Trim() };
        }

        if (request.IsOnlineMeeting)
        {
            body["isOnlineMeeting"] = true;
            body["onlineMeetingProvider"] = "teamsForBusiness";
        }

        if (request.AttendeeEmails is { Count: > 0 })
        {
            var attendees = request.AttendeeEmails
                .Select(a => a.Trim())
                .Where(a => a.Contains('@', StringComparison.Ordinal))
                .Select(a => new
                {
                    emailAddress = new { address = a },
                    type = "required"
                })
                .ToList();

            if (attendees.Count > 0)
            {
                body["attendees"] = attendees;
            }
        }

        var path = string.IsNullOrWhiteSpace(request.CalendarId)
            || string.Equals(request.CalendarId, "default", StringComparison.OrdinalIgnoreCase)
            ? "/me/events"
            : $"/me/calendars/{Uri.EscapeDataString(request.CalendarId)}/events";

        if (UseMcp)
        {
            try
            {
                var createdEl = await _mcpClient!.CreateEntityAsync(path, body, ct).ConfigureAwait(false);
                return createdEl.HasValue
                    ? MapEvent(createdEl.Value, request.CalendarId ?? "default", null)
                    : null;
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex) when (ShouldFallbackToCli(ex))
            {
                DisableMcpWithLog("CreateEvent", ex);
            }
        }

        var jsonPayload = JsonSerializer.Serialize(body);
        using var doc = await InvokeWorkIqJsonAsync(["create", "-u", path, "-b", jsonPayload], allowEmptySuccess: false, ct)
            .ConfigureAwait(false);

        if (doc is null)
        {
            return null;
        }

        return MapEvent(doc.RootElement, request.CalendarId ?? "default", null);
    }

    private async Task<List<JsonElement>> FetchPagedValuesAsync(string initialRelativeUrl, int cap, CancellationToken ct)
    {
        var collected = new List<JsonElement>();
        string? nextUrl = initialRelativeUrl;

        while (!string.IsNullOrWhiteSpace(nextUrl) && collected.Count < cap)
        {
            using var doc = await InvokeWorkIqJsonAsync(["fetch", "-u", nextUrl], allowEmptySuccess: false, ct)
                .ConfigureAwait(false);

            if (doc is null)
            {
                break;
            }

            if (doc.RootElement.TryGetProperty("value", out var valueArray) && valueArray.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in valueArray.EnumerateArray())
                {
                    collected.Add(item.Clone());
                    if (collected.Count >= cap)
                    {
                        break;
                    }
                }
            }

            nextUrl = null;
            if (doc.RootElement.TryGetProperty("@odata.nextLink", out var nextProp) && nextProp.ValueKind == JsonValueKind.String)
            {
                nextUrl = NormalizeNextLink(nextProp.GetString());
            }
        }

        return collected;
    }

    public static string? NormalizeNextLink(string? rawNext)
    {
        if (string.IsNullOrWhiteSpace(rawNext))
        {
            return null;
        }

        var trimmed = rawNext.Trim();
        string path;
        if (trimmed.StartsWith(GraphPrefix + "/", StringComparison.OrdinalIgnoreCase))
        {
            path = trimmed[GraphPrefix.Length..];
        }
        else if (trimmed.StartsWith('/'))
        {
            path = trimmed;
        }
        else
        {
            // Reject unexpected external nextLink hosts
            return null;
        }

        // Work IQ gateway expects slash key syntax (/me/calendars/{id}/...) rather than OData paren syntax (/me/calendars('{id}')/...)
        path = CalendarParenRegex().Replace(path, "/calendars/$1/");
        return path;
    }

    private async Task<JsonDocument?> InvokeWorkIqJsonAsync(
        IReadOnlyList<string> args,
        bool allowEmptySuccess,
        CancellationToken ct)
    {
        var exe = _executableResolver();
        if (string.IsNullOrWhiteSpace(exe))
        {
            throw new InvalidOperationException("workiq.exe was not found. Install @microsoft/workiq or set WorkIqPath in settings.");
        }

        bool acceptedEulaThisCall = false;

        for (int attempt = 0; attempt < 4; attempt++)
        {
            var run = await _runner.RunAsync(exe, args, _commandTimeout, ct).ConfigureAwait(false);
            var combined = (run.StandardOutput ?? string.Empty) + "\n" + (run.StandardError ?? string.Empty);

            if (!acceptedEulaThisCall && NeedsEulaAcceptance(combined))
            {
                acceptedEulaThisCall = true;
                await _runner.RunAsync(exe, ["accept-eula"], TimeSpan.FromSeconds(15), ct).ConfigureAwait(false);
                continue;
            }

            var parsed = TryParseFirstJsonObject(run.StandardOutput);
            if (parsed is not null)
            {
                if (!parsed.RootElement.TryGetProperty("error", out var errorProp) || errorProp.ValueKind == JsonValueKind.Null)
                {
                    return parsed;
                }

                var errorText = errorProp.ToString();
                parsed.Dispose();

                if (IsThrottled(errorText))
                {
                    await _delayAsync(2000 * (attempt + 1), ct).ConfigureAwait(false);
                    continue;
                }

                throw new InvalidOperationException($"Work IQ returned an error: {Truncate(errorText, 240)}");
            }

            if (allowEmptySuccess && run.ExitCode == 0 && !IsThrottled(combined))
            {
                return null;
            }

            if (IsThrottled(combined))
            {
                await _delayAsync(2000 * (attempt + 1), ct).ConfigureAwait(false);
                continue;
            }

            if (!acceptedEulaThisCall && attempt == 0 && run.ExitCode != 0)
            {
                acceptedEulaThisCall = true;
                await _runner.RunAsync(exe, ["accept-eula"], TimeSpan.FromSeconds(15), ct).ConfigureAwait(false);
                continue;
            }

            throw new InvalidOperationException($"Work IQ command failed (exit {run.ExitCode}): {Truncate(combined.Trim(), 240)}");
        }

        throw new InvalidOperationException("Work IQ request was throttled or failed after retries.");
    }

    private static CalendarEvent? MapEvent(
        JsonElement el,
        string calendarId,
        IReadOnlyDictionary<string, string>? categoryPresetMap)
    {
        var id = GetString(el, "id");
        if (string.IsNullOrWhiteSpace(id))
        {
            return null;
        }

        if (!TryParseGraphDateTime(el, "start", out var startUtc) || !TryParseGraphDateTime(el, "end", out var endUtc))
        {
            return null;
        }

        if (endUtc < startUtc)
        {
            endUtc = startUtc.AddMinutes(30);
        }

        var categories = new List<string>();
        if (el.TryGetProperty("categories", out var catEl) && catEl.ValueKind == JsonValueKind.Array)
        {
            foreach (var c in catEl.EnumerateArray())
            {
                if (c.ValueKind != JsonValueKind.String)
                {
                    continue;
                }

                var name = c.GetString();
                if (!string.IsNullOrWhiteSpace(name))
                {
                    categories.Add(name.Trim());
                }
            }
        }

        var colorPreset = "default";
        if (categories.Count > 0 && categoryPresetMap is not null)
        {
            foreach (var cat in categories)
            {
                if (categoryPresetMap.TryGetValue(cat, out var mappedPreset) && !string.IsNullOrWhiteSpace(mappedPreset))
                {
                    colorPreset = mappedPreset;
                    break;
                }
            }
        }

        string organizerName = string.Empty;
        string organizerEmail = string.Empty;
        if (el.TryGetProperty("organizer", out var orgEl)
            && orgEl.ValueKind == JsonValueKind.Object
            && orgEl.TryGetProperty("emailAddress", out var orgAddr)
            && orgAddr.ValueKind == JsonValueKind.Object)
        {
            organizerName = GetString(orgAddr, "name") ?? string.Empty;
            organizerEmail = GetString(orgAddr, "address") ?? string.Empty;
        }

        const int maxStoredAttendees = 25;
        var attendees = new List<CalendarAttendee>();
        int totalAttendeeCount = 0;
        if (el.TryGetProperty("attendees", out var attEl) && attEl.ValueKind == JsonValueKind.Array)
        {
            foreach (var a in attEl.EnumerateArray())
            {
                if (a.ValueKind != JsonValueKind.Object)
                {
                    continue;
                }

                string aName = string.Empty;
                string aEmail = string.Empty;
                if (a.TryGetProperty("emailAddress", out var addr) && addr.ValueKind == JsonValueKind.Object)
                {
                    aName = GetString(addr, "name") ?? string.Empty;
                    aEmail = GetString(addr, "address") ?? string.Empty;
                }

                if (string.IsNullOrWhiteSpace(aName) && string.IsNullOrWhiteSpace(aEmail))
                {
                    continue;
                }

                totalAttendeeCount++;
                if (attendees.Count >= maxStoredAttendees)
                {
                    continue;
                }

                string aResp = "none";
                if (a.TryGetProperty("status", out var st) && st.ValueKind == JsonValueKind.Object)
                {
                    aResp = GetString(st, "response") ?? "none";
                }

                var aType = GetString(a, "type") ?? "required";
                attendees.Add(new CalendarAttendee(aName, aEmail, aResp, aType));
            }
        }

        string location = string.Empty;
        if (el.TryGetProperty("location", out var locEl) && locEl.ValueKind == JsonValueKind.Object)
        {
            location = GetString(locEl, "displayName") ?? string.Empty;
        }

        string responseStatus = "none";
        if (el.TryGetProperty("responseStatus", out var respEl) && respEl.ValueKind == JsonValueKind.Object)
        {
            responseStatus = GetString(respEl, "response") ?? "none";
        }

        string? rawJoin = null;
        if (el.TryGetProperty("onlineMeeting", out var omEl) && omEl.ValueKind == JsonValueKind.Object)
        {
            rawJoin = GetString(omEl, "joinUrl");
        }

        if (string.IsNullOrWhiteSpace(rawJoin))
        {
            rawJoin = GetString(el, "onlineMeetingUrl");
        }

        var joinUrl = MeetingLinkResolver.SanitizeHttpsUrl(rawJoin);
        var teamsDeepLink = MeetingLinkResolver.ToTeamsDeepLink(joinUrl);
        var webLink = MeetingLinkResolver.SanitizeHttpsUrl(GetString(el, "webLink"));

        var eventType = GetString(el, "type") ?? string.Empty;
        var seriesMasterId = GetString(el, "seriesMasterId");
        var isRecurring = !string.IsNullOrWhiteSpace(seriesMasterId)
            || string.Equals(eventType, "occurrence", StringComparison.OrdinalIgnoreCase)
            || string.Equals(eventType, "exception", StringComparison.OrdinalIgnoreCase)
            || string.Equals(eventType, "seriesMaster", StringComparison.OrdinalIgnoreCase);

        return new CalendarEvent(
            Id: id,
            CalendarId: calendarId,
            SeriesMasterId: seriesMasterId,
            Title: GetString(el, "subject") is { Length: > 0 } subj ? subj : "(No title)",
            StartUtc: startUtc,
            EndUtc: endUtc,
            IsAllDay: GetBool(el, "isAllDay"),
            IsCancelled: GetBool(el, "isCancelled"),
            IsRecurring: isRecurring,
            ShowAs: GetString(el, "showAs") ?? "busy",
            ResponseStatus: responseStatus,
            Location: location,
            OrganizerName: organizerName,
            OrganizerEmail: organizerEmail,
            Attendees: attendees,
            Categories: categories,
            ColorPreset: colorPreset,
            JoinUrl: joinUrl,
            TeamsDeepLink: teamsDeepLink,
            IsOnlineMeeting: GetBool(el, "isOnlineMeeting") || joinUrl is not null,
            WebLink: webLink,
            TotalAttendeeCount: totalAttendeeCount);
    }

    private static bool TryParseGraphDateTime(JsonElement parent, string propertyName, out DateTimeOffset utc)
    {
        utc = default;
        if (!parent.TryGetProperty(propertyName, out var dtObj) || dtObj.ValueKind != JsonValueKind.Object)
        {
            return false;
        }

        var raw = GetString(dtObj, "dateTime");
        if (string.IsNullOrWhiteSpace(raw))
        {
            return false;
        }

        var tzName = GetString(dtObj, "timeZone") ?? "UTC";
        var normalized = raw.Length >= 19 ? raw[..19] : raw;

        if (!DateTime.TryParse(
                normalized,
                System.Globalization.CultureInfo.InvariantCulture,
                System.Globalization.DateTimeStyles.None,
                out var dt))
        {
            return false;
        }

        if (string.Equals(tzName, "UTC", StringComparison.OrdinalIgnoreCase)
            || string.Equals(tzName, "GMT", StringComparison.OrdinalIgnoreCase)
            || string.Equals(tzName, "Coordinated Universal Time", StringComparison.OrdinalIgnoreCase))
        {
            utc = new DateTimeOffset(DateTime.SpecifyKind(dt, DateTimeKind.Utc));
            return true;
        }

        try
        {
            var tz = TimeZoneInfo.FindSystemTimeZoneById(tzName);
            var offset = tz.GetUtcOffset(dt);
            utc = new DateTimeOffset(dt, offset).ToUniversalTime();
            return true;
        }
        catch
        {
            utc = new DateTimeOffset(DateTime.SpecifyKind(dt, DateTimeKind.Utc));
            return true;
        }
    }

    private static JsonDocument? TryParseFirstJsonObject(string? output)
    {
        if (string.IsNullOrWhiteSpace(output))
        {
            return null;
        }

        var idx = output.IndexOf('{');
        if (idx < 0)
        {
            return null;
        }

        try
        {
            return JsonDocument.Parse(output[idx..]);
        }
        catch
        {
            return null;
        }
    }

    private static bool NeedsEulaAcceptance(string text) =>
        text.Contains("accept-eula", StringComparison.OrdinalIgnoreCase)
        || text.Contains("End User License Agreement", StringComparison.OrdinalIgnoreCase);

    private static bool IsThrottled(string text) =>
        ThrottleRegex().IsMatch(text);

    [GeneratedRegex(@"TooManyRequests|Too Many Requests|statusCode\W+429", RegexOptions.IgnoreCase)]
    private static partial Regex ThrottleRegex();

    [GeneratedRegex(@"/calendars\('([^']+)'\)/", RegexOptions.IgnoreCase)]
    private static partial Regex CalendarParenRegex();

    private static string? GetString(JsonElement el, string name) =>
        el.TryGetProperty(name, out var prop) && prop.ValueKind == JsonValueKind.String
            ? prop.GetString()
            : null;

    private static bool GetBool(JsonElement el, string name) =>
        el.TryGetProperty(name, out var prop) && prop.ValueKind == JsonValueKind.True;

    private static string Truncate(string s, int max) =>
        s.Length <= max ? s : s[..max];
}
