@echo off
rem Turns Danger OS off, removes it from startup and restarts Explorer to unload it.
if exist "%~dp0DangerOS-Dock.exe" "%~dp0DangerOS-Dock.exe" --restore-taskbar
"%~dp0DangerOS.exe" --uninstall
