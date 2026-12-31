# SPDX-License-Identifier: AGPL-3.0-or-later
# Opens RustyTavern on the desktop and keeps writing down which window is there.
# A program started over SSH has no desktop, so scripts/vm-test-windows runs this
# as a task of the signed-in user.
param([string]$Engine, [int]$Port, [string]$Data)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class Win {
  public struct Rect { public int L, T, R, B; }
  public struct Point { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr w, out Rect r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref Point p);
}
'@
[void][Win]::SetProcessDPIAware()
$status = "C:\rt\window-$Engine.json"
Remove-Item $status -ErrorAction SilentlyContinue
# --no-focus also turns off the message box that says which engine failed. The log still says it.
$app = Start-Process C:\rt\app\rustytavern.exe -PassThru -ArgumentList @(
  "--webview=$Engine", '--no-focus', '--port', $Port, '--data-dir', $Data)
[void]$app.Handle  # without this, ExitCode stays empty
while ($true) {
  $windows = @(Get-Process rustytavern, rustytavern-servo -ErrorAction SilentlyContinue |
    Where-Object { $_.MainWindowTitle -like '*RustyTavern*' } | ForEach-Object {
      $r = New-Object Win+Rect
      $p = New-Object Win+Point
      [void][Win]::GetClientRect($_.MainWindowHandle, [ref]$r)
      [void][Win]::ClientToScreen($_.MainWindowHandle, [ref]$p)
      @{ program = $_.ProcessName; title = $_.MainWindowTitle; x = $p.X; y = $p.Y; width = $r.R; height = $r.B }
    })
  $exit = if ($app.HasExited) { $app.ExitCode } else { $null }
  $text = @{ windows = $windows; exit = $exit } | ConvertTo-Json -Depth 4 -Compress
  [IO.File]::WriteAllText("$status.part", $text)
  Move-Item -Force "$status.part" $status
  if ($app.HasExited) { exit }
  Start-Sleep -Milliseconds 500
}
