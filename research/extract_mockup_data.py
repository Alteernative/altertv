"""Build mockup/data.js from cached provider data (offline, no network)."""
import json, time, re, os
import xml.etree.ElementTree as ET

GROUPS = ["8730", "6583", "8898", "6592", "6601", "8501", "8499", "8495", "8899", "6595",
          "6607", "7121", "6613", "6620", "8836", "6781", "6622", "6828"]
NOW = 1797792259                       # server time_now from auth.json (2026-12-20 18:44 UTC)
WIN_FROM, WIN_TO = NOW - 6 * 3600, NOW + 12 * 3600
MAX_PER_GROUP = 45

cats = {c["category_id"]: c["category_name"] for c in json.load(open("get_live_categories.json", encoding="utf-8"))}
streams = json.load(open("get_live_streams.json", encoding="utf-8"))
dtable = {e["start_timestamp"] for e in json.load(open("simple_data_table.json", encoding="utf-8"))["epg_listings"] if e["has_archive"]}

groups, channels, epg_ids = [], [], set()
for gid in GROUPS:
    chs = [s for s in streams if s["category_id"] == gid][:MAX_PER_GROUP]
    groups.append({"id": gid, "name": cats[gid], "count": len(chs)})
    for s in chs:
        channels.append({
            "id": s["stream_id"], "num": s["num"], "name": s["name"].strip(), "logo": s["stream_icon"] or "",
            "group": gid, "epg": s["epg_channel_id"] or "", "archive": int(s["tv_archive"] or 0),
            "archiveDays": int(s["tv_archive_duration"] or 0),
        })
        if s["epg_channel_id"]:
            epg_ids.add(s["epg_channel_id"])

def ts(x):
    return int(time.mktime(time.strptime(x[:14], "%Y%m%d%H%M%S"))) - time.timezone

clean = lambda t: re.sub(r"\s*[ᴺᵉʷᴸᶦᵛ]+\s*", " ", t or "").strip()
progs = {}
for _, el in ET.iterparse("xmltv.xml", events=("end",)):
    if el.tag == "programme":
        ch = el.get("channel")
        if ch in epg_ids:
            a, b = ts(el.get("start")), ts(el.get("stop"))
            if b > WIN_FROM and a < WIN_TO:
                progs.setdefault(ch, []).append([a, b, clean(el.findtext("title")), (el.findtext("desc") or "")[:320]])
        el.clear()
    elif el.tag == "channel":
        el.clear()
for v in progs.values():
    v.sort()

def load(p):
    return json.load(open(p, encoding="utf-8")) if os.path.exists(p) else []

movies = [{"id": m["stream_id"], "name": m["name"], "poster": m["stream_icon"], "rating": m.get("rating"),
           "ext": m["container_extension"]} for m in load("vod_streams_cat.json")[:120]]
series = [{"id": s["series_id"], "name": s["name"], "poster": s["cover"], "rating": s.get("rating"),
           "plot": s.get("plot", ""), "genre": s.get("genre", ""), "year": (s.get("releaseDate") or "")[:4],
           "backdrop": (s.get("backdrop_path") or [""])[0]} for s in load("series_cat.json")[:120]]
def probe(i):
    """Compact provider-side ffprobe summary (info.video / info.audio / info.bitrate)."""
    v, a = i.get("video") or {}, i.get("audio") or {}
    return {"vcodec": v.get("codec_name"), "profile": v.get("profile"), "w": v.get("width"), "h": v.get("height"),
            "fps": v.get("r_frame_rate"), "pix": v.get("pix_fmt"), "transfer": v.get("color_transfer"),
            "primaries": v.get("color_primaries"), "acodec": a.get("codec_name"), "ach": a.get("channels"),
            "arate": a.get("sample_rate"), "alang": (a.get("tags") or {}).get("language"), "kbps": i.get("bitrate")}

vod_info = load("vod_info.json")
series_info = load("series_info.json")

out = {"now": NOW, "groups": groups, "channels": channels, "epg": progs, "movies": movies, "series": series,
       "movieInfo": vod_info and {"id": 1386014, **{k: vod_info["info"].get(k) for k in
                    ["name", "plot", "cast", "director", "genre", "releasedate", "duration", "rating", "backdrop_path", "cover_big"]}, "probe": probe(vod_info["info"])},
       "seriesInfo": series_info and {"id": 33150, "seasons": series_info.get("seasons"),
                    "episodes": {k: [{"id": e["id"], "n": e["episode_num"], "title": e["title"], "img": e["info"].get("movie_image"),
                                      "dur": e["info"].get("duration"), "plot": (e["info"].get("plot") or "")[:200], "probe": probe(e["info"])} for e in v]
                                 for k, v in series_info["episodes"].items()}}}
os.makedirs("../mockup", exist_ok=True)
with open("../mockup/data.js", "w", encoding="utf-8") as f:
    f.write("window.DATA=" + json.dumps(out, ensure_ascii=False, separators=(",", ":")) + ";")
print(f"groups {len(groups)} | channels {len(channels)} | channels w/ epg {sum(1 for c in channels if c['epg'] in progs)} "
      f"| programmes {sum(len(v) for v in progs.values())} | movies {len(movies)} | series {len(series)} "
      f"| size {os.path.getsize('../mockup/data.js')/1e3:.0f} KB")
