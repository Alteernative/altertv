use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sources(
  id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, name TEXT NOT NULL, url TEXT NOT NULL,
  username TEXT, password TEXT, epg_url TEXT, info TEXT,
  last_refresh INTEGER, last_epg INTEGER, created INTEGER NOT NULL DEFAULT (unixepoch()),
  epg_gen INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS groups(
  id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, ext_id TEXT NOT NULL,
  name TEXT NOT NULL, dn TEXT NOT NULL, cc TEXT NOT NULL, nn TEXT NOT NULL, sort INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS channels(
  id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, group_id INTEGER, ext_key TEXT NOT NULL,
  stream_id INTEGER, num INTEGER NOT NULL, name TEXT NOT NULL, dn TEXT NOT NULL, cc TEXT NOT NULL,
  quality TEXT NOT NULL, ini TEXT NOT NULL, logo TEXT, epg_id TEXT, archive_days INTEGER NOT NULL DEFAULT 0,
  url TEXT, nn TEXT NOT NULL, sort INTEGER NOT NULL, catchup_url TEXT, catchup_correction INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS ix_ch_group ON channels(group_id, sort);
CREATE INDEX IF NOT EXISTS ix_ch_epg ON channels(source_id, epg_id);
CREATE INDEX IF NOT EXISTS ix_ch_key ON channels(source_id, ext_key);
CREATE INDEX IF NOT EXISTS ix_ch_num ON channels(num);
CREATE TABLE IF NOT EXISTS programmes(
  id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, epg_id TEXT NOT NULL,
  start INTEGER NOT NULL, stop INTEGER NOT NULL, title TEXT NOT NULL, descr TEXT NOT NULL,
  gen INTEGER NOT NULL DEFAULT 0);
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
  hidden INTEGER NOT NULL DEFAULT 0, pos INTEGER, name TEXT, nn TEXT, PRIMARY KEY(source_id, ext_id));
CREATE TABLE IF NOT EXISTS channel_prefs(source_id INTEGER NOT NULL, group_ext TEXT NOT NULL, ext_key TEXT NOT NULL,
  pos INTEGER NOT NULL, PRIMARY KEY(source_id, group_ext, ext_key));
CREATE TABLE IF NOT EXISTS channel_hidden(source_id INTEGER NOT NULL, group_ext TEXT NOT NULL, ext_key TEXT NOT NULL,
  PRIMARY KEY(source_id, group_ext, ext_key));
CREATE TABLE IF NOT EXISTS track_prefs(source_id INTEGER NOT NULL, kind TEXT NOT NULL, ext_id TEXT NOT NULL,
  audio TEXT, sub TEXT, sub_hint TEXT, PRIMARY KEY(source_id, kind, ext_id));
CREATE TABLE IF NOT EXISTS recordings(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, channel_id INTEGER NOT NULL,
  channel_name TEXT NOT NULL, title TEXT NOT NULL, start INTEGER NOT NULL, stop INTEGER NOT NULL, status TEXT NOT NULL,
  file TEXT, error TEXT, catchup INTEGER NOT NULL DEFAULT 0, created INTEGER NOT NULL DEFAULT (unixepoch()),
  ended INTEGER, parts INTEGER NOT NULL DEFAULT 1, ext_key TEXT, leftovers TEXT, join_error TEXT);
CREATE TABLE IF NOT EXISTS settings(k TEXT PRIMARY KEY, v TEXT NOT NULL);
CREATE VIRTUAL TABLE IF NOT EXISTS channels_fts USING fts5(nn, tokenize='trigram remove_diacritics 1',
  content='channels', content_rowid='id');
CREATE VIRTUAL TABLE IF NOT EXISTS groups_fts USING fts5(nn, tokenize='trigram remove_diacritics 1',
  content='groups', content_rowid='id');
CREATE VIRTUAL TABLE IF NOT EXISTS prog_fts USING fts5(title, descr, tokenize='unicode61 remove_diacritics 2',
  prefix='2 3', content='programmes', content_rowid='id');
";

type Migration = fn(&Connection) -> rusqlite::Result<()>;

const MIGRATIONS: &[Migration] = &[recording_end_and_parts, source_ids_never_reused, guide_generations, no_m3u_catchup, searchable_group_names, recording_channel_keys, recording_joins, playlist_catchup];

fn has_column(c: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    let mut st = c.prepare(&format!("SELECT 1 FROM pragma_table_info('{table}') WHERE name=?"))?;
    st.exists([column])
}

fn add_column(c: &Connection, table: &str, column: &str, decl: &str) -> rusqlite::Result<()> {
    if !has_column(c, table, column)? {
        c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"))?;
    }
    Ok(())
}

fn recording_end_and_parts(c: &Connection) -> rusqlite::Result<()> {
    add_column(c, "recordings", "ended", "INTEGER")?;
    add_column(c, "recordings", "parts", "INTEGER NOT NULL DEFAULT 1")
}

fn source_ids_never_reused(c: &Connection) -> rusqlite::Result<()> {
    let sql: String = c.query_row("SELECT sql FROM sqlite_master WHERE type='table' AND name='sources'", [], |r| r.get(0))?;
    if !sql.to_uppercase().contains("AUTOINCREMENT") {
        c.execute_batch(
            "CREATE TABLE sources_new(
               id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, name TEXT NOT NULL, url TEXT NOT NULL,
               username TEXT, password TEXT, epg_url TEXT, info TEXT,
               last_refresh INTEGER, last_epg INTEGER, created INTEGER NOT NULL DEFAULT (unixepoch()));
             INSERT INTO sources_new(id, kind, name, url, username, password, epg_url, info, last_refresh, last_epg, created)
               SELECT id, kind, name, url, username, password, epg_url, info, last_refresh, last_epg, created FROM sources;
             DROP TABLE sources;
             ALTER TABLE sources_new RENAME TO sources;",
        )?;
    }
    let used: i64 = c.query_row(
        "SELECT max(coalesce((SELECT max(id) FROM sources), 0), coalesce((SELECT max(source_id) FROM recordings), 0))",
        [],
        |r| r.get(0),
    )?;
    let seq: i64 = c.query_row("SELECT coalesce((SELECT seq FROM sqlite_sequence WHERE name='sources'), 0)", [], |r| r.get(0))?;
    if used > seq {
        c.execute("DELETE FROM sqlite_sequence WHERE name='sources'", [])?;
        c.execute("INSERT INTO sqlite_sequence(name, seq) VALUES('sources', ?)", [used])?;
    }
    Ok(())
}

fn guide_generations(c: &Connection) -> rusqlite::Result<()> {
    add_column(c, "sources", "epg_gen", "INTEGER NOT NULL DEFAULT 0")?;
    add_column(c, "programmes", "gen", "INTEGER NOT NULL DEFAULT 0")?;
    c.execute_batch("DROP INDEX IF EXISTS ix_prog; CREATE INDEX IF NOT EXISTS ix_prog_gen ON programmes(source_id, gen, epg_id, start);")
}

fn no_m3u_catchup(c: &Connection) -> rusqlite::Result<()> {
    c.execute("UPDATE channels SET archive_days=0 WHERE archive_days<>0 AND source_id IN (SELECT id FROM sources WHERE kind='m3u')", [])?;
    Ok(())
}

fn searchable_group_names(c: &Connection) -> rusqlite::Result<()> {
    add_column(c, "group_prefs", "nn", "TEXT")?;
    let named: Vec<(i64, String, String)> = {
        let mut st = c.prepare("SELECT source_id, ext_id, name FROM group_prefs WHERE name IS NOT NULL")?;
        let v = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        v
    };
    let mut up = c.prepare("UPDATE group_prefs SET nn=? WHERE source_id=? AND ext_id=?")?;
    for (source_id, ext_id, name) in named {
        up.execute(params![crate::names::search_norm(&name), source_id, ext_id])?;
    }
    Ok(())
}

fn recording_channel_keys(c: &Connection) -> rusqlite::Result<()> {
    add_column(c, "recordings", "ext_key", "TEXT")?;
    c.execute_batch(
        "UPDATE recordings SET ext_key=(SELECT ch.ext_key FROM channels ch
           WHERE ch.id=recordings.channel_id AND ch.source_id=recordings.source_id AND ch.dn=recordings.channel_name)
         WHERE ext_key IS NULL;
         UPDATE recordings SET ext_key=(SELECT min(ch.ext_key) FROM channels ch
           WHERE ch.source_id=recordings.source_id AND ch.dn=recordings.channel_name HAVING count(DISTINCT ch.ext_key)=1)
         WHERE ext_key IS NULL;",
    )
}

