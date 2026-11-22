using System.Diagnostics;
using System.Runtime.InteropServices;

namespace SimpleAudio;

/// <summary>Core Audio notifications plus a 10-second endpoint-list-only fallback.
/// Never activates IAudioClient or queries supported audio formats.</summary>
public sealed class WindowsOutputDeviceWatcher : IOutputDeviceSource
{
    private readonly ManualResetEvent _stop = new(false);
    private readonly AutoResetEvent _changed = new(false);
    private readonly Thread _thread;
    private int _disposed;
    private OutputDeviceDescriptor[] _devices = [];
    private long _scans;
    private double _lastScanMs;
    public event Action? Changed;
    public event Action? Scanned;
    public IReadOnlyList<OutputDeviceDescriptor> Devices => Volatile.Read(ref _devices);
    public long ScanCount => Interlocked.Read(ref _scans);
    public double LastScanMilliseconds => Volatile.Read(ref _lastScanMs);
    public string? LastError { get; private set; }
    public bool NotificationsActive { get; private set; }

    public WindowsOutputDeviceWatcher()
    {
        if (!OperatingSystem.IsWindows()) throw new PlatformNotSupportedException();
        _thread = new Thread(Run) { IsBackground=true, Name="Soul endpoint notifications" };
        _thread.SetApartmentState(ApartmentState.MTA);
        _thread.Start();
    }
    public void RequestRefresh() { try { _changed.Set(); } catch(ObjectDisposedException) { } }

