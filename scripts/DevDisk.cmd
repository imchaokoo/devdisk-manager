@echo off
setlocal
chcp 65001 >nul
cd /d "%~dp0"
echo 菜单 14 只读检查。15 首次接盘向导。16 拔插校验。
"%~dp0devdisk-manager.exe" menu
if errorlevel 1 pause
