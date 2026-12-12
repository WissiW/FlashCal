using System.Net;
using System.Text;
using FlashCal.Core.Services;

namespace FlashCal.Core.Tests;

public sealed class UpdateCheckerTests
{
    [Fact]
    public void ComparesSemVerAndValidatesReleaseUrls()
    {
        Assert.True(UpdateChecker.IsNewerVersion("1.1.0", "v1.2.0"));
        Assert.True(UpdateChecker.IsNewerVersion("1.2.0", "2.0.0"));
        Assert.False(UpdateChecker.IsNewerVersion("1.2.0", "v1.2.0"));
        Assert.False(UpdateChecker.IsNewerVersion("1.2.0", "v1.1.9"));

        Assert.NotNull(UpdateChecker.SanitizeReleaseUrl("https://github.com/WissiW/FlashCal/releases/tag/v1.3.0"));
        Assert.Null(UpdateChecker.SanitizeReleaseUrl("https://evil.example.com/releases/tag/v1.3.0"));
        Assert.Null(UpdateChecker.SanitizeReleaseUrl("http://github.com/WissiW/FlashCal/releases/tag/v1.3.0"));
    }

    [Fact]
    public async Task DetectsAvailableUpdateFromGitHubReleaseJson()
    {
        const string json = """
        {
          "tag_name": "v1.3.0",
          "html_url": "https://github.com/WissiW/FlashCal/releases/tag/v1.3.0"
        }
        """;

        using var http = new HttpClient(new StubHandler(HttpStatusCode.OK, json));
        var res = await UpdateChecker.CheckLatestAsync("1.2.0", http, "https://api.github.com/repos/WissiW/FlashCal/releases/latest");

        Assert.True(res.Ok);
        Assert.True(res.UpdateAvailable);
        Assert.Equal("1.2.0", res.CurrentVersion);
        Assert.Equal("1.3.0", res.LatestVersion);
        Assert.Equal("https://github.com/WissiW/FlashCal/releases/tag/v1.3.0", res.ReleaseUrl);
    }

    [Fact]
    public async Task ReportsUpToDateWhenLatestMatchesCurrent()
    {
        const string json = """
        {
          "tag_name": "v1.2.0",
          "html_url": "https://github.com/WissiW/FlashCal/releases/tag/v1.2.0"
        }
        """;

        using var http = new HttpClient(new StubHandler(HttpStatusCode.OK, json));
        var res = await UpdateChecker.CheckLatestAsync("1.2.0", http, "https://api.github.com/repos/WissiW/FlashCal/releases/latest");

        Assert.True(res.Ok);
        Assert.False(res.UpdateAvailable);
        Assert.Equal("1.2.0", res.LatestVersion);
    }

    private sealed class StubHandler(HttpStatusCode status, string body) : HttpMessageHandler
    {
        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellationToken) =>
            Task.FromResult(new HttpResponseMessage(status)
            {
                Content = new StringContent(body, Encoding.UTF8, "application/json")
            });
    }
}
