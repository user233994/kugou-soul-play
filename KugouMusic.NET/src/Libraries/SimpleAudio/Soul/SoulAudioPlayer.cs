using System.Text.Json;
using System.Text.Json.Nodes;

namespace SimpleAudio;

/// <summary>Frontend adapter. Encoded HTTP audio is decoded incrementally by the child engine.</summary>
public sealed class SoulAudioPlayer : IAudioPlayer
{
    private readonly object _gate = new();
    private readonly object _commandGate = new();
    private readonly string _executable;
    private readonly CancellationTokenSource _lifetime = new();
    private readonly JsonObject _configuration;
    private SoulHostConnection? _host;
    private bool _initialized;
    private long _generation;
    private int _loading;
    private int _loadVersion;
    private string? _trackId;
    private string? _deviceName;
    private int? _deviceBufferMs;
    private int _readAheadMs;
    private string _state = "stopped";
    private double _position, _duration;
    private float _volume = 1;
    private bool _expectEnd, _seenPlaying, _disposed;
    public string? LastErrorDetail { get; private set; }
    public string? ActiveSource { get; private set; }
    public SoulOutputDeviceRouter? DeviceRouting { get; private set; }
    public void EnableDeviceRouting(bool automatic, IEnumerable<string> priority, string? manualId, string? legacyName)
    {
        DeviceRouting ??= new SoulOutputDeviceRouter(SetSoulOutputDevice, () => LastErrorDetail, automatic, priority, manualId, legacyName);
    }
    public string? PreparedSource { get; private set; }
    public event Action? PlaybackEnded;
    public bool IsPlaying => Volatile.Read(ref _state) == "playing";
    public bool IsPaused => Volatile.Read(ref _state) == "paused";
    public bool IsStopped => Volatile.Read(ref _state) == "stopped";
    public bool IsStalled => Volatile.Read(ref _state) == "loading";
    public bool IsCrossfading => false;
    public float CrossfadeProgress => 0;
    public bool HasPreparedTrack => PreparedSource != null;
    public JsonElement? OutputStatus { get; private set; }

    public SoulAudioPlayer(string executable, bool exclusive, int rate, string backend, string quality, string phase, string? deviceName = null, int? deviceBufferMs = null, int readAheadMs = 5000)
    {
        _executable = executable;
        _deviceName = deviceName;
        _deviceBufferMs = deviceBufferMs; _readAheadMs = readAheadMs;
        _configuration = new JsonObject { ["op"]="configure", ["exclusive"]=exclusive, ["rate"]=rate,
            ["backend"]=backend, ["quality"]=quality, ["phase"]=phase };
        _ = Task.Run(PollAsync);
    }

