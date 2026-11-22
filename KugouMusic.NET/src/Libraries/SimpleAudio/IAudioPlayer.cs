namespace SimpleAudio;

/// <summary>
/// Application-facing playback boundary. Implementations own output devices and
/// must report unsupported capabilities rather than pretending effects are active.
/// Keep this boundary independent of BASS stream handles and Soul transport details.
/// </summary>
public interface IAudioPlayer : IDisposable
{
    event Action? PlaybackEnded;
    bool IsPlaying { get; }
    bool IsPaused { get; }
    bool IsStopped { get; }
    bool IsStalled { get; }
    bool IsCrossfading { get; }
    float CrossfadeProgress { get; }
    bool HasPreparedTrack { get; }
    string? ActiveSource { get; }
    string? PreparedSource { get; }
    string? LastErrorDetail { get; }

    bool Load(string url, float normalizationGain = 1.0f);
    bool Load(
        Stream inputStream,
        long contentLength,
        string sourceDescription,
        IDisposable? owner = null,
        float normalizationGain = 1.0f);
    bool PrepareNext(string url, float normalizationGain = 1.0f);
    bool PrepareNext(
        Stream inputStream,
        long contentLength,
        string sourceDescription,
        IDisposable? owner = null,
        float normalizationGain = 1.0f);
    bool SwitchToPrepared();
    void CancelPrepared();
    void Play();
    void Pause();
    void Stop();
    void SetVolume(float volume);
    bool SetOutputDevice(int deviceId);
    float GetVolume();
    void SetPlaybackSpeed(float speed);
    float GetPlaybackSpeed();
    void SetVolumeNormalizationEnabled(bool enabled);
    void SetActiveNormalizationGain(float gain);
    void SetPosition(TimeSpan time);
    void SetPosition(double percentage);
    TimeSpan GetDuration();
    TimeSpan GetPosition();
    AudioAnalysisSnapshot GetActiveAnalysisSnapshot();
    void SetEQ(float[]? gains);
    void SetSurround(bool enable);
    void SetStereoWidth(float width);
    void SetReverbAmount(float amount);
    void SetReverbTime(float milliseconds);
    bool StartCrossfade(TransitionProfile profile, double? availableOverlapSec = null);
    void AbortCrossfade();
}
