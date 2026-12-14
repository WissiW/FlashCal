using System.Collections.Concurrent;
using System.Diagnostics;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;
using FlashCal.Core.Storage;

namespace FlashCal.Core.Providers;

public sealed record WorkIqFetchItem(
    int StatusCode,
    JsonElement? Data,
    string? ErrorMessage,
    int? RetryAfterSeconds = null);

public interface IWorkIqMcpClient : IDisposable
{
    Task<IReadOnlyList<WorkIqFetchItem>> FetchAsync(IReadOnlyList<string> entityUrls, CancellationToken ct = default);
    Task<JsonElement?> DoActionAsync(string actionUrl, object jsonBody, CancellationToken ct = default);
    Task<JsonElement?> CreateEntityAsync(string parentUrl, object jsonBody, CancellationToken ct = default);
}

public sealed partial class WorkIqMcpClient : IWorkIqMcpClient
{
    private const string EulaUrl = "https://github.com/microsoft/work-iq";

    private readonly Func<string?> _executableResolver;
    private readonly DiagnosticLog? _log;
    private readonly TimeSpan _rpcTimeout;
    private readonly TimeSpan _idleTimeout;
    private readonly SemaphoreSlim _initLock = new(1, 1);
    private readonly SemaphoreSlim _writeLock = new(1, 1);
    private readonly ConcurrentDictionary<long, TaskCompletionSource<JsonElement>> _pending = new();
    private readonly System.Threading.Timer _idleTimer;

    private Process? _process;
    private StreamWriter? _stdin;
    private CancellationTokenSource? _readerCts;
    private long _nextId;
    private string _sessionId = Guid.NewGuid().ToString("D");
    private long _lastActivityTicks = DateTimeOffset.UtcNow.UtcTicks;
    private volatile bool _initialized;
    private volatile bool _disposed;

    public WorkIqMcpClient(
        Func<string?> executableResolver,
        DiagnosticLog? log = null,
        TimeSpan? rpcTimeout = null,
        TimeSpan? idleTimeout = null)
    {
        _executableResolver = executableResolver ?? throw new ArgumentNullException(nameof(executableResolver));
        _log = log;
        _rpcTimeout = rpcTimeout ?? TimeSpan.FromSeconds(45);
        _idleTimeout = idleTimeout ?? TimeSpan.FromMinutes(10);
        _idleTimer = new System.Threading.Timer(_ => CheckIdleShutdown(), null, TimeSpan.FromMinutes(1), TimeSpan.FromMinutes(1));
    }

    public async Task<IReadOnlyList<WorkIqFetchItem>> FetchAsync(IReadOnlyList<string> entityUrls, CancellationToken ct = default)
    {
        if (entityUrls.Count == 0)
        {
            return [];
        }

        var args = new Dictionary<string, object?>
        {
            ["entityUrls"] = entityUrls,
            ["sessionId"] = _sessionId
        };

        var result = await CallToolWithRecoveryAsync("fetch", args, ct).ConfigureAwait(false);
        return ParseFetchResults(result, entityUrls.Count);
    }

    public async Task<JsonElement?> DoActionAsync(string actionUrl, object jsonBody, CancellationToken ct = default)
    {
        var args = new Dictionary<string, object?>
        {
            ["actionUrl"] = actionUrl,
            ["jsonBody"] = jsonBody,
            ["sessionId"] = _sessionId
        };

        var result = await CallToolWithRecoveryAsync("do_action", args, ct).ConfigureAwait(false);
        return ExtractSingleResultData(result, allowEmptySuccess: true);
    }

    public async Task<JsonElement?> CreateEntityAsync(string parentUrl, object jsonBody, CancellationToken ct = default)
    {
        var args = new Dictionary<string, object?>
        {
            ["parentUrl"] = parentUrl,
            ["jsonBody"] = jsonBody,
            ["sessionId"] = _sessionId
        };

        var result = await CallToolWithRecoveryAsync("create_entity", args, ct).ConfigureAwait(false);
        return ExtractSingleResultData(result, allowEmptySuccess: false);
    }

