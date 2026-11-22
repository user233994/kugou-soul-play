using System.Collections.Concurrent;
using System.Diagnostics;
using System.Text.Json;
using KugouAvaloniaPlayer.Services;

var results = new List<object>();
var failures = 0;
async Task Case(string name, Func<Task> test) {
    var watch = Stopwatch.StartNew();
    try { await test(); Console.WriteLine($"PASS {name} ({watch.ElapsedMilliseconds}ms)"); results.Add(new { name, passed=true, ms=watch.ElapsedMilliseconds }); }
    catch (Exception ex) { failures++; Console.WriteLine($"FAIL {name}: {ex.Message}"); results.Add(new { name, passed=false, detail=ex.Message }); }
}
static void Check(bool value, string detail) { if (!value) throw new InvalidOperationException(detail); }
static void Near(double actual, double expected) => Check(Math.Abs(actual-expected)<0.001, $"expected {expected}, got {actual}");
static async Task Until(Func<bool> predicate, string detail, int timeout=2500) {
    var w=Stopwatch.StartNew(); while (!predicate()) { if(w.ElapsedMilliseconds>timeout) throw new TimeoutException(detail); await Task.Delay(5); }
}
static TaskCompletionSource<string?> Gate() => new(TaskCreationOptions.RunContinuationsAsynchronously);

