using System;
using System.Collections.Generic;
using System.IO;
using System.Text.Json;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Presenters;
using Avalonia.Controls.Primitives;
using Avalonia.Controls.Templates;
using Avalonia.Data;
using Avalonia.Media;
using Avalonia.Styling;
using KugouAvaloniaPlayer.Models;
using SukiUI;
using SukiUI.Controls;

namespace KugouAvaloniaPlayer.Services;

public sealed record ThemePresetOption(string Id, string Name, string? FilePath)
{
    public bool IsDefault => string.IsNullOrEmpty(Id);
    public override string ToString() => Name;
}

/// <summary>Default SilverMint theme across Light/Dark modes plus user JSON theme support.</summary>
public static class SilverMintThemeService
{
    public static readonly ThemePresetOption DefaultPreset = new(string.Empty, "银灰薄荷（默认）", null);

    private sealed record ThemePalette(
        Color Primary,
        Color Accent,
        Color WindowBackground,
        Color StrongBackground,
        Color CardBackground,
        Color Border,
        Color Text,
        Color SecondaryText,
        Color SliderTrack,
        Color SvgIcon,
        bool OverrideSurfaces);

    private sealed record ParsedCustomTheme(
        string Name,
        string? BaseTheme,
        ThemePalette Light,
        ThemePalette Dark);

    private static readonly ThemePalette SilverMintLight = new(
        Primary: Color.Parse("#276249"),
        Accent: Color.Parse("#459269"),
        WindowBackground: Color.Parse("#EEF0F1"),
        StrongBackground: Color.Parse("#E3ECE7"),
        CardBackground: Color.Parse("#EBF4EF"),
        Border: Color.Parse("#C3D0C9"),
        Text: Color.Parse("#2E3836"),
        SecondaryText: Color.Parse("#5B6B66"),
        SliderTrack: Color.Parse("#C9D6CF"),
        SvgIcon: Color.Parse("#2E3836"),
        OverrideSurfaces: true);

    private static readonly ThemePalette SilverMintDark = new(
        Primary: Color.Parse("#4CA378"),
        Accent: Color.Parse("#68BE92"),
        WindowBackground: Color.Parse("#121922"),
        StrongBackground: Color.Parse("#18212C"),
        CardBackground: Color.Parse("#1B2531"),
        Border: Color.Parse("#2D3B48"),
        Text: Color.Parse("#EAF2EE"),
        SecondaryText: Color.Parse("#9AB0A6"),
        SliderTrack: Color.Parse("#40FFFFFF"),
        SvgIcon: Color.Parse("#CBE6D8"),
        OverrideSurfaces: false);

    private static Style? CardStyle;
    private static Style? WindowStyle;
    private static Style? CardSurfaceStyle;
    private static Style? SliderStyle;
    private static readonly Dictionary<string, (bool Present, object? Value)> Originals = new();

    public static string UserThemesDirectory =>
        Path.Combine(SimpleAudio.IntegrationProfile.RoamingRoot, "themes");

    public static string BundledThemesDirectory =>
        Path.Combine(AppContext.BaseDirectory, "themes");

    public static IReadOnlyList<ThemePresetOption> DiscoverThemes()
    {
        var list = new List<ThemePresetOption> { DefaultPreset };
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        foreach (var dir in new[] { UserThemesDirectory, BundledThemesDirectory })
        {
            if (!Directory.Exists(dir)) continue;
            string[] files;
            try { files = Directory.GetFiles(dir, "*.json"); }
            catch { continue; }
            Array.Sort(files, StringComparer.OrdinalIgnoreCase);

            foreach (var file in files)
            {
                var id = Path.GetFileName(file);
                if (!seen.Add(id)) continue;
                if (TryParseTheme(file, out var parsed, out _) && parsed != null)
                    list.Add(new ThemePresetOption(id, parsed.Name, file));
            }
        }

        return list;
    }

