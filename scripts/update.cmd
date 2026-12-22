@echo off
rem SPDX-License-Identifier: AGPL-3.0-or-later
rem cmd wrapper for update.ps1. Usage: scripts\update.cmd [branch] [-ServerOnly]
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0update.ps1" %*
exit /b %ERRORLEVEL%
