using System.Collections.Concurrent;
using System.Text.Json;
using FlashCal.Core.Models;
using FlashCal.Core.Providers;

namespace FlashCal.Core.Tests;

public sealed class WorkIqMcpProviderTests
{
    [Fact]
    public async Task GetMetadataAsyncBatchesCalendarsAndCategoriesInSingleMcpFetch()
    {
        var mcp = new FakeMcpClient(urls =>
        {
            Assert.Equal(2, urls.Count);
            Assert.Contains(urls, u => u.StartsWith("/me/calendars", StringComparison.Ordinal));
            Assert.Contains(urls, u => u.StartsWith("/me/outlook/masterCategories", StringComparison.Ordinal));

            var calsJson = JsonDocument.Parse("""
                { "value": [ { "id": "cal-1", "name": "Calendar", "isDefaultCalendar": true, "canEdit": true } ] }
                """).RootElement.Clone();
            var catsJson = JsonDocument.Parse("""
                { "value": [ { "displayName": "Customer", "color": "preset7" } ] }
                """).RootElement.Clone();

            return Task.FromResult<IReadOnlyList<WorkIqFetchItem>>([
                new WorkIqFetchItem(200, calsJson, null),
                new WorkIqFetchItem(200, catsJson, null)
            ]);
        });

        using var provider = new WorkIqCliProvider(mcpClient: mcp, executableResolver: () => "workiq.exe");
        var (cals, cats) = await provider.GetMetadataAsync();

        Assert.Equal(1, mcp.FetchCallCount);
        Assert.Single(cals);
        Assert.Single(cats);
        Assert.Equal("Customer", cats[0].Name);
        Assert.Equal("preset7", cats[0].ColorPreset);
    }

    [Fact]
    public async Task GetEventsAsyncSlices42DaysPipelinedUnderConcurrencyCapAndDeduplicates()
    {
        int active = 0;
        int maxActive = 0;
        var seenUrls = new ConcurrentBag<string>();

        var mcp = new FakeMcpClient(async urls =>
        {
            var cur = Interlocked.Increment(ref active);
            UpdateMax(ref maxActive, cur);
            try
            {
                await Task.Delay(25);
                var url = Assert.Single(urls);
                seenUrls.Add(url);

                // First slice simulates a 2nd page via @odata.nextLink + an event spanning slice boundaries
                if (url.Contains("2026-12-07") && !url.Contains("$skip=25"))
                {
                    var p1 = JsonDocument.Parse("""
                        {
                          "value": [
                            { "id": "ev-shared", "subject": "Multi-day", "start": { "dateTime": "2026-12-13T23:00:00", "timeZone": "UTC" }, "end": { "dateTime": "2026-12-14T02:00:00", "timeZone": "UTC" } },
                            { "id": "ev-p1", "subject": "Week1 P1", "start": { "dateTime": "2026-12-08T09:00:00", "timeZone": "UTC" }, "end": { "dateTime": "2026-12-08T10:00:00", "timeZone": "UTC" } }
                          ],
                          "@odata.nextLink": "https://graph.microsoft.com/v1.0/me/calendars('cal-1')/calendarView?startDateTime=2026-12-07T00:00:00Z&$skip=25"
                        }
                        """).RootElement.Clone();
                    return [new WorkIqFetchItem(200, p1, null)];
                }

                if (url.Contains("$skip=25"))
                {
                    var p2 = JsonDocument.Parse("""
                        {
                          "value": [
                            { "id": "ev-p2", "subject": "Week1 P2", "start": { "dateTime": "2026-12-09T11:00:00", "timeZone": "UTC" }, "end": { "dateTime": "2026-12-09T12:00:00", "timeZone": "UTC" } }
                          ]
                        }
                        """).RootElement.Clone();
                    return [new WorkIqFetchItem(200, p2, null)];
                }

                // Second slice repeats ev-shared to verify cross-slice deduplication
                if (url.Contains("2026-12-14"))
                {
                    var s2 = JsonDocument.Parse("""
                        {
                          "value": [
                            { "id": "ev-shared", "subject": "Multi-day", "start": { "dateTime": "2026-12-13T23:00:00", "timeZone": "UTC" }, "end": { "dateTime": "2026-12-14T02:00:00", "timeZone": "UTC" } },
                            { "id": "ev-w2", "subject": "Week2", "start": { "dateTime": "2026-12-15T14:00:00", "timeZone": "UTC" }, "end": { "dateTime": "2026-12-15T15:00:00", "timeZone": "UTC" } }
                          ]
                        }
                        """).RootElement.Clone();
                    return [new WorkIqFetchItem(200, s2, null)];
                }

                var empty = JsonDocument.Parse("""{ "value": [] }""").RootElement.Clone();
                return [new WorkIqFetchItem(200, empty, null)];
            }
            finally
            {
                Interlocked.Decrement(ref active);
            }
        });

        using var provider = new WorkIqCliProvider(
            mcpClient: mcp,
            executableResolver: () => "workiq.exe",
            delayAsync: (_, _) => Task.CompletedTask);

        var start = DateTimeOffset.Parse("2026-12-07T00:00:00Z");
        var end = DateTimeOffset.Parse("2027-01-18T00:00:00Z"); // 42 days -> 6 x 7d slices + 1 nextLink = 7 RPC calls
        var events = await provider.GetEventsAsync(start, end, ["cal-1"]);

        Assert.Equal(7, seenUrls.Count);
        Assert.InRange(maxActive, 2, 3); // Pipelined concurrently, never exceeding MailboxConcurrency headroom (3)
        Assert.Equal(4, events.Count);   // ev-shared deduplicated cleanly
        Assert.Equal(["ev-p1", "ev-p2", "ev-shared", "ev-w2"], events.Select(e => e.Id).ToArray());
    }