    private SoulHostConnection Connect()
    {
        ObjectDisposedException.ThrowIf(_disposed,this);
        if(_host is {IsClosed:false})return _host;
        _host?.Dispose();_initialized=false;
        return _host=new SoulHostConnection(_executable);
    }
    private SoulHostConnection Host
    {
        get
        {
            var connection=Connect();
            if(_initialized)return connection;
            if(_deviceName!=null)connection.Call(new JsonObject{["op"]="device",["name"]=_deviceName});
            connection.Call(new JsonObject{["op"]="buffers",["device_ms"]=_deviceBufferMs,["read_ahead_ms"]=_readAheadMs});
            connection.Call((JsonObject)_configuration.DeepClone());
            connection.Call(new JsonObject{["op"]="volume",["percent"]=(int)Math.Round(_volume*100)});
            _initialized=true;
            return connection;
        }
    }
    private bool Send(JsonObject command)
    {
        lock (_commandGate)
        {
            try { Host.Call(command); LastErrorDetail=null; return true; }
            catch (Exception ex) { LastErrorDetail=ex.Message; return false; }
        }
    }
    public bool Load(string url, float normalizationGain = 1)
    {
        lock (_commandGate)
        {
            var operation=Volatile.Read(ref _loadVersion);
            Volatile.Write(ref _loading,1);
            try
            {
                _expectEnd=false; _seenPlaying=false;
                var id=Guid.NewGuid().ToString("N");
                var source=Uri.TryCreate(url,UriKind.Absolute,out var uri) && uri.Scheme is "http" or "https" ? url : Path.GetFullPath(url);
                var reply=Host.Call(new JsonObject{["op"]="load",["path"]=source,["track_id"]=id});
                if(operation!=Volatile.Read(ref _loadVersion))return false;
                lock (_gate)
                {
                _generation=reply.GetProperty("generation").GetInt64();_trackId=id;ActiveSource=url;
                _position=0;_duration=0;_state="stopped";LastErrorDetail=null;
                }
                return true;
            }
            catch(Exception ex) { LastErrorDetail=ex.Message;return false; }
            finally { Volatile.Write(ref _loading,0); }
        }
    }
    public void CancelPendingLoad()
    {
        if(Volatile.Read(ref _loading)==0)return;
        Interlocked.Increment(ref _loadVersion);
        var connection=Interlocked.Exchange(ref _host,null);
        connection?.Abort();
        lock(_gate){_expectEnd=false;_seenPlaying=false;_state="stopped";OutputStatus=null;_position=0;_duration=0;_trackId=null;ActiveSource=null;}
    }
    // Intentionally never materialize a .NET stream as a whole temporary song.
    // The coordinator routes HTTP URLs straight to the incremental host source.
    public bool Load(Stream inputStream,long contentLength,string sourceDescription,IDisposable? owner=null,float normalizationGain=1)
    { LastErrorDetail="Soul 后端暂不接受自定义 .NET Stream；请使用本地路径或 HTTP 音源。";owner?.Dispose();return false; }
    public bool PrepareNext(string url,float normalizationGain=1)
    { lock(_gate) { PreparedSource=url;return true; } }
    public bool PrepareNext(Stream inputStream,long contentLength,string sourceDescription,IDisposable? owner=null,float normalizationGain=1)
    { owner?.Dispose();LastErrorDetail="Soul 后端不接受自定义流预加载。";return false; }
    public bool SwitchToPrepared()
    { var source=PreparedSource;if(source==null)return false;PreparedSource=null;return Load(source); }
    public void CancelPrepared() { lock(_gate) PreparedSource=null; }
    public void Play() { if(Send(new JsonObject{["op"]="play"})) {lock(_gate)_expectEnd=true;} }
    public void Pause() { Send(new JsonObject{["op"]="pause"}); }
    public void Stop()
    { CancelPendingLoad(); lock(_gate){_expectEnd=false;_seenPlaying=false;} if(_host!=null)Send(new JsonObject{["op"]="stop"});lock(_gate){_state="stopped";PreparedSource=null;} }
    public void SetVolume(float volume)
    { _volume=Math.Clamp(volume,0,1);Send(new JsonObject{["op"]="volume",["percent"]=(int)Math.Round(_volume*100)}); }
    public float GetVolume() => Volatile.Read(ref _volume);
    public bool SetOutputDevice(int deviceId)
    {
        if(deviceId!=-1) { LastErrorDetail="Soul 使用独立设备标识，不接受 BASS 的设备编号。";return false; }
        return Send(new JsonObject{["op"]="device",["name"]=null});
    }
    public bool SetBuffers(int? deviceMs, int readAheadMs)
    {
        lock(_commandGate)
        {
            try{Connect().Call(new JsonObject{["op"]="buffers",["device_ms"]=deviceMs,["read_ahead_ms"]=readAheadMs});LastErrorDetail=null;}
            catch(Exception ex){LastErrorDetail=ex.Message;return false;}
            _deviceBufferMs=deviceMs;_readAheadMs=readAheadMs;return true;
        }
    }
    public bool SetExclusive(bool enabled)
    {
        lock(_commandGate)
        {
            if(!Send(new JsonObject{["op"]="exclusive",["enabled"]=enabled}))return false;
            _configuration["exclusive"]=enabled;
            return true;
        }
    }
    public bool Configure(bool exclusive, int rate, string backend, string quality, string phase)
    {
        lock(_commandGate)
        {
            var command=new JsonObject { ["op"]="configure",["exclusive"]=exclusive,["rate"]=rate,
                ["backend"]=backend,["quality"]=quality,["phase"]=phase };
            if(!Send(command))return false;
            _configuration["exclusive"]=exclusive;_configuration["rate"]=rate;
            _configuration["backend"]=backend;_configuration["quality"]=quality;_configuration["phase"]=phase;
            return true;
        }
    }
    public string[] GetSoulDevices()
    {
        lock (_commandGate)
        {
            try { return Connect().Call(new JsonObject { ["op"]="devices" }).EnumerateArray()
                .Select(x=>x.GetProperty("name").GetString()!).ToArray(); }
            catch(Exception ex){LastErrorDetail=ex.Message;return [];}
        }
    }
    public JsonElement? GetOutputStatus() { lock(_gate) return OutputStatus; }
    public bool SetSoulOutputDevice(string? name)
    {
        lock(_commandGate)
        {
            if(_disposed)return false;
            SoulPlaybackDiagnostics.Write("device",$"request target={name??"default"} position={_position:F3}s");
            try
            {
                if(_host is {IsClosed:false})_host.Call(new JsonObject{["op"]="device",["name"]=name});
                LastErrorDetail=null;_deviceName=name;
                SoulPlaybackDiagnostics.Write("device","target applied");return true;
            }
            catch(Exception ex){ReportPlaybackError(ex.Message);return false;}
        }
    }
    private void ReportPlaybackError(string detail)
    {
        if(LastErrorDetail!=detail)SoulPlaybackDiagnostics.Write("error",$"position={_position:F3}s {detail}");
        LastErrorDetail=detail;
    }
    public void SetPosition(TimeSpan time) => Send(new JsonObject{["op"]="seek",["seconds"]=time.TotalSeconds});
    public void SetPosition(double percentage) { SetPosition(TimeSpan.FromSeconds(Volatile.Read(ref _duration)*Math.Clamp(percentage,0,1))); }
    public TimeSpan GetDuration() => TimeSpan.FromSeconds(Math.Min(Volatile.Read(ref _duration),TimeSpan.MaxValue.TotalSeconds-1));
    public TimeSpan GetPosition() => TimeSpan.FromSeconds(Volatile.Read(ref _position));
    public AudioAnalysisSnapshot GetActiveAnalysisSnapshot() => AudioAnalysisSnapshot.Empty with {PositionSeconds=GetPosition().TotalSeconds,DurationSeconds=GetDuration().TotalSeconds};
    public float GetPlaybackSpeed() => 1;
    private void Unsupported(string name) => LastErrorDetail=$"Soul 后端尚未接入{name}；请使用原生 BASS 后端。";
    public void SetPlaybackSpeed(float speed) {if(speed!=1)Unsupported("变速");}
    public void SetVolumeNormalizationEnabled(bool enabled) {if(enabled)Unsupported("音量平衡");}
    public void SetActiveNormalizationGain(float gain) {if(gain!=1)Unsupported("音量补偿");}
    public void SetEQ(float[]? gains) {if(gains?.Any(x=>x!=0)==true)Unsupported("均衡器");}
    public void SetSurround(bool enable) {if(enable)Unsupported("环绕音效");}
    public void SetStereoWidth(float width) {if(width!=0)Unsupported("立体声扩展");}
    public void SetReverbAmount(float amount) {if(amount!=0)Unsupported("混响");}
    public void SetReverbTime(float milliseconds) { }
    public bool StartCrossfade(TransitionProfile profile,double? availableOverlapSec=null) {Unsupported("双轨转场");return false;}
    public void AbortCrossfade() { }

