@echo off
rem Emergency off switch: restores Explorer windows immediately (saved in settings),
rem and shows the Windows taskbar again if the Hyalo Dock had hidden it.
"%~dp0hyalo.exe" --disable
if exist "%~dp0hyalo-dock.exe" "%~dp0hyalo-dock.exe" --restore-taskbar
