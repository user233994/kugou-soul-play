using System;
using System.Threading;
using System.Threading.Tasks;
using Avalonia.Threading;
using KugouAvaloniaPlayer.Services;
using Microsoft.Extensions.Logging;
using SukiUI.Toasts;

namespace KugouAvaloniaPlayer.ViewModels;

public partial class PlayerViewModel
{
    private PlaybackSeekController? _progressSeek;
    private DispatcherTimer? _seekPositionTimer;
    private bool _settingDisplayedPosition;
    public PlaybackSeekController? ProgressSeek => _progressSeek;

    private void InitializeProgressSeeking()
    {
        // The ordinary playback timer stops on Pause. Pending seeks must still
        // poll/confirm while paused instead of leaving the buffering flag stuck forever.
        _seekPositionTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(50) };
        _seekPositionTimer.Tick += OnSeekPositionTimerTick;
        var controller = new PlaybackSeekController(SeekBackendAsync, action =>
        {
            if (Dispatcher.UIThread.CheckAccess()) action();
            else Dispatcher.UIThread.Post(action);
        });
        _progressSeek = controller;
        controller.Changed += () =>
        {
            if (Volatile.Read(ref _disposeState) != 0) return;
            IsDraggingProgress = controller.IsDragging;
            IsBuffering = controller.IsPending || _player.IsStalled;
            SetDisplayedPlaybackPosition(controller.Position);
            if (controller.IsDragging || controller.IsPending)
                SyncCurrentLyricFromPosition(controller.Position * 1000);
            if (controller.IsPending) _seekPositionTimer.Start();
            else _seekPositionTimer.Stop();
        };
        controller.Failed += detail =>
        {
            _logger.LogWarning("播放跳转失败：{Detail}", detail);
            _toastManager.CreateToast().WithTitle("跳转失败").WithContent(detail)
                .Dismiss().After(TimeSpan.FromSeconds(4)).Queue();
        };
    }

    private void OnSeekPositionTimerTick(object? sender, EventArgs e)
    {
        if (Volatile.Read(ref _disposeState) != 0 || _progressSeek?.IsPending != true)
        {
            _seekPositionTimer?.Stop();
            return;
        }
        // While playing, the existing timer already performs this poll.
        if (_playbackTimer.IsEnabled) return;
        _progressSeek.UpdatePlaybackPosition(_player.GetPosition().TotalSeconds, _player.IsPlaying);
        IsBuffering = _progressSeek.IsPending || _player.IsStalled;
    }

    private async Task<string?> SeekBackendAsync(double target, CancellationToken cancellationToken)
    {
        var trackVersion = Volatile.Read(ref _playRequestVersion);
        await _playSongLock.WaitAsync(cancellationToken).ConfigureAwait(false);
        try
        {
            cancellationToken.ThrowIfCancellationRequested();
            if (Volatile.Read(ref _disposeState) != 0) return "播放器已关闭。";
            if (trackVersion != Volatile.Read(ref _playRequestVersion))
                return "歌曲已切换，本次跳转已取消。";
            if (_player.ActiveSource == null) return "请先加载歌曲。";
            // Preserve the original BASS crossfade reset, but keep UI-owned state on UI.
            if (_player.IsCrossfading)
            {
                _player.AbortCrossfade();
                await Dispatcher.UIThread.InvokeAsync(() =>
                {
                    cancellationToken.ThrowIfCancellationRequested();
                    if (Volatile.Read(ref _disposeState) == 0) ResetTransitionPipeline(false);
                });
            }
            cancellationToken.ThrowIfCancellationRequested();
            // This synchronous decoder/IPC call is on the single seek worker, never UI.
            _player.SetPosition(TimeSpan.FromSeconds(target));
            return _player.LastErrorDetail;
        }
        finally { _playSongLock.Release(); }
    }

    private void SetDisplayedPlaybackPosition(double seconds)
    {
        _settingDisplayedPosition = true;
        try { CurrentPositionSeconds = seconds; }
        finally { _settingDisplayedPosition = false; }
    }

    private void ResetProgressSeeking(double position = 0)
    {
        _progressSeek?.Reset(position, TotalDurationSeconds);
        SetDisplayedPlaybackPosition(position);
    }

    private void RequestPlaybackSeek(double target)
    {
        _progressSeek?.SetDuration(TotalDurationSeconds);
        _progressSeek?.RequestSeek(target);
        SyncCurrentLyricFromPosition(target * 1000);
    }
}
