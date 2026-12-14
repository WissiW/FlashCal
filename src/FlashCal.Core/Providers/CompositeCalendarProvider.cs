using FlashCal.Core.Models;

namespace FlashCal.Core.Providers;

public sealed class CompositeCalendarProvider : ICalendarProvider, IDisposable
{
    private readonly ICalendarProvider? _workIqProvider;
    private readonly IcsCalendarProvider _icsProvider;
    private volatile bool _workIqAvailable;
    private volatile bool _icsAvailable;
    private IReadOnlyList<string> _lastWarnings = [];

    public string ProviderId => "composite";

    public string DisplayName => (_workIqAvailable, _icsAvailable) switch
    {
        (true, true) => "Work IQ + ICS",
        (true, false) => _workIqProvider?.DisplayName ?? "Work IQ CLI",
        (false, true) => "ICS",
        _ => "No source"
    };

    public bool SupportsWrite => _workIqAvailable && (_workIqProvider?.SupportsWrite ?? false);

    public IReadOnlyList<string> LastWarnings => _lastWarnings;

    public IcsCalendarProvider IcsProvider => _icsProvider;

    public CompositeCalendarProvider(
        ICalendarProvider? workIqProvider,
        IcsCalendarProvider icsProvider)
    {
        _workIqProvider = workIqProvider;
        _icsProvider = icsProvider ?? throw new ArgumentNullException(nameof(icsProvider));
    }

    public async Task<bool> IsAvailableAsync(CancellationToken ct = default)
    {
        _workIqAvailable = _workIqProvider is not null && await _workIqProvider.IsAvailableAsync(ct).ConfigureAwait(false);
        _icsAvailable = await _icsProvider.IsAvailableAsync(ct).ConfigureAwait(false);
        return _workIqAvailable || _icsAvailable;
    }

    public async Task<(IReadOnlyList<CalendarSourceInfo> Calendars, IReadOnlyList<CalendarCategory> Categories)> GetMetadataAsync(
        CancellationToken ct = default)
    {
        await IsAvailableAsync(ct).ConfigureAwait(false);

        var warnings = new List<string>();
        var calendars = new List<CalendarSourceInfo>();
        IReadOnlyList<CalendarCategory> categories = [];

        var icsTask = _icsAvailable
            ? _icsProvider.GetCalendarsAsync(ct)
            : Task.FromResult<IReadOnlyList<CalendarSourceInfo>>([]);

        if (_workIqAvailable && _workIqProvider is not null)
        {
            try
            {
                var (workCals, workCats) = await _workIqProvider.GetMetadataAsync(ct).ConfigureAwait(false);
                calendars.AddRange(workCals);
                categories = workCats;
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex)
            {
                var icsFallback = await icsTask.ConfigureAwait(false);
                if (icsFallback.Count == 0)
                {
                    throw;
                }

                warnings.Add($"Work IQ: {ex.Message}");
                calendars.AddRange(icsFallback);
                _lastWarnings = warnings;
                return (calendars, categories);
            }
        }

        calendars.AddRange(await icsTask.ConfigureAwait(false));
        _lastWarnings = warnings;
        return (calendars, categories);
    }

    public async Task<IReadOnlyList<CalendarSourceInfo>> GetCalendarsAsync(CancellationToken ct = default)
    {
        await IsAvailableAsync(ct).ConfigureAwait(false);

        var warnings = new List<string>();
        var result = new List<CalendarSourceInfo>();

        var icsCals = _icsAvailable
            ? await _icsProvider.GetCalendarsAsync(ct).ConfigureAwait(false)
            : [];

        if (_workIqAvailable && _workIqProvider is not null)
        {
            try
            {
                var workCals = await _workIqProvider.GetCalendarsAsync(ct).ConfigureAwait(false);
                result.AddRange(workCals);
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex)
            {
                if (icsCals.Count == 0)
                {
                    throw;
                }

                warnings.Add($"Work IQ: {ex.Message}");
            }
        }

        result.AddRange(icsCals);
        _lastWarnings = warnings;
        return result;
    }

