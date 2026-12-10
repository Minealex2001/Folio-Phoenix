@echo off
rem Doble clic: compila Folio y lo abre. Ver abrir.ps1.
pwsh -NoProfile -ExecutionPolicy Bypass -File "%~dp0abrir.ps1" %*
if errorlevel 1 pause
