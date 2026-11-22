using System.Security.Cryptography;
using System.Text;

namespace SimpleAudio;

public static class IntegrationProfile
{
    private static string? OverrideRoot => Environment.GetEnvironmentVariable("SOUL_KUGOU_PROFILE");
    public static bool IsPortable => File.Exists(Path.Combine(AppContext.BaseDirectory,"portable.mode"));
    private static string? LocalProfile => !string.IsNullOrWhiteSpace(OverrideRoot)
        ? Path.GetFullPath(OverrideRoot) : IsPortable ? Path.Combine(AppContext.BaseDirectory,"data") : null;
    public static string RoamingRoot => LocalProfile
        ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData),"SoulKugou");
    public static string LocalRoot => LocalProfile is {} profile ? Path.Combine(profile,"cache")
        : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"SoulKugou");
    public static string InstanceSuffix => Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(RoamingRoot)))[..16];
}
