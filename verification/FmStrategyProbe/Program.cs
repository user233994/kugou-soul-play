using System.Diagnostics;
using System.Net;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Nodes;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Markup.Xaml.Styling;
using Avalonia.Media;
using Avalonia.Media.Imaging;
using Avalonia.Styling;
using Avalonia.Threading;
using Avalonia.VisualTree;
using KuGou.Net.Clients;
using KuGou.Net.Infrastructure.Http;
using KuGou.Net.Protocol.Raw;
using KuGou.Net.Protocol.Session;
using KuGou.Net.Protocol.Transport;
using KugouAvaloniaPlayer.Models;
using KugouAvaloniaPlayer.Services;
using KugouAvaloniaPlayer.ViewModels;
using KugouAvaloniaPlayer.Views;
using Microsoft.Extensions.Logging.Abstractions;
using SukiUI;
using SukiUI.Toasts;

internal static class Program {
    private static readonly List<object> Cases=new();
    [STAThread] private static void Main(string[] args) {
        var output=Path.GetFullPath(args[0]);var previews=Path.GetDirectoryName(output)!;
        Directory.CreateDirectory(previews);
        AppBuilder.Configure<ProbeApp>().UsePlatformDetect().SetupWithoutStarting();
        if (args.Contains("--preview")) { ShowInteractivePreview(output); return; }
        var session=new KgSessionManager(new CookieContainer());session.UpdateAuth("123","offline-test-token","0","",null);
        var transport=new LocalTransport();var client=new RecommendClient(new RawDiscoveryApi(transport),session);
        using var fm=new PersonalFmService(client,NullLogger<PersonalFmService>.Instance);
        var modes=new[]{PersonalFmMode.Normal,PersonalFmMode.Small,PersonalFmMode.Peak};
        var pools=new[]{PersonalFmSongPoolId.Style,PersonalFmSongPoolId.Taste,PersonalFmSongPoolId.Explore};
        foreach(var mode in modes)foreach(var pool in pools) {
            var first=transport.Requests.Count;
            var songs=fm.FetchPreviewAsync(mode,pool).GetAwaiter().GetResult();
            Check(songs.Count==5,"real parsed FM preview should return five unique local fixtures");
            Check(transport.Requests.Count==first+1,"one endpoint request per preview");
            AssertRequest(transport.Requests[^1],mode,pool,"play");
            var start=fm.StartAsync(songs,mode,pool).GetAwaiter().GetResult();
            Check(start!=null&&fm.CurrentMode==mode&&fm.CurrentSongPoolId==pool,"session lost the selected combination");
            AssertRequest(transport.Requests[^1],mode,pool,"play");
            var next=fm.PlayNextAsync(25,false,false).GetAwaiter().GetResult();
            Check(next.Success,"existing FM next/refill path failed");AssertRequest(transport.Requests[^1],mode,pool,"play");
            var dislike=fm.DislikeCurrentAsync().GetAwaiter().GetResult();
            Check(dislike.Success,"existing dislike/refill path failed");AssertRequest(transport.Requests[^1],mode,pool,"garbage");
            Check(fm.CurrentSongPoolId==pool&&fm.CurrentMode==mode,"feedback changed the current strategy");
            Cases.Add(new{name="real preview/session/next/dislike request combination",mode=PersonalFmPresentation.GetModeApiValue(mode),songPoolId=(int)pool,passed=true});
            fm.Clear();
        }
        var player=(PlayerViewModel)RuntimeHelpers.GetUninitializedObject(typeof(PlayerViewModel));
        typeof(PlayerViewModel).GetField("_personalFmService",BindingFlags.NonPublic|BindingFlags.Instance)!.SetValue(player,fm);
        using var vm=new DailyRecommendViewModel(client,player,null!,session,new SukiToastManager(),NullLogger<DailyRecommendViewModel>.Instance);
        var view=new DailyRecommendView{DataContext=vm};
        var window=new Window{Width=1000,Height=660,Position=new PixelPoint(-24000,-24000),ShowActivated=false,ShowInTaskbar=false,WindowDecorations=WindowDecorations.None,Content=view};
        try {
            window.Show();Layout(window);
            var track=view.FindControl<Border>("FmStrategyTrack") ?? throw new InvalidOperationException("missing track");
            var slots=view.FindControl<Grid>("FmStrategySlots") ?? throw new InvalidOperationException("missing slots");
            var thumb=view.FindControl<Border>("FmStrategyThumb") ?? throw new InvalidOperationException("missing thumb");
            var panel=view.FindControl<Border>("PersonalFmPanel") ?? throw new InvalidOperationException("missing radio panel");
            Check(track.GetVisualAncestors().Contains(panel),"selector must be INSIDE the radio card");
            Check(view.GetVisualDescendants().OfType<Border>().Count(b=>b.Classes.Contains("daily-fm-panel"))==1,"do not create another floating radio-style rectangle");
            Near(thumb.Bounds.Height,slots.Bounds.Height/3);
            Check(track.CornerRadius.TopLeft>=track.Bounds.Width/2&&thumb.CornerRadius.TopLeft>=thumb.Bounds.Width/2,"track/thumb must have stadium ends");
            foreach(var theme in new[]{ThemeVariant.Light,ThemeVariant.Dark}) {
                window.RequestedThemeVariant=theme;
                foreach(var size in new[]{(1000d,660d),(800d,600d),(600d,600d)}) {
                    window.Width=size.Item1;window.Height=size.Item2;Layout(window);Wait(50);
                    var panelPoint=panel.TranslatePoint(default,view)!.Value;
                    var trackPoint=track.TranslatePoint(default,view)!.Value;
                    Check(panelPoint.X>=0&&panelPoint.X+panel.Bounds.Width<=view.Bounds.Width+.1,"radio card overflows narrow page");
                    Check(trackPoint.X>=panelPoint.X&&trackPoint.Y>=panelPoint.Y,"slider isn't inside radio");
                    Near(thumb.Bounds.Height,slots.Bounds.Height/3);
                    Cases.Add(new{name="one card/stadium track responsive layout",theme=theme.ToString(),width=size.Item1,height=size.Item2,cardWidth=panel.Bounds.Width,passed=true});
                    if(size.Item1==1000) {
                        vm.SelectedFmSongPoolId=PersonalFmSongPoolId.Taste;Wait(220);Layout(window);
                        using var image=new RenderTargetBitmap(new PixelSize((int)window.Width,(int)window.Height));image.Render(view);
                        using var imageFile=File.Create(Path.Combine(previews,$"fm-track-{theme.ToString().ToLowerInvariant()}.png")); image.Save(imageFile, PngBitmapEncoderOptions.Default);
                    }
                }
            }
            window.Width=1000;window.Height=660;Layout(window);window.RequestedThemeVariant=ThemeVariant.Light;
            foreach(var mode in modes) {
                vm.ChangePersonalFmModeCommand.Execute(mode);Until(()=>!vm.IsFmLoading,"mode update");
                foreach(var pool in pools) {
                    var index=Array.IndexOf(pools,pool);var prior=vm.SelectedFmSongPoolId;var before=transport.Requests.Count;
                    Click(index);Until(()=>!vm.IsFmLoading,"strategy update");Wait(220);
                    Check(vm.SelectedFmMode==mode&&vm.SelectedFmSongPoolId==pool,"clicked strategy lost the inner FM mode");
                    Near(Transform().Y,index*Slot());
                    if(prior!=pool)Check(transport.Requests.Count==before+1,"strategy click must issue exactly one request");
                    Check(vm.FmCardTagline==PersonalFmPresentation.GetModeLabel(mode)+" · "+PersonalFmPresentation.GetSongPoolLabel(pool),"combination label is stale");
                    AssertRequest(transport.Requests[^1],mode,pool,"play");
                    Cases.Add(new{name="native click preserves mode and sends exact combination",mode=mode.ToString(),pool=(int)pool,passed=true});
                }
            }
            vm.SelectedFmSongPoolId=PersonalFmSongPoolId.Taste;Wait(220);
            var mouse=new Avalonia.Input.Pointer(500,PointerType.Mouse,true);var n=transport.Requests.Count;
            var startY=Slot()*1.5;Press(mouse,startY);Move(mouse,startY+Slot()*.35);
            Near(Transform().Y,Slot()*1.35);Check(vm.SelectedFmSongPoolId==PersonalFmSongPoolId.Taste&&transport.Requests.Count==n,"drag preview must not fetch on every movement");
            Move(mouse,Slot()*2.5);Near(Transform().Y,Slot()*2);Release(mouse,Slot()*2.5);
            Until(()=>!vm.IsFmLoading,"drag release");Wait(220);Check(vm.SelectedFmSongPoolId==PersonalFmSongPoolId.Explore,"drag did not snap to exploration");
            Check(transport.Requests.Count==n+1&&mouse.Captured==null,"drag must submit once and release capture");
            Cases.Add(new{name="single grey thumb tracks drag before a single release request",passed=true});

            vm.SelectedFmSongPoolId=PersonalFmSongPoolId.Taste;Wait(220);n=transport.Requests.Count;
            Press(mouse,Slot()*1.5);Move(mouse,-60);Near(Transform().Y,0);mouse.Capture(null);Wait(50);
            Near(Transform().Y,Slot());Check(vm.SelectedFmSongPoolId==PersonalFmSongPoolId.Taste&&transport.Requests.Count==n,"lost capture must cancel without fetching");
            Cases.Add(new{name="capture loss cancels slider and restores selected strategy",passed=true});
            Press(mouse,Slot()*1.5);Move(mouse,300);Release(mouse,300);Until(()=>!vm.IsFmLoading,"outside release");Wait(220);Near(Transform().Y,Slot()*2);
            Check(vm.SelectedFmSongPoolId==PersonalFmSongPoolId.Explore,"out-of-bounds release wasn't clamped");Cases.Add(new{name="drag outside stadium stays captured and clamps",passed=true});
            n=transport.Requests.Count;var right=new Avalonia.Input.Pointer(501,PointerType.Mouse,true);
            track.RaiseEvent(new PointerPressedEventArgs(track,right,window,Root(Slot()/2),1,new PointerPointProperties(RawInputModifiers.RightMouseButton,PointerUpdateKind.RightButtonPressed),KeyModifiers.None,1));Pump();
            Check(right.Captured==null&&transport.Requests.Count==n,"right mouse cannot change strategy");Cases.Add(new{name="right mouse is ignored",passed=true});

            vm.SelectedFmSongPoolId=PersonalFmSongPoolId.Taste;Wait(220);transport.BlockNext=true;n=transport.Requests.Count;Click(0);Pump();
            Check(vm.IsFmLoading&&!track.IsEffectivelyEnabled,"loading must disable repeated strategy interactions");
            Click(2);Check(transport.Requests.Count==n+1&&vm.SelectedFmSongPoolId==PersonalFmSongPoolId.Style,"disabled track sent another request");
            transport.Unblock();Until(()=>!vm.IsFmLoading,"pending local response");Wait(220);Near(Transform().Y,0);
            Cases.Add(new{name="pending request disables edits until completion",passed=true});
            vm.SelectedFmSongPoolId=PersonalFmSongPoolId.Taste;Wait(220);SendKey(Key.End);Until(()=>!vm.IsFmLoading,"keyboard end");Wait(220);
            Check(vm.SelectedFmSongPoolId==PersonalFmSongPoolId.Explore,"keyboard end must choose explore");
            SendKey(Key.Home);Until(()=>!vm.IsFmLoading,"keyboard home");Wait(220);Check(vm.SelectedFmSongPoolId==PersonalFmSongPoolId.Style,"keyboard home must choose style");
            Cases.Add(new{name="keyboard home/end support",passed=true});
            var selected=vm.SelectedFmSongPoolId;n=transport.Requests.Count;Press(mouse,Slot()/2);Move(mouse,200);window.Content=null;Pump();
            Check(mouse.Captured==null&&vm.SelectedFmSongPoolId==selected&&transport.Requests.Count==n,"detaching view must cancel without changing strategy");
            window.Content=view;Layout(window);vm.SelectedFmSongPoolId=PersonalFmSongPoolId.Explore;Wait(220);Near(Transform().Y,Slot()*2);
            Cases.Add(new{name="detaching/reopening cancels gesture and reobserves selection",passed=true});

            session.Logout();Until(()=>!vm.IsFmLoading,"logged out");n=transport.Requests.Count;Click(1);Wait(50);
            Check(!vm.CanUsePersonalFm&&transport.Requests.Count==n,"logged-out selection must never call the API");
            Check(vm.FmCardTagline.Contains("根据口味"),"logged-out selection label should update");
            Cases.Add(new{name="logged-out choice previews without any request",passed=true});
            var report=new{passed=true,noNetwork=true,noSoundDeviceOpened=true,noProductionStartup=true,componentWindowOnly=true,noGlobalInput=true,
                appAssembly=typeof(DailyRecommendView).Assembly.Location,appSha256=Hash(typeof(DailyRecommendView).Assembly.Location),
                apiAssembly=typeof(RecommendClient).Assembly.Location,apiSha256=Hash(typeof(RecommendClient).Assembly.Location),
                cases=Cases,requestCount=transport.Requests.Count};
            File.WriteAllText(output,JsonSerializer.Serialize(report,new JsonSerializerOptions{WriteIndented=true}));
            Console.WriteLine($"PASS FM strategy: {Cases.Count} cases, 9 parameter combinations, one stadium thumb, native click/drag/cancel, no network/audio");
            return;

            double Slot()=>slots.Bounds.Height/3;
            TranslateTransform Transform()=>(TranslateTransform)thumb.RenderTransform!;
            Point Root(double y)=>slots.TranslatePoint(new Point(slots.Bounds.Width/2,y),window)!.Value;
            void Press(IPointer pointer,double y){track.RaiseEvent(new PointerPressedEventArgs(track,pointer,window,Root(y),1,new PointerPointProperties(RawInputModifiers.LeftMouseButton,PointerUpdateKind.LeftButtonPressed),KeyModifiers.None,1));Pump();}
            void Move(IPointer pointer,double y){track.RaiseEvent(new PointerEventArgs(InputElement.PointerMovedEvent,track,pointer,window,Root(y),2,new PointerPointProperties(RawInputModifiers.LeftMouseButton,PointerUpdateKind.Other),KeyModifiers.None));Pump();}
            void Release(IPointer pointer,double y){track.RaiseEvent(new PointerReleasedEventArgs(track,pointer,window,Root(y),3,new PointerPointProperties(RawInputModifiers.None,PointerUpdateKind.LeftButtonReleased),KeyModifiers.None,MouseButton.Left));Pump();}
            void Click(int index){var pointer=new Avalonia.Input.Pointer(Interlocked.Increment(ref LocalTransport.PointerId),PointerType.Mouse,true);Press(pointer,Slot()*(index+.5));Release(pointer,Slot()*(index+.5));}
            void SendKey(Key key){track.RaiseEvent(new KeyEventArgs{RoutedEvent=InputElement.KeyDownEvent,Key=key});Pump();}
        } finally {window.Close();Pump();}
    }
    private static void ShowInteractivePreview(string output)
    {
        var session = new KgSessionManager(new CookieContainer());
        session.UpdateAuth("123", "offline-preview-token", "0", "", null);
        var transport = new LocalTransport();
        var client = new RecommendClient(new RawDiscoveryApi(transport), session);
        using var fm = new PersonalFmService(client, NullLogger<PersonalFmService>.Instance);
        var player = (PlayerViewModel)RuntimeHelpers.GetUninitializedObject(typeof(PlayerViewModel));
        typeof(PlayerViewModel).GetField("_personalFmService", BindingFlags.NonPublic | BindingFlags.Instance)!.SetValue(player, fm);
        using var vm = new DailyRecommendViewModel(client, player, null!, session,
            new SukiToastManager(), NullLogger<DailyRecommendViewModel>.Instance);
        var page = new DailyRecommendView { DataContext = vm };
        var themeButtons = new StackPanel { Orientation = Avalonia.Layout.Orientation.Horizontal, Spacing = 6 };
        var description = new TextBlock {
            Text = "离线外观预览 · 可拖动左侧灰色滑块、切换 Radio · 不联网、不播放",
            FontSize = 12, VerticalAlignment = Avalonia.Layout.VerticalAlignment.Center
        };
        var toolbar = new Grid { ColumnDefinitions = new ColumnDefinitions("*,Auto"), Margin = new Thickness(15, 8) };
        toolbar.Children.Add(description);
        Grid.SetColumn(themeButtons, 1); toolbar.Children.Add(themeButtons);
        var root = new Grid { RowDefinitions = new RowDefinitions("Auto,*") };
        root.Children.Add(toolbar); Grid.SetRow(page, 1); root.Children.Add(page);
        var window = new Window {
            Title = "Soul × 酷狗 — 当前外观预览（离线）", Width = 1100, Height = 750,
            MinWidth = 700, MinHeight = 520, Content = root,
            WindowStartupLocation = WindowStartupLocation.CenterScreen,
            ShowInTaskbar = true, ShowActivated = true
        };
        void Theme(string value) {
            SilverMintThemeService.Apply(value);
            window.RequestedThemeVariant = value == AppSettings.ThemeDark ? ThemeVariant.Dark : ThemeVariant.Light;
            window.Background = new SolidColorBrush(Color.Parse(value == AppSettings.ThemeDark ? "#12192A" : "#EEF0F1"));
            description.Foreground = new SolidColorBrush(Color.Parse(value == AppSettings.ThemeDark ? "#DDE8FF" : "#2E3836"));
        }
        foreach (var (label, value) in new[] {
            ("银灰薄荷", AppSettings.ThemeSilverMint), ("浅色", AppSettings.ThemeLight), ("深色", AppSettings.ThemeDark)
        }) {
            var button = new Button { Content = label, Padding = new Thickness(10, 5) };
            button.Click += (_, _) => Theme(value); themeButtons.Children.Add(button);
        }
        var frame = new DispatcherFrame();
        window.Closed += (_, _) => frame.Continue = false;
        try {
            window.Show(); Theme(AppSettings.ThemeSilverMint); Layout(window);
            // These buttons belong only to the isolated preview. The real app is
            // not changed, and no audio backend/source/coordinator is instantiated.
            foreach (var button in page.GetVisualDescendants().OfType<Button>())
                if (button.Classes.Contains("fm-play-fab") ||
                    ReferenceEquals(button.Command, vm.DislikePersonalFmCommand))
                    button.IsEnabled = false;
            window.Activate();
            File.WriteAllText(output, JsonSerializer.Serialize(new {
                ready = true, pid = Environment.ProcessId, title = window.Title,
                noNetwork = true, noAudioBackend = true, isolatedInteractivePreview = true,
                appAssembly = typeof(DailyRecommendView).Assembly.Location,
                appSha256 = Hash(typeof(DailyRecommendView).Assembly.Location),
                shape = "one Radio card; no divider; single narrow stadium track; vertical two-character labels"
            }, new JsonSerializerOptions { WriteIndented = true }));
            Dispatcher.UIThread.PushFrame(frame);
        }
        finally { window.Close(); Pump(); }
    }

