using System;
using System.IO;
using System.IO.Pipes;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace WrenWindows
{
    public sealed class WrenException : Exception
    {
        public string Code { get; private set; }
        public WrenException(string code, string message, Exception inner = null) : base(message, inner) { Code = code; }
    }

    public static class WrenErrors
    {
        public static string Describe(Exception error)
        {
            var known = error as WrenException;
            return (known == null ? "OPERATION_FAILED" : known.Code) + ": " + error.Message;
        }
    }

    // Both adapters use the same bounded protocol and Windows identity scope.
    public static class WrenIpc
    {
        public const int MaxMessageBytes = 32768;
        public static string Scope {
            get {
                using (var identity = WindowsIdentity.GetCurrent())
                using (var process = System.Diagnostics.Process.GetCurrentProcess())
                using (var hash = System.Security.Cryptography.SHA256.Create())
                    return identity.User.Value + "_" + process.SessionId + "_" + BitConverter.ToString(hash.ComputeHash(Encoding.UTF8.GetBytes(Path.GetFullPath(WrenStorage.DataDir).TrimEnd('\\').ToUpperInvariant()))).Replace("-", "");
            }
        }
        public static string PipeName { get { return "WrenWindowsIPC_" + Scope; } }
        public static string MutexName { get { return @"Local\WrenWindows_" + Scope; } }

        public static NamedPipeServerStream CreateServer(string name = null)
        {
            var security = new PipeSecurity();
            security.SetAccessRuleProtection(true, false);
            security.AddAccessRule(new PipeAccessRule(new SecurityIdentifier(WellKnownSidType.NetworkSid, null), PipeAccessRights.FullControl, AccessControlType.Deny));
            using (var identity = WindowsIdentity.GetCurrent())
                security.AddAccessRule(new PipeAccessRule(identity.User, PipeAccessRights.FullControl, AccessControlType.Allow));
            return new NamedPipeServerStream(name ?? PipeName, PipeDirection.InOut, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous, 4096, 4096, security);
        }

        public static async Task<string> ReadLineAsync(Stream stream, CancellationToken cancellation, int timeoutMs = 5000)
        {
            using (var deadline = CancellationTokenSource.CreateLinkedTokenSource(cancellation))
            {
                deadline.CancelAfter(timeoutMs);
                // Closing the stream also interrupts Framework pipe reads that ignore cancellation.
                using (deadline.Token.Register(() => stream.Dispose()))
                using (var bytes = new MemoryStream())
                {
                    var one = new byte[1];
                    while (bytes.Length < MaxMessageBytes)
                    {
                        int count;
                        try { count = await stream.ReadAsync(one, 0, 1, deadline.Token).ConfigureAwait(false); }
                        catch (Exception) when (deadline.IsCancellationRequested)
                        {
                            cancellation.ThrowIfCancellationRequested();
                            throw new WrenException("IPC_TIMEOUT", "The peer did not complete its message within the deadline.");
                        }
                        if (deadline.IsCancellationRequested)
                        {
                            cancellation.ThrowIfCancellationRequested();
                            throw new WrenException("IPC_TIMEOUT", "The peer did not complete its message within the deadline.");
                        }
                        if (count == 0) throw new WrenException("IPC_EOF", "The peer closed before completing its message.");
                        if (one[0] == 10) return new UTF8Encoding(false, true).GetString(bytes.ToArray()).TrimEnd('\r');
                        bytes.WriteByte(one[0]);
                    }
                    throw new WrenException("IPC_LIMIT", "The IPC message exceeds 32768 bytes.");
                }
            }
        }

        public static void WriteLine(Stream stream, string message)
        {
            byte[] bytes = new UTF8Encoding(false).GetBytes(message + "\n");
            if (bytes.Length > MaxMessageBytes) throw new WrenException("IPC_LIMIT", "The IPC message is too long.");
            using (var timeout = new CancellationTokenSource(5000))
            using (timeout.Token.Register(() => stream.Dispose()))
                stream.WriteAsync(bytes, 0, bytes.Length, timeout.Token).GetAwaiter().GetResult();
        }

        public static string Send(string command)
        {
            try
            {
            using (var client = new NamedPipeClientStream(".", PipeName, PipeDirection.InOut, PipeOptions.Asynchronous))
            {
                client.Connect(1000);
                WriteLine(client, command);
                return ReadLineAsync(client, CancellationToken.None).GetAwaiter().GetResult();
            }
            }
            catch (Exception ex) when (ex is TimeoutException || ex is IOException || ex is UnauthorizedAccessException)
            { throw new WrenException("IPC_UNAVAILABLE", "Cannot contact Wren in this Windows user/session. Start the desktop tray app and retry. " + ex.Message, ex); }
        }
    }
}
