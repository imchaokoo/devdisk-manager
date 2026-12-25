@echo off
setlocal
chcp 65001 >nul
cd /d "%~dp0"
"%~dp0devdisk-manager.exe" menu
if errorlevel 1 pause
