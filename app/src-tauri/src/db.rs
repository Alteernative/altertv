use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sources(
  id INTEGER PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, url TEXT NOT NULL,
  username TEXT, password TEXT, epg_url TEXT, info TEXT,
  last_refresh INTEGER, last_epg INTEGER, created INTEGER NOT NULL DEFAULT (unixepoch()));
CREATE TABLE IF NOT EXISTS groups(
  id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, ext_id TEXT NOT NULL,
  name TEXT NOT NULL, dn TEXT NOT NULL, cc TEXT NOT NULL, nn TEXT NOT NULL, sort INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS channels(
  id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, group_id INTEGER, ext_key TEXT NOT NULL,
  stream_id INTEGER, num INTEGER NOT NULL, name TEXT NOT NULL, dn TEXT NOT NULL, cc TEXT NOT NULL,
  quality TEXT NOT NULL, ini TEXT NOT NULL, logo TEXT, epg_id TEXT, archive_days INTEGER NOT NULL DEFAULT 0,
  url TEXT, nn TEXT NOT NULL, sort INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS ix_ch_group ON channels(group_id, sort);
CREATE INDEX IF NOT EXISTS ix_ch_epg ON channels(source_id, epg_id);
CREATE INDEX IF NOT EXISTS ix_ch_key ON channels(source_id, ext_key);
CREATE INDEX IF NOT EXISTS ix_ch_num ON channels(num);
CREATE TABLE IF NOT EXISTS programmes(
  id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, epg_id TEXT NOT NULL,
  start INTEGER NOT NULL, stop INTEGER NOT NULL, title TEXT NOT NULL, descr TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS ix_prog ON programmes(source_id, epg_id, start);
CREATE TABLE IF NOT EXISTS favourites(source_id INTEGER NOT NULL, ext_key TEXT NOT NULL, added INTEGER NOT NULL,
  PRIMARY KEY(source_id, ext_key));
CREATE TABLE IF NOT EXISTS recent(source_id INTEGER NOT NULL, ext_key TEXT NOT NULL, at INTEGER NOT NULL,
  PRIMARY KEY(source_id, ext_key));
CREATE TABLE IF NOT EXISTS reminders(source_id INTEGER NOT NULL, ext_key TEXT NOT NULL, start INTEGER NOT NULL,
  stop INTEGER NOT NULL, title TEXT NOT NULL, PRIMARY KEY(source_id, ext_key, start));
CREATE TABLE IF NOT EXISTS vod_categories(
  id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, kind TEXT NOT NULL, ext_id INTEGER NOT NULL,
  name TEXT NOT NULL, dn TEXT NOT NULL, cc TEXT NOT NULL, sort INTEGER NOT NULL,
  fetched INTEGER, items INTEGER, UNIQUE(source_id, kind, ext_id));
CREATE TABLE IF NOT EXISTS vod(
  id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, kind TEXT NOT NULL, ext_id INTEGER NOT NULL,
  cat INTEGER NOT NULL, name TEXT NOT NULL, title TEXT NOT NULL, year INTEGER, quality TEXT NOT NULL,
  cc TEXT NOT NULL, poster TEXT, rating REAL, added INTEGER, ext TEXT, genre TEXT, plot TEXT, nn TEXT NOT NULL,
  sort INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS ix_vod_cat ON vod(source_id, kind, cat, sort);
CREATE INDEX IF NOT EXISTS ix_vod_ext ON vod(source_id, kind, ext_id);
CREATE TABLE IF NOT EXISTS vod_info(source_id INTEGER NOT NULL, kind TEXT NOT NULL, ext_id INTEGER NOT NULL,
  fetched INTEGER NOT NULL, json TEXT NOT NULL, PRIMARY KEY(source_id, kind, ext_id));
CREATE TABLE IF NOT EXISTS progress(source_id INTEGER NOT NULL, kind TEXT NOT NULL, ext_id INTEGER NOT NULL,
  pos REAL NOT NULL, dur REAL NOT NULL, updated INTEGER NOT NULL, watched INTEGER NOT NULL DEFAULT 0,
  title TEXT NOT NULL, poster TEXT, parent INTEGER, ext TEXT, PRIMARY KEY(source_id, kind, ext_id));
CREATE TABLE IF NOT EXISTS group_prefs(source_id INTEGER NOT NULL, ext_id TEXT NOT NULL,
  hidden INTEGER NOT NULL DEFAULT 0, pos INTEGER, name TEXT, PRIMARY KEY(source_id, ext_id));
CREATE TABLE IF NOT EXISTS channel_prefs(source_id INTEGER NOT NULL, group_ext TEXT NOT NULL, ext_key TEXT NOT NULL,
  pos INTEGER NOT NULL, PRIMARY KEY(source_id, group_ext, ext_key));
CREATE TABLE IF NOT EXISTS channel_hidden(source_id INTEGER NOT NULL, group_ext TEXT NOT NULL, ext_key TEXT NOT NULL,
  PRIMARY KEY(source_id, group_ext, ext_key));
CREATE TABLE IF NOT EXISTS track_prefs(source_id INTEGER NOT NULL, kind TEXT NOT NULL, ext_id TEXT NOT NULL,
  audio TEXT, sub TEXT, sub_hint TEXT, PRIMARY KEY(source_id, kind, ext_id));
CREATE TABLE IF NOT EXISTS recordings(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, channel_id INTEGER NOT NULL,
  channel_name TEXT NOT NULL, title TEXT NOT NULL, start INTEGER NOT NULL, stop INTEGER NOT NULL, status TEXT NOT NULL,
  file TEXT, error TEXT, catchup INTEGER NOT NULL DEFAULT 0, created INTEGER NOT NULL DEFAULT (unixepoch()));
CREATE TABLE IF NOT EXISTS settings(k TEXT PRIMARY KEY, v TEXT NOT NULL);
CREATE VIRTUAL TABLE IF NOT EXISTS channels_fts USING fts5(nn, tokenize='trigram remove_diacritics 1',
  content='channels', content_rowid='id');
CREATE VIRTUAL TABLE IF NOT EXISTS groups_fts USING fts5(nn, tokenize='trigram remove_diacritics 1',
  content='groups', content_rowid='id');
CREATE VIRTUAL TABLE IF NOT EXISTS prog_fts USING fts5(title, descr, tokenize='unicode61 remove_diacritics 2',
  prefix='2 3', content='programmes', content_rowid='id');
";

pub struct Db {
    pub path: PathBuf,
    pub conn: Mutex<Connection>,
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-65536;")?;
    c.busy_timeout(std::time::Duration::from_secs(30))?;
    Ok(c)
}

impl Db {
    pub fn init(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let c = open(path).map_err(|e| e.to_string())?;
        c.execute_batch(SCHEMA).map_err(|e| format!("schema: {e}"))?;
        let _ = c.execute("ALTER TABLE recordings ADD COLUMN ended INTEGER", []);
        let _ = c.execute("ALTER TABLE recordings ADD COLUMN parts INTEGER NOT NULL DEFAULT 1", []);
        Ok(Db { path: path.to_path_buf(), conn: Mutex::new(c) })
    }

    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        let c = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        f(&c).map_err(|e| e.to_string())
    }

    pub fn setting(&self, k: &str) -> Option<String> {
        self.with(|c| c.query_row("SELECT v FROM settings WHERE k=?", [k], |r| r.get(0)).optional())
            .ok()
            .flatten()
    }

    pub fn set_setting(&self, k: &str, v: &str) -> Result<(), String> {
        self.with(|c| c.execute("INSERT INTO settings(k,v) VALUES(?,?) ON CONFLICT(k) DO UPDATE SET v=excluded.v", params![k, v]))
            .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts5_trigram_with_diacritics_is_available() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        let v: String = c.query_row("SELECT sqlite_version()", [], |r| r.get(0)).unwrap();
        c.execute("INSERT INTO groups(id,source_id,ext_id,name,dn,cc,nn,sort) VALUES(1,1,'1','x','x','','cinema 4k',0)", []).unwrap();
        c.execute("INSERT INTO groups_fts(groups_fts) VALUES('rebuild')", []).unwrap();
        let n: i64 = c.query_row("SELECT count(*) FROM groups_fts WHERE groups_fts MATCH '\"ném\"'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1, "sqlite {v}");
    }
}
