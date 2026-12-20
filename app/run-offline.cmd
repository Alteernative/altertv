@echo off
setlocal
cd /d "%~dp0"
start "IPTV test stream" /min python ..\poc-mpv\media\server.py
set "IPTV_DEV_DATA=%~dp0..\research"
set "IPTV_DEV_STREAM=http://127.0.0.1:8765/live/live.ts"
set "IPTV_DEV_VOD_STREAM=http://127.0.0.1:8765/movie/vod.mkv"
set "IPTV_DEV_CLOCK=auto"
set "IPTV_DB=%~dp0dev-data\iptv.db"
start "" "%~dp0src-tauri\target\release\altertv.exe"
