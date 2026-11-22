using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Linq;
using Avalonia.Threading;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using KugouAvaloniaPlayer.Services;
using SimpleAudio;

namespace KugouAvaloniaPlayer.ViewModels;

public sealed record SoulDeviceOption(string? Id, string Name, bool IsAvailable = true)
{
    public override string ToString() => IsAvailable ? Name : $"{Name}（未连接）";
}

public partial class SettingViewModel
{
    private readonly Dictionary<string, string> _knownSoulDevices = new(StringComparer.Ordinal);
    public ObservableCollection<SoulDeviceOption> SoulDevices { get; } = [];
    public ObservableCollection<SoulDeviceOption> SoulDevicePriorities { get; } = [];
    [ObservableProperty] private SoulDeviceOption? _selectedSoulDevice;
    [ObservableProperty] private SoulDeviceOption? _selectedSoulPriority;
    [ObservableProperty] private string _soulDeviceRoutingStatus = "设备自动切换仅适用于 Windows Soul 后端。";
    public bool SoulAutoSwitchDevices
    {
        get => SettingsManager.Settings.SoulAutoSwitchDevices ?? string.IsNullOrEmpty(SettingsManager.Settings.SoulDeviceName);
        set
        {
            if(value==SoulAutoSwitchDevices)return;
            SettingsManager.Settings.SoulAutoSwitchDevices=value;SettingsManager.Save();
            OnPropertyChanged();OnPropertyChanged(nameof(CanSelectSoulDevice));
            ConfigureSoulDeviceRouting();
        }
    }
    public bool CanSelectSoulDevice => !SoulAutoSwitchDevices;
    private void InitializeSoulDevices()
    {
        foreach(var pair in SettingsManager.Settings.SoulDevicePriorityNames??[])_knownSoulDevices[pair.Key]=pair.Value;
        if(Player.SoulBackend?.DeviceRouting is {} routing)
            routing.Changed+=()=>Dispatcher.UIThread.Post(UpdateSoulDeviceLists);
        UpdateSoulDeviceLists();
    }
    private void ConfigureSoulDeviceRouting()
    {
        var settings=SettingsManager.Settings;
        Player.SoulBackend?.DeviceRouting?.Configure(SoulAutoSwitchDevices,
            settings.SoulDevicePriorityIds??[],settings.SoulManualDeviceId,settings.SoulDeviceName);
        UpdateSoulDeviceLists();
    }
    private void UpdateSoulDeviceLists()
    {
        var settings=SettingsManager.Settings;
        var routing=Player.SoulBackend?.DeviceRouting;
        var devices=routing?.Devices??Array.Empty<OutputDeviceDescriptor>();
        foreach(var device in devices)_knownSoulDevices[device.Id]=device.Name;
        var priority=(settings.SoulDevicePriorityIds??[]).Distinct(StringComparer.Ordinal).ToList();
        var ordered=priority.Select(id=>devices.FirstOrDefault(d=>d.Id==id)
            ??new OutputDeviceDescriptor(id,_knownSoulDevices.GetValueOrDefault(id,$"已保存设备 {id}"),OutputDeviceKind.Other,false))
            .Concat(devices.Where(d=>!priority.Contains(d.Id)).OrderBy(d=>d.Kind).ThenBy(d=>d.Name,StringComparer.Ordinal))
            .Select(d=>new SoulDeviceOption(d.Id,d.Name,d.IsAvailable)).ToArray();
        var savedId=settings.SoulManualDeviceId??OutputDevicePriority.FindLegacyDevice(devices,settings.SoulDeviceName)?.Id
            ?? (string.IsNullOrEmpty(settings.SoulDeviceName)?null:"legacy:"+settings.SoulDeviceName);
        var selectedId=SelectedSoulDevice?.Id??savedId;
        var selectedPriorityId=SelectedSoulPriority?.Id;
        var options=new List<SoulDeviceOption>{new(null,"系统默认设备")};
        options.AddRange(ordered.Where(d=>d.IsAvailable));
        if(savedId!=null && !options.Any(d=>d.Id==savedId))
            options.Add(new(savedId,settings.SoulDeviceName??_knownSoulDevices.GetValueOrDefault(savedId,savedId),false));
        // Do not reset selection/focus every fallback scan when the list is unchanged.
        if(!SoulDevices.SequenceEqual(options))
        {
            SoulDevices.Clear();foreach(var option in options)SoulDevices.Add(option);
            SelectedSoulDevice=SoulDevices.FirstOrDefault(d=>d.Id==selectedId)??SoulDevices[0];
        }
        if(!SoulDevicePriorities.SequenceEqual(ordered))
        {
            SoulDevicePriorities.Clear();foreach(var option in ordered)SoulDevicePriorities.Add(option);
            SelectedSoulPriority=SoulDevicePriorities.FirstOrDefault(d=>d.Id==selectedPriorityId)??SoulDevicePriorities.FirstOrDefault();
        }
        SoulDeviceRoutingStatus=routing?.Status??"设备自动切换仅适用于 Windows Soul 后端。";
    }
    [RelayCommand]
    private void RefreshSoulDevices() => Player.SoulBackend?.DeviceRouting?.RequestRefresh();
    [RelayCommand]
    private void SwitchSoulDevice()
    {
        if(SoulAutoSwitchDevices || SelectedSoulDevice is not {IsAvailable:true} device)return;
        var settings=SettingsManager.Settings;
        settings.SoulManualDeviceId=device.Id;
        settings.SoulDeviceName=device.Id==null?null:device.Name;
        // Explicit manual mode also persists when the user selects system default.
        settings.SoulAutoSwitchDevices=false;SettingsManager.Save();ConfigureSoulDeviceRouting();
    }
    [RelayCommand] private void MoveSoulPriorityUp() => MoveSoulPriority(-1);
    [RelayCommand] private void MoveSoulPriorityDown() => MoveSoulPriority(1);
    private void MoveSoulPriority(int direction)
    {
        if(SelectedSoulPriority is not {} selected)return;
        var index=SoulDevicePriorities.IndexOf(selected);var next=index+direction;
        if(index<0 || next<0 || next>=SoulDevicePriorities.Count)return;
        SoulDevicePriorities.Move(index,next);SelectedSoulPriority=selected;
        SettingsManager.Settings.SoulDevicePriorityIds=SoulDevicePriorities.Select(d=>d.Id!).ToList();
        SettingsManager.Settings.SoulDevicePriorityNames=SoulDevicePriorities.ToDictionary(d=>d.Id!,d=>d.Name);
        SettingsManager.Save();ConfigureSoulDeviceRouting();
    }
    [RelayCommand]
    private void ResetSoulPriorities()
    {
        SettingsManager.Settings.SoulDevicePriorityIds=[];SettingsManager.Save();ConfigureSoulDeviceRouting();
    }
}
