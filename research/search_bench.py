"""Offline search benchmark on cached provider data (no network)."""
import json, os, re, sqlite3, time, unicodedata
import xml.etree.ElementTree as ET

DB = "search_bench.db"
if os.path.exists(DB):
    os.remove(DB)

def norm(s: str) -> str:
    """Lowercase, strip accents, drop provider decorations (FR ★, FHD, [4K], ◉ ...)."""
    s = unicodedata.normalize("NFKD", s or "")
    s = "".join(c for c in s if not unicodedata.combining(c)).lower()
    s = re.sub(r"[^\w\s+]", " ", s)                       # symbols ★ ❖ ◉ | : [ ]
    s = re.sub(r"\b(fhd|uhd|hd|sd|4k|hevc|h265|vip|raw|backup)\b", " ", s)
    return re.sub(r"\s+", " ", s).strip()

db = sqlite3.connect(DB)
db.executescript("""
PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
CREATE TABLE groups(id TEXT PRIMARY KEY, name TEXT);
CREATE TABLE channels(id INTEGER PRIMARY KEY, stream_id INTEGER, name TEXT, group_id TEXT, epg_id TEXT);
CREATE TABLE programmes(id INTEGER PRIMARY KEY, epg_id TEXT, start INTEGER, stop INTEGER, title TEXT, descr TEXT);
-- word/prefix search (fast, typo-sensitive) and trigram (substring) search
CREATE VIRTUAL TABLE groups_fts   USING fts5(name, tokenize='trigram remove_diacritics 1', content='');
CREATE VIRTUAL TABLE channels_fts USING fts5(name, tokenize='trigram remove_diacritics 1', content='');
CREATE VIRTUAL TABLE prog_fts     USING fts5(title, descr, tokenize='unicode61 remove_diacritics 2', prefix='2 3', content='');
""")

t0 = time.perf_counter()
cats = json.load(open("get_live_categories.json", encoding="utf-8"))
db.executemany("INSERT INTO groups VALUES(?,?)", [(c["category_id"], c["category_name"]) for c in cats])
db.executemany("INSERT INTO groups_fts(rowid,name) VALUES(?,?)", [(int(c["category_id"]), norm(c["category_name"])) for c in cats])
streams = json.load(open("get_live_streams.json", encoding="utf-8"))
db.executemany("INSERT INTO channels VALUES(?,?,?,?,?)", [(i, s["stream_id"], s["name"], s["category_id"], s["epg_channel_id"]) for i, s in enumerate(streams, 1)])
db.executemany("INSERT INTO channels_fts(rowid,name) VALUES(?,?)", [(i, norm(s["name"])) for i, s in enumerate(streams, 1)])
t1 = time.perf_counter()

def ts(x):  # "20261217170000 +0000"
    return int(time.mktime(time.strptime(x[:14], "%Y%m%d%H%M%S"))) - time.timezone

batch, n = [], 0
for _, el in ET.iterparse("xmltv.xml", events=("end",)):
    if el.tag == "programme":
        n += 1
        batch.append((n, el.get("channel"), ts(el.get("start")), ts(el.get("stop")), el.findtext("title") or "", el.findtext("desc") or ""))
        el.clear()
        if len(batch) >= 50000:
            db.executemany("INSERT INTO programmes VALUES(?,?,?,?,?,?)", batch); batch.clear()
    elif el.tag == "channel":
        el.clear()
db.executemany("INSERT INTO programmes VALUES(?,?,?,?,?,?)", batch)
t2 = time.perf_counter()
db.execute("INSERT INTO prog_fts(rowid,title,descr) SELECT id,title,descr FROM programmes")
db.execute("CREATE INDEX ix_prog ON programmes(epg_id,start)")
db.commit()
t3 = time.perf_counter()
print(f"import channels+groups: {t1-t0:.1f}s | parse+insert {n:,} programmes: {t2-t1:.1f}s | build FTS+index: {t3-t2:.1f}s")
print(f"DB size: {os.path.getsize(DB)/1e6:.0f} MB\n")

NOW = int(time.time())

def bench(label, sql, args, show):
    db.execute(sql, args).fetchall()                      # warm
    t = time.perf_counter(); rows = db.execute(sql, args).fetchall(); ms = (time.perf_counter() - t) * 1000
    print(f"  {label:<38} {ms:7.1f} ms  {len(rows):>5} hits  e.g. {show(rows)[:90]}")

def channels(q):
    return ("SELECT c.name FROM channels_fts f JOIN channels c ON c.id=f.rowid WHERE channels_fts MATCH ? ORDER BY rank LIMIT 50",
            ('"' + norm(q) + '"',))
def groups(q):
    return ("SELECT g.name FROM groups_fts f JOIN groups g ON CAST(g.id AS INT)=f.rowid WHERE groups_fts MATCH ? ORDER BY rank LIMIT 20",
            ('"' + norm(q) + '"',))
def progs(q, upcoming=True):
    terms = " ".join(w + "*" for w in norm(q).split())
    where = "AND p.stop > ?" if upcoming else ""
    args = (f"title : ({terms})", NOW) if upcoming else (f"title : ({terms})",)
    return (f"SELECT p.title, datetime(p.start,'unixepoch') FROM prog_fts f JOIN programmes p ON p.id=f.rowid "
            f"WHERE prog_fts MATCH ? {where} ORDER BY p.start LIMIT 100", args)

first = lambda r: " | ".join(str(x[0]) for x in r[:3])
print("CHANNELS (substring, accent-insensitive):")
for q in ["m6", "bein", "canal+", "france 2", "eurosport", "tf1"]:
    bench(f'"{q}"', *channels(q), first)
print("GROUPS:")
for q in ["sport", "france", "premier league", "xmas"]:
    bench(f'"{q}"', *groups(q), first)
print("EPG titles (word/prefix, upcoming only):")
for q in ["ncis", "lakers", "champions league", "meteo", "journal", "simpson"]:
    bench(f'"{q}"', *progs(q), lambda r: " | ".join(f"{a} @{b}" for a, b in r[:2]))
print("EPG titles+descriptions, all dates:")
sql = "SELECT p.title FROM prog_fts f JOIN programmes p ON p.id=f.rowid WHERE prog_fts MATCH ? LIMIT 100"
for q in ["mbappe", "real madrid"]:
    bench(f'"{q}" (desc)', sql, (" ".join(w + "*" for w in norm(q).split()),), first)
