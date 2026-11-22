using System.Security.Cryptography;
using System.Text.Json;
using KugouAvaloniaPlayer.Services;
using SimpleAudio;

var mode=args[0];
var profile=Path.GetFullPath(args[1]);
var output=Path.GetFullPath(args[2]);
var sourceDefaults=Path.GetFullPath(args[3]);
var baseDirectory=Path.GetFullPath(AppContext.BaseDirectory);
var workspace=Path.GetFullPath(args[4]);
if(!profile.StartsWith(Path.Combine(workspace,"verification")+Path.DirectorySeparatorChar,StringComparison.OrdinalIgnoreCase)
    || !baseDirectory.StartsWith(Path.Combine(workspace,"verification")+Path.DirectorySeparatorChar,StringComparison.OrdinalIgnoreCase))
    throw new InvalidOperationException("defaults tests may write only to isolated verification profiles/tools, never a user deployment");
Directory.CreateDirectory(profile);
Environment.SetEnvironmentVariable("SOUL_KUGOU_PROFILE",profile);
var marker=Path.Combine(baseDirectory,"portable.mode");
var defaults=Path.Combine(baseDirectory,"portable-defaults.json");
if(mode=="nonportable"){if(File.Exists(marker))File.Delete(marker);}else File.WriteAllText(marker,"Isolated defaults test\n");
if(mode=="missing"){if(File.Exists(defaults))File.Delete(defaults);}else File.Copy(sourceDefaults,defaults,true);
var expected=JsonDocument.Parse(File.ReadAllText(sourceDefaults)).RootElement.Clone();
var cases=new List<object>();
void Check(bool condition,string name){if(!condition)throw new InvalidOperationException(name);cases.Add(new{name,passed=true});}
var legacy=Path.Combine(profile,"kugou","AvaloniaPlayerSettings.json");
var saved="";
if(mode is "existing" or "sparse"){
    saved=mode=="sparse"?"{\"SoulDeviceBufferMs\":50}":"{\"UseSoulPlayback\":false,\"SoulExclusive\":false,\"SoulSampleRate\":44100,\"SoulDeviceBufferMs\":20,\"SoulReadAheadMs\":1000,\"SoulResampler\":\"r8brain\",\"SoulResamplingQuality\":\"balanced\",\"SoulPhase\":\"linear\"}";
    AppSqliteStore.SaveValue("settings","app",saved);
    Directory.CreateDirectory(Path.GetDirectoryName(legacy)!);
    File.WriteAllText(legacy,"{\"SoulDeviceBufferMs\":100}");
}else if(mode=="legacy"){
    Directory.CreateDirectory(Path.GetDirectoryName(legacy)!);
    File.WriteAllText(legacy,"{\"SoulDeviceBufferMs\":100,\"SoulReadAheadMs\":2000,\"SoulResampler\":\"rubato\",\"SoulResamplingQuality\":\"fast\",\"SoulPhase\":\"intermediate\"}");
}else if(mode=="emptydb"){
    AppDatabase.EnsureDatabaseCreated();
}
SettingsManager.Load();
var s=SettingsManager.Settings;
if(mode is "fresh" or "emptydb"){
    Check(s.UseSoulPlayback==expected.GetProperty("UseSoulPlayback").GetBoolean(),"package default playback backend");
    Check(s.SoulExclusive==expected.GetProperty("SoulExclusive").GetBoolean(),"package default exclusive preference");
    Check(s.SoulSampleRate==expected.GetProperty("SoulSampleRate").GetInt32(),"package default auto-rate");
    Check(s.SoulDeviceBufferMs==expected.GetProperty("SoulDeviceBufferMs").GetInt32(),"package default device buffer 200ms");
    Check(s.SoulReadAheadMs==expected.GetProperty("SoulReadAheadMs").GetInt32(),"package default decoder read-ahead 3000ms");
    Check(s.SoulResampler==expected.GetProperty("SoulResampler").GetString()&&s.SoulResamplingQuality==expected.GetProperty("SoulResamplingQuality").GetString(),"package default soxr/maximum");
    Check(s.SoulPhase==expected.GetProperty("SoulPhase").GetString(),"package default minimum phase");
    Check(s.SoulAutoSwitchDevices==true&&s.MusicQuality=="high", "package default auto routing and audio quality");
    Check(string.IsNullOrWhiteSpace(s.SoulDeviceName)&&string.IsNullOrWhiteSpace(s.SoulManualDeviceId)&&s.SoulDevicePriorityIds.Count==0,"portable defaults don't lock another machine to private device IDs");
    Check(AppSqliteStore.LoadValue("settings","app") is {Length:>0},"first load persists defaults into only the isolated new database");
    s.SoulDeviceBufferMs=50;s.SoulReadAheadMs=1000;s.SoulResampler="r8brain";s.SoulPhase="linear";SettingsManager.Save();
    SettingsManager.Load();
    Check(SettingsManager.Settings.SoulDeviceBufferMs==50&&SettingsManager.Settings.SoulReadAheadMs==1000&&SettingsManager.Settings.SoulResampler=="r8brain"&&SettingsManager.Settings.SoulPhase=="linear","subsequent restart keeps edited settings instead of reapplying package defaults");
}else if(mode=="existing"){
    Check(!s.UseSoulPlayback&&!s.SoulExclusive&&s.SoulSampleRate==44100,"existing output/backend preferences win");
    Check(s.SoulDeviceBufferMs==20&&s.SoulReadAheadMs==1000&&s.SoulResampler=="r8brain"&&s.SoulResamplingQuality=="balanced"&&s.SoulPhase=="linear","existing audio settings win over package defaults");
    Check(AppSqliteStore.LoadValue("settings","app")==saved,"existing database settings are not rewritten on Load");
    Check(File.Exists(legacy),"existing DB wins over legacy JSON without removing it");
}else if(mode=="sparse"){
    Check(s.SoulDeviceBufferMs==50,"existing sparse preferences win");
    Check(s.SoulReadAheadMs==5000&&s.SoulResamplingQuality=="high"&&s.SoulPhase=="linear","package defaults are not merged into existing sparse settings");
    Check(AppSqliteStore.LoadValue("settings","app")==saved,"sparse database settings not overwritten");
}else if(mode=="legacy"){
    Check(s.SoulDeviceBufferMs==100&&s.SoulReadAheadMs==2000&&s.SoulResampler=="rubato"&&s.SoulResamplingQuality=="fast"&&s.SoulPhase=="intermediate","legacy profile preferences win over package defaults");
    Check(!File.Exists(legacy)&&AppSqliteStore.LoadValue("settings","app") is {Length:>0},"legacy migration remains unchanged");
}else if(mode is "missing" or "nonportable"){
    Check(s.SoulDeviceBufferMs==null&&s.SoulReadAheadMs==5000&&s.SoulResamplingQuality=="high"&&s.SoulPhase=="linear","nonportable or missing-defaults build keeps original application defaults");
    Check(string.IsNullOrWhiteSpace(AppSqliteStore.LoadValue("settings","app")),"no package defaults are persisted when unavailable/not portable");
}else throw new InvalidOperationException("unknown defaults test mode");
string Hash(string path)=>Convert.ToHexString(SHA256.HashData(File.ReadAllBytes(path))).ToLowerInvariant();
File.WriteAllText(output,JsonSerializer.Serialize(new{passed=true,mode,noNetwork=true,noSoundDeviceOpened=true,noProductionStartup=true,
    profile,appAssembly=typeof(SettingsManager).Assembly.Location,appSha256=Hash(typeof(SettingsManager).Assembly.Location),
    defaultsSha256=Hash(sourceDefaults),cases},new JsonSerializerOptions{WriteIndented=true}));
Console.WriteLine($"PASS portable defaults {mode}: {cases.Count} checks; no user data/network/audio");