    private async Task PollAsync()
    {
        try
        {
            using var timer=new PeriodicTimer(TimeSpan.FromMilliseconds(100));
            while(await timer.WaitForNextTickAsync(_lifetime.Token).ConfigureAwait(false))
            {
                bool ended=false;
                if(_host==null || _disposed)continue;
                var connection=_host;
                if(connection==null)continue;
                try
                {
                    var snapshot=await connection.CallAsync(new JsonObject{["op"]="status"}, _lifetime.Token).ConfigureAwait(false);
                    lock(_gate)
                    {
                        if(!ReferenceEquals(connection,_host))continue;
                        OutputStatus=snapshot;
                        if(snapshot.GetProperty("generation").GetInt64()!=_generation)continue;
                        if(snapshot.TryGetProperty("track_id",out var id) && id.GetString()!=_trackId)continue;
                        var errors=snapshot.GetProperty("errors");
                        if(errors.GetArrayLength()>0){ReportPlaybackError(errors[errors.GetArrayLength()-1].GetString()??"Unknown playback error");_expectEnd=false;}
                        _state=snapshot.GetProperty("state").GetString()??"stopped";
                        _position=snapshot.GetProperty("position").GetDouble();_duration=snapshot.GetProperty("duration").GetDouble();
                        if(_state=="playing")_seenPlaying=true;
                        ended=_expectEnd&&_seenPlaying&&_state=="stopped";
                        if(ended){_expectEnd=false;_seenPlaying=false;}
                    }
                }
                catch(Exception ex){lock(_gate){if(ReferenceEquals(connection,_host)){ReportPlaybackError(ex.Message);_expectEnd=false;_state="stopped";}}}
                if(ended)PlaybackEnded?.Invoke();
            }
        }
        catch(OperationCanceledException) { }
    }
    public void Dispose()
    { DeviceRouting?.Dispose();lock(_gate){if(_disposed)return;_disposed=true;_lifetime.Cancel();_host?.Dispose();_host=null;} }
}
