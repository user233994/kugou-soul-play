using System.Collections.Concurrent;
using System.Diagnostics;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace SimpleAudio;

/// <summary>One private child process. Never attaches to a user's running Soul instance.</summary>
internal sealed class SoulHostConnection : IDisposable
{
    private readonly Process _process;
    private readonly ConcurrentDictionary<long, TaskCompletionSource<JsonElement>> _pending = new();
    private readonly SemaphoreSlim _writeGate = new(1, 1);
    private long _nextId;
    private int _disposed;
    private Exception? _closedFailure;
    public string? LastDiagnostic { get; private set; }
    public bool IsClosed => Volatile.Read(ref _disposed)!=0 || Volatile.Read(ref _closedFailure)!=null;

    public SoulHostConnection(string executable)
    {
        if (!File.Exists(executable)) throw new FileNotFoundException("未找到 Soul 音频引擎，请安装完整集成版。", executable);
        _process = new Process { StartInfo = new ProcessStartInfo(Path.GetFullPath(executable))
        {
            UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardInput = true, RedirectStandardOutput = true, RedirectStandardError = true,
            StandardInputEncoding = new UTF8Encoding(false), StandardOutputEncoding = Encoding.UTF8,
            WorkingDirectory = Path.GetDirectoryName(Path.GetFullPath(executable))!
        }};
        _process.Start();
        _ = ReadResponsesAsync();
        _ = ReadDiagnosticsAsync();
        try
        {
            var hello = Call(new JsonObject { ["op"] = "hello" });
            if (hello.GetProperty("protocol").GetInt32() != 1) throw new IOException("Soul 播放协议版本不兼容。");
        }
        catch { Dispose(); throw; }
    }

    public JsonElement Call(JsonObject command) => CallAsync(command).GetAwaiter().GetResult();

    public async Task<JsonElement> CallAsync(JsonObject command, CancellationToken cancellationToken = default)
    {
        ObjectDisposedException.ThrowIf(Volatile.Read(ref _disposed) != 0, this);
        if(Volatile.Read(ref _closedFailure) is {} failure)throw new IOException("Soul 音频引擎连接已关闭。",failure);
        var id = Interlocked.Increment(ref _nextId);
        var completion = new TaskCompletionSource<JsonElement>(TaskCreationOptions.RunContinuationsAsynchronously);
        _pending[id] = completion;
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken);
        timeout.CancelAfter(TimeSpan.FromSeconds(15));
        try
        {
            await _writeGate.WaitAsync(timeout.Token).ConfigureAwait(false);
            try
            {
                var line = new JsonObject { ["version"] = 1, ["id"] = id, ["command"] = command }.ToJsonString();
                await _process.StandardInput.WriteLineAsync(line.AsMemory(), timeout.Token).ConfigureAwait(false);
                await _process.StandardInput.FlushAsync(timeout.Token).ConfigureAwait(false);
            }
            finally { _writeGate.Release(); }
            return await completion.Task.WaitAsync(timeout.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (!cancellationToken.IsCancellationRequested)
        {
            // Unknown command outcome must not be retried on the same engine.
            Dispose();
            throw new TimeoutException("Soul 音频引擎响应超时，已关闭本次播放会话。请切换后端或重启播放器。");
        }
        finally { _pending.TryRemove(id, out _); }
    }

    private async Task ReadResponsesAsync()
    {
        Exception failure = new IOException("Soul 音频引擎已退出。");
        try
        {
            while (await _process.StandardOutput.ReadLineAsync().ConfigureAwait(false) is { } line)
            {
                using var doc = JsonDocument.Parse(line);
                var response = doc.RootElement;
                if (response.GetProperty("version").GetInt32() != 1) throw new IOException("无效的 Soul 协议版本。");
                var id = response.GetProperty("id").GetInt64();
                if (!_pending.TryRemove(id, out var completion)) continue;
                if (response.GetProperty("ok").GetBoolean()) completion.TrySetResult(response.GetProperty("data").Clone());
                else completion.TrySetException(new IOException(response.GetProperty("error").GetString()));
            }
        }
        catch (Exception ex) { failure = ex; }
        finally
        {
            Volatile.Write(ref _closedFailure,failure);
            foreach (var item in _pending) item.Value.TrySetException(failure);
        }
    }

    private async Task ReadDiagnosticsAsync()
    {
        try
        {
            while (await _process.StandardError.ReadLineAsync().ConfigureAwait(false) is { } line)
            {
                LastDiagnostic=line;
                if(line.StartsWith("[Soul HTTP]",StringComparison.Ordinal))SoulPlaybackDiagnostics.Write("http",line);
                else if(line.StartsWith("[Soul Audio]",StringComparison.Ordinal))SoulPlaybackDiagnostics.Write("audio",line);
            }
        }
        catch (Exception) { /* Shutdown closes the reader. */ }
    }

    public void Abort()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0) return;
        foreach(var item in _pending) item.Value.TrySetException(new OperationCanceledException("Soul 播放加载已取消。"));
        try { if(!_process.HasExited)_process.Kill(entireProcessTree:true); } catch(Exception) { }
        _process.Dispose();
    }
    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0) return;
        foreach (var item in _pending) item.Value.TrySetException(new ObjectDisposedException(nameof(SoulHostConnection)));
        try { _process.StandardInput.Close(); } catch (Exception) { }
        try { if (!_process.WaitForExit(1500)) _process.Kill(entireProcessTree: true); } catch (Exception) { }
        _process.Dispose();
    }
}