await Case("UI preview precedes a synchronously blocked backend; stale polls cannot roll back", async () => {
    using var release=new ManualResetEventSlim(); var began=new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
    var uiThread=Environment.CurrentManagedThreadId; var backendThread=0; var notifications=0; var notifiedBeforeBackend=false;
    using var c=new PlaybackSeekController((target, token)=>{
        backendThread=Environment.CurrentManagedThreadId; notifiedBeforeBackend=Volatile.Read(ref notifications)>0;
        began.TrySetResult(); release.Wait(3000); return Task.FromResult<string?>(null);
    }, a=>a());
    c.Changed+=()=>Interlocked.Increment(ref notifications); c.SetDuration(240); c.UpdatePlaybackPosition(12);
    var w=Stopwatch.StartNew(); c.RequestSeek(120); var elapsed=w.ElapsedMilliseconds;
    try { Near(c.Position,120); Check(c.IsPending,"pending missing"); Check(elapsed<100,"UI waited for blocking seek");
        await began.Task.WaitAsync(TimeSpan.FromSeconds(2)); Check(backendThread!=uiThread,"backend ran on caller/UI thread");
        Check(notifiedBeforeBackend,"backend ran before display notification"); c.UpdatePlaybackPosition(12.1); Near(c.Position,120);
    } finally { release.Set(); }
});
await Case("drag previews multiple values and sends exactly one request on release", async () => {
    var calls=new ConcurrentQueue<double>(); var done=Gate(); using var c=new PlaybackSeekController((t,ct)=>{calls.Enqueue(t);return done.Task;},a=>a());
    c.SetDuration(240); c.UpdatePlaybackPosition(20); c.BeginDrag(); c.Preview(60); c.Preview(90);
    c.UpdatePlaybackPosition(22); Near(c.Position,90); Check(c.IsDragging,"drag missing"); Check(calls.IsEmpty,"seek issued before release");
    c.CommitDrag(); Near(c.Position,90); Check(!c.IsDragging&&c.IsPending,"release did not commit");
    try { await Until(()=>calls.Count==1,"release request missing"); Near(calls.Single(),90); } finally { done.TrySetResult(null); }
});
await Case("cancel drag restores the latest real position without backend work", () => {
    var calls=0; using var c=new PlaybackSeekController((t,ct)=>{calls++;return Task.FromResult<string?>(null);},a=>a());
    c.SetDuration(240); c.UpdatePlaybackPosition(20); c.BeginDrag(); c.Preview(100); c.UpdatePlaybackPosition(24); c.CancelDrag();
    Near(c.Position,24); Check(!c.IsDragging&&!c.IsPending&&calls==0,"cancel submitted seek"); return Task.CompletedTask;
});
await Case("rapid requests retain newest target and suppress obsolete failures", async () => {
    var calls=new ConcurrentQueue<double>(); var old=Gate(); var latest=Gate(); var running=0; var max=0; CancellationToken oldToken=default; var errors=0;
    using var c=new PlaybackSeekController(async (t,ct)=>{ calls.Enqueue(t); if(Interlocked.Increment(ref running)>1)max=2; else max=Math.Max(max,1);
        try { if(t==40){oldToken=ct;return await old.Task;}return await latest.Task; } finally {Interlocked.Decrement(ref running);} },a=>a());
    c.Failed+=_=>errors++; c.SetDuration(240); c.RequestSeek(40);
    try { await Until(()=>calls.Count==1,"old request missing"); c.RequestSeek(50);c.RequestSeek(60);c.RequestSeek(130);Near(c.Position,130);
        old.TrySetResult("obsolete backend error"); await Until(()=>calls.Count==2,"latest request missing");
        Check(calls.SequenceEqual(new[]{40d,130d}),"intermediate queued seeks were not coalesced");
        Check(errors==0,"obsolete error leaked");Check(max==1,"concurrent backend seeks");
        Check(oldToken.IsCancellationRequested,"superseded request cancellation was not signaled");
    } finally {old.TrySetResult(null);latest.TrySetResult(null);}
});
await Case("superseding a cancellable wait does not wait for the obsolete target", async () => {
    var calls=new ConcurrentQueue<double>(); var release=Gate(); using var c=new PlaybackSeekController(async (t,ct)=>{
        calls.Enqueue(t); if(t==40) await release.Task.WaitAsync(ct);return null; },a=>a());
    c.SetDuration(240);c.RequestSeek(40);
    try {await Until(()=>calls.Count==1,"old request missing");c.RequestSeek(100);await Until(()=>calls.Count==2,"superseded cancellable seek is still blocking",350);Near(c.Position,100);}
    finally {release.TrySetResult(null);}
});
await Case("backend acceptance alone never marks fresh audio confirmed", async () => {
    var done=Gate(); var calls=0;using var c=new PlaybackSeekController((t,ct)=>{Interlocked.Increment(ref calls);return done.Task;},a=>a());
    c.SetDuration(240);c.UpdatePlaybackPosition(10);c.RequestSeek(100);try {await Until(()=>calls==1,"seek missing");done.TrySetResult(null);await Task.Delay(25);
        Check(c.IsPending,"acceptance cleared pending");c.UpdatePlaybackPosition(11);Near(c.Position,100);Check(c.IsPending,"stale poll cleared pending");
        c.UpdatePlaybackPosition(100.1);Check(!c.IsPending,"fresh position did not confirm seek");Near(c.Position,100.1);
    } finally {done.TrySetResult(null);}
});
await Case("paused seek confirms only matching actual position", async () => {
    var calls=0;using var c=new PlaybackSeekController((t,ct)=>{Interlocked.Increment(ref calls);return Task.FromResult<string?>(null);},a=>a());
    c.SetDuration(240);c.UpdatePlaybackPosition(10,false);c.RequestSeek(80);await Until(()=>calls==1,"seek missing");await Task.Delay(25);
    c.UpdatePlaybackPosition(82,false);Check(c.IsPending,"paused unrelated position accepted");Near(c.Position,80);
    c.UpdatePlaybackPosition(80,false);Check(!c.IsPending,"paused matching position rejected");
});
await Case("timeout restores actual position once and invalidates late errors", async () => {
    var clock=new FakeClock();var gate=Gate();var started=0;var errors=new ConcurrentQueue<string>();
    using var c=new PlaybackSeekController((t,ct)=>{Interlocked.Increment(ref started);return gate.Task;},a=>a(),clock);
    c.Failed+=errors.Enqueue;c.SetDuration(240);c.UpdatePlaybackPosition(10);c.RequestSeek(160);
    try {await Until(()=>started==1,"seek missing");clock.Advance(TimeSpan.FromSeconds(16));c.UpdatePlaybackPosition(12);
        Check(!c.IsPending,"timeout left pending");Near(c.Position,12);Check(errors.Count==1,"timeout error missing/duplicated");
        gate.TrySetResult("late obsolete error");await Task.Delay(25);Check(errors.Count==1,"late error after timeout leaked");
        c.UpdatePlaybackPosition(13);Check(errors.Count==1,"timeout repeated");
    } finally {gate.TrySetResult(null);}
});
await Case("reset cancels old track work and cannot roll back new track preview", async () => {
    var gate=Gate();var calls=new ConcurrentQueue<double>();CancellationToken oldToken=default;var errors=0;
    using var c=new PlaybackSeekController((t,ct)=>{calls.Enqueue(t);if(t==60){oldToken=ct;return gate.Task;}return Task.FromResult<string?>(null);},a=>a());
    c.Failed+=_=>errors++;c.SetDuration(240);c.RequestSeek(60);
    try {await Until(()=>calls.Count==1,"old request missing");c.Reset(0,180);Check(oldToken.IsCancellationRequested,"reset did not cancel");Near(c.Position,0);
        c.RequestSeek(30);gate.TrySetResult("old track error");await Until(()=>calls.Count==2,"new track request missing");await Task.Delay(15);
        Near(c.Position,30);Check(errors==0,"old track completion leaked");c.UpdatePlaybackPosition(30,false);Check(!c.IsPending,"new track seek not confirmed");
    } finally {gate.TrySetResult(null);}
});
await Case("a failure posted to UI is rechecked against newest revision before showing", async () => {
    var dispatch=new ConcurrentQueue<Action>();var calls=0;var errors=0;
    using var c=new PlaybackSeekController((t,ct)=>{Interlocked.Increment(ref calls);return Task.FromResult<string?>(t==10?"obsolete failure":null);},a=>dispatch.Enqueue(a));
    c.Failed+=_=>errors++;c.SetDuration(240);c.RequestSeek(10);await Until(()=>calls==1&&!c.IsPending,"first failure missing");await Task.Delay(25);
    c.RequestSeek(100);while(dispatch.TryDequeue(out var action))action();Near(c.Position,100);Check(errors==0,"stale UI error toast was not suppressed");
});
await Case("current backend error restores actual display and reports failure", async () => {
    var errors=new ConcurrentQueue<string>();using var c=new PlaybackSeekController((t,ct)=>Task.FromResult<string?>("device test failure"),a=>a());
    c.Failed+=errors.Enqueue;c.SetDuration(240);c.UpdatePlaybackPosition(12);c.RequestSeek(100);
    await Until(()=>errors.Count==1,"failure missing");Near(c.Position,12);Check(!c.IsPending,"failure left pending");Check(errors.Single()=="device test failure","wrong failure");
});
await Case("exceptions are surfaced without an unobserved background task", async () => {
    var errors=new ConcurrentQueue<string>();using var c=new PlaybackSeekController((t,ct)=>throw new InvalidOperationException("isolated failure"),a=>a());
    c.Failed+=errors.Enqueue;c.SetDuration(240);c.RequestSeek(100);await Until(()=>errors.Count==1,"exception missing");Check(!c.IsPending,"exception left pending");
});
await Case("invalid inputs never reach the backend", async () => {
    var calls=0;using var c=new PlaybackSeekController((t,ct)=>{Interlocked.Increment(ref calls);return Task.FromResult<string?>(null);},a=>a());
    c.SetDuration(double.NaN);c.RequestSeek(1);c.BeginDrag();Check(!c.IsDragging,"zero duration drag accepted");
    c.SetDuration(240);c.RequestSeek(double.NaN);c.RequestSeek(double.PositiveInfinity);await Task.Delay(20);Check(calls==0,"invalid seek submitted");
});
await Case("seek and drag values are clamped to song bounds", async () => {
    var calls=new ConcurrentQueue<double>();using var c=new PlaybackSeekController((t,ct)=>{calls.Enqueue(t);return Task.FromResult<string?>(null);},a=>a());
    c.SetDuration(240);c.RequestSeek(-50);Near(c.Position,0);await Until(()=>calls.Count==1,"seek missing");Near(calls.Single(),0);
    c.BeginDrag();c.Preview(1000);Near(c.Position,240);c.CancelDrag();
});
await Case("duration changes also clamp the visible and pending target", async () => {
    var gate=Gate();var started=0;using var c=new PlaybackSeekController((t,ct)=>{Interlocked.Increment(ref started);return gate.Task;},a=>a());
    c.SetDuration(240);c.UpdatePlaybackPosition(200);c.SetDuration(120);Near(c.Position,120);
    c.SetDuration(240);c.RequestSeek(200);try {await Until(()=>started==1,"seek missing");c.SetDuration(120);Near(c.Position,120);
        gate.TrySetResult(null);await Task.Delay(25);c.UpdatePlaybackPosition(120,false);Check(!c.IsPending,"clamped target never confirmed");
    } finally {gate.TrySetResult(null);}
});
await Case("zero duration invalidates pending work and ends any active drag", async () => {
    var gate=Gate();CancellationToken token=default;var started=0;using var c=new PlaybackSeekController((t,ct)=>{token=ct;Interlocked.Increment(ref started);return gate.Task;},a=>a());
    c.SetDuration(240);c.RequestSeek(100);try {await Until(()=>started==1,"seek missing");c.BeginDrag();c.Preview(120);c.SetDuration(0);
        Check(!c.IsPending&&!c.IsDragging,"zero duration left pending/dragging");Check(token.IsCancellationRequested,"zero duration did not invalidate work");Near(c.Position,0);
    } finally {gate.TrySetResult(null);}
});
await Case("cancelling a new drag preserves an older pending target", async () => {
    var gate=Gate();using var c=new PlaybackSeekController((t,ct)=>gate.Task,a=>a());c.SetDuration(240);c.UpdatePlaybackPosition(20);c.RequestSeek(60);
    try {c.BeginDrag();c.Preview(90);c.UpdatePlaybackPosition(22);c.CancelDrag();Near(c.Position,60);Check(c.IsPending,"cancel discarded pending seek");}
    finally {gate.TrySetResult(null);}
});
await Case("disposed sessions suppress delayed UI events and backend completions", async () => {
    var dispatch=new ConcurrentQueue<Action>();var gate=Gate();var events=0;var started=0;
    var c=new PlaybackSeekController((t,ct)=>{Interlocked.Increment(ref started);return gate.Task;},a=>dispatch.Enqueue(a));c.Changed+=()=>events++;c.Failed+=_=>events++;
    c.SetDuration(240);c.RequestSeek(60);try {await Until(()=>started==1,"seek missing");c.Dispose();gate.TrySetResult("late error");await Task.Delay(25);
        while(dispatch.TryDequeue(out var action))action();Check(events==0,"disposed session emitted UI event");c.RequestSeek(80);Near(c.Position,60);
    } finally {gate.TrySetResult(null);c.Dispose();}
});
await Case("identical cached position polls avoid redundant UI notifications", () => {
    var changes=0;using var c=new PlaybackSeekController((t,ct)=>Task.FromResult<string?>(null),a=>a());c.Changed+=()=>changes++;
    c.SetDuration(240);c.UpdatePlaybackPosition(10);var before=changes;for(var i=0;i<100;i++)c.UpdatePlaybackPosition(10);
    Check(changes==before,"100 identical polls re-notified UI 100 times");return Task.CompletedTask;
});

var output=args.FirstOrDefault(a=>a.EndsWith(".json",StringComparison.OrdinalIgnoreCase));
if(output!=null)File.WriteAllText(output,JsonSerializer.Serialize(new {passed=failures==0, count=results.Count, failures, cases=results},new JsonSerializerOptions {WriteIndented=true}));
Console.WriteLine($"Controller regression: {results.Count-failures} passed / {failures} failed");Environment.ExitCode=failures==0?0:1;
sealed class FakeClock : TimeProvider {
    private long _ticks; public override long TimestampFrequency=>TimeSpan.TicksPerSecond;
    public override long GetTimestamp()=>Interlocked.Read(ref _ticks);
    public void Advance(TimeSpan duration)=>Interlocked.Add(ref _ticks,duration.Ticks);
}
