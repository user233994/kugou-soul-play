using System;
using System.Linq;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.VisualTree;
using KugouAvaloniaPlayer.Services;

namespace KugouAvaloniaPlayer.Controls;

/// <summary>
/// A playback-only slider: capture press/drag across the entire hit area, preview immediately,
/// and commit a single seek on release. Ordinary volume/settings sliders remain unchanged.
/// </summary>
public sealed class PlaybackSeekSlider : Slider
{
    public static readonly StyledProperty<PlaybackSeekController?> SeekControllerProperty =
        AvaloniaProperty.Register<PlaybackSeekSlider, PlaybackSeekController?>(nameof(SeekController));

    public PlaybackSeekController? SeekController
    {
        get => GetValue(SeekControllerProperty);
        set => SetValue(SeekControllerProperty, value);
    }

    protected override Type StyleKeyOverride => typeof(Slider);
    private IPointer? _pointer;
    private PlaybackSeekController? _gestureController;
    private double _grabOffset;

    public PlaybackSeekSlider()
    {
        // Tunnel before the template's RepeatButtons/Thumb handle the pointer.
        AddHandler(PointerPressedEvent, OnSeekPressed, RoutingStrategies.Tunnel, handledEventsToo: true);
        AddHandler(PointerMovedEvent, OnSeekMoved, RoutingStrategies.Tunnel, handledEventsToo: true);
        AddHandler(PointerReleasedEvent, OnSeekReleased, RoutingStrategies.Tunnel, handledEventsToo: true);
        AddHandler(PointerCaptureLostEvent, OnSeekCaptureLost, RoutingStrategies.Direct, handledEventsToo: true);
    }

    private void OnSeekPressed(object? sender, PointerPressedEventArgs e)
    {
        if (!IsEffectivelyEnabled || SeekController is not { } controller || Maximum <= Minimum || _pointer != null)
            return;
        if (e.Pointer.Type == PointerType.Mouse && !e.GetCurrentPoint(this).Properties.IsLeftButtonPressed)
            return;
        controller.SetDuration(Maximum);
        controller.BeginDrag();
        if (!controller.IsDragging) return;
        var position = e.GetPosition(this);
        var thumb = e.Source as Thumb ?? (e.Source as Visual)?.FindAncestorOfType<Thumb>();
        _grabOffset = thumb != null ? Value - ValueAtPoint(position) : 0;
        _pointer = e.Pointer;
        _gestureController = controller;
        controller.Changed += OnGestureControllerChanged;
        PseudoClasses.Set(":pressed", true);
        e.Pointer.Capture(this);
        Preview(position);
        e.Handled = true;
        e.PreventGestureRecognition();
        Focus();
    }

    private void OnSeekMoved(object? sender, PointerEventArgs e)
    {
        if (_pointer?.Id != e.Pointer.Id) return;
        if (_gestureController?.IsDragging != true) { CancelGesture(); return; }
        Preview(e.GetPosition(this));
        e.Handled = true;
    }

    private void OnSeekReleased(object? sender, PointerReleasedEventArgs e)
    {
        if (_pointer?.Id != e.Pointer.Id) return;
        if (e.Pointer.Type == PointerType.Mouse && e.InitialPressMouseButton != MouseButton.Left) return;
        if (_gestureController?.IsDragging != true) { CancelGesture(); return; }
        Preview(e.GetPosition(this));
        var pointer = _pointer;
        var controller = _gestureController;
        _pointer = null; // Releasing capture must not cancel the committed target.
        _gestureController = null;
        controller.Changed -= OnGestureControllerChanged;
        PseudoClasses.Set(":pressed", false);
        pointer.Capture(null);
        controller.CommitDrag();
        e.Handled = true;
    }

    private void OnSeekCaptureLost(object? sender, PointerCaptureLostEventArgs e)
    {
        if (_pointer?.Id != e.Pointer.Id) return;
        var controller = _gestureController;
        _pointer = null;
        _gestureController = null;
        if (controller != null) controller.Changed -= OnGestureControllerChanged;
        PseudoClasses.Set(":pressed", false);
        controller?.CancelDrag();
    }

    private void CancelGesture()
    {
        var pointer = _pointer;
        var controller = _gestureController;
        _pointer = null;
        _gestureController = null;
        if (controller != null) controller.Changed -= OnGestureControllerChanged;
        PseudoClasses.Set(":pressed", false);
        pointer?.Capture(null);
        controller?.CancelDrag();
    }

    private void OnGestureControllerChanged()
    {
        if (_pointer != null && _gestureController?.IsDragging != true) CancelGesture();
    }

    protected override void OnPropertyChanged(AvaloniaPropertyChangedEventArgs change)
    {
        // The captured controller, not the new property value, owns the old gesture.
        if (change.Property == SeekControllerProperty ||
            (change.Property == IsEffectivelyEnabledProperty && !IsEffectivelyEnabled))
            CancelGesture();
        base.OnPropertyChanged(change);
    }

    protected override void OnDetachedFromVisualTree(VisualTreeAttachmentEventArgs e)
    {
        CancelGesture();
        base.OnDetachedFromVisualTree(e);
    }

    private void Preview(Point point)
    {
        var value = Math.Clamp(ValueAtPoint(point) + _grabOffset, Minimum, Maximum);
        // SetCurrentValue preserves the one-way display binding while the controller
        // notifies all the other time labels/seek bars of the same preview.
        SetCurrentValue(ValueProperty, value);
        _gestureController?.Preview(value);
    }

    private double ValueAtPoint(Point point)
    {
        var thumb = this.GetVisualDescendants().OfType<Thumb>().FirstOrDefault();
        var halfThumb = (thumb?.Bounds.Width ?? 12) / 2;
        var usable = Math.Max(1, Bounds.Width - 2 * halfThumb);
        var ratio = Math.Clamp((point.X - halfThumb) / usable, 0, 1);
        if (IsDirectionReversed) ratio = 1 - ratio;
        return Minimum + ratio * (Maximum - Minimum);
    }

    protected override void OnKeyDown(KeyEventArgs e)
    {
        var before = Value;
        base.OnKeyDown(e);
        if (Value != before)
        {
            SeekController?.SetDuration(Maximum);
            SeekController?.RequestSeek(Value);
        }
    }
}
