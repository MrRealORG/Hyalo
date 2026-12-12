@echo off
rem Turns Hyalo off, removes it from startup and restarts Explorer to unload it.
if exist "%~dp0hyalo-dock.exe" "%~dp0hyalo-dock.exe" --restore-taskbar
"%~dp0hyalo.exe" --uninstall