fn playlist_catchup(c: &Connection) -> rusqlite::Result<()> {
    add_column(c, "channels", "catchup_url", "TEXT")?;
    add_column(c, "channels", "catchup_correction", "INTEGER NOT NULL DEFAULT 0")
}

fn recording_joins(c: &Connection) -> rusqlite::Result<()> {
    add_column(c, "recordings", "leftovers", "TEXT")?;
    add_column(c, "recordings", "join_error", "TEXT")?;
    c.execute_batch(
        "UPDATE recordings SET leftovers=substr(file, 1, length(file) - length(' (joined).ts')) || '.ts'
         WHERE file LIKE '% (joined).ts' AND leftovers IS NULL",
    )
}

pub fn migrate(c: &Connection) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute_batch(SCHEMA)?;
    let from = tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?;
    let from = usize::try_from(from).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(0, from))?;
    if from < MIGRATIONS.len() {
        for m in &MIGRATIONS[from..] {
            m(&tx)?;
        }
        tx.pragma_update(None, "user_version", MIGRATIONS.len() as i64)?;
    }
    tx.commit()
}

pub struct Db {
    pub path: PathBuf,
    pub conn: Mutex<Connection>,
}

pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-65536;")?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    Ok(c)
}

struct Queue {
    next: u64,
    serving: u64,
}

