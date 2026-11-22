using System;
using System.Collections.ObjectModel;
using System.Threading.Tasks;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using KugouAvaloniaPlayer.Services;

namespace KugouAvaloniaPlayer.ViewModels;

public partial class SettingViewModel
{
    public bool UseSoulPlayback
    {
        get => SettingsManager.Settings.UseSoulPlayback;
        set { SettingsManager.Settings.UseSoulPlayback=value;SettingsManager.Save();OnPropertyChanged(); }
    }
    public bool SoulExclusive
    {
        get => SettingsManager.Settings.SoulExclusive;
        set { _ = Player.SetSoulExclusivePreferenceAsync(value);OnPropertyChanged(); }
    }
    private readonly System.Threading.SemaphoreSlim _bufferSettingsGate = new(1,1);
    public int[] SoulDeviceBufferOptions { get; } = [0,3,5,10,20,50,100,200,500,1000];
    public int[] SoulReadAheadOptions { get; } = [500,1000,2000,3000,5000,10000];
    public int SoulDeviceBufferMs
    {
        get => SettingsManager.Settings.SoulDeviceBufferMs ?? 0;
        set {
            if(value==SoulDeviceBufferMs)return;
            SettingsManager.Settings.SoulDeviceBufferMs=value==0?null:value;
            SettingsManager.Save();OnPropertyChanged();_ = ApplySoulBuffersAsync();
        }
    }
    public int SoulReadAheadMs
    {
        get => SettingsManager.Settings.SoulReadAheadMs;
        set {
            if(value==SoulReadAheadMs)return;
            SettingsManager.Settings.SoulReadAheadMs=value;
            SettingsManager.Save();OnPropertyChanged();_ = ApplySoulBuffersAsync();
        }
    }
    private async Task ApplySoulBuffersAsync()
    {
        if(Player.SoulBackend is not {} backend)return;
        await _bufferSettingsGate.WaitAsync();
        try {
            var device=SettingsManager.Settings.SoulDeviceBufferMs;
            var ahead=SettingsManager.Settings.SoulReadAheadMs;
            var ok=await Task.Run(()=>backend.SetBuffers(device,ahead));
            SoulOutputStatus=ok?"缓冲偏好已保存。设备缓冲由驱动协商；预读大小在新加载的音源上生效。":backend.LastErrorDetail??"缓冲设置应用失败";
        }
        catch(Exception ex){SoulOutputStatus=ex.Message;}
        finally{_bufferSettingsGate.Release();}
    }
    public int[] SoulRateOptions { get; } = [0,44100,48000,88200,96000,176400,192000,352800,384000];
    public string[] SoulResamplerOptions { get; } = ["auto","soxr","r8brain","rubato"];
    public string[] SoulQualityOptions { get; } = ["fast","balanced","high","maximum"];
    public string[] SoulPhaseOptions { get; } = ["linear","intermediate","minimum"];
    public int SoulSampleRate
    {
        get => SettingsManager.Settings.SoulSampleRate;
        set { SettingsManager.Settings.SoulSampleRate=value;SettingsManager.Save();OnPropertyChanged(); }
    }
    public string SoulResampler
    {
        get => SettingsManager.Settings.SoulResampler;
        set { SettingsManager.Settings.SoulResampler=value;SettingsManager.Save();OnPropertyChanged(); }
    }
    public string SoulQuality
    {
        get => SettingsManager.Settings.SoulResamplingQuality;
        set { SettingsManager.Settings.SoulResamplingQuality=value;SettingsManager.Save();OnPropertyChanged(); }
    }
    public string SoulPhase
    {
        get => SettingsManager.Settings.SoulPhase;
        set { SettingsManager.Settings.SoulPhase=value;SettingsManager.Save();OnPropertyChanged(); }
    }
    [ObservableProperty] private string _soulOutputStatus = "选择后端后需要重启。输出参数可在 Soul 后端运行时应用。";

    [RelayCommand]
    private async Task ApplySoulOutputAsync()
    {
        if(Player.SoulBackend is not { } backend) { SoulOutputStatus="当前正在使用 BASS；启用 Soul 后请重启应用。";return; }
        var exclusive=SoulExclusive;var rate=SoulSampleRate;var resampler=SoulResampler;var quality=SoulQuality;var phase=SoulPhase;
        SoulOutputStatus="正在应用输出设置…";
        var success=await Task.Run(()=>backend.Configure(exclusive,rate,resampler,quality,phase));
        SoulOutputStatus=success ? "已应用。重采样与相位在下一次加载音源时生效；同采样率旁路不进行重采样。" : backend.LastErrorDetail??"应用失败";
    }
    [RelayCommand]
    private async Task RefreshSoulStatusAsync()
    {
        var backend=Player.SoulBackend;
        if(backend == null || await Task.Run(backend.GetOutputStatus) is not { } snapshot){SoulOutputStatus="Soul 引擎尚未启动。";return;}
        if(backend.LastErrorDetail is { } error){SoulOutputStatus=error;return;}
        if(!snapshot.TryGetProperty("exclusive",out var exclusive))return;
        var mode=exclusive.GetProperty("active").GetBoolean()?"独占输出中":exclusive.GetProperty("released").GetBoolean()?"独占已启用，设备已释放":exclusive.GetProperty("fallback").GetBoolean()?"独占不可用，已回退共享":"共享输出";
        SoulOutputStatus=$"{mode} · {snapshot.GetProperty("state").GetString()}";
        if(snapshot.TryGetProperty("signal_path",out var signal) && signal.TryGetProperty("output",out var output) && output.ValueKind==System.Text.Json.JsonValueKind.Object)
            SoulOutputStatus+=$" · {output.GetProperty("sampleRate").GetInt32()} Hz · {output.GetProperty("deviceName").GetString()}";
    }

