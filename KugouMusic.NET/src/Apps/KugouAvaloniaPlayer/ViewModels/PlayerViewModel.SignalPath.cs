using System;
using System.Text.Json;
using System.Threading.Tasks;
using Avalonia.Threading;
using CommunityToolkit.Mvvm.Input;
using KugouAvaloniaPlayer.Services;

namespace KugouAvaloniaPlayer.ViewModels;

public partial class PlayerViewModel
{
    private DispatcherTimer? _signalPathTimer;
    private string _signalStatus = "音频链路 · 未开始播放";
    private string _sourceSignal = "—";
    private string _streamSignal = "—";
    private string _outputSignal = "—";
    private string _resamplerSignal = "—";
    private string _outputDeviceSignal = "";
    private bool _exclusiveSwitchBusy;
    public string SignalStatus { get => _signalStatus; private set => SetProperty(ref _signalStatus,value); }
    public string SourceSignal { get => _sourceSignal; private set => SetProperty(ref _sourceSignal,value); }
    public string StreamSignal { get => _streamSignal; private set => SetProperty(ref _streamSignal,value); }
    public string OutputSignal { get => _outputSignal; private set => SetProperty(ref _outputSignal,value); }
    public string ResamplerSignal { get => _resamplerSignal; private set => SetProperty(ref _resamplerSignal,value); }
    public string OutputDeviceSignal { get => _outputDeviceSignal; private set => SetProperty(ref _outputDeviceSignal,value); }
    public bool SoulExclusivePreference => SettingsManager.Settings.SoulExclusive;
    public bool CanToggleSoulExclusive => IsSoulBackend && !_exclusiveSwitchBusy;
    public string ExclusiveButtonText => _exclusiveSwitchBusy ? "切换中…" : SoulExclusivePreference ? "独占：开" : "独占：关";

    private void InitializeSoulSignalPath()
    {
        _signalPathTimer = new DispatcherTimer { Interval=TimeSpan.FromMilliseconds(250) };
        _signalPathTimer.Tick += (_,_) => RefreshSoulSignalPath();
        _signalPathTimer.Start();
        RefreshSoulSignalPath();
    }
    [RelayCommand(CanExecute=nameof(CanToggleSoulExclusive))]
    private Task ToggleSoulExclusiveAsync() => SetSoulExclusivePreferenceAsync(!SoulExclusivePreference);

    public async Task SetSoulExclusivePreferenceAsync(bool enabled)
    {
        if(_exclusiveSwitchBusy)return;
        if(SoulBackend is not { } backend)
        {
            SettingsManager.Settings.SoulExclusive=enabled;SettingsManager.Save();NotifyExclusivePreference();return;
        }
        _exclusiveSwitchBusy=true;NotifyExclusivePreference();
        try
        {
            var success=await Task.Run(()=>backend.SetExclusive(enabled));
            if(success){SettingsManager.Settings.SoulExclusive=enabled;SettingsManager.Save();}
            else SignalStatus=backend.LastErrorDetail??"独占切换失败，已保留原设置。";
        }
        finally {_exclusiveSwitchBusy=false;NotifyExclusivePreference();RefreshSoulSignalPath();}
    }
    private void NotifyExclusivePreference()
    {
        OnPropertyChanged(nameof(SoulExclusivePreference));OnPropertyChanged(nameof(ExclusiveButtonText));
        OnPropertyChanged(nameof(CanToggleSoulExclusive));ToggleSoulExclusiveCommand.NotifyCanExecuteChanged();
    }
    private static string StringValue(JsonElement value,string key,string fallback="—") => value.TryGetProperty(key,out var p)&&p.ValueKind==JsonValueKind.String?p.GetString()??fallback:fallback;
    private static int IntValue(JsonElement value,string key) => value.TryGetProperty(key,out var p)&&p.ValueKind==JsonValueKind.Number&&p.TryGetInt32(out var n)?n:0;
    private static bool Flag(JsonElement value,string key) => value.TryGetProperty(key,out var p)&&p.ValueKind==JsonValueKind.True;
    private static string FormatSignal(JsonElement value,string format)
    {
        var rate=IntValue(value,"sampleRate");var bits=IntValue(value,"bitsPerSample");var channels=IntValue(value,"channels");
        return $"{format} {(rate>0?$"{rate/1000.0:0.###}kHz":"—")} {(channels>0?$"{channels}ch":"—")} {(bits>0?(Flag(value,"float")?$"F{bits}":$"{bits}bit"):"—")}";
    }
    private void RefreshSoulSignalPath()
    {
        if(SoulBackend is not { } backend){SignalStatus="BASS 原生播放 · Soul 链路未启用";return;}
        if(backend.GetOutputStatus() is not { } snapshot){SignalStatus=backend.LastErrorDetail??"Soul 音频链路 · 待播放";return;}
        if(snapshot.TryGetProperty("exclusive",out var ex))
        {
            var mode=Flag(ex,"active")?"独占输出":Flag(ex,"released")?"独占已启用 · 设备已释放":Flag(ex,"fallback")?"独占不可用 · 共享回退":"共享输出";
            var state=StringValue(snapshot,"state");state=state switch{"playing"=>"播放中","paused"=>"已暂停","stopped"=>"已停止","loading"=>"缓冲中",_=>state};
            SignalStatus=$"{state} · {mode}";
        }
        if(backend.LastErrorDetail is { } error)SignalStatus=error;
        SourceSignal=StreamSignal=OutputSignal=ResamplerSignal="—";OutputDeviceSignal="";
        if(!snapshot.TryGetProperty("signal_path",out var path))return;
        if(path.TryGetProperty("source",out var source)&&source.ValueKind==JsonValueKind.Object)
            SourceSignal=FormatSignal(source,StringValue(source,"format"));
        if(path.TryGetProperty("stream",out var stream)&&stream.ValueKind==JsonValueKind.Object)
        {
            var resampled=Flag(stream,"resampled");StreamSignal=FormatSignal(stream,resampled?"SRC·PCM":"PCM");
            ResamplerSignal=resampled?$"{StringValue(stream,"resampler")} · {StringValue(stream,"resamplerQuality")}":"旁路 · 未重采样";
        }
        if(path.TryGetProperty("output",out var output)&&output.ValueKind==JsonValueKind.Object)
        {
            OutputSignal=FormatSignal(output,"PCM");
            var frames=IntValue(output,"bufferFrames");var rate=IntValue(output,"sampleRate");
            var actual=frames>0&&rate>0?$" · 实际设备缓冲 {frames*1000.0/rate:0.###}ms ({frames}帧)":"";
            OutputDeviceSignal=$"{StringValue(output,"api")} · {StringValue(output,"deviceName")} · 容器 {IntValue(output,"containerBits")}bit{actual}";
            SignalStatus=$"{StringValue(output,"api")} · {SignalStatus}";
        }
    }
}