struct Turns {
    queue: Mutex<Queue>,
    ready: Condvar,
}

pub struct WriteTurn<'a>(&'a Turns);

impl Turns {
    const fn new() -> Self {
        Turns { queue: Mutex::new(Queue { next: 0, serving: 0 }), ready: Condvar::new() }
    }

    fn take(&self) -> WriteTurn<'_> {
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let mine = q.next;
        q.next += 1;
        while q.serving != mine {
            q = self.ready.wait(q).unwrap_or_else(|e| e.into_inner());
        }
        WriteTurn(self)
    }
}

impl Drop for WriteTurn<'_> {
    fn drop(&mut self) {
        self.0.queue.lock().unwrap_or_else(|e| e.into_inner()).serving += 1;
        self.0.ready.notify_all();
    }
}

static WRITERS: Turns = Turns::new();

pub fn write_turn() -> WriteTurn<'static> {
    WRITERS.take()
}

impl Db {
    pub fn init(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let c = open(path).map_err(|e| e.to_string())?;
        migrate(&c).map_err(|e| format!("database upgrade failed: {e}"))?;
        Ok(Db { path: path.to_path_buf(), conn: Mutex::new(c) })
    }

    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        let c = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        if cfg!(debug_assertions) {
            c.pragma_update(None, "query_only", true).map_err(|e| e.to_string())?;
        }
        let r = f(&c).map_err(|e| e.to_string());
        if cfg!(debug_assertions) {
            c.pragma_update(None, "query_only", false).map_err(|e| e.to_string())?;
        }
        r
    }

    pub fn write<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, String> {
        let _turn = write_turn();
        let c = self.conn.lock().map_err(|_| "db lock poisoned".to_string())?;
        f(&c).map_err(|e| e.to_string())
    }

    pub fn setting(&self, k: &str) -> Option<String> {
        self.with(|c| c.query_row("SELECT v FROM settings WHERE k=?", [k], |r| r.get(0)).optional())
            .ok()
            .flatten()
    }

    pub fn set_setting(&self, k: &str, v: &str) -> Result<(), String> {
        self.write(|c| c.execute("INSERT INTO settings(k,v) VALUES(?,?) ON CONFLICT(k) DO UPDATE SET v=excluded.v", params![k, v]))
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

    #[test]
    fn writers_take_turns_in_the_order_they_asked() {
        let turns = Turns::new();
        let order = Mutex::new(vec![]);
        std::thread::scope(|scope| {
            let first = turns.take();
            for n in 1..5 {
                let (turns, order) = (&turns, &order);
                scope.spawn(move || {
                    let _turn = turns.take();
                    order.lock().unwrap().push(n);
                });
                while turns.queue.lock().unwrap().next <= n {
                    std::thread::yield_now();
                }
            }
            drop(first);
        });
        assert_eq!(*order.lock().unwrap(), [1, 2, 3, 4]);
    }

    #[test]
    fn a_write_through_the_reading_side_is_refused_in_debug_builds() {
        let p = std::env::temp_dir().join(format!("altertv-ro-{}.db", std::process::id()));
        let db = Db::init(&p).unwrap();
        assert!(db.with(|c| c.execute("INSERT INTO settings VALUES('a', '1')", [])).is_err());
        db.set_setting("a", "2").unwrap();
        assert_eq!(db.setting("a").as_deref(), Some("2"));
    }

    fn columns(c: &Connection, table: &str) -> Vec<String> {
        let mut st = c.prepare(&format!("SELECT name FROM pragma_table_info('{table}')")).unwrap();
        st.query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    fn version(c: &Connection) -> i64 {
        c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_new_database_gets_the_latest_shape_and_version() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        assert!(columns(&c, "recordings").iter().any(|n| n == "parts"));
        assert_eq!(version(&c), MIGRATIONS.len() as i64);
        migrate(&c).unwrap();
        assert_eq!(version(&c), MIGRATIONS.len() as i64);
    }

    #[test]
    fn an_old_database_is_upgraded_and_keeps_its_rows() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE recordings(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, channel_id INTEGER NOT NULL,
               channel_name TEXT NOT NULL, title TEXT NOT NULL, start INTEGER NOT NULL, stop INTEGER NOT NULL,
               status TEXT NOT NULL, file TEXT, error TEXT, catchup INTEGER NOT NULL DEFAULT 0,
               created INTEGER NOT NULL DEFAULT (unixepoch()));
             INSERT INTO recordings(source_id,channel_id,channel_name,title,start,stop,status) VALUES(1,2,'TF1','News',0,60,'done');",
        )
        .unwrap();
        migrate(&c).unwrap();
        let (parts, ended): (i64, Option<i64>) = c.query_row("SELECT parts, ended FROM recordings", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((parts, ended), (1, None));
        assert_eq!(version(&c), MIGRATIONS.len() as i64);
    }

    #[test]
    fn source_ids_are_never_reused_even_for_kept_recordings() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE sources(id INTEGER PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL, url TEXT NOT NULL,
               username TEXT, password TEXT, epg_url TEXT, info TEXT, last_refresh INTEGER, last_epg INTEGER,
               created INTEGER NOT NULL DEFAULT (unixepoch()));
             INSERT INTO sources(id, kind, name, url) VALUES(3, 'm3u', 'a', 'x');
             CREATE TABLE recordings(id INTEGER PRIMARY KEY, source_id INTEGER NOT NULL, channel_id INTEGER NOT NULL,
               channel_name TEXT NOT NULL, title TEXT NOT NULL, start INTEGER NOT NULL, stop INTEGER NOT NULL,
               status TEXT NOT NULL, file TEXT, error TEXT, catchup INTEGER NOT NULL DEFAULT 0,
               created INTEGER NOT NULL DEFAULT (unixepoch()));
             INSERT INTO recordings(source_id,channel_id,channel_name,title,start,stop,status) VALUES(7,1,'x','y',0,1,'done');",
        )
        .unwrap();
        migrate(&c).unwrap();
        let name: String = c.query_row("SELECT name FROM sources WHERE id=3", [], |r| r.get(0)).unwrap();
        assert_eq!(name, "a");
        c.execute("DELETE FROM sources WHERE id=3", []).unwrap();
        c.execute("INSERT INTO sources(kind, name, url) VALUES('m3u', 'b', 'y')", []).unwrap();
        assert_eq!(c.last_insert_rowid(), 8);
    }

    #[test]
    fn m3u_channels_lose_their_catch_up_days_and_xtream_ones_keep_them() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "INSERT INTO sources(id, kind, name, url) VALUES(1, 'm3u', 'a', 'x'), (2, 'xtream', 'b', 'y');
             INSERT INTO channels(source_id, ext_key, num, name, dn, cc, quality, ini, archive_days, nn, sort)
               VALUES(1, 'a', 1, 'A', 'A', '', '', '', 7, '', 0), (2, 'b', 1, 'B', 'B', '', '', '', 3, '', 0);
             PRAGMA user_version=3;",
        )
        .unwrap();
        migrate(&c).unwrap();
        let days: Vec<i64> = c.prepare("SELECT archive_days FROM channels ORDER BY source_id").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(days, [0, 3]);
    }

    #[test]
    fn joined_recordings_from_before_the_migration_get_their_leftovers_checked() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "INSERT INTO recordings(id, source_id, channel_id, channel_name, title, start, stop, status, file) VALUES
               (1, 1, 1, 'TF1', 'a', 0, 1, 'done', 'C:\\rec\\TF1 news (joined).ts'),
               (2, 1, 1, 'TF1', 'b', 0, 1, 'done', 'C:\\rec\\TF1 sport.ts');
             UPDATE recordings SET leftovers=NULL;",
        )
        .unwrap();
        recording_joins(&c).unwrap();
        let got: Vec<Option<String>> = c.prepare("SELECT leftovers FROM recordings ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(got, vec![Some("C:\\rec\\TF1 news.ts".to_string()), None]);
    }

    #[test]
    fn recordings_get_their_channel_key_only_when_it_is_certain() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.execute_batch(
            "INSERT INTO sources(id, kind, name, url) VALUES(1, 'xtream', 'a', 'x');
             INSERT INTO channels(id, source_id, ext_key, num, name, dn, cc, quality, ini, nn, sort) VALUES
               (10, 1, 'tf1', 1, 'TF1', 'TF1', '', '', '', '', 0),
               (11, 1, 'm6', 2, 'M6', 'M6', '', '', '', '', 1),
               (12, 1, 'w9a', 3, 'W9', 'W9', '', '', '', '', 2),
               (13, 1, 'w9b', 4, 'W9', 'W9', '', '', '', '', 3);
             INSERT INTO recordings(id, source_id, channel_id, channel_name, title, start, stop, status) VALUES
               (1, 1, 10, 'TF1', 'a', 0, 1, 'scheduled'),
               (2, 1, 10, 'M6', 'b', 0, 1, 'scheduled'),
               (3, 1, 99, 'W9', 'c', 0, 1, 'scheduled');
             UPDATE recordings SET ext_key=NULL;
             PRAGMA user_version=5;",
        )
        .unwrap();
        migrate(&c).unwrap();
        let keys: Vec<Option<String>> = c.prepare("SELECT ext_key FROM recordings ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        assert_eq!(keys, [Some("tf1".to_string()), Some("m6".to_string()), None]);
    }

    #[test]
    fn a_database_from_0_6_8_with_the_columns_already_added_is_upgraded() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        assert_eq!(version(&c), 0);
        migrate(&c).unwrap();
        assert_eq!(version(&c), MIGRATIONS.len() as i64);
    }

    #[test]
    fn a_database_from_a_newer_version_keeps_its_version() {
        let c = Connection::open_in_memory().unwrap();
        migrate(&c).unwrap();
        c.pragma_update(None, "user_version", MIGRATIONS.len() as i64 + 1).unwrap();
        migrate(&c).unwrap();
        assert_eq!(version(&c), MIGRATIONS.len() as i64 + 1);
    }
}
