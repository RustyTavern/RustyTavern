# SPDX-License-Identifier: AGPL-3.0-or-later
# Spike: start a program, wait for it to settle, sample memory of its whole process tree
# (the program plus every child process), then stop the tree. Other programs on the
# machine are not counted. Private bytes (commit) is used because Windows can trim
# working sets under memory pressure, which makes working-set numbers noisy.
param([string]$Exe, [string[]]$ArgList, [int]$SettleSec = 25, [int]$Samples = 5, [string]$Label, [string]$Shot = "", [string]$Marker = "")
Add-Type -AssemblyName System.Drawing
# Windows reuses process ids, and a process keeps the id of a parent that has exited.
# Matching on parent id alone can therefore pick up unrelated programs (it once closed
# the user's own Firefox). A process counts only if it started after this script did
# and after its parent, and (when -Marker is given) its command line contains the marker.
$scriptStart = Get-Date
function Get-Tree($rootId) {
  $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, CreationDate, CommandLine
  $byId = @{}; foreach ($x in $all) { $byId[$x.ProcessId] = $x }
  if (-not $byId.ContainsKey($rootId)) { return @() }
  $tree = @($rootId); $added = $true
  while ($added) { $added = $false
    foreach ($x in $all) {
      if ($tree -contains $x.ProcessId -or -not ($tree -contains $x.ParentProcessId)) { continue }
      if ($x.CreationDate -lt $scriptStart) { continue }
      if ($x.CreationDate -lt $byId[$x.ParentProcessId].CreationDate) { continue }
      if ($Marker -and ($x.CommandLine -notlike "*$Marker*")) { continue }
      $tree += $x.ProcessId; $added = $true } }
  $tree
}
$freeBefore = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB
$p = Start-Process -FilePath $Exe -ArgumentList $ArgList -PassThru
Start-Sleep -Seconds $SettleSec
$privs = @(); $wss = @(); $count = 0
for ($i = 0; $i -lt $Samples; $i++) {
  $procs = Get-Tree $p.Id | ForEach-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }
  $count = $procs.Count
  $privs += ($procs | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB
  $wss += ($procs | Measure-Object WorkingSet64 -Sum).Sum / 1MB
  Start-Sleep -Seconds 2
}
if ($Shot) {
  $bmp = New-Object System.Drawing.Bitmap 1920, 1080
  $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen(0, 0, 0, 0, $bmp.Size); $bmp.Save($Shot); $g.Dispose(); $bmp.Dispose()
}
$freeAfter = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB
Get-Tree $p.Id | ForEach-Object { Stop-Process -Id $_ -Force -ErrorAction SilentlyContinue }
$sp = $privs | Sort-Object; $sw = $wss | Sort-Object
"{0}`t{1}`t{2:N0}`t{3:N0}`t{4:N0}`t{5:N0}`t{6:N0}" -f $Label, $count, $sp[[int]($sp.Count/2)], $sw[[int]($sw.Count/2)], ($sp[-1]-$sp[0]), $freeBefore, $freeAfter
