using System.Collections.Concurrent;
using System.ComponentModel;
using System.Diagnostics;
using System.Text.Json;
using Avalonia;
using Avalonia.Controls;
using Avalonia.Controls.Primitives;
using Avalonia.Data;
using Avalonia.Input;
using Avalonia.Interactivity;

using Avalonia.Markup.Xaml.Styling;
using Avalonia.Threading;
using Avalonia.VisualTree;
using KugouAvaloniaPlayer.Controls;
using KugouAvaloniaPlayer.Services;
using SukiUI;

static class Program {
    private static readonly List<object> Results=new(); private static int Failures; private static int PointerId;
    [STAThread] public static void Main(string[] args) {
        AppBuilder.Configure<ProbeApp>().UsePlatformDetect().SetupWithoutStarting();
        if(args.Contains("--api")) { foreach(var type in new[]{typeof(PointerPressedEventArgs),typeof(PointerEventArgs),typeof(PointerReleasedEventArgs),typeof(KeyEventArgs),typeof(PointerPointProperties),typeof(Avalonia.Input.Pointer)})
            {Console.WriteLine("TYPE "+type);foreach(var c in type.GetConstructors())Console.WriteLine(c);}Console.WriteLine(string.Join(", ",Enum.GetNames<PointerUpdateKind>()));return; }
        Case("original Player Track synchronizes range/value (not the missing binding cause)",()=>{
            using var f=new Fixture(regular:true);var track=f.Track;Near(track.Maximum,240);Near(track.Value,80);
            f.Slider.Value=100;Pump();Near(track.Value,100);
        });
        Case("original routed thumb press/move shows whether framework drag works without VM polling",()=>{
            using var f=new Fixture(regular:true);var start=f.ThumbPoint(0);var pointer=Mouse();
            Press(f,f.Thumb,start,pointer);Move(f,f.Thumb,new Point(start.X+90,start.Y),pointer);Release(f,f.Thumb,new Point(start.X+90,start.Y),pointer);
            Pump();Console.WriteLine($"BASELINE genuine routed pointer: initial=80 final={f.Slider.Value}, IgnoreThumbDrag={f.Track.IgnoreThumbDrag}");
            // This case records actual pointer-path behaviour, not a synthetic DragDelta assumption.
            Results.Add(new {name="old-framework-pointer-observation",initial=80,final=f.Slider.Value});
        });
        Case("old unsuppressed playback poll overwrites an in-progress native thumb drag",()=>{
            using var f=new Fixture(regular:true);var start=f.ThumbPoint(0);var p=Mouse();Press(f,f.Thumb,start,p);
            Move(f,f.Thumb,new Point(start.X+90,start.Y),p);var preview=f.Slider.Value;Check(preview>80,"old native move did not preview");
            // Mirrors the old 16ms timer assigning the adapter's still-cached real position.
            f.Slider.Value=80;Pump();Near(f.Slider.Value,80);
            Release(f,f.Thumb,new Point(start.X+90,start.Y),p);Console.WriteLine($"REPRODUCED old poll rollback: drag preview={preview:F3}, after cached poll={f.Slider.Value:F3}");
        });
        foreach(var classes in new[]{"Player","Player PlayerLight","Player PlayerDark PlayerCompact"}) {
            Case($"native routed full-hit-area click previews immediately and commits once: {classes}",()=>{
                using var f=new Fixture(classes:classes);using var blocked=new ManualResetEventSlim();var calls=new ConcurrentQueue<double>();
                var workerThread=0;var uiThread=Environment.CurrentManagedThreadId;
                using var c=new PlaybackSeekController((target,ct)=>{workerThread=Environment.CurrentManagedThreadId;calls.Enqueue(target);blocked.Wait(3000);return Task.FromResult<string?>(null);},Dispatch);
                f.Connect(c);c.UpdatePlaybackPosition(20);var p=Mouse();var at=new Point(180,3);var watch=Stopwatch.StartNew();
                var press=Press(f,f.Track.IncreaseButton!,at,p);Near(f.Slider.Value,120);Near(f.Source.Position,120);Check(c.IsDragging,"click not captured as gesture");
                Check(press.Handled,"template can also handle click");Check(p.Captured==f.Slider,"pointer not captured to whole slider");Check(calls.IsEmpty,"seek before mouse release");
                c.UpdatePlaybackPosition(21);Near(f.Slider.Value,120);Check(watch.ElapsedMilliseconds<150,"preview is slow/blocked");
                var release=Release(f,f.Slider,at,p);try {PumpUntil(()=>calls.Count==1,"seek was not submitted");Check(release.Handled,"release unhandled");
                    Check(!c.IsDragging&&c.IsPending,"commit state wrong");Near(calls.Single(),120);Near(f.Slider.Value,120);Check(workerThread!=uiThread,"native call ran on UI");
                    c.UpdatePlaybackPosition(22);Near(f.Slider.Value,120);Check(p.Captured==null,"release retained pointer capture");
                    Check(f.Label.Text!.StartsWith("120"),"time label didn't preview");
                } finally {blocked.Set();}
            });
        }
        Case("thumb child hit, grab-offset and movement preview; exactly one backend call",()=>{
            using var f=new Fixture();var calls=new ConcurrentQueue<double>();using var c=new PlaybackSeekController((t,ct)=>{calls.Enqueue(t);return Task.FromResult<string?>(null);},Dispatch);f.Connect(c);c.UpdatePlaybackPosition(80);
            var start=f.ThumbPoint(4);var thumbChild=f.Thumb.GetVisualDescendants().OfType<Border>().First();var p=Mouse();
            Press(f,thumbChild,start,p);Near(f.Slider.Value,80);Check(calls.IsEmpty,"thumb press sent seek");
            for(var i=1;i<=5;i++){Move(f,f.Slider,new Point(start.X+i*15,start.Y),p);Check(calls.IsEmpty,"drag move sent seek");}
            var expected=80+75/(f.Slider.Bounds.Width-f.Thumb.Bounds.Width)*240;Near(f.Slider.Value,expected);Near(f.Source.Position,expected);
            Release(f,f.Slider,new Point(start.X+75,start.Y),p);PumpUntil(()=>calls.Count==1,"release missing");Near(calls.Single(),expected);
        });
        Case("drag outside slider stays captured and release clamps to end",()=>{
            using var f=new Fixture();var calls=new ConcurrentQueue<double>();using var c=new PlaybackSeekController((t,ct)=>{calls.Enqueue(t);return Task.FromResult<string?>(null);},Dispatch);f.Connect(c);
            var p=Mouse();Press(f,f.Slider,new Point(90,15),p);Move(f,f.Slider,new Point(900,-50),p);Near(c.Position,240);
            Release(f,f.Slider,new Point(900,-50),p);PumpUntil(()=>calls.Count==1,"release outside missing");Near(calls.Single(),240);Check(p.Captured==null,"capture retained");
        });
        Case("left edge and reversed direction map correctly",()=>{
            using var f=new Fixture();using var c=new PlaybackSeekController((t,ct)=>Task.FromResult<string?>(null),Dispatch);f.Connect(c);
            var p=Mouse();Press(f,f.Slider,new Point(-100,15),p);Near(c.Position,0);p.Capture(null);Check(!c.IsDragging,"capture loss didn't cancel");
            f.Slider.IsDirectionReversed=true;Pump();p=Mouse();Press(f,f.Slider,new Point(6,15),p);Near(c.Position,240);p.Capture(null);
        });
        Case("right mouse and foreign pointer cannot seek or end the active gesture",()=>{
            using var f=new Fixture();var calls=0;using var c=new PlaybackSeekController((t,ct)=>{Interlocked.Increment(ref calls);return Task.FromResult<string?>(null);},Dispatch);f.Connect(c);
            var right=Mouse();Press(f,f.Slider,new Point(180,15),right,right:true);Check(!c.IsDragging&&calls==0,"right click submitted seek");
            var p=Mouse();Press(f,f.Slider,new Point(120,15),p);var value=c.Position;var alien=Mouse();Move(f,f.Slider,new Point(300,15),alien);Release(f,f.Slider,new Point(300,15),alien);
            Near(c.Position,value);Check(c.IsDragging&&calls==0,"foreign pointer ended seek");
            var rightRelease=new PointerReleasedEventArgs(f.Slider,p,f.Window,Root(f,new Point(300,15)),4,
                new PointerPointProperties(RawInputModifiers.LeftMouseButton,PointerUpdateKind.RightButtonReleased),KeyModifiers.None,MouseButton.Right);
            f.Slider.RaiseEvent(rightRelease);Pump();Check(c.IsDragging&&calls==0,"right-button release committed the held left-button drag");p.Capture(null);
        });
        Case("touch pointer supports preview and a single commit",()=>{
            using var f=new Fixture();var calls=new ConcurrentQueue<double>();using var c=new PlaybackSeekController((t,ct)=>{calls.Enqueue(t);return Task.FromResult<string?>(null);},Dispatch);f.Connect(c);
            var p=new Avalonia.Input.Pointer(++PointerId,PointerType.Touch,true);Press(f,f.Slider,new Point(90,15),p);Move(f,f.Slider,new Point(270,15),p);
            Check(c.IsDragging&&calls.IsEmpty,"touch movement committed too early");Release(f,f.Slider,new Point(270,15),p);PumpUntil(()=>calls.Count==1,"touch release missing");
        });
        Case("lost capture cancels drag without a seek and restores actual position",()=>{
            using var f=new Fixture();var calls=0;using var c=new PlaybackSeekController((t,ct)=>{calls++;return Task.FromResult<string?>(null);},Dispatch);f.Connect(c);c.UpdatePlaybackPosition(40);
            var p=Mouse();Press(f,f.Slider,new Point(240,15),p);c.UpdatePlaybackPosition(41);p.Capture(null);Pump();Check(!c.IsDragging&&calls==0,"capture loss submitted a seek");Near(f.Slider.Value,41);
        });
        Case("disabling a captured seek cancels safely without a stuck drag",()=>{
            using var f=new Fixture();using var c=new PlaybackSeekController((t,ct)=>Task.FromResult<string?>(null),Dispatch);f.Connect(c);
            var p=Mouse();Press(f,f.Slider,new Point(180,15),p);f.Slider.IsEnabled=false;Pump();Check(!c.IsDragging&&p.Captured==null,"disabled slider retains drag/capture");
        });
        Case("replacing controller cancels the old captured gesture",()=>{
            using var f=new Fixture();using var old=new PlaybackSeekController((t,ct)=>Task.FromResult<string?>(null),Dispatch);using var next=new PlaybackSeekController((t,ct)=>Task.FromResult<string?>(null),Dispatch);f.Connect(old);
            var p=Mouse();Press(f,f.Slider,new Point(180,15),p);((PlaybackSeekSlider)f.Slider).SeekController=next;Pump();Check(!old.IsDragging&&p.Captured==null,"old controller left dragging");
        });
        Case("detaching control cancels the captured gesture",()=>{
            using var f=new Fixture();using var c=new PlaybackSeekController((t,ct)=>Task.FromResult<string?>(null),Dispatch);f.Connect(c);var p=Mouse();Press(f,f.Slider,new Point(180,15),p);
            f.Panel.Children.Remove(f.Slider);Pump();Check(!c.IsDragging&&p.Captured==null,"detached slider retains gesture");
        });
        Case("track reset during drag immediately releases pointer without committing",()=>{
            using var f=new Fixture();var calls=0;using var c=new PlaybackSeekController((t,ct)=>{Interlocked.Increment(ref calls);return Task.FromResult<string?>(null);},Dispatch);f.Connect(c);
            var p=Mouse();Press(f,f.Slider,new Point(180,15),p);c.Reset(0,120);Pump();Check(!c.IsDragging&&p.Captured==null&&calls==0,"song reset left captured drag");Near(f.Slider.Value,0);
        });
        Case("keyboard right/end/home perform asynchronous seeks",()=>{
            using var f=new Fixture();var calls=new ConcurrentQueue<double>();using var c=new PlaybackSeekController((t,ct)=>{calls.Enqueue(t);return Task.FromResult<string?>(null);},Dispatch);f.Connect(c);c.UpdatePlaybackPosition(40);
            f.Slider.RaiseEvent(new KeyEventArgs{RoutedEvent=InputElement.KeyDownEvent,Key=Key.Right});PumpUntil(()=>calls.Count==1,"right key missing");Check(c.Position>40,"right key didn't advance");
            f.Slider.RaiseEvent(new KeyEventArgs{RoutedEvent=InputElement.KeyDownEvent,Key=Key.End});PumpUntil(()=>calls.Count==2,"end key missing");Near(c.Position,240);
            f.Slider.RaiseEvent(new KeyEventArgs{RoutedEvent=InputElement.KeyDownEvent,Key=Key.Home});PumpUntil(()=>calls.Count==3,"home key missing");Near(c.Position,0);
        });
        Case("two playback seek views and labels mirror previews without breaking OneWay binding",()=>{
            using var f=new Fixture();using var other=new Fixture(classes:"Player PlayerDark");using var c=new PlaybackSeekController((t,ct)=>Task.FromResult<string?>(null),Dispatch);
            f.Connect(c);other.Connect(c);c.UpdatePlaybackPosition(40);var p=Mouse();Press(f,f.Slider,new Point(250,15),p);Near(other.Slider.Value,f.Slider.Value);Near(other.Source.Position,f.Source.Position);
            p.Capture(null);c.UpdatePlaybackPosition(42);Near(f.Slider.Value,42);Near(other.Slider.Value,42);Check(other.Label.Text!.StartsWith("42"),"second time label stale");
        });
        var output=args.FirstOrDefault(a=>a.EndsWith(".json",StringComparison.OrdinalIgnoreCase));
        if(output!=null)File.WriteAllText(output,JsonSerializer.Serialize(new{passed=Failures==0,failures=Failures,cases=Results,onlyIsolatedOffscreenWindows=true,noGlobalInput=true},new JsonSerializerOptions{WriteIndented=true}));
        Console.WriteLine($"Native pointer regression: {Failures} failed");Environment.ExitCode=Failures==0?0:1;
    }
    private static void Case(string name,Action test){try {test();Console.WriteLine("PASS "+name);Results.Add(new{name,passed=true});}catch(Exception ex){Failures++;Console.WriteLine("FAIL "+name+": "+ex);Results.Add(new{name,passed=false,detail=ex.Message});}}
    internal static void Check(bool value,string detail){if(!value)throw new InvalidOperationException(detail);}
    internal static void Near(double value,double expected){Check(Math.Abs(value-expected)<0.01,$"expected {expected:F5}, got {value:F5}");}
    internal static void Pump()=>Dispatcher.UIThread.RunJobs();
    internal static void Dispatch(Action action){if(Dispatcher.UIThread.CheckAccess())action();else Dispatcher.UIThread.Post(action);}
    internal static void PumpUntil(Func<bool> predicate,string detail,int timeout=2500){var w=Stopwatch.StartNew();while(!predicate()){Pump();if(w.ElapsedMilliseconds>timeout)throw new TimeoutException(detail);Thread.Sleep(3);}Pump();}
    private static Avalonia.Input.Pointer Mouse()=>new(++PointerId,PointerType.Mouse,true);
    private static Point Root(Fixture f,Point p)=>f.Slider.TranslatePoint(p,f.Window)!.Value;
    private static PointerPressedEventArgs Press(Fixture f,InputElement source,Point p,IPointer pointer,bool right=false){
        var properties=new PointerPointProperties(right?RawInputModifiers.RightMouseButton:RawInputModifiers.LeftMouseButton,right?PointerUpdateKind.RightButtonPressed:PointerUpdateKind.LeftButtonPressed);
        var args=new PointerPressedEventArgs(source,pointer,f.Window,Root(f,p),1,properties,KeyModifiers.None,1);source.RaiseEvent(args);Pump();return args;
    }
    private static void Move(Fixture f,InputElement source,Point p,IPointer pointer){
        source.RaiseEvent(new PointerEventArgs(InputElement.PointerMovedEvent,source,pointer,f.Window,Root(f,p),2,new PointerPointProperties(RawInputModifiers.LeftMouseButton,PointerUpdateKind.Other),KeyModifiers.None));Pump();
    }
    private static PointerReleasedEventArgs Release(Fixture f,InputElement source,Point p,IPointer pointer){
        var args=new PointerReleasedEventArgs(source,pointer,f.Window,Root(f,p),3,new PointerPointProperties(RawInputModifiers.None,PointerUpdateKind.LeftButtonReleased),KeyModifiers.None,MouseButton.Left);source.RaiseEvent(args);Pump();return args;
    }
    internal sealed class Fixture:IDisposable {
        public Window Window{get;}public StackPanel Panel{get;}public Slider Slider{get;}public TextBlock Label{get;}public DisplaySource Source{get;}=new();
        public Track Track=>Slider.GetVisualDescendants().OfType<Track>().Single();public Thumb Thumb=>Track.Thumb!;
        public Fixture(bool regular=false,string classes="Player") {
            Slider=regular?new Slider():new PlaybackSeekSlider();Slider.Minimum=0;Slider.Maximum=240;Slider.Width=360;Slider.Height=30;Slider.Value=80;
            foreach(var cls in classes.Split(' '))Slider.Classes.Add(cls);
            Label=new TextBlock();Panel=new StackPanel{Children={Slider,Label}};Window=new Window {Width=400,Height=110,ShowActivated=false,ShowInTaskbar=false,Position=new PixelPoint(-12000,-12000),Content=Panel};
            Window.Show();Pump();Window.Measure(new Size(400,110));Window.Arrange(new Rect(0,0,400,110));Panel.Measure(new Size(400,110));Panel.Arrange(new Rect(0,0,400,110));Pump();
            Check(Track.Thumb!=null,"Player template missing thumb");
        }
        public void Connect(PlaybackSeekController c){((PlaybackSeekSlider)Slider).SeekController=c;c.SetDuration(240);Source.Position=c.Position;c.Changed+=()=>Source.Position=c.Position;
            Slider.Bind(Slider.ValueProperty,new Binding(nameof(DisplaySource.Position)){Source=Source,Mode=BindingMode.OneWay});
            Label.Bind(TextBlock.TextProperty,new Binding(nameof(DisplaySource.Position)){Source=Source,Mode=BindingMode.OneWay});Pump();}
        public Point ThumbPoint(double offset){Pump();Window.Measure(new Size(400,110));Window.Arrange(new Rect(0,0,400,110));Panel.Measure(new Size(400,110));Panel.Arrange(new Rect(0,0,400,110));return Thumb.TranslatePoint(new Point(Thumb.Bounds.Width/2+offset,Thumb.Bounds.Height/2),Slider)!.Value;}
        public void Dispose(){Window.Close();Pump();}
    }
}
sealed class DisplaySource:INotifyPropertyChanged {
    private double _position;public double Position{get=>_position;set{if(_position==value)return;_position=value;PropertyChanged?.Invoke(this,new PropertyChangedEventArgs(nameof(Position)));}}
    public event PropertyChangedEventHandler? PropertyChanged;
}
sealed class ProbeApp:Application{
    public override void Initialize(){Styles.Add(new SukiTheme());Styles.Add(new StyleInclude(new Uri("avares://SeekUiProbe/")){Source=new Uri("avares://SeekUiProbe/Styles/SliderPlayer.axaml")});}
}