    private async Task<JsonElement> CallToolWithRecoveryAsync(
        string toolName,
        Dictionary<string, object?> arguments,
        CancellationToken ct)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);

        bool retriedAfterCrash = false;
        bool retriedAfterEula = false;

        while (true)
        {
            try
            {
                await EnsureConnectedAsync(ct).ConfigureAwait(false);
                arguments["sessionId"] = _sessionId;

                var result = await SendRpcAsync(
                    "tools/call",
                    new { name = toolName, arguments },
                    ct).ConfigureAwait(false);

                UpdateSessionIdIfPresent(result);

                if (IsToolError(result, out var errText))
                {
                    if (!retriedAfterEula && NeedsEula(errText))
                    {
                        retriedAfterEula = true;
                        _log?.Write("mcp", "auto-accepting Work IQ EULA");
                        _ = await SendRpcAsync(
                            "tools/call",
                            new { name = "accept_eula", arguments = new { eulaUrl = EulaUrl } },
                            ct).ConfigureAwait(false);
                        continue;
                    }

                    throw new InvalidOperationException(string.IsNullOrWhiteSpace(errText)
                        ? $"Work IQ MCP tool '{toolName}' failed."
                        : errText);
                }

                return result;
            }
            catch (OperationCanceledException) when (ct.IsCancellationRequested)
            {
                throw;
            }
            catch (Exception ex) when (!retriedAfterCrash && IsTransportFailure(ex))
            {
                retriedAfterCrash = true;
                _log?.Write("mcp", $"transport reset on '{toolName}' ({ex.GetType().Name}); restarting session");
                ResetProcess("transport error");
            }
        }
    }

    private async Task EnsureConnectedAsync(CancellationToken ct)
    {
        TouchActivity();
        if (_initialized && _process is { HasExited: false })
        {
            return;
        }

        await _initLock.WaitAsync(ct).ConfigureAwait(false);
        try
        {
            if (_initialized && _process is { HasExited: false })
            {
                return;
            }

            ResetProcessInternal();

            var exe = _executableResolver();
            if (string.IsNullOrWhiteSpace(exe) || !File.Exists(exe))
            {
                throw new InvalidOperationException("workiq.exe was not found. Install @microsoft/workiq or set WorkIqPath in settings.");
            }

            var sw = Stopwatch.StartNew();
            var psi = new ProcessStartInfo
            {
                FileName = exe,
                UseShellExecute = false,
                CreateNoWindow = true,
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                RedirectStandardError = true,
                StandardInputEncoding = new UTF8Encoding(encoderShouldEmitUTF8Identifier: false),
                StandardOutputEncoding = Encoding.UTF8,
                StandardErrorEncoding = Encoding.UTF8
            };
            psi.ArgumentList.Add("mcp");

            var proc = new Process { StartInfo = psi };
            if (!proc.Start())
            {
                throw new InvalidOperationException("Failed to start workiq.exe mcp.");
            }

            _process = proc;
            _stdin = proc.StandardInput;
            _sessionId = Guid.NewGuid().ToString("D");
            _readerCts = new CancellationTokenSource();
            var readerToken = _readerCts.Token;

            _ = Task.Run(() => ReadStdoutLoopAsync(proc, readerToken), CancellationToken.None);
            _ = Task.Run(() => DrainStderrLoopAsync(proc, readerToken), CancellationToken.None);

            // MCP handshake
            _ = await SendRpcAsync(
                "initialize",
                new
                {
                    protocolVersion = "2024-11-05",
                    capabilities = new { },
                    clientInfo = new { name = "FlashCal", version = "1.3.0" }
                },
                ct).ConfigureAwait(false);

            await SendNotificationAsync("notifications/initialized", ct).ConfigureAwait(false);

            _initialized = true;
            TouchActivity();
            _log?.Write("mcp", $"workiq mcp session ready ({sw.ElapsedMilliseconds}ms)");
        }
        catch
        {
            ResetProcessInternal();
            throw;
        }
        finally
        {
            _initLock.Release();
        }
    }

    private async Task<JsonElement> SendRpcAsync(string method, object parameters, CancellationToken ct)
    {
        var id = Interlocked.Increment(ref _nextId);
        var tcs = new TaskCompletionSource<JsonElement>(TaskCreationOptions.RunContinuationsAsynchronously);
        _pending[id] = tcs;

        try
        {
            var payload = JsonSerializer.Serialize(new
            {
                jsonrpc = "2.0",
                id,
                method,
                @params = parameters
            });

            await WriteLineAsync(payload, ct).ConfigureAwait(false);
            TouchActivity();

            using var timeoutCts = CancellationTokenSource.CreateLinkedTokenSource(ct);
            timeoutCts.CancelAfter(_rpcTimeout);
            using var reg = timeoutCts.Token.Register(() => tcs.TrySetCanceled(timeoutCts.Token));

            JsonElement envelope;
            try
            {
                envelope = await tcs.Task.ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (!ct.IsCancellationRequested)
            {
                throw new TimeoutException($"Work IQ MCP call '{method}' timed out after {(int)_rpcTimeout.TotalSeconds}s.");
            }

            TouchActivity();

            if (envelope.TryGetProperty("error", out var errEl) && errEl.ValueKind == JsonValueKind.Object)
            {
                var msg = errEl.TryGetProperty("message", out var m) && m.ValueKind == JsonValueKind.String
                    ? m.GetString()
                    : errEl.GetRawText();
                throw new InvalidOperationException($"Work IQ MCP RPC error: {msg}");
            }

            if (envelope.TryGetProperty("result", out var resEl))
            {
                return resEl;
            }

            throw new InvalidOperationException($"Work IQ MCP response for '{method}' had no result.");
        }
        finally
        {
            _pending.TryRemove(id, out _);
        }
    }

    private Task SendNotificationAsync(string method, CancellationToken ct)
    {
        var payload = JsonSerializer.Serialize(new { jsonrpc = "2.0", method });
        return WriteLineAsync(payload, ct);
    }

    private async Task WriteLineAsync(string line, CancellationToken ct)
    {
        await _writeLock.WaitAsync(ct).ConfigureAwait(false);
        try
        {
            var stdin = _stdin;
            if (stdin is null || _process is null || _process.HasExited)
            {
                throw new IOException("Work IQ MCP child process is not running.");
            }

            await stdin.WriteLineAsync(line.AsMemory(), ct).ConfigureAwait(false);
            await stdin.FlushAsync(ct).ConfigureAwait(false);
        }
        finally
        {
            _writeLock.Release();
        }
    }

    private async Task ReadStdoutLoopAsync(Process proc, CancellationToken ct)
    {
        try
        {
            var reader = proc.StandardOutput;
            while (!ct.IsCancellationRequested)
            {
                var line = await reader.ReadLineAsync(ct).ConfigureAwait(false);
                if (line is null)
                {
                    break;
                }

                var trimmed = line.Trim();
                if (trimmed.Length == 0 || trimmed[0] != '{')
                {
                    continue;
                }

                try
                {
                    using var doc = JsonDocument.Parse(trimmed);
                    var root = doc.RootElement;
                    if (root.TryGetProperty("id", out var idEl) && idEl.ValueKind == JsonValueKind.Number && idEl.TryGetInt64(out var id))
                    {
                        if (_pending.TryRemove(id, out var tcs))
                        {
                            tcs.TrySetResult(root.Clone());
                        }
                    }
                }
                catch
                {
                    // Ignore malformed diagnostic lines
                }
            }
        }
        catch (OperationCanceledException)
        {
            // Normal shutdown
        }
        catch (Exception ex)
        {
            FailAllPending(new IOException("Work IQ MCP stdout closed unexpectedly.", ex));
        }
        finally
        {
            if (ReferenceEquals(_process, proc))
            {
                _initialized = false;
                FailAllPending(new IOException("Work IQ MCP process exited."));
            }
        }
    }

    private static async Task DrainStderrLoopAsync(Process proc, CancellationToken ct)
    {
        try
        {
            var reader = proc.StandardError;
            while (!ct.IsCancellationRequested)
            {
                var line = await reader.ReadLineAsync(ct).ConfigureAwait(false);
                if (line is null)
                {
                    break;
                }
            }
        }
        catch
        {
            // Best-effort stderr drain to prevent pipe buffer stalls
        }
    }

    private void CheckIdleShutdown()
    {
        if (_disposed || !_initialized || !_pending.IsEmpty)
        {
            return;
        }

        var last = new DateTimeOffset(Interlocked.Read(ref _lastActivityTicks), TimeSpan.Zero);
        if (DateTimeOffset.UtcNow - last < _idleTimeout)
        {
            return;
        }

        if (!_initLock.Wait(0))
        {
            return;
        }

        try
        {
            if (!_pending.IsEmpty)
            {
                return;
            }

            if (_process is not null)
            {
                _log?.Write("mcp", $"stopping idle workiq mcp child after {(int)_idleTimeout.TotalMinutes}m");
                ResetProcessInternal();
            }
        }
        finally
        {
            _initLock.Release();
        }
    }

    private void ResetProcess(string reason)
    {
        if (!_initLock.Wait(TimeSpan.FromSeconds(5)))
        {
            return;
        }

        try
        {
            _log?.Write("mcp", $"resetting workiq mcp child ({reason})");
            ResetProcessInternal();
        }
        finally
        {
            _initLock.Release();
        }
    }

    private void ResetProcessInternal()
    {
        _initialized = false;
        try { _readerCts?.Cancel(); } catch { }
        try { _readerCts?.Dispose(); } catch { }
        _readerCts = null;

        var proc = _process;
        _process = null;
        _stdin = null;

        if (proc is not null)
        {
            try
            {
                if (!proc.HasExited)
                {
                    proc.Kill(entireProcessTree: true);
                }
            }
            catch { }
            try { proc.Dispose(); } catch { }
        }

        FailAllPending(new IOException("Work IQ MCP session was reset."));
    }

    private void FailAllPending(Exception ex)
    {
        foreach (var kv in _pending)
        {
            if (_pending.TryRemove(kv.Key, out var tcs))
            {
                tcs.TrySetException(ex);
            }
        }
    }

    private void TouchActivity() => Interlocked.Exchange(ref _lastActivityTicks, DateTimeOffset.UtcNow.UtcTicks);

    private void UpdateSessionIdIfPresent(JsonElement result)
    {
        if (result.TryGetProperty("structuredContent", out var sc)
            && sc.ValueKind == JsonValueKind.Object
            && sc.TryGetProperty("sessionId", out var sid)
            && sid.ValueKind == JsonValueKind.String)
        {
            var val = sid.GetString();
            if (!string.IsNullOrWhiteSpace(val))
            {
                _sessionId = val;
            }
        }
    }

    private static bool IsToolError(JsonElement result, out string errorText)
    {
        errorText = string.Empty;
        if (!result.TryGetProperty("isError", out var errProp) || errProp.ValueKind != JsonValueKind.True)
        {
            return false;
        }

        var parts = new List<string>();
        if (result.TryGetProperty("content", out var content) && content.ValueKind == JsonValueKind.Array)
        {
            foreach (var c in content.EnumerateArray())
            {
                if (c.ValueKind == JsonValueKind.Object
                    && c.TryGetProperty("text", out var txt)
                    && txt.ValueKind == JsonValueKind.String)
                {
                    parts.Add(txt.GetString() ?? string.Empty);
                }
            }
        }

        if (parts.Count == 0 && result.TryGetProperty("structuredContent", out var sc))
        {
            parts.Add(sc.GetRawText());
        }

        errorText = string.Join(" ", parts).Trim();
        return true;
    }

    private static IReadOnlyList<WorkIqFetchItem> ParseFetchResults(JsonElement result, int expectedCount)
    {
        if (result.TryGetProperty("structuredContent", out var sc)
            && sc.ValueKind == JsonValueKind.Object
            && sc.TryGetProperty("results", out var resultsArr)
            && resultsArr.ValueKind == JsonValueKind.Array)
        {
            var list = new List<WorkIqFetchItem>(expectedCount);
            foreach (var item in resultsArr.EnumerateArray())
            {
                int statusCode = 200;
                if (item.TryGetProperty("statusCode", out var scProp) && scProp.ValueKind == JsonValueKind.Number && scProp.TryGetInt32(out var code))
                {
                    statusCode = code;
                }
                else if (item.TryGetProperty("status", out var stProp) && stProp.ValueKind == JsonValueKind.Number && stProp.TryGetInt32(out var code2))
                {
                    statusCode = code2;
                }

                JsonElement? data = null;
                if (item.TryGetProperty("data", out var dataEl) && dataEl.ValueKind is JsonValueKind.Object or JsonValueKind.Array)
                {
                    data = dataEl.Clone();
                }

                string? errMsg = null;
                int? retryAfter = null;
                if (statusCode < 200 || statusCode >= 300)
                {
                    errMsg = ExtractErrorMessage(item);
                    retryAfter = ExtractRetryAfterSeconds(item, errMsg);
                }

                list.Add(new WorkIqFetchItem(statusCode, data, errMsg, retryAfter));
            }

            return list;
        }

        // Fallback if a single object was returned in content text
        var fallback = ExtractSingleResultData(result, allowEmptySuccess: false);
        return fallback.HasValue
            ? [new WorkIqFetchItem(200, fallback.Value, null, null)]
            : [];
    }

    private static JsonElement? ExtractSingleResultData(JsonElement result, bool allowEmptySuccess)
    {
        if (result.TryGetProperty("structuredContent", out var sc) && sc.ValueKind == JsonValueKind.Object)
        {
            if (sc.TryGetProperty("statusCode", out var codeEl)
                && codeEl.ValueKind == JsonValueKind.Number
                && codeEl.TryGetInt32(out var code)
                && (code < 200 || code >= 300))
            {
                throw new InvalidOperationException(ExtractErrorMessage(sc) ?? $"Work IQ returned HTTP {code}.");
            }

            if (sc.TryGetProperty("data", out var dataEl) && dataEl.ValueKind is JsonValueKind.Object or JsonValueKind.Array)
            {
                return dataEl.Clone();
            }

            if (sc.TryGetProperty("results", out var arr) && arr.ValueKind == JsonValueKind.Array && arr.GetArrayLength() > 0)
            {
                var first = arr[0];
                if (first.TryGetProperty("statusCode", out var fc) && fc.TryGetInt32(out var fcode) && (fcode < 200 || fcode >= 300))
                {
                    throw new InvalidOperationException(ExtractErrorMessage(first) ?? $"Work IQ returned HTTP {fcode}.");
                }

                if (first.TryGetProperty("data", out var fd) && fd.ValueKind is JsonValueKind.Object or JsonValueKind.Array)
                {
                    return fd.Clone();
                }
            }

            if (sc.TryGetProperty("id", out _))
            {
                return sc.Clone();
            }
        }

        if (result.TryGetProperty("content", out var content) && content.ValueKind == JsonValueKind.Array)
        {
            foreach (var c in content.EnumerateArray())
            {
                if (c.ValueKind == JsonValueKind.Object
                    && c.TryGetProperty("text", out var txt)
                    && txt.ValueKind == JsonValueKind.String)
                {
                    var raw = txt.GetString()?.Trim();
                    if (!string.IsNullOrEmpty(raw) && raw[0] == '{')
                    {
                        using var doc = JsonDocument.Parse(raw);
                        return doc.RootElement.Clone();
                    }
                }
            }
        }

        return allowEmptySuccess ? null : throw new InvalidOperationException("Work IQ MCP returned no data payload.");
    }

    private static string? ExtractErrorMessage(JsonElement el)
    {
        if (el.TryGetProperty("error", out var err))
        {
            if (err.ValueKind == JsonValueKind.String) return err.GetString();
            if (err.ValueKind == JsonValueKind.Object && err.TryGetProperty("message", out var em) && em.ValueKind == JsonValueKind.String)
            {
                return em.GetString();
            }
            return err.GetRawText();
        }

        if (el.TryGetProperty("message", out var msg) && msg.ValueKind == JsonValueKind.String)
        {
            return msg.GetString();
        }

        if (el.TryGetProperty("data", out var data)
            && data.ValueKind == JsonValueKind.Object
            && data.TryGetProperty("error", out var innerErr)
            && innerErr.ValueKind == JsonValueKind.Object
            && innerErr.TryGetProperty("message", out var innerMsg)
            && innerMsg.ValueKind == JsonValueKind.String)
        {
            return innerMsg.GetString();
        }

        return null;
    }

    private static int? ExtractRetryAfterSeconds(JsonElement el, string? errMsg)
    {
        foreach (var prop in new[] { "retryAfterSeconds", "retryAfter", "retry_after" })
        {
            if (el.TryGetProperty(prop, out var p) && p.ValueKind == JsonValueKind.Number && p.TryGetInt32(out var secs) && secs > 0)
            {
                return Math.Clamp(secs, 1, 30);
            }
        }

        if (!string.IsNullOrWhiteSpace(errMsg))
        {
            var m = RetryAfterRegex().Match(errMsg);
            if (m.Success && int.TryParse(m.Groups[1].Value, out var secs) && secs > 0)
            {
                return Math.Clamp(secs, 1, 30);
            }
        }

        return null;
    }

    private static bool NeedsEula(string text) =>
        text.Contains("accept-eula", StringComparison.OrdinalIgnoreCase)
        || text.Contains("accept the End User License Agreement", StringComparison.OrdinalIgnoreCase)
        || text.Contains("EULA", StringComparison.OrdinalIgnoreCase);

    private static bool IsTransportFailure(Exception ex) =>
        ex is IOException or TimeoutException or ObjectDisposedException;

    public void Dispose()
    {
        if (_disposed)
        {
            return;
        }

        _disposed = true;
        try { _idleTimer.Dispose(); } catch { }
        ResetProcessInternal();
        try { _initLock.Dispose(); } catch { }
        try { _writeLock.Dispose(); } catch { }
    }

    [GeneratedRegex(@"retry[- ]?after[^0-9]*([0-9]+)", RegexOptions.IgnoreCase)]
    private static partial Regex RetryAfterRegex();
}
