@echo off
rem Emergency off switch: restores Explorer windows immediately (saved in settings),
rem and shows the Windows taskbar again if the Danger OS Dock had hidden it.
"%~dp0DangerOS.exe" --disable
if exist "%~dp0DangerOS-Dock.exe" "%~dp0DangerOS-Dock.exe" --restore-taskbar
