# Provider API research (2026-12-20)

10 requests total, spaced ≥4s apart. No streams opened (account = 1 max connection, 24h trial).
Responses cached in this folder — **use these for development, don't re-fetch.**
⚠ Files contain credentials — keep out of git.

## Account (player_api.php, no action)
- trial, `max_connections: 1`, exp = created + 24h, formats `m3u8`, `ts`
- server tz `Africa/Dakar` (UTC). EPG `start`/`end` strings are server-local → **use `*_timestamp` fields**.
- Server sends `Access-Control-Allow-Origin: *`.

## Endpoints & sizes
| Call | Result |
|---|---|
| `player_api.php?action=get_live_categories` | 461 cats `{category_id, category_name, parent_id}` |
| `action=get_live_streams` | 21,911 streams, 6.7 MB (0.47 MB gzipped) |
| `action=get_vod_categories` / `get_series_categories` | 202 / 115 cats (full lists not fetched) |
| `action=get_short_epg&stream_id=X&limit=N` | next N programmes, **title/description base64** |
| `action=get_simple_data_table&stream_id=X` | full EPG for 1 channel (~241 entries), `has_archive` flag for catchup |
| `xmltv.php` | 257 MB XML on a single line (40 MB gzip, ~9s). 6,254 channels, 797,552 programmes, range −3d … +3d, times `YYYYMMDDhhmmss +0000` |
| `get.php?type=m3u_plus&output=ts` | 182 MB, 787,364 entries (live + 128k movies + 637k series episodes) |

## Stream fields (live)
`num, name, stream_type, stream_id, stream_icon, epg_channel_id, added, category_id, custom_sid, tv_archive, direct_source, tv_archive_duration`
- 8,603 have `epg_channel_id`; 8,584 of them match an XMLTV `<channel id>`.
- 406 have catchup (`tv_archive=1`, duration in days).

## URL formats
- Live: `{host}/live/{user}/{pass}/{stream_id}.{ts|m3u8}` (M3U uses short form `{host}/{user}/{pass}/{id}`)
- Movie: `{host}/movie/{user}/{pass}/{id}.{ext}` — Series: `{host}/series/{user}/{pass}/{id}.{ext}`
- Catchup (standard Xtream): `{host}/timeshift/{user}/{pass}/{duration_min}/{YYYY-MM-DD:HH-MM}/{stream_id}.ts`

## Live stream test (M6 FHD, id 2632, 8s, 1 connection, released after)
- `/live/{u}/{p}/{id}.ts` → **302** to edge `http://edge.example/...ts?token=…&fid=…` → 200 `video/mp2t`
- First byte 0.53s; 12.8 MB in 8s (initial burst, faster than realtime)
- H.264 High 1080p25 + AAC-LC 48k stereo (lang `fra`), MPEG-TS, ~9.2 Mbps
- Player must follow redirects; tokenised edge URL → don't cache it, always start from the `/live/` URL.
- `active_cons` back to 0 a few seconds after disconnect. Sample: `sample.ts`, frame: `frame.jpg`.

## HLS (.m3u8) live
- `/live/{u}/{p}/{id}.m3u8` → 302 to edge → HLS v3 playlist, 15 × 4s segments, **relative** segment paths `/hls/{u}/{p}/{id}/{hash}/{id}_{seq}.ts` (resolve against edge host, no token needed on segments)
- Segment: 4.6 MB, same H.264 1080p25 + AAC. → Both ts and m3u8 work; ts is simpler for mpv, m3u8 gives a 60s window.

## Catchup (timeshift) ✅
- `/timeshift/{u}/{p}/{duration_min}/{YYYY-MM-DD:HH-MM}/{stream_id}.ts` (time in **UTC/server tz**) → 302 to `/streaming/timeshift.php?token=…` → 200 `video/mp2t`
- Tested NCIS: Los Angeles on M6 from yesterday 21:50 UTC — correct programme (`catchup.jpg`).
- Delivered **much faster than realtime** (77 MB in 8s) → cap player read-ahead (mpv `demuxer-max-bytes`) to be polite.
- Use `has_archive` from `get_simple_data_table` + `tv_archive_duration` to know what's replayable.

## Movies (VOD) ✅
- `get_vod_streams&category_id=X` (865 movies in FR 4K, 45 KB) — **always fetch per category**, never the full 128k list.
- `get_vod_info&vod_id=X` → `info` (tmdb_id, plot, cast, director, genre, backdrop, trailer, duration, video/audio probe) + `movie_data`
- `/movie/{u}/{p}/{id}.{container_extension}` → 302 to edge → **206 Range supported** (seek to middle OK, ~0.5s first byte)
- Sample "4K" movie: 28 GB MKV, actually 3D SBS 3840×1080 H.264, audio EAC3 + AC3 + **TrueHD 7.1**, 4 **PGS** subs → needs mpv (browser can't).

## Series ✅
- `get_series&category_id=X` (141 in FR SERIES 4K) → `series_id`, cover, plot, cast, genre, rating, backdrop, trailer
- `get_series_info&series_id=X` → `{seasons[], info, episodes{ "1":[...], "2":[...] }}`; episode `id` + `container_extension` + info (tmdb, plot, duration, image)
- `/series/{u}/{p}/{episode_id}.{ext}` → 302 → 206 Range OK
- Sample episode: 1.7 GB, **HEVC Main10 4K HDR10** (smpte2084) + EAC3 5.1 + ASS subs → mpv w/ HDR handling (d3d11 / gpu-next).

`active_cons` returned to 0 after every test. Total session: ~21 requests.

## Implications for the app
- XMLTV must be **stream-parsed** (SAX), never loaded whole; store in SQLite indexed by (channel, start).
- Raw M3U imports can be ~800k entries / 180 MB → streaming parser + bulk DB insert.
- For Xtream, prefer JSON API over M3U (far smaller); refresh EPG at most ~1×/day.
- Only one connection: stop the current stream before starting another (no previews / multi-view on this account).
