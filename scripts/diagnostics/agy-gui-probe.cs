// Manual Windows diagnostic, not part of Aether's runtime. Build as /target:winexe.
// Usage: agy-gui-probe.exe <absolute agy.exe path|--self-test> <new output directory>
// Raw stdout/stderr remain private in that directory; the result JSON contains metadata only.
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;

static class AgyGuiProbe
{
    const uint Flags = 0x08000004; // CREATE_NO_WINDOW | CREATE_SUSPENDED
    delegate bool EnumProc(IntPtr hwnd, IntPtr unused);
    delegate void EventProc(IntPtr hook, uint kind, IntPtr hwnd, int obj, int child, uint thread, uint time);
    [StructLayout(LayoutKind.Sequential)]
    struct Security { public int Size; public IntPtr Descriptor; public int Inherit; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct Startup
    {
        public uint Size;
        public string Reserved, Desktop, Title;
        public uint X, Y, XSize, YSize, XChars, YChars, Fill, Flags;
        public ushort Show, ReservedSize;
        public IntPtr ReservedBytes, Input, Output, Error;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Child { public IntPtr Process, Thread; public uint Pid, Tid; }
    [StructLayout(LayoutKind.Sequential)]
    struct Accounting
    {
        public long User, Kernel, PeriodUser, PeriodKernel;
        public uint Faults, Total, Active, Terminated;
    }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcessW(string app, StringBuilder command, IntPtr pa, IntPtr ta,
        bool inherit, uint flags, IntPtr environment, string cwd, ref Startup startup, out Child child);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr CreateFileW(string path, uint access, uint share, ref Security security,
        uint disposition, uint attributes, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)] static extern IntPtr CreateJobObjectW(IntPtr security, IntPtr name);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool QueryInformationJobObject(IntPtr job, int kind, out Accounting info, int size, IntPtr length);
    [DllImport("kernel32.dll", SetLastError = true)] static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32.dll", SetLastError = true)] static extern bool GetExitCodeProcess(IntPtr process, out uint code);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr handle, uint timeout);
    [DllImport("kernel32.dll")] static extern bool TerminateJobObject(IntPtr job, uint code);
    [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr process, uint code);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll")] static extern IntPtr GetConsoleWindow();
    [DllImport("kernel32.dll", SetLastError = true)] static extern uint GetConsoleProcessList([Out] uint[] ids, uint size);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc callback, IntPtr unused);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr hwnd, StringBuilder name, int count);
    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr SetWinEventHook(uint min, uint max, IntPtr module, EventProc callback, uint pid, uint tid, uint flags);
    [DllImport("user32.dll")] static extern bool UnhookWinEvent(IntPtr hook);

    static readonly HashSet<string> Baseline = new HashSet<string>();
    static readonly Dictionary<string, object> Windows = new Dictionary<string, object>();
    static readonly Stopwatch Clock = new Stopwatch();
    static EventProc Callback;
    static int Samples, Shows;
    static long LastSample, MaxGap;

    static void Check(bool ok) { if (!ok) throw new Win32Exception(Marshal.GetLastWin32Error()); }
    static string Key(IntPtr hwnd, out uint pid)
    {
        GetWindowThreadProcessId(hwnd, out pid);
        return hwnd.ToInt64().ToString("x") + ":" + pid;
    }
    static void Observe(IntPtr hwnd, string source)
    {
        if (hwnd == IntPtr.Zero || !IsWindowVisible(hwnd) || GetAncestor(hwnd, 2) != hwnd) return;
        uint pid;
        string key = Key(hwnd, out pid);
        if (Baseline.Contains(key) || Windows.ContainsKey(key)) return;
        var cls = new StringBuilder(256);
        GetClassNameW(hwnd, cls, cls.Capacity);
        string name = "unavailable";
        try { using (var p = Process.GetProcessById((int)pid)) name = p.ProcessName; } catch (ArgumentException) { }
        Windows.Add(key, new { hwnd = hwnd.ToInt64().ToString("x"), pid, process = name,
            windowClass = cls.ToString(), source, elapsedMs = Clock.ElapsedMilliseconds });
    }
    static void Sample()
    {
        Application.DoEvents(); // Required for out-of-context WinEvent delivery.
        long now = Clock.ElapsedMilliseconds;
        MaxGap = Math.Max(MaxGap, now - LastSample);
        LastSample = now;
        Check(EnumWindows(delegate(IntPtr w, IntPtr p) { Observe(w, "EnumWindows"); return true; }, IntPtr.Zero));
        Samples++;
        Thread.Sleep(10); // Nominal only; report the measured maximum interval.
    }
    static Accounting Count(IntPtr job)
    {
        Accounting info;
        Check(QueryInformationJobObject(job, 1, out info, Marshal.SizeOf(typeof(Accounting)), IntPtr.Zero));
        return info;
    }
    static IntPtr Open(string path, uint access, uint disposition)
    {
        var security = new Security { Size = Marshal.SizeOf(typeof(Security)), Inherit = 1 };
        IntPtr h = CreateFileW(path, access, 3, ref security, disposition, 0x80, IntPtr.Zero);
        Check(h != new IntPtr(-1));
        return h;
    }

    [STAThread]
    static int Main(string[] args)
    {
        if (args.Length == 1 && args[0] == "--leaf") { Thread.Sleep(100); return 0; }
        if (args.Length == 1 && args[0] == "--control")
        {
            using (var leaf = Process.Start(new ProcessStartInfo(Application.ExecutablePath, "--leaf")
                { UseShellExecute = false, CreateNoWindow = true }))
            using (var form = new Form { Text = "AGY probe positive control", Width = 320, Height = 100 })
            {
                form.Show();
                var timer = Stopwatch.StartNew();
                while (timer.ElapsedMilliseconds < 500) { Application.DoEvents(); Thread.Sleep(10); }
                form.Close();
                leaf.WaitForExit();
            }
            return 23;
        }
        if (args.Length != 2) return 64;
        string directory = Path.GetFullPath(args[1]);
        if (Directory.Exists(directory)) return 65; // Never overwrite previous evidence.
        Directory.CreateDirectory(directory);
        IntPtr job = IntPtr.Zero, hook = IntPtr.Zero;
        var handles = new List<IntPtr>();
        Child child = new Child();
        bool assigned = false;
        try
        {
            bool control = args[0] == "--self-test";
            string exe = control ? Application.ExecutablePath : Path.GetFullPath(args[0]);
            if (!File.Exists(exe) || !exe.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
                throw new ArgumentException("An existing native executable is required.");
            long consoleWindow = GetConsoleWindow().ToInt64();
            uint consoleProcesses = GetConsoleProcessList(new uint[1], 1);
            int consoleError = Marshal.GetLastWin32Error();
            if (consoleWindow != 0 || consoleProcesses != 0)
                throw new InvalidOperationException("The GUI parent has a console; this attempt is invalid.");
            job = CreateJobObjectW(IntPtr.Zero, IntPtr.Zero);
            Check(job != IntPtr.Zero);
            var startup = new Startup { Size = (uint)Marshal.SizeOf(typeof(Startup)), Flags = 0x100 };
            startup.Input = Open("NUL", 0x80000000, 3); handles.Add(startup.Input);
            startup.Output = Open(Path.Combine(directory, "stdout.private.txt"), 0x40000000, 1); handles.Add(startup.Output);
            startup.Error = Open(Path.Combine(directory, "stderr.private.txt"), 0x40000000, 1); handles.Add(startup.Error);
            Callback = delegate(IntPtr h, uint e, IntPtr w, int obj, int c, uint t, uint ms)
            {
                if (obj == 0 && c == 0) { Shows++; Observe(w, "EVENT_OBJECT_SHOW"); }
            };
            hook = SetWinEventHook(0x8002, 0x8002, IntPtr.Zero, Callback, 0, 0, 0);
            Check(hook != IntPtr.Zero);
            Check(EnumWindows(delegate(IntPtr w, IntPtr p)
            {
                if (IsWindowVisible(w)) { uint pid; Baseline.Add(Key(w, out pid)); }
                return true;
            }, IntPtr.Zero));
            DateTime startedUtc = DateTime.UtcNow;
            Clock.Start();
            var command = new StringBuilder("\"" + exe + "\" " + (control ? "--control" : "usage --json"));
            Check(CreateProcessW(exe, command, IntPtr.Zero, IntPtr.Zero, true, Flags,
                IntPtr.Zero, directory, ref startup, out child));
            Check(AssignProcessToJobObject(job, child.Process));
            assigned = true;
            Check(ResumeThread(child.Thread) != uint.MaxValue);
            bool timeout = false;
            while (WaitForSingleObject(child.Process, 0) == 258 || Count(job).Active != 0)
            {
                Sample();
                if (Clock.ElapsedMilliseconds >= 40000) { timeout = true; Check(TerminateJobObject(job, 124)); break; }
            }
            uint exitCode;
            Check(GetExitCodeProcess(child.Process, out exitCode));
            long processMs = Clock.ElapsedMilliseconds;
            long tail = Clock.ElapsedMilliseconds + 1000;
            while (Clock.ElapsedMilliseconds < tail) Sample();
            Accounting accounting = Count(job);
            foreach (IntPtr h in handles) CloseHandle(h);
            handles.Clear();
            string jsonStatus = null;
            bool validJson = false;
            if (!control)
            {
                try
                {
                    var parsed = new JavaScriptSerializer().DeserializeObject(File.ReadAllText(Path.Combine(directory, "stdout.private.txt"))) as Dictionary<string, object>;
                    validJson = parsed != null;
                    if (parsed != null && parsed.ContainsKey("status")) jsonStatus = Convert.ToString(parsed["status"]);
                }
                catch (ArgumentException) { }
            }
            var result = new { startedUtc = startedUtc.ToString("o"), control, launcherPid = Process.GetCurrentProcess().Id,
                consoleWindow, consoleProcesses, consoleError, childPid = child.Pid,
                method = "GUI PE / CreateProcessW / CREATE_NO_WINDOW | CREATE_SUSPENDED / assign job / ResumeThread",
                creationFlags = "0x08000004", exitCode, timeout, processMs,
                totalProcesses = accounting.Total, descendantProcesses = accounting.Total - 1,
                activeProcesses = accounting.Active, newVisibleWindows = Windows.Count, windows = Windows.Values,
                samples = Samples, maxSampleGapMs = MaxGap, showEvents = Shows, tailMs = 1000,
                validJson, jsonStatus, stdoutBytes = new FileInfo(Path.Combine(directory, "stdout.private.txt")).Length,
                stderrBytes = new FileInfo(Path.Combine(directory, "stderr.private.txt")).Length };
            File.WriteAllText(Path.Combine(directory, "result.json"), new JavaScriptSerializer().Serialize(result));
            if (control) return !timeout && exitCode == 23 && accounting.Total == 2 && accounting.Active == 0 && Windows.Count > 0 ? 0 : 1;
            return timeout ? 124 : 0; // Observation is not a universal window-safety verdict.
        }
        catch (Exception e)
        {
            File.WriteAllText(Path.Combine(directory, "error.txt"), e.ToString());
            return 1;
        }
        finally
        {
            if (hook != IntPtr.Zero) UnhookWinEvent(hook);
            if (assigned) TerminateJobObject(job, 125);
            else if (child.Process != IntPtr.Zero) TerminateProcess(child.Process, 125);
            foreach (IntPtr h in handles) CloseHandle(h);
            if (child.Thread != IntPtr.Zero) CloseHandle(child.Thread);
            if (child.Process != IntPtr.Zero) CloseHandle(child.Process);
            if (job != IntPtr.Zero) CloseHandle(job);
            GC.KeepAlive(Callback);
        }
    }
}
