# Starts Waless, measures RAM while idle and scrolling, saves screenshots, then closes it.
# Messages go straight to its window, so the real mouse and keyboard are not touched.
param([string]$OutDir = $env:TEMP)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class W {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  delegate bool Cb(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(Cb c, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  // The largest visible window: winit also owns small helper windows.
  public static IntPtr Find(uint pid) {
    IntPtr best = IntPtr.Zero; int area = 10000;
    EnumWindows((h, l) => { uint p; R r; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r)) {
        int a = (r.Rt - r.L) * (r.B - r.T); if (a > area) { area = a; best = h; } }
      return true; }, IntPtr.Zero);
    return best;
  }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
}
'@
[void][W]::SetProcessDPIAware()
$p = Start-Process "$PSScriptRoot\..\target\release\waless.exe" -ArgumentList '--demo' -PassThru

function Show-Ram($label) {
  $p.Refresh()
  '{0,-14} private {1,6:N1} MB   working set {2,6:N1} MB   cpu {3:N2} s' -f $label, ($p.PrivateMemorySize64 / 1MB), ($p.WorkingSet64 / 1MB), $p.TotalProcessorTime.TotalSeconds
}
function Save-Shot($name) {
  $r = New-Object W+R; [void][W]::GetWindowRect($h, [ref]$r)
  $b = New-Object Drawing.Bitmap ($r.Rt - $r.L), ($r.B - $r.T)
  $g = [Drawing.Graphics]::FromImage($b); $dc = $g.GetHdc()
  [void][W]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc)
  $b.Save("$OutDir\$name.png"); $g.Dispose(); $b.Dispose()
}
function Get-Point($x, $y) { [IntPtr](($y -shl 16) -bor $x) }

try {
  $h = [IntPtr]::Zero
  for ($i = 0; $i -lt 50 -and $h -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 200; $h = [W]::Find($p.Id) }
  if ($h -eq [IntPtr]::Zero) { throw 'no window appeared' }
  Start-Sleep 4
  Show-Ram 'idle'
  Save-Shot 'waless-dark'

  $c = New-Object W+R; [void][W]::GetClientRect($h, [ref]$c)
  [void][W]::PostMessage($h, 0x200, [IntPtr]0, (Get-Point ([int]($c.Rt * 0.7)) ([int]($c.B * 0.5))))
  for ($i = 0; $i -lt 200; $i++) {
    [void][W]::PostMessage($h, 0x20A, [IntPtr](360 -shl 16), (Get-Point 0 0))
    Start-Sleep -Milliseconds 25
  }
  Start-Sleep 1
  Show-Ram 'after scroll'
  Save-Shot 'waless-scrolled'

  $t = Get-Point 32 ($c.B - 30)
  [void][W]::PostMessage($h, 0x200, [IntPtr]0, $t)
  [void][W]::PostMessage($h, 0x201, [IntPtr]1, $t)
  [void][W]::PostMessage($h, 0x202, [IntPtr]0, $t)
  Start-Sleep 2
  Show-Ram 'settings open'
  Save-Shot 'waless-settings'
  [void][W]::PostMessage($h, 0x200, [IntPtr]0, (Get-Point ([int]($c.Rt * 0.5)) ([int]($c.B * 0.5))))
  for ($i = 0; $i -lt 30; $i++) { [void][W]::PostMessage($h, 0x20A, [IntPtr](-360 * 65536), (Get-Point 0 0)); Start-Sleep -Milliseconds 25 }
  Start-Sleep 1
  Save-Shot 'waless-settings-end'
  [void][W]::MoveWindow($h, 100, 100, 560, 700, $true)
  Start-Sleep 1
  Save-Shot 'waless-narrow'
  $t = Get-Point 32 82
  [void][W]::PostMessage($h, 0x200, [IntPtr]0, $t); [void][W]::PostMessage($h, 0x201, [IntPtr]1, $t); [void][W]::PostMessage($h, 0x202, [IntPtr]0, $t)
  Start-Sleep 1
  Save-Shot 'waless-narrow-chat'
} finally {
  if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit() }
  Remove-Item -Recurse -Force "$env:TEMP\waless-demo-$($p.Id)" -ErrorAction SilentlyContinue
}
