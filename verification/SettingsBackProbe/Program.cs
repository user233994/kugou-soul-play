using System.Diagnostics;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Security.Cryptography;
using System.Text.Json;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Markup.Xaml.Styling;
using Avalonia.Styling;
using Avalonia.Threading;
using Avalonia.VisualTree;
using KugouAvaloniaPlayer.Controls;
using KugouAvaloniaPlayer.Converters;
using KugouAvaloniaPlayer.Services;
using KugouAvaloniaPlayer.ViewModels;
using KugouAvaloniaPlayer.Views;
using SukiUI;

internal static class Program {
    [STAThread] private static void Main(string[] args) {
        var output = Path.GetFullPath(args[0]);
        AppBuilder.Configure<ProbeApp>().UsePlatformDetect().SetupWithoutStarting();
        // No production constructors/startup/services run: this only tests compiled
        // view layout and the real existing back command with a private navigation stack.
        var navigation = new NavigationService();
        var main = (MainWindowViewModel)RuntimeHelpers.GetUninitializedObject(typeof(MainWindowViewModel));
        typeof(MainWindowViewModel).GetField("_navigationService",BindingFlags.Instance|BindingFlags.NonPublic)!.SetValue(main,navigation);
        var page = new SettingView { DataContext = null };
        var window = new ProbeWindow {
            Width = 900, Height = 620, Position = new PixelPoint(-24000,-24000),
            ShowInTaskbar = false, WindowDecorations = WindowDecorations.None,
            Content = page, DataContext = main
        };
        var cases = new List<object>();
        try {
            window.Show(); Pump();
            var button = page.GetVisualDescendants().OfType<Button>().Single(b => b.GetVisualDescendants().OfType<TextBlock>().Any(t=>t.Text=="返回"));
            var scroller = page.GetVisualDescendants().OfType<ScrollViewer>().Single(s => s.Content is StackPanel);
            var old = button.GetVisualAncestors().OfType<ScrollViewer>().Any();
            // Keep the actual compiled scroll region; add only a local filler so
            // every theme/size can exercise a genuinely scrolled viewport.
            var content = (StackPanel)scroller.Content!;
            content.Children.Add(new Border { Height = 2400, IsHitTestVisible = false });
            var testedOld = false;
            foreach (var theme in new[]{ThemeVariant.Light,ThemeVariant.Dark}) {
                window.RequestedThemeVariant=theme;
                foreach (var size in new[]{(900d,620d),(800d,600d),(1100d,720d)}) {
                    window.Width=size.Item1;window.Height=size.Item2;
                    window.UpdateLayout();Pump();
                    scroller.Offset=new Vector(0,0);window.UpdateLayout();Pump();
                    var first=button.TranslatePoint(new Point(0,0),page)!.Value;
                    scroller.ScrollToEnd();window.UpdateLayout();Pump();
                    var last=button.TranslatePoint(new Point(0,0),page)!.Value;
                    Check(scroller.Offset.Y>100,"must actually scroll settings");
                    var inside=last.Y>=0 && last.Y+button.Bounds.Height<=page.Bounds.Height;
                    if(old) {
                        Check(last.Y<0,"old back button must leave the visible page after scrolling");
                        cases.Add(new {name="old compiled settings header disappears in scroll",offset=scroller.Offset.Y,beforeY=first.Y,afterY=last.Y,passed=true});
                        testedOld=true;break;
                    }
                    Check(!button.GetVisualAncestors().OfType<ScrollViewer>().Any(),"back must not belong to a scrolling ancestor");
                    Check(Math.Abs(first.Y-last.Y)<.01 && inside,"back button moved out of viewport");
                    Check(button.Command!=null && ReferenceEquals(button.Command,main.NavigateBackCommand),"real parent navigation command binding failed");
                    var root=new DummyPage("previous page");var settings=new DummyPage("settings");
                    navigation.NavigateRoot(root);navigation.Navigate(settings);
                    Check(ReferenceEquals(navigation.CurrentPage,settings),"settings was not current");
                    var p=new Avalonia.Input.Pointer(1,PointerType.Mouse,true);
                    var at=button.TranslatePoint(new Point(button.Bounds.Width/2,button.Bounds.Height/2),window)!.Value;
                    button.RaiseEvent(new PointerPressedEventArgs(button,p,window,at,1,
                        new PointerPointProperties(RawInputModifiers.LeftMouseButton,PointerUpdateKind.LeftButtonPressed),KeyModifiers.None,1));
                    button.RaiseEvent(new PointerReleasedEventArgs(button,p,window,at,2,
                        new PointerPointProperties(RawInputModifiers.None,PointerUpdateKind.LeftButtonReleased),KeyModifiers.None,MouseButton.Left));
                    Pump();
                    Check(ReferenceEquals(navigation.CurrentPage,root),"native button pointer did not return to previous page");
                    Check(!navigation.CanGoBack,"button returned more or less than one history entry");
                    cases.Add(new {name="fixed settings header + native back click",theme=theme.ToString(),width=size.Item1,height=size.Item2,
                        scrollOffset=scroller.Offset.Y,buttonY=last.Y,buttonHeight=button.Bounds.Height,realCommandBound=true,passed=true});
                }
                if(testedOld)break;
            }
            File.WriteAllText(output,JsonSerializer.Serialize(new {passed=true,oldView=testedOld,noNetwork=true,noPlayerOrServicesCreated=true,
                componentWindowOnly=true,noGlobalInput=true,appAssembly=typeof(SettingView).Assembly.Location,
                appSha256=Convert.ToHexString(SHA256.HashData(File.ReadAllBytes(typeof(SettingView).Assembly.Location))).ToLowerInvariant(),cases},
                new JsonSerializerOptions {WriteIndented=true}));
            Console.WriteLine($"PASS compiled settings view: {(testedOld?"old scroll-away reproduced":"fixed header remains visible and real navigation back pointer works")} ({cases.Count} cases)");
        } finally {window.Close();Pump();}
    }
    private static void Check(bool condition,string message){if(!condition)throw new InvalidOperationException(message);}
    private static void Pump()=>Dispatcher.UIThread.RunJobs();
}
sealed class ProbeWindow:KugouWindow {public ProbeWindow(){TransparencyLevelHint=[WindowTransparencyLevel.None];}}
sealed class DummyPage(string name):PageViewModelBase {
    public override string DisplayName=>name;public override string Icon=>string.Empty;
}
sealed class ProbeApp:Application {
    public override void Initialize(){
        Styles.Add(new SukiTheme());
        Resources["NowPlayingBackgroundSourceConverter"]=new NowPlayingBackgroundSourceConverter();
        Resources["CloseBehaviorConverter"]=new CloseBehaviorConverter();
        Resources["PlaybackQualityDisplayConverter"]=new PlaybackQualityDisplayConverter();
        foreach(var style in new[]{"SliderPlayer","GorgeousThemeSwitch","ThemeSvgIconStyles","SegmentedStyles"})
            Styles.Add(new StyleInclude(new Uri("avares://KugouAvaloniaPlayer/")){Source=new Uri($"avares://KugouAvaloniaPlayer/Styles/{style}.axaml")});
    }
}
