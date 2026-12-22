# Lists the top-level windows that belong to a process of the tree below -RootPid (the process itself included) and are
# either visible or console windows. One line per window: "<pid> <process> class=<class> visible=<0|1> title=<title>".
# No output = no window. Used by the Windows tests ("no extra console windows"); reads, changes nothing.
param([Parameter(Mandatory = $true)][int]$RootPid)
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Win {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  public static List<string[]> All() {
    var r = new List<string[]>();
    EnumWindows((h, l) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      var c = new StringBuilder(256); GetClassName(h, c, 256);
      var t = new StringBuilder(256); GetWindowText(h, t, 256);
      r.Add(new[] { pid.ToString(), c.ToString(), IsWindowVisible(h) ? "1" : "0", t.ToString() });
      return true;
    }, IntPtr.Zero);
    return r;
  }
}
'@
$all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
$tree = New-Object 'System.Collections.Generic.HashSet[int]'
[void]$tree.Add($RootPid)
do {
  $before = $tree.Count
  foreach ($p in $all) { if ($tree.Contains([int]$p.ParentProcessId)) { [void]$tree.Add([int]$p.ProcessId) } }
} while ($tree.Count -ne $before)
$names = @{}
foreach ($p in $all) { $names[[int]$p.ProcessId] = $p.Name }
foreach ($w in [Win]::All()) {
  $wpid = [int]$w[0]
  if (-not $tree.Contains($wpid)) { continue }
  $isConsole = $w[1] -eq 'ConsoleWindowClass' -or $w[1] -eq 'PseudoConsoleWindow'
  # ConPTY keeps one hidden pseudo-console window per terminal: it is not visible and is not what a user sees
  if ($w[1] -eq 'PseudoConsoleWindow' -and $w[2] -eq '0') { continue }
  if ($w[2] -eq '1' -or $isConsole) {
    "{0} {1} class={2} visible={3} title={4}" -f $wpid, $names[$wpid], $w[1], $w[2], $w[3]
  }
}