    private static void AssertRequest(JsonObject request,PersonalFmMode mode,PersonalFmSongPoolId pool,string action){
        Check(request["mode"]!.GetValue<string>()==PersonalFmPresentation.GetModeApiValue(mode),"wrong inner mode");
        Check(request["song_pool_id"]!.GetValue<int>()==(int)pool,"wrong outer song pool");
        Check(request["action"]!.GetValue<string>()==action,"wrong action");
    }
    private static string Hash(string p)=>Convert.ToHexString(SHA256.HashData(File.ReadAllBytes(p))).ToLowerInvariant();
    private static void Check(bool ok,string message){if(!ok)throw new InvalidOperationException(message);}
    private static void Near(double value,double target)=>Check(Math.Abs(value-target)<.1,$"expected {target}, got {value}");
    private static void Layout(Window w){w.UpdateLayout();Pump();w.UpdateLayout();}
    private static void Pump()=>Dispatcher.UIThread.RunJobs();
    private static void Wait(int milliseconds)=>Until(()=>false,"wait",milliseconds,true);
    private static void Until(Func<bool> test,string message,int timeout=5000,bool waitOnly=false){
        var frame=new DispatcherFrame();var clock=Stopwatch.StartNew();Exception? error=null;var timer=new DispatcherTimer{Interval=TimeSpan.FromMilliseconds(10)};
        timer.Tick+=(_,_)=>{try{if(test()){frame.Continue=false;return;}if(clock.ElapsedMilliseconds>=timeout){if(!waitOnly)error=new TimeoutException(message);frame.Continue=false;}}catch(Exception ex){error=ex;frame.Continue=false;}};
        timer.Start();try{Dispatcher.UIThread.PushFrame(frame);}finally{timer.Stop();}if(error!=null)throw error;Pump();
    }
}
sealed class LocalTransport:IKgTransport {
    public static int PointerId=2000;
    public List<JsonObject> Requests{get;}=new();
    public bool BlockNext{get;set;}
    private TaskCompletionSource<JsonElement>? _pending;
    private JsonElement _pendingValue;
    public Task<JsonElement> SendAsync(KgRequest request){
        if(request.Path!="/v2/personal_recommend"||request.SpecificRouter!="persnfm.service.kugou.com"||request.Method!=HttpMethod.Post)throw new InvalidOperationException("unexpected endpoint in offline FM test");
        var body=(JsonObject)request.Body!;Requests.Add((JsonObject)body.DeepClone());
        var batch=Requests.Count;var songs=new JsonArray();
        for(var i=0;i<7;i++)songs.Add(new JsonObject{["songname"]=$"本地测试 {batch}-{i%6}",["author_name"]="离线夹具",["hash"]=$"offline-{batch}-{i%6}",["time_length"]=180,["songid"]=batch*100+i,["album_id"]="1"});
        var data=new JsonObject{["status"]=1,["data"]=new JsonObject{["mode"]=body["mode"]!.GetValue<string>(),["song_list"]=songs}};
        var response=JsonSerializer.SerializeToElement(data);
        if(!BlockNext)return Task.FromResult(response);
        BlockNext=false;_pendingValue=response;_pending=new TaskCompletionSource<JsonElement>(TaskCreationOptions.RunContinuationsAsynchronously);return _pending.Task;
    }
    public void Unblock(){var pending=_pending;_pending=null;pending!.SetResult(_pendingValue);}
}
sealed class ProbeApp:Application {
    public override void Initialize(){
        Styles.Add(new SukiTheme());
        Resources["KugouHeroBackgroundImageVisible"]=true;
        Styles.Add(new StyleInclude(new Uri("avares://KugouAvaloniaPlayer/")){Source=new Uri("avares://KugouAvaloniaPlayer/Styles/ThemeSvgIconStyles.axaml")});
    }
}