    public async Task<IReadOnlyList<CalendarCategory>> GetCategoriesAsync(CancellationToken ct = default)
    {
        if (!_workIqAvailable || _workIqProvider is null)
        {
            return [];
        }

        try
        {
            return await _workIqProvider.GetCategoriesAsync(ct).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (ct.IsCancellationRequested)
        {
            throw;
        }
        catch
        {
            return [];
        }
    }

    public async Task<IReadOnlyList<CalendarEvent>> GetEventsAsync(
        DateTimeOffset startUtc,
        DateTimeOffset endUtc,
        IReadOnlyCollection<string>? calendarIds = null,
        IReadOnlyDictionary<string, string>? categoryPresetMap = null,
        CancellationToken ct = default)
    {
        await IsAvailableAsync(ct).ConfigureAwait(false);

        var warnings = new List<string>();
        var all = new List<CalendarEvent>();

        List<string>? workIqCalIds = null;
        List<string>? icsCalIds = null;

        if (calendarIds is { Count: > 0 })
        {
            workIqCalIds = calendarIds.Where(id => !IcsCalendarProvider.IsIcsCalendarId(id)).ToList();
            icsCalIds = calendarIds.Where(IcsCalendarProvider.IsIcsCalendarId).ToList();
        }

        var runWorkIq = _workIqAvailable
            && _workIqProvider is not null
            && (workIqCalIds is null || workIqCalIds.Count > 0);

        var runIcs = _icsAvailable
            && (icsCalIds is null || icsCalIds.Count > 0);

        Task<IReadOnlyList<CalendarEvent>>? workIqTask = null;
        Exception? workIqFailure = null;
        if (runWorkIq)
        {
            try
            {
                workIqTask = _workIqProvider!.GetEventsAsync(startUtc, endUtc, workIqCalIds, categoryPresetMap, ct);
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex)
            {
                workIqFailure = ex;
                warnings.Add($"Work IQ: {ex.Message}");
            }
        }

        Task<IReadOnlyList<CalendarEvent>>? icsTask = runIcs
            ? _icsProvider.GetEventsAsync(startUtc, endUtc, icsCalIds, categoryPresetMap, ct)
            : null;

        if (workIqTask is not null)
        {
            try
            {
                all.AddRange(await workIqTask.ConfigureAwait(false));
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex)
            {
                workIqFailure = ex;
                warnings.Add($"Work IQ: {ex.Message}");
            }
        }

        if (icsTask is not null)
        {
            all.AddRange(await icsTask.ConfigureAwait(false));
            foreach (var kv in _icsProvider.FeedErrors)
            {
                warnings.Add(kv.Value);
            }
        }

        _lastWarnings = warnings;

        if (workIqFailure is not null && !runIcs)
        {
            throw workIqFailure;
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
        CancellationToken ct = default)
    {
        if (IcsCalendarProvider.IsIcsCalendarId(eventId))
        {
            throw new NotSupportedException("ICS events are read-only.");
        }

        if (!_workIqAvailable || _workIqProvider is null)
        {
            throw new InvalidOperationException("Work IQ CLI is required to respond to invitations.");
        }

        return _workIqProvider.RespondToEventAsync(eventId, action, sendResponse, ct);
    }

    public Task<CalendarEvent?> CreateEventAsync(CreateEventRequest request, CancellationToken ct = default)
    {
        if (IcsCalendarProvider.IsIcsCalendarId(request.CalendarId))
        {
            throw new NotSupportedException("Cannot create events in a read-only ICS feed.");
        }

        if (!_workIqAvailable || _workIqProvider is null)
        {
            throw new InvalidOperationException("Work IQ CLI is required to create events.");
        }

        return _workIqProvider.CreateEventAsync(request, ct);
    }

    public void Dispose()
    {
        (_workIqProvider as IDisposable)?.Dispose();
        _icsProvider.Dispose();
    }
}
