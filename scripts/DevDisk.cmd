@echo off
setlocal
chcp 65001 >nul
cd /d "%~dp0"
echo 菜单 14 只读检查新盘。菜单 13 备份与恢复 IDE 配置。
"%~dp0devdisk-manager.exe" menu
if errorlevel 1 pause
