using System.Collections.Generic;
using Avalonia;
using Avalonia.Media;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Controls.Presenters;
using Avalonia.Controls.Templates;
using Avalonia.Data;
using SukiUI.Controls;
using Avalonia.Styling;
using KugouAvaloniaPlayer.Models;
using SukiUI;

namespace KugouAvaloniaPlayer.Services;

/// <summary>Optional palette overlay; removing it restores the upstream Suki theme.</summary>
public static class SilverMintThemeService
{
    private static SukiUI.Models.SukiColorTheme? PreviousAccent;
    private static Style? CardStyle;
    private static Style? WindowStyle;
    private static Style? CardSurfaceStyle;
    private static readonly Dictionary<string, (bool Present, object? Value)> Originals = new();

    public static void Apply(string theme)
    {
        var app = Application.Current;
        if (app == null) return;
        if (PreviousAccent != null) { SukiTheme.GetInstance().ChangeColorTheme(PreviousAccent); PreviousAccent = null; }
        foreach (var (key, original) in Originals)
        {
            if (original.Present) app.Resources[key] = original.Value;
            else app.Resources.Remove(key);
        }
        Originals.Clear();
        if (CardStyle != null) app.Styles.Remove(CardStyle);
        if (WindowStyle != null) app.Styles.Remove(WindowStyle);
        if (CardSurfaceStyle != null) app.Styles.Remove(CardSurfaceStyle);
        CardStyle = null; WindowStyle = null; CardSurfaceStyle = null;
        var mint = theme == AppSettings.ThemeSilverMint;
        if (mint || theme == AppSettings.ThemeLight)
            SukiTheme.GetInstance().ChangeBaseTheme(ThemeVariant.Light);
        else if (theme == AppSettings.ThemeDark)
            SukiTheme.GetInstance().ChangeBaseTheme(ThemeVariant.Dark);
        if (!mint) return;
        PreviousAccent = SukiTheme.GetInstance().ActiveColorTheme;
        SukiTheme.GetInstance().ChangeColorTheme(new SukiUI.Models.SukiColorTheme("银灰薄荷", Color.Parse("#276249"), Color.Parse("#459269")));

        void Set(string key, object value)
        {
            Originals[key] = (app.Resources.TryGetValue(key, out var previous), previous);
            app.Resources[key] = value;
        }
        void Brush(string key, string color) => Set(key, new SolidColorBrush(Color.Parse(color)));
        Brush("SoulThemeBackgroundBrush", "#EEF0F1");
        Set("SukiCardBackground", Color.Parse("#EBF4EF"));
        Set("SukiText", Color.Parse("#2E3836"));
        Set("SukiLowText", Color.Parse("#5B6B66"));
        Set("SukiBorderBrush", Color.Parse("#C3D0C9"));
        Set("SukiPrimaryColor", Color.Parse("#276249"));
        CardStyle = new Style(selector => selector.OfType<GlassCard>());
        CardStyle.Setters.Add(new Setter(TemplatedControl.BackgroundProperty, new SolidColorBrush(Color.Parse("#EBF4EF"))));
        app.Styles.Add(CardStyle);
        // Suki's opaque glass surface paints a fixed white layer over Background.
        // Replace only opaque card templates while this palette is active; keep
        // translucent interactive controls on the upstream template.
        CardSurfaceStyle = new Style(selector => selector.OfType<GlassCard>().PropertyEquals(GlassCard.IsOpaqueProperty, true));
        CardSurfaceStyle.Setters.Add(new Setter(TemplatedControl.TemplateProperty,
            new FuncControlTemplate<GlassCard>((card, names) =>
            {
                var root = new Grid { Name = "RootPanel" };
                names.Register("RootPanel", root);
                var content = new ContentPresenter();
                content.Bind(ContentPresenter.ContentProperty, new Binding("Content") { Source = card });
                content.Bind(ContentPresenter.ContentTemplateProperty, new Binding("ContentTemplate") { Source = card });
                content.Bind(ContentPresenter.PaddingProperty, new Binding("Padding") { Source = card });
                var border = new Border { Background = new SolidColorBrush(Color.Parse("#EBF4EF")),
                    BorderBrush = new SolidColorBrush(Color.Parse("#C3D0C9")), Child = content };
                border.Bind(Border.CornerRadiusProperty, new Binding("CornerRadius") { Source = card });
                border.Bind(Border.BorderThicknessProperty, new Binding("BorderThickness") { Source = card });
                // Preserve Suki's required template parts for animation handlers.
                // The opaque palette surface is above its decorative glass layers.
                var light = new Border { Name = "PART_BorderCardLight" };
                var dark = new Border { Name = "PART_BorderCardDark" };
                var clip = new Border { Name = "PART_ClipBorder", ClipToBounds = true, Child = border };
                clip.Bind(Border.CornerRadiusProperty, new Binding("CornerRadius") { Source = card });
                names.Register("PART_BorderCardLight", light);
                names.Register("PART_BorderCardDark", dark);
                names.Register("PART_ClipBorder", clip);
                root.Children.Add(light); root.Children.Add(dark); root.Children.Add(clip);
                return root;
            })));
        app.Styles.Add(CardSurfaceStyle);
        WindowStyle = new Style(selector => selector.OfType<Window>());
        WindowStyle.Setters.Add(new Setter(TemplatedControl.ForegroundProperty, new SolidColorBrush(Color.Parse("#2E3836"))));
        app.Styles.Add(WindowStyle);
    }
}
