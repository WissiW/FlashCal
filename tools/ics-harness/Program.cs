// Parity harness: runs FlashCal v1.3's own ICS code (FlashCal.Core.dll, read-only from dist)
// on the test feeds and writes what it produces, for comparison with the Rust port.
using System.Text.Json;
using FlashCal.Core.Providers;
using FlashCal.Core.Services;

var dir = args[0];
var outPath = args[1];
var start = DateTimeOffset.Parse(args[2]);
var end = DateTimeOffset.Parse(args[3]);
var opts = new JsonSerializerOptions { PropertyNamingPolicy = JsonNamingPolicy.CamelCase, WriteIndented = true };
var feeds = new Dictionary<string, object?>();
foreach (var f in Directory.GetFiles(dir).OrderBy(x => x, StringComparer.Ordinal))
{
    var name = Path.GetFileName(f);
    var sw = System.Diagnostics.Stopwatch.StartNew();
    try
    {
        var text = File.ReadAllText(f);
        var cal = IcsCalendarProvider.ParseCalendar(text);
        var evs = IcsCalendarProvider.ExpandCalendarEvents(cal, "ics:test", "preset4", start, end);
        feeds[name] = new { name = IcsCalendarProvider.ExtractCalendarName(cal), ms = sw.ElapsedMilliseconds, events = evs.OrderBy(e => e.StartUtc).ThenBy(e => e.EndUtc).ThenBy(e => e.Id, StringComparer.Ordinal).ToList() };
    }
    catch (Exception ex) { feeds[name] = new { error = ex.GetType().Name, ms = sw.ElapsedMilliseconds }; }
}
var urls = File.ReadAllLines(Path.Combine(dir, "..", "urls.txt"));
var norm = urls.Select(u => new { input = u, feed = IcsCalendarProvider.NormalizeFeedUrl(u), meeting = MeetingLinkResolver.ExtractFirstMeetingUrl(u), web = MeetingLinkResolver.SanitizeHttpsUrl(u), teams = MeetingLinkResolver.ToTeamsDeepLink(MeetingLinkResolver.ExtractFirstMeetingUrl(u)) }).ToList();
File.WriteAllText(outPath, JsonSerializer.Serialize(new { feeds, urls = norm }, opts));
Console.WriteLine($"ok {feeds.Count} feeds, {norm.Count} urls");