    [Fact]
    public async Task RetriesOnlyThrottled429PageUsingRetryAfterAndSupportsMcpWrites()
    {
        int pageAttempts = 0;
        var recordedDelays = new List<int>();
        string? actionUrlSeen = null;
        string? createParentSeen = null;

        var mcp = new FakeMcpClient(
            onFetch: urls =>
            {
                if (Interlocked.Increment(ref pageAttempts) == 1)
                {
                    return Task.FromResult<IReadOnlyList<WorkIqFetchItem>>([
                        new WorkIqFetchItem(429, null, "ApplicationThrottled", RetryAfterSeconds: 2)
                    ]);
                }

                var ok = JsonDocument.Parse("""
                    { "value": [ { "id": "ev-ok", "subject": "Recovered", "start": { "dateTime": "2026-12-14T10:00:00", "timeZone": "UTC" }, "end": { "dateTime": "2026-12-14T11:00:00", "timeZone": "UTC" } } ] }
                    """).RootElement.Clone();
                return Task.FromResult<IReadOnlyList<WorkIqFetchItem>>([new WorkIqFetchItem(200, ok, null)]);
            },
            onAction: (url, _) =>
            {
                actionUrlSeen = url;
                return Task.FromResult<JsonElement?>(null);
            },
            onCreate: (parent, _) =>
            {
                createParentSeen = parent;
                var created = JsonDocument.Parse("""
                    { "id": "ev-new", "subject": "Created Fast", "start": { "dateTime": "2026-12-14T15:00:00", "timeZone": "UTC" }, "end": { "dateTime": "2026-12-14T15:30:00", "timeZone": "UTC" } }
                    """).RootElement.Clone();
                return Task.FromResult<JsonElement?>(created);
            });

        using var provider = new WorkIqCliProvider(
            mcpClient: mcp,
            executableResolver: () => "workiq.exe",
            delayAsync: (ms, _) => { recordedDelays.Add(ms); return Task.CompletedTask; });

        var events = await provider.GetEventsAsync(
            DateTimeOffset.Parse("2026-12-14T00:00:00Z"),
            DateTimeOffset.Parse("2026-12-16T00:00:00Z"),
            ["cal-1"]);

        Assert.Single(events);
        Assert.Equal("ev-ok", events[0].Id);
        Assert.Equal([2000], recordedDelays);

        await provider.RespondToEventAsync("ev-ok", RsvpAction.Accept);
        Assert.Equal("/me/events/ev-ok/accept", actionUrlSeen);

        var createdEv = await provider.CreateEventAsync(new CreateEventRequest(
            "Created Fast",
            DateTimeOffset.Parse("2026-12-14T15:00:00Z"),
            DateTimeOffset.Parse("2026-12-14T15:30:00Z"),
            IsAllDay: false,
            IsOnlineMeeting: true));
        Assert.Equal("/me/events", createParentSeen);
        Assert.NotNull(createdEv);
        Assert.Equal("ev-new", createdEv!.Id);
    }

    private static void UpdateMax(ref int target, int candidate)
    {
        int current;
        while (candidate > (current = Volatile.Read(ref target)))
        {
            if (Interlocked.CompareExchange(ref target, candidate, current) == current) break;
        }
    }

    private sealed class FakeMcpClient(
        Func<IReadOnlyList<string>, Task<IReadOnlyList<WorkIqFetchItem>>> onFetch,
        Func<string, object, Task<JsonElement?>>? onAction = null,
        Func<string, object, Task<JsonElement?>>? onCreate = null) : IWorkIqMcpClient
    {
        private int _fetchCalls;
        public int FetchCallCount => _fetchCalls;

        public Task<IReadOnlyList<WorkIqFetchItem>> FetchAsync(IReadOnlyList<string> entityUrls, CancellationToken ct = default)
        {
            Interlocked.Increment(ref _fetchCalls);
            return onFetch(entityUrls);
        }

        public Task<JsonElement?> DoActionAsync(string actionUrl, object jsonBody, CancellationToken ct = default) =>
            onAction is not null ? onAction(actionUrl, jsonBody) : Task.FromResult<JsonElement?>(null);

        public Task<JsonElement?> CreateEntityAsync(string parentUrl, object jsonBody, CancellationToken ct = default) =>
            onCreate is not null ? onCreate(parentUrl, jsonBody) : Task.FromResult<JsonElement?>(null);

        public void Dispose() { }
    }
}