    public static (ThemePresetOption? Option, string? Error) ImportThemeFile(string sourcePath)
    {
        if (string.IsNullOrWhiteSpace(sourcePath) || !File.Exists(sourcePath))
            return (null, "未找到所选主题文件。");

        if (!TryParseTheme(sourcePath, out var parsed, out var error) || parsed == null)
            return (null, error ?? "主题 JSON 格式无效。");

        try
        {
            Directory.CreateDirectory(UserThemesDirectory);
            var fileName = Path.GetFileName(sourcePath);
            if (!fileName.EndsWith(".json", StringComparison.OrdinalIgnoreCase))
                fileName += ".json";

            var destPath = Path.Combine(UserThemesDirectory, fileName);
            if (!string.Equals(Path.GetFullPath(sourcePath), Path.GetFullPath(destPath), StringComparison.OrdinalIgnoreCase))
                File.Copy(sourcePath, destPath, overwrite: true);

            return (new ThemePresetOption(fileName, parsed.Name, destPath), null);
        }
        catch (Exception ex)
        {
            return (null, $"导入主题失败：{ex.Message}");
        }
    }

    public static void Apply(string theme) =>
        Apply(theme, SettingsManager.Settings.CustomThemeFile);

    public static void Apply(string theme, string? customThemeId, bool applyCustomBaseTheme = false)
    {
        var app = Application.Current;
        if (app == null) return;

        foreach (var (key, original) in Originals)
        {
            if (original.Present) app.Resources[key] = original.Value;
            else app.Resources.Remove(key);
        }
        Originals.Clear();

        if (CardStyle != null) app.Styles.Remove(CardStyle);
        if (WindowStyle != null) app.Styles.Remove(WindowStyle);
        if (CardSurfaceStyle != null) app.Styles.Remove(CardSurfaceStyle);
        if (SliderStyle != null) app.Styles.Remove(SliderStyle);
        CardStyle = null; WindowStyle = null; CardSurfaceStyle = null; SliderStyle = null;

        ParsedCustomTheme? custom = null;
        if (!string.IsNullOrWhiteSpace(customThemeId))
        {
            var path = ResolveThemePath(customThemeId);
            if (path != null)
                TryParseTheme(path, out custom, out _);
        }

        var isDark = theme == AppSettings.ThemeDark ||
                     (theme == AppSettings.ThemeDefault && app.ActualThemeVariant == ThemeVariant.Dark);
        if (applyCustomBaseTheme && custom?.BaseTheme != null)
        {
            if (custom.BaseTheme.Equals("Dark", StringComparison.OrdinalIgnoreCase))
                isDark = true;
            else if (custom.BaseTheme.Equals("Light", StringComparison.OrdinalIgnoreCase))
                isDark = false;
        }

        var palette = custom != null
            ? (isDark ? custom.Dark : custom.Light)
            : (isDark ? SilverMintDark : SilverMintLight);
        var themeName = custom?.Name ?? (isDark ? "银灰薄荷·暗" : "银灰薄荷");

        SukiTheme.GetInstance().ChangeBaseTheme(isDark ? ThemeVariant.Dark : ThemeVariant.Light);
        SukiTheme.GetInstance().ChangeColorTheme(new SukiUI.Models.SukiColorTheme(themeName, palette.Primary, palette.Accent));

        void Set(string key, object value)
        {
            Originals[key] = (app.Resources.TryGetValue(key, out var previous), previous);
            app.Resources[key] = value;
        }

        Set("SoulHeroFadeBrush", BuildHeroFadeBrush(palette.WindowBackground, isDark));
        Set("KugouThemeSvgIconCss", BuildSvgCss(palette.SvgIcon));

        SliderStyle = new Style(selector => selector.OfType<Slider>().Class("Player"));
        SliderStyle.Setters.Add(new Setter(TemplatedControl.BackgroundProperty, new SolidColorBrush(palette.SliderTrack)));
        SliderStyle.Setters.Add(new Setter(TemplatedControl.ForegroundProperty, new SolidColorBrush(palette.Primary)));
        app.Styles.Add(SliderStyle);

        if (!palette.OverrideSurfaces) return;

        Set("SoulThemeBackgroundBrush", new SolidColorBrush(palette.WindowBackground));
        Set("SukiBackground", palette.WindowBackground);
        Set("SukiStrongBackground", palette.StrongBackground);
        Set("SukiCardBackground", palette.CardBackground);
        Set("SukiText", palette.Text);
        Set("SukiLowText", palette.SecondaryText);
        Set("SukiBorderBrush", palette.Border);
        Set("SukiBorder", palette.Border);
        Set("SukiPrimaryColor", palette.Primary);

        var cardBrush = new SolidColorBrush(palette.CardBackground);
        var borderBrush = new SolidColorBrush(palette.Border);

        CardStyle = new Style(selector => selector.OfType<GlassCard>());
        CardStyle.Setters.Add(new Setter(TemplatedControl.BackgroundProperty, cardBrush));
        app.Styles.Add(CardStyle);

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
                var border = new Border
                {
                    Background = cardBrush,
                    BorderBrush = borderBrush,
                    Child = content
                };
                border.Bind(Border.CornerRadiusProperty, new Binding("CornerRadius") { Source = card });
                border.Bind(Border.BorderThicknessProperty, new Binding("BorderThickness") { Source = card });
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
        WindowStyle.Setters.Add(new Setter(TemplatedControl.ForegroundProperty, new SolidColorBrush(palette.Text)));
        app.Styles.Add(WindowStyle);
    }

