namespace SimpleAudio;

public interface IOutputDeviceSource : IDisposable
{
    event Action? Scanned;
    IReadOnlyList<OutputDeviceDescriptor> Devices { get; }
    long ScanCount { get; }
    string? LastError { get; }
    void RequestRefresh();
}

/// <summary>Serializes lightweight endpoint selection; opens output only when the target changes.</summary>
public sealed class SoulOutputDeviceRouter : IDisposable
{
    private readonly object _gate = new();
    private readonly IOutputDeviceSource _watcher;
    private readonly Func<string?, bool> _switch;
    private readonly Func<string?> _error;
    private bool _automatic, _disposed, _pending, _running;
    private string[] _priority = [];
    private string? _manualId, _legacyName, _currentId;
    public event Action? Changed;
    public IReadOnlyList<OutputDeviceDescriptor> Devices => _watcher.Devices;
    public string Status { get; private set; } = "正在读取输出设备…";
    public IOutputDeviceSource Watcher => _watcher;

    public SoulOutputDeviceRouter(Func<string?, bool> switchDevice, Func<string?> error,
        bool automatic, IEnumerable<string> priority, string? manualId, string? legacyName, IOutputDeviceSource? source = null)
    {
        _switch=switchDevice; _error=error;
        _automatic=automatic; _priority=priority.ToArray(); _manualId=manualId; _legacyName=legacyName;
        _watcher=source??new WindowsOutputDeviceWatcher();
        _watcher.Scanned+=QueueCheck;
        QueueCheck();
    }
    public void Configure(bool automatic, IEnumerable<string> priority, string? manualId, string? legacyName)
    {
        lock(_gate)
        {
            _automatic=automatic; _priority=priority.ToArray(); _manualId=manualId; _legacyName=legacyName;
            QueueCheck();
        }
    }
    public void RequestRefresh() => _watcher.RequestRefresh();
    private void QueueCheck()
    {
        lock(_gate)
        {
            if(_disposed)return;
            _pending=true;
            if(_running)return;
            _running=true;
            _=Task.Run(Process);
        }
    }
    private void Process()
    {
        while(true)
        {
            bool automatic; string[] priority; string? manual, legacy;
            lock(_gate)
            {
                if(_disposed || !_pending){_running=false;return;}
                _pending=false;
                automatic=_automatic;priority=_priority;manual=_manualId;legacy=_legacyName;
            }
            try
            {
                var devices=Devices;
                // Never hold the UI configuration lock across a native device switch.
                if(_watcher.ScanCount==0 || _watcher.LastError!=null)
                    Status=_watcher.LastError??"正在读取输出设备…";
                else
                {
                    if(_currentId!=null && !devices.Any(d=>d.Id==_currentId))_currentId=null;
                    if(manual==null && !string.IsNullOrWhiteSpace(legacy))
                        manual=OutputDevicePriority.FindLegacyDevice(devices,legacy)?.Id ?? "missing-legacy-device";
                    var target=OutputDevicePriority.Select(devices,automatic,priority,manual,_currentId);
                    if(target==null)
                        Status=automatic?"没有可用输出设备，等待设备接入。":"手动设备未连接；保留选择，不切换到其他设备。";
                    else if(target.Id!=_currentId)
                    {
                        if(_switch(target.Id))
                        {_currentId=target.Id;Status=$"{(automatic?"自动":"手动")}输出：{target.Name}";}
                        else Status=$"设备切换失败：{_error()??target.Name}（下次设备检查重试）";
                    }
                    else Status=$"{(automatic?"自动":"手动")}输出：{target.Name}";
                }
            }
            catch(Exception ex){Status=ex.Message;}
            try{Changed?.Invoke();}catch { /* UI shutdown must not terminate routing. */ }
        }
    }
    public void Dispose()
    {
        lock(_gate){if(_disposed)return;_disposed=true;}
        _watcher.Scanned-=QueueCheck;_watcher.Dispose();
    }
}
