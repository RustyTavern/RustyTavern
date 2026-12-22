# SPDX-License-Identifier: AGPL-3.0-or-later
#
# PowerShell twin of scripts/update (same steps, same fail-closed checks).
#
#   scripts\update.ps1                 update main
#   scripts\update.ps1 <branch>        update that branch instead
#   scripts\update.ps1 -ServerOnly     build without the desktop window
#
# Runs in Windows PowerShell 5.1 and PowerShell 7. From cmd use scripts\update.cmd.
# Result: target\release\rustytavern.exe
[CmdletBinding()]
param(
  [Parameter(Position = 0)][string]$Branch = 'main',
  [switch]$ServerOnly
)
# Continue, not Stop: Windows PowerShell 5.1 turns native stderr into terminating errors under Stop.
# Every native call below checks $LASTEXITCODE itself.
$ErrorActionPreference = 'Continue'

function Fail([string]$msg) { [Console]::Error.WriteLine("update: $msg"); exit 1 }
# Native commands do not throw on a non-zero exit, so every call goes through here.
function Run {
  param([string]$Exe, [string[]]$Rest)
  & $Exe @Rest
  if ($LASTEXITCODE -ne 0) { Fail "'$Exe $($Rest -join ' ')' failed (exit $LASTEXITCODE)" }
}
function Out([string]$Exe, [string[]]$Rest) {
  $o = & $Exe @Rest 2>$null
  if ($LASTEXITCODE -ne 0) { return $null }
  return ($o -join "`n").Trim()
}

foreach ($tool in 'git', 'node', 'npm', 'cargo') {
  if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { Fail "$tool is not installed or not on PATH" }
}

$root = Out git @('rev-parse', '--show-toplevel')
if (-not $root) { Fail 'not inside a git checkout' }
Set-Location $root

if (Out git @('status', '--porcelain', '--untracked-files=no')) {
  Fail 'tracked files have uncommitted changes; commit or stash them first'
}

Run git @('fetch', '--prune', 'origin')
if ($null -eq (Out git @('rev-parse', '--verify', '--quiet', "refs/remotes/origin/$Branch"))) {
  Fail "origin has no branch '$Branch'"
}

& git checkout $Branch 2>$null
if ($LASTEXITCODE -ne 0) {
  & git checkout -b $Branch --track "origin/$Branch"
  if ($LASTEXITCODE -ne 0) { Fail "could not check out '$Branch'" }
}
if ((Out git @('symbolic-ref', '--short', 'HEAD')) -ne $Branch) { Fail "not on '$Branch' after checkout" }

if ((Out git @('rev-list', '--count', "origin/$Branch..HEAD")) -ne '0') {
  Fail "'$Branch' has local commits that are not on origin; push or move them first"
}
& git merge --ff-only "origin/$Branch"
if ($LASTEXITCODE -ne 0) { Fail "'$Branch' cannot fast-forward to origin; resolve it by hand" }

Write-Host "update: on $Branch at $(Out git @('rev-parse', '--short', 'HEAD'))"

Run git @('config', 'core.hooksPath', '.githooks')

Run npm @('--prefix', 'web', 'ci', '--no-audit', '--no-fund')
Run npm @('--prefix', 'web', 'run', 'build')
# The binary embeds web/dist, so the web build comes first.
$cargoArgs = @('build', '-p', 'rt-server', '--release', '--locked')
if ($ServerOnly) { $cargoArgs += '--no-default-features' }
Run cargo $cargoArgs

Write-Host 'update: done. Binary: target\release\rustytavern.exe'
