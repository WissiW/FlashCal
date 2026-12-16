// Same stack as FlashCal v1.3 (WinForms + WebView2, same wwwroot, same state message), in an
// off-screen window that never takes focus. Measures process start -> first rendered timeline,
// then stays alive a few seconds so the caller can read the process tree memory.
using System.Diagnostics;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

static class Program
{
    [STAThread]
    static void Main(string[] args)
    {
        var start = Process.GetCurrentProcess().StartTime;
        string html = args[0], stateJson = File.ReadAllText(args[1]), outPath = args[2], udf = args[3];
        int stayMs = args.Length > 4 ? int.Parse(args[4]) : 6000;
        ApplicationConfiguration.Initialize();
        var form = new QuietForm { StartPosition = FormStartPosition.Manual, Location = new Point(-12000, 0), Size = new Size(460, 760), ShowInTaskbar = false, FormBorderStyle = FormBorderStyle.None };
        var wv = new WebView2 { Dock = DockStyle.Fill };
        form.Controls.Add(wv);
        form.Shown += async (_, _) =>
        {
            var tShown = (DateTime.Now - start).TotalMilliseconds;
            var env = await CoreWebView2Environment.CreateAsync(null, udf);
            await wv.EnsureCoreWebView2Async(env);
            var tCore = (DateTime.Now - start).TotalMilliseconds;
            wv.CoreWebView2.NavigationCompleted += async (_, _) =>
            {
                wv.CoreWebView2.PostWebMessageAsJson(stateJson);
                for (int i = 0; i < 300; i++)
                {
                    var n = await wv.ExecuteScriptAsync("document.querySelectorAll('.event-card').length");
                    if (n != "0") break;
                    await Task.Delay(5);
                }
                // one animation frame after the DOM is built = pixels ready
                await wv.ExecuteScriptAsync("new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)))");
                var tFirst = (DateTime.Now - start).TotalMilliseconds;
                File.WriteAllText(outPath, $"{{\"pid\":{Environment.ProcessId},\"msToFormShown\":{tShown:F0},\"msToWebView2Ready\":{tCore:F0},\"msToFirstRenderedTimeline\":{tFirst:F0}}}");
                await Task.Delay(stayMs);
                form.Close();
            };
            wv.CoreWebView2.Navigate(new Uri(html).AbsoluteUri);
        };
        Application.Run(form);
    }
}

sealed class QuietForm : Form
{
    protected override bool ShowWithoutActivation => true;
    protected override CreateParams CreateParams { get { var cp = base.CreateParams; cp.ExStyle |= 0x08000000 /* WS_EX_NOACTIVATE */ | 0x80 /* WS_EX_TOOLWINDOW */; return cp; } }
}
