# SPDX-License-Identifier: AGPL-3.0-or-later
# Runs once, at the first sign-in of a new test machine. SSH answers when it is done.
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force C:\rt | Out-Null
Start-Transcript C:\rt\setup.log

powercfg /change monitor-timeout-ac 0
powercfg /change standby-timeout-ac 0
powercfg /hibernate off

# A plain background, so that a screenshot shows the window and nothing else.
Set-ItemProperty 'HKCU:\Control Panel\Desktop' WallPaper ''
Set-ItemProperty 'HKCU:\Control Panel\Colors' Background '0 0 0'
# Pop-ups would cover the window.
reg add HKCU\Software\Microsoft\Windows\CurrentVersion\PushNotifications /v ToastEnabled /t REG_DWORD /d 0 /f

Copy-Item "$PSScriptRoot\window.ps1" C:\rt\
Expand-Archive "$PSScriptRoot\OpenSSH-Win64.zip" 'C:\Program Files'
Rename-Item 'C:\Program Files\OpenSSH-Win64' OpenSSH
& 'C:\Program Files\OpenSSH\install-sshd.ps1'
New-Item -ItemType Directory -Force C:\ProgramData\ssh | Out-Null
Set-Content C:\ProgramData\ssh\sshd_config @'
PasswordAuthentication no
KbdInteractiveAuthentication no
Subsystem sftp sftp-server.exe
Match Group administrators
  AuthorizedKeysFile __PROGRAMDATA__/ssh/administrators_authorized_keys
'@
$keys = 'C:\ProgramData\ssh\administrators_authorized_keys'
Copy-Item "$PSScriptRoot\ssh-key.pub" $keys
icacls $keys /inheritance:r /grant 'SYSTEM:F' /grant 'BUILTIN\Administrators:F'
New-NetFirewallRule -Name sshd -DisplayName sshd -Direction Inbound -Protocol TCP -LocalPort 22 -Action Allow | Out-Null
Set-Service sshd -StartupType Automatic
Start-Service sshd
Stop-Transcript
