# SPDX-License-Identifier: AGPL-3.0-or-later
param([int]$Runs = 3)
# Firefox runs use a separate throwaway profile; -Marker limits cleanup to processes using it.
$d = $PSScriptRoot
$m = "$d\measure.ps1"
$wry = "$d\target-wry\release\host-wry.exe"; $servo = "$d\target\release\host-servo.exe"
$ff = "C:\Program Files\Mozilla Firefox\firefox.exe"
$prof = "C:\Users\rihoj\AppData\Local\Temp\claude\s\354946792751\scratchpad\ffprofile"
$u = "http://127.0.0.1:5199/"
$ffTabs = @("-no-remote", "-new-instance", "-profile", "`"$prof`"") + (1..10 | ForEach-Object { "${u}?tabs=1&t=$_" })
"label`tprocesses`tprivate_MB_median`tworkingset_MB_median`tprivate_spread_MB`tfree_RAM_before_MB`tfree_RAM_after_MB"
foreach ($r in 1..$Runs) {
  & $m -Exe $wry -ArgList "${u}?tabs=10&all=1" -Label "webview2_10tabs"
  & $m -Exe $servo -ArgList "${u}?tabs=10&all=1" -Label "servo_10tabs"
  & $m -Exe $ff -ArgList (@("-no-remote", "-new-instance", "-profile", "`"$prof`"", "${u}?tabs=10&all=1")) -Label "firefox_1tab_10inapp" -Marker "ffprofile"
  & $m -Exe $ff -ArgList $ffTabs -SettleSec 35 -Label "firefox_10browsertabs" -Marker "ffprofile"
  & $m -Exe $wry -ArgList "${u}?tabs=10&all=1&stream=1" -Label "webview2_10tabs_streaming"
  & $m -Exe $servo -ArgList "${u}?tabs=10&all=1&stream=1" -Label "servo_10tabs_streaming"
}
