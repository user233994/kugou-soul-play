using System;
using System.Threading;
using System.Threading.Tasks;

namespace KugouAvaloniaPlayer.Services;

/// <summary>
/// Separates the displayed seek preview from the decoder's confirmed position.
/// One worker coalesces requests and cooperatively cancels obsolete work. In-flight
/// synchronous native calls can finish, but cannot roll back a newer preview or show stale errors.
/// </summary>
public sealed class PlaybackSeekController : IDisposable
{
    private readonly object _gate = new();
    private readonly Func<double, CancellationToken, Task<string?>> _seek;
    private readonly Action<Action> _dispatch;
    private readonly TimeProvider _clock;
    private long _revision;
    private bool _disposed, _workerRunning, _acknowledged;
    private Request? _queued, _active;
    private double _position, _actual, _duration, _target;
    private bool _dragging, _pending;
    private long _pendingSince;

    private sealed class Request(long revision, double target)
    {
        public long Revision { get; } = revision;
        public double Target { get; set; } = target;
        public CancellationTokenSource Source { get; } = new();
        public CancellationToken Cancellation => Source.Token;
    }

    public PlaybackSeekController(Func<double, CancellationToken, Task<string?>> seek,
        Action<Action> dispatch, TimeProvider? clock = null)
    {
        _seek = seek;
        _dispatch = dispatch;
        _clock = clock ?? TimeProvider.System;
    }

    public event Action? Changed;
    public event Action<string>? Failed;
    public double Position { get { lock (_gate) return _position; } }
    public bool IsDragging { get { lock (_gate) return _dragging; } }
    public bool IsPending { get { lock (_gate) return _pending; } }

    public void SetDuration(double duration)
    {
        Request? queued = null, active = null;
        bool changed;
        lock (_gate)
        {
            if (_disposed) return;
            var normalized = double.IsFinite(duration) ? Math.Max(0, duration) : 0;
            if (_duration == normalized) return;
            _duration = normalized;
            var position = Clamp(_position);
            changed = _position != position;
            _position = position;
            _actual = Clamp(_actual);
            _target = Clamp(_target);
            if (_queued != null) _queued.Target = Clamp(_queued.Target);
            if (_duration <= 0)
            {
                changed |= _dragging || _pending;
                _dragging = _pending = _acknowledged = false;
                ++_revision;
                queued = _queued;
                active = _active;
                _queued = null;
            }
        }
        Cancel(active);
        CancelAndDispose(queued);
        if (changed) Notify();
    }

    public void BeginDrag()
    {
        lock (_gate)
        {
            if (_disposed || _duration <= 0) return;
            _dragging = true;
        }
        Notify();
    }

    public void Preview(double seconds)
    {
        lock (_gate)
        {
            if (!_dragging || _disposed || !double.IsFinite(seconds)) return;
            var position = Clamp(seconds);
            if (_position == position) return;
            _position = position;
        }
        Notify();
    }

    public void CommitDrag()
    {
        double target;
        lock (_gate)
        {
            if (!_dragging || _disposed) return;
            _dragging = false;
            target = _position;
        }
        RequestSeek(target);
    }

    public void CancelDrag()
    {
        lock (_gate)
        {
            if (!_dragging || _disposed) return;
            _dragging = false;
            _position = _pending ? _target : _actual;
        }
        Notify();
    }

    public void RequestSeek(double seconds)
    {
        bool startWorker;
        Request? queued, active;
        lock (_gate)
        {
            if (_disposed || _duration <= 0 || !double.IsFinite(seconds)) return;
            _dragging = false;
            _target = _position = Clamp(seconds);
            _pending = true;
            _acknowledged = false;
            _pendingSince = _clock.GetTimestamp();
            queued = _queued;
            active = _active;
            _queued = new Request(++_revision, _target);
            startWorker = !_workerRunning;
            _workerRunning = true;
        }
        // The UI observes the target before any backend call starts or is cancelled.
        Notify();
        Cancel(active);
        CancelAndDispose(queued);
        if (startWorker) _ = Task.Run(ProcessRequestsAsync);
    }

