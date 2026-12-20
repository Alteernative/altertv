#!/usr/bin/env bash
cd "$(dirname "$0")"
export IPTV_DEV_DATA="$(cd ../research && pwd -W)"
export IPTV_DEV_STREAM="http://127.0.0.1:8765/live/live.ts"
export IPTV_DEV_VOD_STREAM="http://127.0.0.1:8765/movie/vod.mkv"
export IPTV_DEV_CLOCK=auto
export IPTV_DB="$(pwd -W)/dev-data/iptv.db"
exec npx tauri dev "$@"
