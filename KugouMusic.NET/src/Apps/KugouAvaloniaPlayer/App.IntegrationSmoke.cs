using System;
using System.IO;
using System.Reflection;
using System.Threading.Tasks;
using Avalonia;
using Avalonia.Controls.ApplicationLifetimes;
using Avalonia.Media.Imaging;
using Avalonia.Threading;
using Avalonia.Controls;
using Avalonia.VisualTree;
using System.Linq;
using KugouAvaloniaPlayer.ViewModels;
using KugouAvaloniaPlayer.Views;

namespace KugouAvaloniaPlayer;

partial class App
{
    private void ScheduleIntegrationSmoke(MainWindow window, IClassicDesktopStyleApplicationLifetime desktop, MainWindowViewModel vm, PlayerViewModel player)
    {
        if(Environment.GetEnvironmentVariable("SOUL_KUGOU_SMOKE")!="1")return;
        var directory=Environment.GetEnvironmentVariable("SOUL_KUGOU_SMOKE_OUTPUT");
        var audio=Environment.GetEnvironmentVariable("SOUL_KUGOU_SMOKE_AUDIO");
        if(string.IsNullOrWhiteSpace(directory)||string.IsNullOrWhiteSpace(audio))return;
        Directory.CreateDirectory(directory);
        window.Position=new PixelPoint(-12000,-12000);window.ShowInTaskbar=false;
        var timer=new DispatcherTimer{Interval=TimeSpan.FromSeconds(2)};
        timer.Tick+=async (_,_) =>
        {
            timer.Stop();
            try
            {
                if(player.SoulBackend is not {} backend)throw new Exception("Expected Soul backend in isolated smoke profile");
                player.MusicVolume=0;
                var remote=Environment.GetEnvironmentVariable("SOUL_KUGOU_SMOKE_URL");
                var song=new SongItem { LocalFilePath=remote==null?audio:null, RemoteUrl=remote,
                    LocalSourceType=remote==null?null:Services.LocalMusicLibraryService.SourceTypeJellyfin,
                    Name="音频链路验证（静音）",Singer="Soul × 酷狗",DurationSeconds=30,Hash="isolated-smoke" };
                await player.PlaySongAsync(song, new[]{song});
                await Task.Delay(1800);
                if(!player.IsPlayingAudio || player.CurrentPositionSeconds<=0)throw new Exception("Normal frontend playback pipeline did not advance");
                if(!player.SourceSignal.Contains("44.1"))throw new Exception("Source row missing actual 44.1 kHz: "+player.SourceSignal);
                if(!player.StreamSignal.Contains("kHz"))throw new Exception("Stream row missing");
                SaveWindow("full-window-signal-path.png");
                await player.SetSoulExclusivePreferenceAsync(false);await Task.Delay(400);
                if(player.SoulExclusivePreference||_exclusiveItem?.IsChecked!=false)throw new Exception("Tray/preference did not synchronize off");
                await player.SetSoulExclusivePreferenceAsync(true);await Task.Delay(400);
                if(!player.SoulExclusivePreference||_exclusiveItem?.IsChecked!=true)throw new Exception("Tray/preference did not synchronize on");
                var settings=(SettingViewModel)typeof(MainWindowViewModel).GetField("_settingViewModel",BindingFlags.NonPublic|BindingFlags.Instance)!.GetValue(vm)!;
                vm.ActivePage=settings;await Task.Delay(600);
                if(settings.SoulExclusive!=player.SoulExclusivePreference)throw new Exception("Settings preference is not synchronized");
                if(settings.SoulDeviceBufferMs!=20 || settings.SoulReadAheadMs!=2000)throw new Exception("Saved buffer settings were not restored");
                settings.SoulReadAheadMs=3000;await Task.Delay(500);
                settings.SoulDeviceBufferMs=50;await Task.Delay(700);
                await player.SetSoulExclusivePreferenceAsync(false);await player.SetSoulExclusivePreferenceAsync(true);await Task.Delay(400);
                var buffers=backend.GetOutputStatus()!.Value.GetProperty("buffer_preferences");
                if(buffers.GetProperty("device_ms").GetInt32()!=50 || buffers.GetProperty("read_ahead_ms").GetInt32()!=3000)throw new Exception("Buffer preferences were lost across quick toggles");
                SaveWindow("full-window-settings.png");
                var settingsView=window.GetVisualDescendants().OfType<SettingView>().FirstOrDefault();
                var scroll=settingsView?.GetVisualDescendants().OfType<ScrollViewer>().FirstOrDefault();
                if(scroll!=null){scroll.Offset=new Vector(0,420);await Task.Delay(250);SaveWindow("full-window-buffers.png");}
                if(Environment.GetEnvironmentVariable("SOUL_DEVICE_SWITCH_SMOKE")=="1")
                {
                    // Test profile only; keep the free speaker first to avoid taking the user's headset.
                    var speaker=settings.SoulDevicePriorities.First(d=>d.Name.Contains("Realtek"));
                    settings.SelectedSoulPriority=speaker;
                    while(settings.SoulDevicePriorities.IndexOf(speaker)>0)settings.MoveSoulPriorityUpCommand.Execute(null);
                    settings.SoulAutoSwitchDevices=true;await Task.Delay(500);
                    if(settings.CanSelectSoulDevice)throw new Exception("Manual selector enabled in automatic mode");
                    var toggle=settingsView!.GetVisualDescendants().OfType<ToggleSwitch>().Single(t=>Equals(t.Content,"自动切换"));
                    if(toggle.IsChecked!=true)throw new Exception("Automatic switch binding failed");
                    var priority=settingsView!.GetVisualDescendants().OfType<ListBox>().Single(l=>ReferenceEquals(l.ItemsSource,settings.SoulDevicePriorities));
                    if(!priority.IsEffectivelyVisible)throw new Exception("Priority list did not expand");
                    if(priority.GetVisualDescendants().OfType<TextBlock>().Any(t=>t.Text?.Contains("SoulDeviceOption")==true))throw new Exception("Device labels were not rendered");
                    toggle.BringIntoView();await Task.Delay(150);
                    if(scroll!=null)scroll.Offset=new Vector(0,scroll.Offset.Y+260);
                    await Task.Delay(250);SaveWindow("device-switch-expanded.png");
                    settings.SoulAutoSwitchDevices=false;
                    settings.SelectedSoulPriority=speaker;settings.MoveSoulPriorityDownCommand.Execute(null);
                    settings.MoveSoulPriorityUpCommand.Execute(null);await Task.Delay(500);
                    settings.SoulAutoSwitchDevices=false;await Task.Delay(300);
                    if(!settings.CanSelectSoulDevice || priority.IsEffectivelyVisible)throw new Exception("Manual/collapsed state failed");
                    SaveWindow("device-switch-collapsed.png");
                    var persisted=Services.SettingsManager.Settings;
                    if(persisted.SoulAutoSwitchDevices!=false || persisted.SoulDevicePriorityIds.First()!=speaker.Id)
                        throw new Exception("Device preferences were not persisted");
                    File.WriteAllText(Path.Combine(directory,"device-switch-ui.result"),"PASS: toggle/binding/expanded priorities/reorder/manual state/persistence");
                }
                File.WriteAllText(Path.Combine(directory,"full-app-smoke.result"),$"PASS\n{player.SignalStatus}\n{player.SourceSignal}\n{player.StreamSignal}\n{player.OutputSignal}\n{player.ResamplerSignal}\nNormal frontend playback/progress, tray/settings quick toggle, and both buffer settings verified.\n");
            }
            catch(Exception ex){File.WriteAllText(Path.Combine(directory,"full-app-smoke.result"),"FAIL\n"+ex);}
            finally{window.CanClose=true;desktop.Shutdown();}
        };
        timer.Start();
        void SaveWindow(string name)
        {
            var size=window.ClientSize;
            using var image=new RenderTargetBitmap(new PixelSize((int)Math.Ceiling(size.Width),(int)Math.Ceiling(size.Height)),new Vector(96,96));
            image.Render(window);
#pragma warning disable CS0618
            image.Save(Path.Combine(directory,name));
#pragma warning restore CS0618
        }
    }
}
