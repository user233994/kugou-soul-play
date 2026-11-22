using System;
using System.ComponentModel;
using Avalonia.Animation;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Media;
using KugouAvaloniaPlayer.Models;
using KugouAvaloniaPlayer.ViewModels;

namespace KugouAvaloniaPlayer.Views;

public partial class DailyRecommendView : UserControl
{
    private readonly TranslateTransform _fmThumbTransform = new();
    private readonly Transitions _fmThumbTransitions =
    [
        new DoubleTransition { Property = TranslateTransform.YProperty, Duration = TimeSpan.FromMilliseconds(160) }
    ];
    private DailyRecommendViewModel? _fmViewModel;
    private IPointer? _fmPointer;
    private double _fmGrabOffset;
    private double _fmThumbOffset;

    public DailyRecommendView()
    {
        InitializeComponent();
        FmStrategyThumb.RenderTransform = _fmThumbTransform;
        DataContextChanged += (_, _) => ObserveFmSelection();
        AttachedToVisualTree += (_, _) => ObserveFmSelection();
        DetachedFromVisualTree += (_, _) =>
        {
            CancelFmStrategyDrag();
            if (_fmViewModel != null) _fmViewModel.PropertyChanged -= OnFmSelectionChanged;
            _fmViewModel = null;
        };
        FmStrategySlots.SizeChanged += (_, _) => MoveFmThumbToSelection(false);
        FmStrategyTrack.PropertyChanged += (_, e) =>
        {
            if (e.Property == IsEnabledProperty && !FmStrategyTrack.IsEnabled && _fmPointer != null) CancelFmStrategyDrag();
        };
    }

    private void ObserveFmSelection()
    {
        if (_fmViewModel != null) _fmViewModel.PropertyChanged -= OnFmSelectionChanged;
        CancelFmStrategyDrag();
        _fmViewModel = DataContext as DailyRecommendViewModel;
        if (_fmViewModel != null) _fmViewModel.PropertyChanged += OnFmSelectionChanged;
        MoveFmThumbToSelection(false);
    }

    private void OnFmSelectionChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName != nameof(DailyRecommendViewModel.SelectedFmSongPoolId)) return;
        if (_fmPointer != null) CancelFmStrategyDrag();
        else MoveFmThumbToSelection(true);
    }

    private double FmSlotHeight => FmStrategySlots.Bounds.Height / 3;
    private int FmSelectedIndex => _fmViewModel?.SelectedFmSongPoolId switch
    {
        PersonalFmSongPoolId.Style => 0,
        PersonalFmSongPoolId.Explore => 2,
        _ => 1
    };

    private void MoveFmThumb(double offset, bool animate)
    {
        if (FmSlotHeight <= 0) return;
        FmStrategyThumb.Height = FmSlotHeight;
        _fmThumbOffset = Math.Clamp(offset, 0, FmSlotHeight * 2);
        _fmThumbTransform.Transitions = animate ? _fmThumbTransitions : null;
        _fmThumbTransform.Y = _fmThumbOffset;
    }

    private void MoveFmThumbToSelection(bool animate)
    {
        if (_fmPointer == null) MoveFmThumb(FmSelectedIndex * FmSlotHeight, animate);
    }

    private void OnFmStrategyPointerPressed(object? sender, PointerPressedEventArgs e)
    {
        if (_fmViewModel == null || _fmPointer != null || !FmStrategyTrack.IsEffectivelyEnabled || FmSlotHeight <= 0) return;
        if (e.Pointer.Type != PointerType.Touch && !e.GetCurrentPoint(FmStrategyTrack).Properties.IsLeftButtonPressed) return;
        FmStrategyTrack.Focus();
        _fmPointer = e.Pointer;
        _fmPointer.Capture(FmStrategyTrack);
        var y = e.GetPosition(FmStrategySlots).Y;
        _fmGrabOffset = y >= _fmThumbOffset && y <= _fmThumbOffset + FmSlotHeight
            ? y - _fmThumbOffset : FmSlotHeight / 2;
        MoveFmThumb(y - _fmGrabOffset, false);
        e.Handled = true;
    }

    private void OnFmStrategyPointerMoved(object? sender, PointerEventArgs e)
    {
        if (_fmPointer?.Id != e.Pointer.Id) return;
        MoveFmThumb(e.GetPosition(FmStrategySlots).Y - _fmGrabOffset, false);
        e.Handled = true;
    }

    private void OnFmStrategyPointerReleased(object? sender, PointerReleasedEventArgs e)
    {
        if (_fmPointer?.Id != e.Pointer.Id) return;
        if (e.Pointer.Type == PointerType.Mouse && e.InitialPressMouseButton != MouseButton.Left) return;
        MoveFmThumb(e.GetPosition(FmStrategySlots).Y - _fmGrabOffset, false);
        var index = FmSlotHeight > 0
            ? (int)Math.Round(_fmThumbOffset / FmSlotHeight, MidpointRounding.AwayFromZero) : FmSelectedIndex;
        _fmPointer = null;
        e.Pointer.Capture(null);
        SelectFmStrategy(Math.Clamp(index, 0, 2));
        e.Handled = true;
    }

    private void OnFmStrategyPointerCaptureLost(object? sender, PointerCaptureLostEventArgs e)
    {
        if (_fmPointer?.Id == e.Pointer.Id) CancelFmStrategyDrag();
    }

    private void CancelFmStrategyDrag()
    {
        var pointer = _fmPointer;
        _fmPointer = null;
        pointer?.Capture(null);
        MoveFmThumbToSelection(false);
    }

    private void OnFmStrategyKeyDown(object? sender, KeyEventArgs e)
    {
        var index = e.Key switch
        {
            Key.Up => Math.Max(0, FmSelectedIndex - 1),
            Key.Down => Math.Min(2, FmSelectedIndex + 1),
            Key.Home => 0,
            Key.End => 2,
            _ => -1
        };
        if (index < 0) return;
        SelectFmStrategy(index);
        e.Handled = true;
    }

    private void SelectFmStrategy(int index)
    {
        if (_fmViewModel == null || !FmStrategyTrack.IsEffectivelyEnabled) { MoveFmThumbToSelection(false); return; }
        var pool = index switch
        {
            0 => PersonalFmSongPoolId.Style,
            2 => PersonalFmSongPoolId.Explore,
            _ => PersonalFmSongPoolId.Taste
        };
        MoveFmThumb(index * FmSlotHeight, true);
        var command = _fmViewModel.ChangePersonalFmSongPoolCommand;
        if (command.CanExecute(pool)) command.Execute(pool);
        else MoveFmThumbToSelection(true);
    }
}
