using System.Security.Cryptography;
using System.Text;

namespace FlashCal.Core.Storage;

public interface ISecretProtector
{
    string Protect(string plaintext);
    string? Unprotect(string? protectedValue);
    bool IsProtected(string? value);
}

public sealed class WindowsDpapiSecretProtector : ISecretProtector
{
    private const string Prefix = "dpapi:";
    private static readonly byte[] Entropy = Encoding.UTF8.GetBytes("FlashCal.IcsFeedSecret.v1");

    public bool IsProtected(string? value) =>
        !string.IsNullOrWhiteSpace(value) && value.StartsWith(Prefix, StringComparison.Ordinal);

    public string Protect(string plaintext)
    {
        if (string.IsNullOrWhiteSpace(plaintext))
        {
            throw new ArgumentException("Secret value cannot be empty.", nameof(plaintext));
        }

        var trimmed = plaintext.Trim();
        if (IsProtected(trimmed))
        {
            return trimmed;
        }

        if (!OperatingSystem.IsWindows())
        {
            throw new PlatformNotSupportedException("Windows DPAPI secret protection requires Windows.");
        }

        var raw = Encoding.UTF8.GetBytes(trimmed);
        var cipher = ProtectedData.Protect(raw, Entropy, DataProtectionScope.CurrentUser);
        return Prefix + Convert.ToBase64String(cipher);
    }

    public string? Unprotect(string? protectedValue)
    {
        if (string.IsNullOrWhiteSpace(protectedValue))
        {
            return null;
        }

        var trimmed = protectedValue.Trim();
        if (!IsProtected(trimmed))
        {
            return trimmed;
        }

        if (!OperatingSystem.IsWindows())
        {
            return null;
        }

        try
        {
            var cipher = Convert.FromBase64String(trimmed[Prefix.Length..]);
            var raw = ProtectedData.Unprotect(cipher, Entropy, DataProtectionScope.CurrentUser);
            return Encoding.UTF8.GetString(raw);
        }
        catch
        {
            return null;
        }
    }
}
