namespace SimpleAudio;

/// <summary>Small, bounded playback diagnostics. Never log song URLs or login credentials.</summary>
internal static class SoulPlaybackDiagnostics
{
    private static readonly object Gate = new();
    public static void Write(string category, string detail)
    {
        // Native recovery messages only contain offsets, retry counts and sanitized errors.
        // Omit any unexpected URL-bearing line rather than risk persisting signed credentials.
        if(detail.Contains("http://",StringComparison.OrdinalIgnoreCase) || detail.Contains("https://",StringComparison.OrdinalIgnoreCase))
            detail="[URL-bearing diagnostic omitted]";
        if(detail.Length>1600)detail=detail[..1600];
        try
        {
            lock(Gate)
            {
                var directory=Path.Combine(IntegrationProfile.RoamingRoot,"kugou","logs");
                Directory.CreateDirectory(directory);
                var path=Path.Combine(directory,"soul-playback.log");
                if(File.Exists(path)&&new FileInfo(path).Length>1024*1024)File.Move(path,path+".1",true);
                File.AppendAllText(path,$"{DateTimeOffset.Now:O} [{category}] {detail.Replace('\r',' ').Replace('\n',' ')}{Environment.NewLine}");
            }
        }
        catch(IOException) { }
        catch(UnauthorizedAccessException) { }
    }
}