    private static string? ResolveThemePath(string idOrPath)
    {
        if (Path.IsPathRooted(idOrPath) && File.Exists(idOrPath))
            return idOrPath;

        var fileName = Path.GetFileName(idOrPath);
        var userCandidate = Path.Combine(UserThemesDirectory, fileName);
        if (File.Exists(userCandidate)) return userCandidate;

        var bundledCandidate = Path.Combine(BundledThemesDirectory, fileName);
        if (File.Exists(bundledCandidate)) return bundledCandidate;

        return null;
    }

    private static LinearGradientBrush BuildHeroFadeBrush(Color bg, bool isDark)
    {
        return new LinearGradientBrush
        {
            StartPoint = new RelativePoint(0, 0, RelativeUnit.Relative),
            EndPoint = new RelativePoint(0, 1, RelativeUnit.Relative),
            GradientStops =
            {
                new GradientStop(Color.FromArgb(0x00, bg.R, bg.G, bg.B), 0),
                new GradientStop(Color.FromArgb(isDark ? (byte)0xA0 : (byte)0x38, bg.R, bg.G, bg.B), 0.56),
                new GradientStop(Color.FromArgb(isDark ? (byte)0xFF : (byte)0xF6, bg.R, bg.G, bg.B), 1)
            }
        };
    }

    private static string BuildSvgCss(Color color)
    {
        var hex = $"#{color.R:X2}{color.G:X2}{color.B:X2}";
        return $"* {{ color: {hex}; }} svg[fill]:not([fill='none']), g[fill]:not([fill='none']), path[fill]:not([fill='none']), polygon[fill]:not([fill='none']) {{ fill: {hex}; }} *[stroke]:not([stroke='none']), .o {{ stroke: {hex}; }}";
    }

    private static bool TryParseTheme(string filePath, out ParsedCustomTheme? parsed, out string? error)
    {
        parsed = null;
        error = null;
        try
        {
            var raw = File.ReadAllText(filePath);
            using var doc = JsonDocument.Parse(raw, new JsonDocumentOptions
            {
                CommentHandling = JsonCommentHandling.Skip,
                AllowTrailingCommas = true
            });
            var root = doc.RootElement;
            if (root.ValueKind != JsonValueKind.Object)
            {
                error = "主题根节点必须是 JSON 对象。";
                return false;
            }

            var name = TryGetString(root, "name") ?? Path.GetFileNameWithoutExtension(filePath);
            var baseTheme = TryGetString(root, "baseTheme");

            var hasLight = TryGetObject(root, "light", out var lightEl);
            var hasDark = TryGetObject(root, "dark", out var darkEl);

            int validColors = 0;
            ThemePalette lightPalette;
            ThemePalette darkPalette;

            if (hasLight || hasDark)
            {
                lightPalette = hasLight
                    ? ParsePaletteBlock(lightEl, SilverMintLight, forceSurfaceOverride: true, ref validColors, out error)
                    : SilverMintLight;
                if (error != null) return false;

                darkPalette = hasDark
                    ? ParsePaletteBlock(darkEl, SilverMintDark, forceSurfaceOverride: HasSurfaceKeys(darkEl), ref validColors, out error)
                    : SilverMintDark with { Primary = lightPalette.Accent, Accent = lightPalette.Accent };
                if (error != null) return false;
            }
            else
            {
                var isDarkBase = string.Equals(baseTheme, "Dark", StringComparison.OrdinalIgnoreCase);
                var baseDefault = isDarkBase ? SilverMintDark : SilverMintLight;
                var flat = ParsePaletteBlock(root, baseDefault, forceSurfaceOverride: !isDarkBase || HasSurfaceKeys(root), ref validColors, out error);
                if (error != null) return false;
                lightPalette = isDarkBase ? SilverMintLight : flat;
                darkPalette = isDarkBase ? flat : (SilverMintDark with { Primary = flat.Accent, Accent = flat.Accent });
            }

            if (validColors == 0)
            {
                error = "主题文件中未检测到任何有效的颜色字段（如 primaryColor、cardBackground）。";
                return false;
            }

            parsed = new ParsedCustomTheme(name.Trim(), baseTheme, lightPalette, darkPalette);
            return true;
        }
        catch (JsonException ex)
        {
            error = $"JSON 语法错误（第 {ex.LineNumber + 1} 行）：{ex.Message}";
            return false;
        }
        catch (Exception ex)
        {
            error = $"读取主题文件失败：{ex.Message}";
            return false;
        }
    }