    public ObservableCollection<ThemePresetOption> AvailableThemes { get; } = new();
    private ThemePresetOption? _selectedThemePreset;
    private bool _isSyncingThemePresets;

    [ObservableProperty]
    private string _customThemeStatus = "默认使用银灰薄荷；可导入 JSON 主题或放入 themes 文件夹";

    public ThemePresetOption? SelectedThemePreset
    {
        get => _selectedThemePreset;
        set
        {
            if (Equals(_selectedThemePreset, value)) return;
            _selectedThemePreset = value;
            OnPropertyChanged();
            OnPropertyChanged(nameof(CanResetDefaultTheme));
            if (_isSyncingThemePresets || value == null) return;

            SettingsManager.Settings.CustomThemeFile = value.IsDefault ? null : value.Id;
            SilverMintThemeService.Apply(SettingsManager.Settings.AppTheme, SettingsManager.Settings.CustomThemeFile, applyCustomBaseTheme: !value.IsDefault);
            SettingsManager.Settings.AppTheme = Avalonia.Styling.ThemeVariant.Dark == SukiUI.SukiTheme.GetInstance().ActiveBaseTheme
                ? KugouAvaloniaPlayer.Models.AppSettings.ThemeDark
                : KugouAvaloniaPlayer.Models.AppSettings.ThemeSilverMint;
            SettingsManager.Save();
            OnPropertyChanged(nameof(IsDarkMode));
            CustomThemeStatus = value.IsDefault
                ? "已应用默认主题：银灰薄荷"
                : $"已启用自制主题：{value.Name}（{value.Id}）";
        }
    }

    public bool CanResetDefaultTheme => _selectedThemePreset is { IsDefault: false };

    public void RefreshThemePresets()
    {
        _isSyncingThemePresets = true;
        try
        {
            var currentId = SettingsManager.Settings.CustomThemeFile ?? string.Empty;
            AvailableThemes.Clear();
            ThemePresetOption? matched = null;
            foreach (var item in SilverMintThemeService.DiscoverThemes())
            {
                AvailableThemes.Add(item);
                if (string.Equals(item.Id, currentId, StringComparison.OrdinalIgnoreCase))
                    matched = item;
            }

            matched ??= AvailableThemes.Count > 0 ? AvailableThemes[0] : SilverMintThemeService.DefaultPreset;
            _selectedThemePreset = matched;
            OnPropertyChanged(nameof(SelectedThemePreset));
            OnPropertyChanged(nameof(CanResetDefaultTheme));
        }
        finally
        {
            _isSyncingThemePresets = false;
        }
    }

    [RelayCommand]
    private async Task ImportCustomThemeAsync()
    {
        var path = await _folderPickerService.PickSingleThemeFileAsync("导入自制 JSON 主题");
        if (string.IsNullOrWhiteSpace(path)) return;

        var (option, error) = SilverMintThemeService.ImportThemeFile(path);
        if (option == null)
        {
            CustomThemeStatus = error ?? "导入失败，请检查 JSON 主题文件格式。";
            return;
        }

        SettingsManager.Settings.CustomThemeFile = option.Id;
        RefreshThemePresets();
        SilverMintThemeService.Apply(SettingsManager.Settings.AppTheme, option.Id, applyCustomBaseTheme: true);
        SettingsManager.Settings.AppTheme = Avalonia.Styling.ThemeVariant.Dark == SukiUI.SukiTheme.GetInstance().ActiveBaseTheme
            ? KugouAvaloniaPlayer.Models.AppSettings.ThemeDark
            : KugouAvaloniaPlayer.Models.AppSettings.ThemeSilverMint;
        SettingsManager.Save();
        OnPropertyChanged(nameof(IsDarkMode));
        CustomThemeStatus = $"已导入并启用：{option.Name}（已保存至 themes 目录）";
    }

    [RelayCommand]
    private void ResetDefaultTheme()
    {
        SettingsManager.Settings.CustomThemeFile = null;
        RefreshThemePresets();
        SilverMintThemeService.Apply(SettingsManager.Settings.AppTheme, null);
        SettingsManager.Save();
        OnPropertyChanged(nameof(IsDarkMode));
        CustomThemeStatus = "已恢复默认主题：银灰薄荷";
    }
}