    public void UpdatePlaybackPosition(double seconds, bool allowForwardAdvance = true)
    {
        string? failure = null;
        Request? queued = null, active = null;
        long failureRevision = 0;
        bool changed = false;
        lock (_gate)
        {
            if (_disposed || !double.IsFinite(seconds)) return;
            _actual = Clamp(seconds);
            if (_dragging) return;
            if (_pending)
            {
                var elapsed = _clock.GetElapsedTime(_pendingSince).TotalSeconds;
                // Protocol acceptance is not decoder completion. Poll a matching actual position.
                var match = Math.Abs(_actual - _target) <= 0.45;
                if (allowForwardAdvance && _actual >= _target &&
                    _actual - _target <= Math.Min(elapsed + 0.5, 2.5)) match = true;
                if (_acknowledged && match)
                {
                    _pending = false;
                    changed = true;
                }
                else if (elapsed >= 15)
                {
                    _pending = _acknowledged = false;
                    failureRevision = ++_revision;
                    queued = _queued;
                    active = _active;
                    _queued = null;
                    changed = true;
                    failure = "跳转超时，已恢复显示实际播放位置。";
                }
                else return;
            }
            changed |= _position != _actual;
            _position = _actual;
        }
        Cancel(active);
        CancelAndDispose(queued);
        if (changed) Notify();
        if (failure != null) NotifyFailure(failure, failureRevision);
    }

    /// <summary>Invalidate work when stopping, loading another source, or disposing.</summary>
    public void Reset(double position, double duration)
    {
        Request? queued, active;
        lock (_gate)
        {
            if (_disposed) return;
            ++_revision;
            queued = _queued;
            active = _active;
            _queued = null;
            _dragging = _pending = _acknowledged = false;
            _duration = double.IsFinite(duration) ? Math.Max(0, duration) : 0;
            _position = _actual = _target = Clamp(position);
        }
        Cancel(active);
        CancelAndDispose(queued);
        Notify();
    }

    private async Task ProcessRequestsAsync()
    {
        while (true)
        {
            Request request;
            CancellationToken cancellation;
            lock (_gate)
            {
                if (_disposed || _queued == null)
                {
                    _workerRunning = false;
                    return;
                }
                request = _queued;
                cancellation = request.Cancellation;
                _active = request;
                _queued = null;
            }
            string? failure = null;
            try
            {
                cancellation.ThrowIfCancellationRequested();
                failure = await _seek(request.Target, cancellation).ConfigureAwait(false);
            }
            catch (OperationCanceledException) when (cancellation.IsCancellationRequested) { }
            catch (Exception ex) { failure = ex.Message; }
            bool changed = false;
            lock (_gate)
            {
                if (!_disposed && request.Revision == _revision && !cancellation.IsCancellationRequested)
                {
                    if (failure == null)
                        _acknowledged = true;
                    else
                    {
                        _pending = _acknowledged = false;
                        if (!_dragging) _position = _actual;
                        changed = true;
                    }
                }
                else failure = null;
                _active = null;
            }
            request.Source.Dispose();
            if (changed) Notify();
            if (failure != null) NotifyFailure(failure, request.Revision);
        }
    }

    // A captured active request may have completed and disposed its CTS before Cancel.
    // Invoke cancellation outside _gate so cancellation callbacks cannot deadlock the state lock.
    private static void Cancel(Request? request)
    {
        if (request == null) return;
        try { request.Source.Cancel(); }
        catch (ObjectDisposedException) { }
    }
    private static void CancelAndDispose(Request? request)
    {
        Cancel(request);
        request?.Source.Dispose();
    }

    private double Clamp(double seconds) => Math.Clamp(double.IsFinite(seconds) ? seconds : 0, 0, _duration);
    private void Notify() => _dispatch(() =>
    {
        lock (_gate) { if (_disposed) return; }
        Changed?.Invoke();
    });
    private void NotifyFailure(string message, long revision) => _dispatch(() =>
    {
        lock (_gate) { if (_disposed || revision != _revision) return; }
        Failed?.Invoke(message);
    });

    public void Dispose()
    {
        Request? queued, active;
        lock (_gate)
        {
            if (_disposed) return;
            _disposed = true;
            ++_revision;
            queued = _queued;
            active = _active;
            _queued = null;
            _dragging = _pending = false;
        }
        Cancel(active);
        CancelAndDispose(queued);
    }
}
