using FlashCal.Core.Models;
using FlashCal.Core.Providers;

namespace FlashCal.Core.Tests;

public sealed class WorkIqCliProviderTests
{
    private sealed class FakeRunner : IProcessRunner
    {
        private readonly Queue<ProcessRunResult> _responses = new();
        public List<IReadOnlyList<string>> RecordedCalls { get; } = [];

        public void Enqueue(int exitCode, string stdout, string stderr = "") =>
            _responses.Enqueue(new ProcessRunResult(exitCode, stdout, stderr));

        public Task<ProcessRunResult> RunAsync(
            string fileName,
            IReadOnlyList<string> arguments,
            TimeSpan timeout,
            CancellationToken ct = default)
        {
            RecordedCalls.Add(arguments.ToList());
            return Task.FromResult(_responses.Dequeue());
        }
    }

    [Fact]
    public async Task RetriesAfterEulaBannerAndParsesCategoriesAndEvents()
    {
        var runner = new FakeRunner();
        runner.Enqueue(1, "Please run workiq accept-eula to accept the End User License Agreement.");
        runner.Enqueue(0, "EULA accepted.");
        runner.Enqueue(0, """
        {
          "value": [
            { "displayName": "Customer", "color": "preset0" },
            { "displayName": "Focus", "color": "preset4" }
          ]
        }
        """);

        var provider = new WorkIqCliProvider(
            runner,
            executableResolver: () => "fake-workiq.exe",
            delayAsync: (_, _) => Task.CompletedTask);

        var categories = await provider.GetCategoriesAsync();

        Assert.Equal(2, categories.Count);
        Assert.Equal("preset0", categories[0].ColorPreset);
        Assert.Equal("accept-eula", runner.RecordedCalls[1][0]);

        // Test pagination + category color mapping + Teams join extraction
        runner.Enqueue(0, """
        {
          "value": [
            {
              "id": "evt-1",
              "subject": "Quarterly Review",
              "start": { "dateTime": "2026-12-11T10:00:00.0000000", "timeZone": "UTC" },
              "end": { "dateTime": "2026-12-11T11:00:00.0000000", "timeZone": "UTC" },
              "isAllDay": false,
              "isCancelled": false,
              "showAs": "tentative",
              "responseStatus": { "response": "tentativelyAccepted" },
              "categories": ["Customer"],
              "location": { "displayName": "Microsoft Teams Meeting" },
              "organizer": { "emailAddress": { "name": "Samira Patel", "address": "samira@contoso.example" } },
              "attendees": [
                { "type": "required", "status": { "response": "accepted" }, "emailAddress": { "name": "Jordan Lee", "address": "jordan@contoso.example" } }
              ],
              "isOnlineMeeting": true,
              "onlineMeeting": { "joinUrl": "https://teams.microsoft.com/l/meetup-join/19%3ameeting_demo/0?context=%7b%7d" },
              "webLink": "https://outlook.office365.com/owa/?itemid=evt1",
              "type": "occurrence",
              "seriesMasterId": "master-1"
            }
          ],
          "@odata.nextLink": "https://graph.microsoft.com/v1.0/me/calendarView?$skip=1"
        }
        """);
        runner.Enqueue(0, """{ "value": [] }""");

        var map = categories.ToDictionary(c => c.Name, c => c.ColorPreset, StringComparer.OrdinalIgnoreCase);
        var events = await provider.GetEventsAsync(
            DateTimeOffset.Parse("2026-12-11T00:00:00Z"),
            DateTimeOffset.Parse("2026-12-12T00:00:00Z"),
            categoryPresetMap: map);

        var ev = Assert.Single(events);
        Assert.Equal("preset0", ev.ColorPreset);
        Assert.Equal("tentative", ev.ShowAs);
        Assert.Equal("tentativelyAccepted", ev.ResponseStatus);
        Assert.True(ev.IsRecurring);
        Assert.StartsWith("msteams:/l/meetup-join/", ev.TeamsDeepLink);
        Assert.Single(ev.Attendees);
    }

