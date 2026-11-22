namespace SimpleAudio;

public enum OutputDeviceKind { Headphones, Speakers, DisplayAudio, Other }

/// <summary>Stable endpoint identity and lightweight OS metadata; no format probing.</summary>
public sealed record OutputDeviceDescriptor(string Id, string Name, OutputDeviceKind Kind,
    bool IsAvailable = true, bool IsSystemDefault = false);

public static class OutputDevicePriority
{
    public static OutputDeviceDescriptor? FindLegacyDevice(IReadOnlyList<OutputDeviceDescriptor> devices, string? name)
    {
        if(string.IsNullOrWhiteSpace(name))return null;
        return devices.FirstOrDefault(d=>d.Name==name)
            ?? devices.FirstOrDefault(d=>d.Name.StartsWith(name+" (",StringComparison.Ordinal));
    }

    /// <summary>Select a target only. The caller switches only if its stable ID changes.</summary>
    public static OutputDeviceDescriptor? Select(IReadOnlyList<OutputDeviceDescriptor> devices,
        bool automatic, IReadOnlyList<string> priorityIds, string? manualId, string? currentId)
    {
        var available = devices.Where(d => d.IsAvailable).ToArray();
        if (!automatic)
            return manualId == null ? available.FirstOrDefault(d => d.IsSystemDefault)
                : available.FirstOrDefault(d => d.Id == manualId);
        var order = new Dictionary<string, int>(StringComparer.Ordinal);
        foreach (var id in priorityIds)
            if (!string.IsNullOrWhiteSpace(id) && !order.ContainsKey(id)) order[id] = order.Count;
        int Rank(OutputDeviceDescriptor d) => order.TryGetValue(d.Id, out var rank)
            ? rank : order.Count + (int)d.Kind;
        return available.OrderBy(Rank)
            .ThenBy(d => d.Id == currentId ? 0 : 1)
            .ThenBy(d => d.IsSystemDefault ? 0 : 1)
            .ThenBy(d => d.Id, StringComparer.Ordinal).FirstOrDefault();
    }
}
