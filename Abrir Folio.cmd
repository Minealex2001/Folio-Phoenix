@echo off
rem Doble clic: compila Folio y lo abre. Ver abrir.ps1.
set "PS=pwsh"
where pwsh >nul 2>nul || set "PS=%LOCALAPPDATA%\Microsoft\WindowsApps\pwsh.exe"
if not "%PS%"=="pwsh" if not exist "%PS%" set "PS=powershell"
"%PS%" -NoProfile -ExecutionPolicy Bypass -File "%~dp0abrir.ps1" %*
if errorlevel 1 pause