    private void Run()
    {
        IMMDeviceEnumerator? enumerator=null;
        var callback=new EndpointNotifications(RequestRefresh);
        try
        {
            enumerator=(IMMDeviceEnumerator)new MMDeviceEnumerator();
            try{NotificationsActive=enumerator.RegisterEndpointNotificationCallback(callback)>=0;}
            catch(COMException){NotificationsActive=false;} // Enumeration fallback still works without notifications.
            var handles=new WaitHandle[]{_stop,_changed};
            while(!_stop.WaitOne(0))
            {
                try
                {
                    var timer=Stopwatch.StartNew();
                    var snapshot=Enumerate(enumerator);
                    Volatile.Write(ref _lastScanMs,timer.Elapsed.TotalMilliseconds);
                    LastError=null;
                    if(!snapshot.SequenceEqual(Volatile.Read(ref _devices)))
                    {
                        Volatile.Write(ref _devices,snapshot);
                        Changed?.Invoke();
                    }
                    Interlocked.Increment(ref _scans);
                    Scanned?.Invoke();
                }
                catch(Exception ex){LastError=ex.Message;Scanned?.Invoke();}
                var signal=WaitHandle.WaitAny(handles,10000);
                if(signal==0)break;
                if(signal==1)
                {
                    // Collapse bursts (added/state/default/property) into one scan.
                    if(_stop.WaitOne(300))break;
                    while(_changed.WaitOne(0)) { }
                }
            }
        }
        catch(Exception ex){LastError=ex.Message;}
        finally
        {
            if(enumerator!=null)
            {
                if(NotificationsActive)enumerator.UnregisterEndpointNotificationCallback(callback);
                Release(enumerator);
            }
            NotificationsActive=false;
        }
    }
    private static OutputDeviceDescriptor[] Enumerate(IMMDeviceEnumerator enumerator)
    {
        string? defaultId=null;
        if(enumerator.GetDefaultAudioEndpoint(0,1,out var defaultDevice)>=0)
        {
            try { if(defaultDevice.GetId(out var p)>=0){try{defaultId=Marshal.PtrToStringUni(p);}finally{Marshal.FreeCoTaskMem(p);}} }
            finally{Release(defaultDevice);}
        }
        Marshal.ThrowExceptionForHR(enumerator.EnumAudioEndpoints(0,1,out var collection));
        try
        {
            Marshal.ThrowExceptionForHR(collection.GetCount(out var count));
            var devices=new List<OutputDeviceDescriptor>();
            for(uint i=0;i<count;i++)
            {
                if(collection.Item(i,out var device)<0)continue;
                try
                {
                    if(device.GetId(out var p)<0)continue;
                    string? id;try{id=Marshal.PtrToStringUni(p);}finally{Marshal.FreeCoTaskMem(p);}
                    if(string.IsNullOrEmpty(id))continue;
                    var name=id;var form=10u;
                    if(device.OpenPropertyStore(0,out var properties)>=0)
                    {
                        try
                        {
                            var nameKey=new PropertyKey(new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"),14);
                            if(properties.GetValue(ref nameKey,out var value)>=0)
                            {try{if(value.Type==31)name=Marshal.PtrToStringUni(value.Pointer)??id;}finally{PropVariantClear(ref value);}}
                            var formKey=new PropertyKey(new Guid("1da5d803-d492-4edd-8c23-e0c0ffee7f0e"),0);
                            if(properties.GetValue(ref formKey,out value)>=0)
                            {try{if(value.Type is 3 or 19)form=value.Number;}finally{PropVariantClear(ref value);}}
                        }
                        finally{Release(properties);}
                    }
                    devices.Add(new(id,name,Classify(form,name),true,id==defaultId));
                }
                finally{Release(device);}
            }
            return devices.OrderBy(d=>d.Id,StringComparer.Ordinal).ToArray();
        }
        finally{Release(collection);}
    }
    private static OutputDeviceKind Classify(uint form,string name)
    {
        if(form is 3 or 5)return OutputDeviceKind.Headphones;
        if(form==9)return OutputDeviceKind.DisplayAudio;
        if(form==1)return OutputDeviceKind.Speakers;
        var n=name.ToLowerInvariant();
        if(n.Contains("耳机")||n.Contains("headphone")||n.Contains("headset"))return OutputDeviceKind.Headphones;
        if(n.Contains("hdmi")||n.Contains("displayport")||n.Contains("显示器")||n.Contains("monitor"))return OutputDeviceKind.DisplayAudio;
        if(n.Contains("扬声器")||n.Contains("speaker"))return OutputDeviceKind.Speakers;
        return OutputDeviceKind.Other;
    }
    private static void Release(object value)
    { if(OperatingSystem.IsWindows()&&Marshal.IsComObject(value))Marshal.ReleaseComObject(value); }
    public void Dispose()
    {
        if(Interlocked.Exchange(ref _disposed,1)!=0)return;
        _stop.Set();_changed.Set();
        if(_thread.Join(2000)){_stop.Dispose();_changed.Dispose();}
    }

    [ComVisible(true),ClassInterface(ClassInterfaceType.None)]
    private sealed class EndpointNotifications(Action notify) : IMMNotificationClient
    {
        public int OnDeviceStateChanged(string id,uint state){notify();return 0;}
        public int OnDeviceAdded(string id){notify();return 0;}
        public int OnDeviceRemoved(string id){notify();return 0;}
        public int OnDefaultDeviceChanged(int flow,int role,string? id){if(flow==0)notify();return 0;}
        public int OnPropertyValueChanged(string id,PropertyKey key){notify();return 0;}
    }
    [ComVisible(true),Guid("7991EEC9-7E89-4D85-8390-6C703CEC60C0"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMNotificationClient
    {
        [PreserveSig]int OnDeviceStateChanged([MarshalAs(UnmanagedType.LPWStr)]string id,uint state);
        [PreserveSig]int OnDeviceAdded([MarshalAs(UnmanagedType.LPWStr)]string id);
        [PreserveSig]int OnDeviceRemoved([MarshalAs(UnmanagedType.LPWStr)]string id);
        [PreserveSig]int OnDefaultDeviceChanged(int flow,int role,[MarshalAs(UnmanagedType.LPWStr)]string? id);
        [PreserveSig]int OnPropertyValueChanged([MarshalAs(UnmanagedType.LPWStr)]string id,PropertyKey key);
    }
    [ComImport,Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
    private class MMDeviceEnumerator { }
    [ComImport,Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDeviceEnumerator
    {
        [PreserveSig]int EnumAudioEndpoints(int flow,uint state,out IMMDeviceCollection devices);
        [PreserveSig]int GetDefaultAudioEndpoint(int flow,int role,out IMMDevice device);
        [PreserveSig]int GetDevice([MarshalAs(UnmanagedType.LPWStr)]string id,out IMMDevice device);
        [PreserveSig]int RegisterEndpointNotificationCallback(IMMNotificationClient callback);
        [PreserveSig]int UnregisterEndpointNotificationCallback(IMMNotificationClient callback);
    }
    [ComImport,Guid("0BD7A1BE-7A1A-44DB-8397-CC5392387B5E"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDeviceCollection
    {
        [PreserveSig]int GetCount(out uint count);
        [PreserveSig]int Item(uint index,out IMMDevice device);
    }
    [ComImport,Guid("D666063F-1587-4E43-81F1-B948E807363F"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IMMDevice
    {
        [PreserveSig]int Activate(ref Guid iid,uint clsctx,IntPtr activation,out IntPtr instance);
        [PreserveSig]int OpenPropertyStore(uint access,out IPropertyStore properties);
        [PreserveSig]int GetId(out IntPtr id);
        [PreserveSig]int GetState(out uint state);
    }
    [ComImport,Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"),InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IPropertyStore
    {
        [PreserveSig]int GetCount(out uint count);
        [PreserveSig]int GetAt(uint index,out PropertyKey key);
        [PreserveSig]int GetValue(ref PropertyKey key,out PropVariant value);
        [PreserveSig]int SetValue(ref PropertyKey key,ref PropVariant value);
        [PreserveSig]int Commit();
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct PropertyKey(Guid format,uint id){public Guid Format=format;public uint Id=id;}
    [StructLayout(LayoutKind.Explicit,Size=24)]
    private struct PropVariant
    {
        [FieldOffset(0)]public ushort Type;
        [FieldOffset(8)]public IntPtr Pointer;
        [FieldOffset(8)]public uint Number;
    }
    [DllImport("ole32.dll")]private static extern int PropVariantClear(ref PropVariant value);
}