    [Fact]
    public async Task RetriesOn429AndSendsRsvpAndCreatePayloads()
    {
        var runner = new FakeRunner();
        runner.Enqueue(1, """{"error":{"code":"TooManyRequests","message":"statusCode 429"}}""");
        runner.Enqueue(0, "");

        var provider = new WorkIqCliProvider(
            runner,
            executableResolver: () => "fake-workiq.exe",
            delayAsync: (_, _) => Task.CompletedTask);

        await provider.RespondToEventAsync("evt-9", RsvpAction.Accept, sendResponse: true);

        Assert.Equal(2, runner.RecordedCalls.Count);
        Assert.Equal("do-action", runner.RecordedCalls[1][0]);
        Assert.Contains("/me/events/evt-9/accept", runner.RecordedCalls[1][2]);

        runner.Enqueue(0, """
        {
          "id": "evt-new",
          "subject": "Quick Prep",
          "start": { "dateTime": "2026-12-11T15:00:00", "timeZone": "UTC" },
          "end": { "dateTime": "2026-12-11T15:30:00", "timeZone": "UTC" },
          "isAllDay": false,
          "isCancelled": false,
          "isOnlineMeeting": true,
          "onlineMeeting": { "joinUrl": "https://teams.microsoft.com/l/meetup-join/19%3ameeting_new/0" }
        }
        """);

        var created = await provider.CreateEventAsync(new CreateEventRequest(
            "Quick Prep",
            DateTimeOffset.Parse("2026-12-11T15:00:00Z"),
            DateTimeOffset.Parse("2026-12-11T15:30:00Z"),
            IsAllDay: false,
            IsOnlineMeeting: true,
            AttendeeEmails: ["teammate@contoso.example"]));

        Assert.NotNull(created);
        Assert.Equal("evt-new", created.Id);
        Assert.Equal("create", runner.RecordedCalls[2][0]);
        Assert.Contains("\"teamsForBusiness\"", runner.RecordedCalls[2][4]);
    }

    [Fact]
    public void NormalizesODataCalendarParenNextLinkToSlashSyntax()
    {
        var raw = "https://graph.microsoft.com/v1.0/me/calendars('AAMk123=')/calendarView?$top=25&$skip=25";
        var normalized = WorkIqCliProvider.NormalizeNextLink(raw);
        Assert.Equal("/me/calendars/AAMk123=/calendarView?$top=25&$skip=25", normalized);

        // External non-Graph hosts are rejected
        Assert.Null(WorkIqCliProvider.NormalizeNextLink("https://evil.example.com/v1.0/me/events"));
    }

    [Fact]
    public async Task CapsStoredAttendeesWhilePreservingTotalAttendeeCount()
    {
        var attJson = string.Join(",", Enumerable.Range(1, 60).Select(i =>
            $"{{\"emailAddress\":{{\"name\":\"User {i}\",\"address\":\"u{i}@contoso.example\"}},\"status\":{{\"response\":\"accepted\"}},\"type\":\"required\"}}"));

        var runner = new FakeRunner();
        runner.Enqueue(0, $$"""
        {
          "value": [
            {
              "id": "evt-big",
              "subject": "Org Office Hours",
              "start": { "dateTime": "2026-12-14T10:00:00", "timeZone": "UTC" },
              "end": { "dateTime": "2026-12-14T11:00:00", "timeZone": "UTC" },
              "isAllDay": false,
              "isCancelled": false,
              "attendees": [{{attJson}}]
            }
          ]
        }
        """);

        var provider = new WorkIqCliProvider(runner, () => "workiq.exe", (_, _) => Task.CompletedTask);
        var events = await provider.GetEventsAsync(
            DateTimeOffset.Parse("2026-12-14T00:00:00Z"),
            DateTimeOffset.Parse("2026-12-15T00:00:00Z"));

        var ev = Assert.Single(events);
        Assert.Equal(25, ev.Attendees.Count);
        Assert.Equal(60, ev.TotalAttendeeCount);
    }
}
