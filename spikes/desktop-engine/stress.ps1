# SPDX-License-Identifier: AGPL-3.0-or-later
# Spike: stress test. For each engine and tab count, start the host, sample memory of
# the host and the processes it started every 2 s until the page posts its result
# (or the host exits = crash, or the timeout passes = hang), then stop only those processes.
# No Firefox. Process matching follows measure.ps1 (start time checks, see README).
param([int[]]$TabCounts = @(10, 25, 50, 100), [int]$Runs = 5, [int]$Streams = 3, [int]$TimeoutSec = 240, [string]$Out = "")
$d = $PSScriptRoot
if (-not $Out) { $Out = "$d\results-stress-mem.tsv" }
$engines = @{ webview2 = "$d\target-wry\release\host-wry.exe"; servo = "$d\target\release\host-servo.exe" }
$resultFile = "$d\results-stress.jsonl"
$scriptStart = Get-Date
function Get-Tree($rootId) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, CreationDate
  $byId = @{}; foreach ($x in $all) { $byId[[int]$x.ProcessId] = $x }
  if (-not $byId.ContainsKey([int]$rootId)) { return @() }
  $tree = @($rootId); $added = $true
  while ($added) { $added = $false
    foreach ($x in $all) {
      if ($tree -contains $x.ProcessId -or -not ($tree -contains $x.ParentProcessId)) { continue }
      if ($x.CreationDate -lt $scriptStart -or $x.CreationDate -lt $byId[[int]$x.ParentProcessId].CreationDate) { continue }
      $tree += $x.ProcessId; $added = $true } }
  $tree
}
if (-not (Test-Path $Out)) { "run`tengine`ttabs`tstreams`toutcome`tseconds`tprocesses`tpeak_private_MB`tfinal_private_MB`tfree_RAM_MB" | Out-File $Out -Encoding utf8 }
foreach ($r in 1..$Runs) {
  foreach ($tabs in $TabCounts) {
    foreach ($e in @('webview2', 'servo')) {
      $id = "$e-$tabs-$Streams-$r-" + (Get-Date -Format HHmmss)
      $url = "http://127.0.0.1:5199/?tabs=$tabs&all=1&streams=$Streams&run=$id"
      $p = Start-Process -FilePath $engines[$e] -ArgumentList $url -PassThru
      $t0 = Get-Date; $peak = 0; $last = 0; $n = 0; $outcome = 'hang'; $tree = @($p.Id)
      while (((Get-Date) - $t0).TotalSeconds -lt $TimeoutSec) {
        Start-Sleep -Seconds 2
        if ($p.HasExited) { $outcome = "crash(exit $($p.ExitCode))"; break }
        $tree = Get-Tree $p.Id
        $procs = $tree | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
        $n = $procs.Count; $last = ($procs | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB
        if ($last -gt $peak) { $peak = $last }
        if ((Test-Path $resultFile) -and (Select-String -Path $resultFile -SimpleMatch $id -Quiet)) { $outcome = 'ok'; break }
      }
      $secs = [int]((Get-Date) - $t0).TotalSeconds
      $free = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB
      $tree | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
      "{0}`t{1}`t{2}`t{3}`t{4}`t{5}`t{6}`t{7:F0}`t{8:F0}`t{9:F0}" -f $id, $e, $tabs, $Streams, $outcome, $secs, $n, $peak, $last, $free | Tee-Object -FilePath $Out -Append
      Start-Sleep -Seconds 3
    }
  }
}
