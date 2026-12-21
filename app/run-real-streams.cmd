@echo off
setlocal
cd /d "%~dp0"
tasklist /FI "IMAGENAME eq IPTVSmartersPro.exe" | find /I "IPTVSmartersPro.exe" >nul && (
  echo IPTV Smarters is running. Quit it first: the account allows 1 connection at a time.
  pause
  exit /b 1
)
tasklist /FI "IMAGENAME eq altertv.exe" | find /I "altertv.exe" >nul && (
  echo AlterTV is already running with different settings. Close it first, then start again.
  pause
  exit /b 1
)
set "IPTV_DEV_DATA=%~dp0..\research"
set "IPTV_DEV_STREAM="
set "IPTV_DEV_VOD_STREAM="
set "IPTV_DB=%~dp0dev-data\iptv.db"
start "" "%~dp0src-tauri\target\release\altertv.exe"
