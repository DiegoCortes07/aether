# Lists the top-level windows owned by one process, one line each:
#   <handle> visible=<True|False> owner=<handle> class=<window class> title=<title>
# Used by the app smoke to tell whether the Tauri window is shown: .NET's MainWindowHandle may pick a helper
# window instead (the single-instance plugin keeps a visible zero-size one), so it cannot be trusted for that.
# Read-only: it only enumerates windows.
param([Parameter(Mandatory = $true)][uint32]$ProcessId)

Add-Type -TypeDefinition @"
using System;
using System.Text;
using System.Runtime.InteropServices;
using System.Collections.Generic;
public static class AetherWindowList {
  private delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
  [DllImport("user32.dll")] private static extern bool EnumWindows(EnumProc proc, IntPtr lParam);
  [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetClassName(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetWindowText(IntPtr hwnd, StringBuilder text, int max);
  [DllImport("user32.dll")] private static extern IntPtr GetWindow(IntPtr hwnd, uint cmd);
  public static List<string> For(uint pid) {
    var rows = new List<string>();
    EnumWindows(delegate (IntPtr hwnd, IntPtr lParam) {
      uint owner;
      GetWindowThreadProcessId(hwnd, out owner);
      if (owner == pid) {
        var cls = new StringBuilder(256);
        var title = new StringBuilder(256);
        GetClassName(hwnd, cls, 256);
        GetWindowText(hwnd, title, 256);
        rows.Add(hwnd.ToInt64() + " visible=" + IsWindowVisible(hwnd) + " owner=" + GetWindow(hwnd, 4).ToInt64() + " class=" + cls + " title=" + title);
      }
      return true;
    }, IntPtr.Zero);
    return rows;
  }
}
"@

[AetherWindowList]::For($ProcessId) | ForEach-Object { $_ }