    private static bool HasSurfaceKeys(JsonElement el)
    {
        foreach (var prop in el.EnumerateObject())
        {
            if (prop.Name.Equals("windowBackground", StringComparison.OrdinalIgnoreCase) ||
                prop.Name.Equals("cardBackground", StringComparison.OrdinalIgnoreCase) ||
                prop.Name.Equals("textColor", StringComparison.OrdinalIgnoreCase))
                return true;
        }
        return false;
    }

    private static ThemePalette ParsePaletteBlock(
        JsonElement el,
        ThemePalette fallback,
        bool forceSurfaceOverride,
        ref int validColors,
        out string? error)
    {
        error = null;
        int localValid = 0;
        Color Read(string key, Color defaultColor)
        {
            var str = TryGetString(el, key);
            if (string.IsNullOrWhiteSpace(str)) return defaultColor;
            if (!Color.TryParse(str.Trim(), out var c))
                throw new FormatException($"字段 \"{key}\" 的颜色值 \"{str}\" 无效，请使用 #RRGGBB 或 #AARRGGBB 格式。");
            localValid++;
            return c;
        }

        try
        {
            var primary = Read("primaryColor", fallback.Primary);
            var accent = Read("accentColor", primary != fallback.Primary ? primary : fallback.Accent);
            var windowBg = Read("windowBackground", fallback.WindowBackground);
            var cardBg = Read("cardBackground", fallback.CardBackground);
            var strongBg = Read("strongBackground", cardBg != fallback.CardBackground ? cardBg : fallback.StrongBackground);
            var border = Read("borderColor", fallback.Border);
            var text = Read("textColor", fallback.Text);
            var secondaryText = Read("secondaryTextColor", fallback.SecondaryText);
            var sliderTrack = Read("sliderTrackColor", fallback.SliderTrack);
            var svgIcon = Read("svgIconColor", text != fallback.Text ? text : fallback.SvgIcon);
            validColors += localValid;

            return new ThemePalette(
                primary, accent, windowBg, strongBg, cardBg, border, text, secondaryText, sliderTrack, svgIcon, forceSurfaceOverride);
        }
        catch (FormatException ex)
        {
            error = ex.Message;
            return fallback;
        }
    }

    private static string? TryGetString(JsonElement obj, string name)
    {
        foreach (var prop in obj.EnumerateObject())
        {
            if (prop.Name.Equals(name, StringComparison.OrdinalIgnoreCase) && prop.Value.ValueKind == JsonValueKind.String)
                return prop.Value.GetString();
        }
        return null;
    }

    private static bool TryGetObject(JsonElement obj, string name, out JsonElement result)
    {
        foreach (var prop in obj.EnumerateObject())
        {
            if (prop.Name.Equals(name, StringComparison.OrdinalIgnoreCase) && prop.Value.ValueKind == JsonValueKind.Object)
            {
                result = prop.Value;
                return true;
            }
        }
        result = default;
        return false;
    }
}
