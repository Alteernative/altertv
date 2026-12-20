import json
import os
import sys
import time
import urllib.request

H, U, P = os.environ["H"], os.environ["U"], os.environ["P"]
UA = "TiviMate/4.7.0"
GAP = 5.0
HERE = os.path.dirname(os.path.abspath(__file__))
last = [0.0]


def get(action, out):
    path = os.path.join(HERE, out)
    if os.path.exists(path):
        print(f"skip {out} (already saved)", flush=True)
        return json.load(open(path, encoding="utf-8"))
    wait = GAP - (time.time() - last[0])
    if wait > 0:
        time.sleep(wait)
    url = f"{H}/player_api.php?username={U}&password={P}&action={action}"
    req = urllib.request.Request(url, headers={"User-Agent": UA})
    t0 = time.time()
    with urllib.request.urlopen(req, timeout=90) as r:
        body = r.read()
    last[0] = time.time()
    data = json.loads(body)
    open(path, "wb").write(body)
    n = len(data) if isinstance(data, list) else len(data.get("episodes") or {}) if isinstance(data, dict) else 0
    print(f"{time.strftime('%H:%M:%S')} {out}: {len(body) / 1024:.0f} KB, {n} items, {time.time() - t0:.1f} s", flush=True)
    return data


if __name__ == "__main__":
    mode = sys.argv[1]
    ids = sys.argv[2:]
    for i in ids:
        if mode == "movies":
            get(f"get_vod_streams&category_id={i}", f"vod_streams_{i}.json")
        elif mode == "series":
            get(f"get_series&category_id={i}", f"series_{i}.json")
        elif mode == "vodinfo":
            get(f"get_vod_info&vod_id={i}", f"vod_info_{i}.json")
        elif mode == "seriesinfo":
            get(f"get_series_info&series_id={i}", f"series_info_{i}.json")
