use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const CHANNEL_COLS: &str = "c.id, c.source_id, c.ext_key, c.num, c.name, c.dn, c.cc, c.quality, c.ini, c.logo, c.epg_id, c.archive_days, c.group_id, \
    EXISTS(SELECT 1 FROM favourites f WHERE f.source_id=c.source_id AND f.ext_key=c.ext_key), c.nn";

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    pub id: i64,
    pub source_id: i64,
    pub key: String,
    pub num: i64,
    pub name: String,
    pub dn: String,
    pub cc: String,
    pub q: String,
    pub ini: String,
    pub logo: Option<String>,
    pub epg: Option<String>,
    pub archive_days: i64,
    pub group: Option<i64>,
    pub fav: bool,
    #[serde(skip)]
    pub nn: String,
}

pub fn channel_from_row(r: &Row) -> rusqlite::Result<Channel> {
    Ok(Channel {
        id: r.get(0)?,
        source_id: r.get(1)?,
        key: r.get(2)?,
        num: r.get(3)?,
        name: r.get(4)?,
        dn: r.get(5)?,
        cc: r.get(6)?,
        q: r.get(7)?,
        ini: r.get(8)?,
        logo: r.get(9)?,
        epg: r.get(10)?,
        archive_days: r.get(11)?,
        group: r.get(12)?,
        fav: r.get(13)?,
        nn: r.get(14)?,
    })
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub id: i64,
    pub source_id: i64,
    pub ext_id: String,
    pub name: String,
    pub dn: String,
    pub original: String,
    pub cc: String,
    pub count: i64,
    pub total: i64,
    pub hidden: bool,
}

pub const NOT_HIDDEN: &str = "NOT EXISTS(SELECT 1 FROM channel_hidden h WHERE h.source_id=c.source_id AND h.group_ext=g.ext_id AND h.ext_key=c.ext_key)";

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TreeChannel {
    pub group_id: i64,
    pub key: String,
    pub num: i64,
    pub dn: String,
    pub quality: String,
    pub hidden: bool,
}

pub fn shown_count(group: &str) -> String {
    format!("(SELECT count(*) FROM channels c WHERE c.group_id={group}.id AND {NOT_HIDDEN})")
}

pub const GROUP_ORDER: &str = "g.source_id, (p.pos IS NULL), p.pos, g.sort";
pub const GROUP_JOIN: &str = "LEFT JOIN group_prefs p ON p.source_id=g.source_id AND p.ext_id=g.ext_id";

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub favourites: i64,
    pub recent: i64,
    pub reminders: i64,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Groups {
    pub library: Library,
    pub groups: Vec<Group>,
}

pub fn groups(c: &Connection, now: i64) -> rusqlite::Result<Groups> {
    let mut st = c.prepare(&format!(
        "SELECT g.id, g.source_id, g.ext_id, g.name, coalesce(p.name, g.dn), g.dn, g.cc,
           {}, coalesce(p.hidden, 0),
           (SELECT count(*) FROM channels c WHERE c.group_id=g.id)
         FROM groups g {GROUP_JOIN} ORDER BY {GROUP_ORDER}",
        shown_count("g")
    ))?;
    let groups = st
        .query_map([], |r| {
            Ok(Group {
                id: r.get(0)?,
                source_id: r.get(1)?,
                ext_id: r.get(2)?,
                name: r.get(3)?,
                dn: r.get(4)?,
                original: r.get(5)?,
                cc: r.get(6)?,
                count: r.get(7)?,
                hidden: r.get::<_, i64>(8)? != 0,
                total: r.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let count = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0));
    Ok(Groups {
        library: Library {
            favourites: count("SELECT count(*) FROM favourites")?,
            recent: count("SELECT count(*) FROM recent")?,
            reminders: c.query_row("SELECT count(*) FROM reminders WHERE start > ?", [now], |r| r.get(0))?,
        },
        groups,
    })
}

pub fn delete_source(c: &Connection, id: i64) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    for t in ["channels", "groups", "favourites", "recent", "reminders", "vod_categories", "vod", "vod_info", "progress", "group_prefs", "channel_prefs", "channel_hidden", "track_prefs"] {
        tx.execute(&format!("DELETE FROM {t} WHERE source_id=?"), [id])?;
    }
    tx.execute(
        "UPDATE recordings SET status='cancelled', error='the playlist was removed' WHERE source_id=? AND status IN ('scheduled','queued')",
        [id],
    )?;
    tx.execute("DELETE FROM settings WHERE k IN (?1, ?2, ?3, ?4)", params![
        format!("vod_sync_ok_{id}_movie"),
        format!("vod_sync_ok_{id}_series"),
        format!("vod_sync_try_{id}_movie"),
        format!("vod_sync_try_{id}_series")
    ])?;
    tx.execute("DELETE FROM sources WHERE id=?", [id])?;
    for f in ["channels_fts", "groups_fts"] {
        tx.execute(&format!("INSERT INTO {f}({f}) VALUES('rebuild')"), [])?;
    }
    tx.commit()
}

#[cfg(test)]
mod channel_order_tests {
    use super::*;

    fn import(c: &Connection, keys: &[&str]) -> i64 {
        c.execute("DELETE FROM channels", []).unwrap();
        c.execute("DELETE FROM groups", []).unwrap();
        c.execute("INSERT INTO groups(source_id,ext_id,name,dn,cc,nn,sort) VALUES(1,'g','G','G','','',0)", []).unwrap();
        let gid = c.last_insert_rowid();
        for (i, k) in keys.iter().enumerate() {
            c.execute(
                "INSERT INTO channels(source_id,group_id,ext_key,num,name,dn,cc,quality,ini,nn,sort) VALUES(1,?,?,?,?,?,'','','','',?)",
                params![gid, k, i as i64 + 1, k, k, i as i64],
            )
            .unwrap();
        }
        gid
    }

    fn order(c: &Connection, gid: i64) -> Vec<String> {
        channels(c, &GroupRef::Group(gid), 0).unwrap().into_iter().map(|x| x.key).collect()
    }

    #[test]
    fn deleting_a_source_removes_its_data_and_cancels_only_its_pending_recordings() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        c.execute_batch(
            "INSERT INTO sources(id, kind, name, url) VALUES(1, 'm3u', 'a', 'x'), (2, 'm3u', 'b', 'y');
             INSERT INTO favourites VALUES(1, 'k', 0), (2, 'k', 0);
             INSERT INTO settings VALUES('vod_sync_ok_1_movie', '1'), ('vod_sync_try_1_series', '1'), ('vod_sync_ok_2_movie', '1');
             INSERT INTO recordings(id, source_id, channel_id, channel_name, title, start, stop, status, file)
               VALUES(1, 1, 1, 'x', 'done one', 0, 1, 'done', 'a.ts'), (2, 1, 1, 'x', 'later', 5, 6, 'scheduled', NULL),
                     (3, 2, 1, 'x', 'other', 5, 6, 'scheduled', NULL);",
        )
        .unwrap();
        delete_source(&c, 1).unwrap();
        let count = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT count(*) FROM sources"), 1);
        assert_eq!(count("SELECT count(*) FROM favourites WHERE source_id=1"), 0);
        assert_eq!(count("SELECT count(*) FROM settings WHERE k LIKE 'vod_sync_%_1_%'"), 0);
        assert_eq!(count("SELECT count(*) FROM settings"), 1);
        let st = |id: i64| c.query_row("SELECT status FROM recordings WHERE id=?", [id], |r| r.get::<_, String>(0)).unwrap();
        assert_eq!((st(1).as_str(), st(2).as_str(), st(3).as_str()), ("done", "cancelled", "scheduled"));
        assert!(c.is_autocommit());
    }

    #[test]
    fn a_failed_delete_rolls_back_and_leaves_no_open_transaction() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        c.execute_batch("INSERT INTO sources(id, kind, name, url) VALUES(1, 'm3u', 'a', 'x'); INSERT INTO favourites VALUES(1, 'k', 0); DROP TABLE track_prefs;").unwrap();
        assert!(delete_source(&c, 1).is_err());
        assert!(c.is_autocommit());
        let favs: i64 = c.query_row("SELECT count(*) FROM favourites", [], |r| r.get(0)).unwrap();
        assert_eq!(favs, 1);
    }

    #[test]
    fn order_survives_reimport() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        let gid = import(&c, &["a", "b", "c"]);
        set_channel_order(&c, 1, "g", &["c".into(), "a".into(), "b".into()]).unwrap();
        assert_eq!(order(&c, gid), ["c", "a", "b"]);
        let gid = import(&c, &["d", "a", "b", "c"]);
        assert_eq!(order(&c, gid), ["c", "a", "b", "d"]);
        reset_channel_order(&c, 1, "g").unwrap();
        assert_eq!(order(&c, gid), ["d", "a", "b", "c"]);
        set_channel_order(&c, 1, "g", &["c".into()]).unwrap();
        set_channel_order(&c, 2, "g", &["c".into()]).unwrap();
        reset_groups(&c, 1).unwrap();
        assert_eq!(order(&c, gid), ["d", "a", "b", "c"]);
        assert_eq!(c.query_row("SELECT count(*) FROM channel_prefs WHERE source_id=2", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn hidden_channels_survive_reimport_and_reset() {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        let gid = import(&c, &["a", "b", "c"]);
        set_channels_hidden(&c, 1, "g", &["b".into()], true).unwrap();
        assert_eq!(order(&c, gid), ["a", "c"]);
        let gid = import(&c, &["c", "b", "a", "d"]);
        assert_eq!(order(&c, gid), ["c", "a", "d"]);
        let g = groups(&c, 0).unwrap().groups.into_iter().find(|g| g.id == gid).unwrap();
        assert_eq!((g.count, g.total), (3, 4));
        let tree = tree_channels(&c, gid).unwrap();
        assert_eq!(tree.iter().filter(|t| t.hidden).map(|t| t.key.as_str()).collect::<Vec<_>>(), ["b"]);
        c.execute("UPDATE channels SET nn=lower(name)", []).unwrap();
        assert_eq!(tree_search(&c, 1, "B", 10).unwrap().len(), 1);
        set_channels_hidden(&c, 1, "g", &["b".into()], false).unwrap();
        assert_eq!(order(&c, gid), ["c", "b", "a", "d"]);
        set_channels_hidden(&c, 1, "g", &["a".into(), "d".into()], true).unwrap();
        show_group_channels(&c, 1, "g").unwrap();
        assert_eq!(order(&c, gid).len(), 4);
        set_channels_hidden(&c, 1, "g", &["a".into()], true).unwrap();
        reset_groups(&c, 1).unwrap();
        assert_eq!(order(&c, gid).len(), 4);
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        for (i, (ext, dn)) in [("10", "A"), ("11", "B"), ("12", "C")].iter().enumerate() {
            c.execute("INSERT INTO groups(source_id,ext_id,name,dn,cc,nn,sort) VALUES(1,?,?,?,'FR','',?)", params![ext, dn, dn, i as i64]).unwrap();
        }
        c
    }

    fn names(c: &Connection) -> Vec<(String, bool)> {
        groups(c, 0).unwrap().groups.into_iter().map(|g| (g.dn, g.hidden)).collect()
    }

    #[test]
    fn prefs_survive_reimport() {
        let c = db();
        set_group_order(&c, 1, &["12".into(), "10".into()]).unwrap();
        rename_group(&c, 1, "10", Some("  Mine ")).unwrap();
        set_groups_hidden(&c, 1, &["11".into()], true).unwrap();
        assert_eq!(names(&c), vec![("C".into(), false), ("Mine".into(), false), ("B".into(), true)]);
        c.execute("DELETE FROM groups", []).unwrap();
        for (i, (ext, dn)) in [("11", "B"), ("10", "A"), ("12", "C"), ("13", "D")].iter().enumerate() {
            c.execute("INSERT INTO groups(source_id,ext_id,name,dn,cc,nn,sort) VALUES(1,?,?,?,'FR','',?)", params![ext, dn, dn, i as i64]).unwrap();
        }
        assert_eq!(names(&c), vec![("C".into(), false), ("Mine".into(), false), ("B".into(), true), ("D".into(), false)]);
        rename_group(&c, 1, "10", Some("")).unwrap();
        reset_groups(&c, 1).unwrap();
        assert_eq!(names(&c).iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), vec!["B", "A", "C", "D"]);
    }
}

pub fn set_groups_hidden(c: &Connection, source_id: i64, ext_ids: &[String], hidden: bool) -> rusqlite::Result<usize> {
    let tx = c.unchecked_transaction()?;
    let mut n = 0;
    {
        let mut st = tx.prepare(
            "INSERT INTO group_prefs(source_id, ext_id, hidden) VALUES(?,?,?)
             ON CONFLICT(source_id, ext_id) DO UPDATE SET hidden=excluded.hidden",
        )?;
        for e in ext_ids {
            n += st.execute(params![source_id, e, hidden as i64])?;
        }
    }
    tx.commit()?;
    Ok(n)
}

pub fn rename_group(c: &Connection, source_id: i64, ext_id: &str, name: Option<&str>) -> rusqlite::Result<()> {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    c.execute(
        "INSERT INTO group_prefs(source_id, ext_id, name, nn) VALUES(?,?,?,?)
         ON CONFLICT(source_id, ext_id) DO UPDATE SET name=excluded.name, nn=excluded.nn",
        params![source_id, ext_id, name, name.map(crate::names::search_norm)],
    )?;
    Ok(())
}

pub fn set_group_order(c: &Connection, source_id: i64, ext_ids: &[String]) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute("UPDATE group_prefs SET pos=NULL WHERE source_id=?", [source_id])?;
    {
        let mut st = tx.prepare(
            "INSERT INTO group_prefs(source_id, ext_id, pos) VALUES(?,?,?)
             ON CONFLICT(source_id, ext_id) DO UPDATE SET pos=excluded.pos",
        )?;
        for (i, e) in ext_ids.iter().enumerate() {
            st.execute(params![source_id, e, i as i64])?;
        }
    }
    tx.commit()
}

pub fn set_channel_order(c: &Connection, source_id: i64, group_ext: &str, ext_keys: &[String]) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute("DELETE FROM channel_prefs WHERE source_id=? AND group_ext=?", params![source_id, group_ext])?;
    {
        let mut st = tx.prepare("INSERT OR IGNORE INTO channel_prefs(source_id, group_ext, ext_key, pos) VALUES(?,?,?,?)")?;
        for (i, k) in ext_keys.iter().enumerate() {
            st.execute(params![source_id, group_ext, k, i as i64])?;
        }
    }
    tx.commit()
}

const TREE_COLS: &str = "c.group_id, c.ext_key, c.num, c.dn, c.quality,
    EXISTS(SELECT 1 FROM channel_hidden h WHERE h.source_id=c.source_id AND h.group_ext=g.ext_id AND h.ext_key=c.ext_key)";

fn tree_row(r: &rusqlite::Row) -> rusqlite::Result<TreeChannel> {
    Ok(TreeChannel { group_id: r.get(0)?, key: r.get(1)?, num: r.get(2)?, dn: r.get(3)?, quality: r.get(4)?, hidden: r.get(5)? })
}

pub fn tree_channels(c: &Connection, group_id: i64) -> rusqlite::Result<Vec<TreeChannel>> {
    let mut st = c.prepare(&format!(
        "SELECT {TREE_COLS} FROM channels c JOIN groups g ON g.id=c.group_id
         LEFT JOIN channel_prefs cp ON cp.source_id=c.source_id AND cp.group_ext=g.ext_id AND cp.ext_key=c.ext_key
         WHERE c.group_id=? ORDER BY (cp.pos IS NULL), cp.pos, c.sort"
    ))?;
    let v = st.query_map([group_id], tree_row)?.collect();
    v
}

pub fn tree_search(c: &Connection, source_id: i64, query: &str, limit: i64) -> rusqlite::Result<Vec<TreeChannel>> {
    let q = crate::names::search_norm(query);
    let q = q.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let mut st = c.prepare(&format!(
        "SELECT {TREE_COLS} FROM channels c JOIN groups g ON g.id=c.group_id
         LEFT JOIN channel_prefs cp ON cp.source_id=c.source_id AND cp.group_ext=g.ext_id AND cp.ext_key=c.ext_key
         WHERE c.source_id=? AND instr(c.nn, ?) > 0 ORDER BY c.group_id, (cp.pos IS NULL), cp.pos, c.sort LIMIT ?"
    ))?;
    let v = st.query_map(params![source_id, q, limit], tree_row)?.collect();
    v
}

pub fn set_channels_hidden(c: &Connection, source_id: i64, group_ext: &str, ext_keys: &[String], hidden: bool) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    {
        let sql = if hidden {
            "INSERT OR IGNORE INTO channel_hidden(source_id, group_ext, ext_key) VALUES(?,?,?)"
        } else {
            "DELETE FROM channel_hidden WHERE source_id=? AND group_ext=? AND ext_key=?"
        };
        let mut st = tx.prepare(sql)?;
        for k in ext_keys {
            st.execute(params![source_id, group_ext, k])?;
        }
    }
    tx.commit()
}

pub fn show_group_channels(c: &Connection, source_id: i64, group_ext: &str) -> rusqlite::Result<usize> {
    c.execute("DELETE FROM channel_hidden WHERE source_id=? AND group_ext=?", params![source_id, group_ext])
}

pub fn reset_channel_order(c: &Connection, source_id: i64, group_ext: &str) -> rusqlite::Result<usize> {
    c.execute("DELETE FROM channel_prefs WHERE source_id=? AND group_ext=?", params![source_id, group_ext])
}

pub fn reset_groups(c: &Connection, source_id: i64) -> rusqlite::Result<usize> {
    let tx = c.unchecked_transaction()?;
    let n = tx.execute("DELETE FROM group_prefs WHERE source_id=?", [source_id])?
        + tx.execute("DELETE FROM channel_prefs WHERE source_id=?", [source_id])?
        + tx.execute("DELETE FROM channel_hidden WHERE source_id=?", [source_id])?;
    tx.commit()?;
    Ok(n)
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "lowercase", tag = "kind", content = "id")]
pub enum GroupRef {
    Favourites,
    Recent,
    Reminders,
    Group(i64),
}

fn collect(c: &Connection, sql: &str, p: impl rusqlite::Params) -> rusqlite::Result<Vec<Channel>> {
    let mut st = c.prepare(sql)?;
    let v = st.query_map(p, channel_from_row)?.collect();
    v
}

fn first_per_key(list: Vec<Channel>) -> Vec<Channel> {
    let mut seen = std::collections::HashSet::new();
    list.into_iter().filter(|c| seen.insert((c.source_id, c.key.clone()))).collect()
}

pub fn channels(c: &Connection, g: &GroupRef, now: i64) -> rusqlite::Result<Vec<Channel>> {
    match g {
        GroupRef::Group(id) => collect(
            c,
            &format!(
                "SELECT {CHANNEL_COLS} FROM channels c JOIN groups g ON g.id=c.group_id
                 LEFT JOIN channel_prefs cp ON cp.source_id=c.source_id AND cp.group_ext=g.ext_id AND cp.ext_key=c.ext_key
                 WHERE c.group_id=? AND {NOT_HIDDEN} ORDER BY (cp.pos IS NULL), cp.pos, c.sort"
            ),
            [id],
        ),
        GroupRef::Favourites => collect(
            c,
            &format!("SELECT {CHANNEL_COLS} FROM favourites f JOIN channels c ON c.source_id=f.source_id AND c.ext_key=f.ext_key ORDER BY f.added, c.sort"),
            [],
        )
        .map(first_per_key),
        GroupRef::Recent => collect(
            c,
            &format!("SELECT {CHANNEL_COLS} FROM recent x JOIN channels c ON c.source_id=x.source_id AND c.ext_key=x.ext_key ORDER BY x.at DESC, c.sort"),
            [],
        )
        .map(first_per_key),
        GroupRef::Reminders => collect(
            c,
            &format!(
                "SELECT {CHANNEL_COLS} FROM (SELECT source_id, ext_key, min(start) s FROM reminders WHERE start > ? GROUP BY source_id, ext_key) x
                 JOIN channels c ON c.source_id=x.source_id AND c.ext_key=x.ext_key ORDER BY x.s, c.sort"
            ),
            [now],
        )
        .map(first_per_key),
    }
}

pub fn channel(c: &Connection, id: i64) -> rusqlite::Result<Option<Channel>> {
    c.query_row(&format!("SELECT {CHANNEL_COLS} FROM channels c WHERE c.id=?"), [id], channel_from_row).optional()
}

pub fn channel_by_key(c: &Connection, source_id: i64, key: &str) -> rusqlite::Result<Option<Channel>> {
    c.query_row(
        &format!("SELECT {CHANNEL_COLS} FROM channels c WHERE c.source_id=? AND c.ext_key=? ORDER BY c.sort LIMIT 1"),
        params![source_id, key],
        channel_from_row,
    )
    .optional()
}

pub fn channel_by_num(c: &Connection, num: i64) -> rusqlite::Result<Option<Channel>> {
    c.query_row(&format!("SELECT {CHANNEL_COLS} FROM channels c WHERE c.num=? ORDER BY c.source_id, c.sort LIMIT 1"), [num], channel_from_row)
        .optional()
}

pub type Prog = (i64, i64, i64, String);

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EpgKey {
    pub source_id: i64,
    pub epg: String,
}

pub fn epg(c: &Connection, keys: &[EpgKey], from: i64, to: i64) -> rusqlite::Result<HashMap<String, Vec<Prog>>> {
    let mut st = c.prepare_cached(
        "SELECT id, start, stop, title FROM programmes
         WHERE source_id=?1 AND gen=(SELECT epg_gen FROM sources WHERE id=?1) AND epg_id=?2 AND stop>?3 AND start<?4 ORDER BY start",
    )?;
    let mut out = HashMap::new();
    for k in keys {
        let v = st
            .query_map(params![k.source_id, k.epg, from, to], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<Vec<Prog>>>()?;
        out.insert(format!("{}|{}", k.source_id, k.epg), v);
    }
    Ok(out)
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProgDetail {
    pub id: i64,
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub descr: String,
}

pub fn programme(c: &Connection, id: i64) -> rusqlite::Result<Option<ProgDetail>> {
    c.query_row("SELECT id, start, stop, title, descr FROM programmes WHERE id=?", [id], |r| {
        Ok(ProgDetail { id: r.get(0)?, start: r.get(1)?, stop: r.get(2)?, title: r.get(3)?, descr: r.get(4)? })
    })
    .optional()
}

pub fn now_title(c: &Connection, ch: &Channel, now: i64) -> rusqlite::Result<Option<Prog>> {
    let Some(e) = &ch.epg else { return Ok(None) };
    c.prepare_cached(
        "SELECT id, start, stop, title FROM programmes
         WHERE source_id=?1 AND gen=(SELECT epg_gen FROM sources WHERE id=?1) AND epg_id=?2 AND start<=?3 AND stop>?3 LIMIT 1",
    )?
    .query_row(params![ch.source_id, e, now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
    .optional()
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct EpgRange {
    pub from: i64,
    pub to: i64,
}

pub fn epg_range(c: &Connection) -> rusqlite::Result<EpgRange> {
    c.query_row("SELECT coalesce(min(p.start),0), coalesce(max(p.stop),0) FROM programmes p JOIN sources s ON s.id=p.source_id AND s.epg_gen=p.gen", [], |r| {
        Ok(EpgRange { from: r.get(0)?, to: r.get(1)? })
    })
}

pub fn toggle_favourite(c: &Connection, source_id: i64, key: &str) -> rusqlite::Result<bool> {
    let tx = c.unchecked_transaction()?;
    let n = tx.execute("DELETE FROM favourites WHERE source_id=? AND ext_key=?", params![source_id, key])?;
    if n == 0 {
        tx.execute("INSERT INTO favourites(source_id, ext_key, added) VALUES(?,?,unixepoch('subsec')*1000)", params![source_id, key])?;
    }
    tx.commit()?;
    Ok(n == 0)
}

pub fn touch_recent(c: &Connection, source_id: i64, key: &str) -> rusqlite::Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO recent(source_id, ext_key, at) VALUES(?,?,unixepoch('subsec')*1000) ON CONFLICT DO UPDATE SET at=excluded.at",
        params![source_id, key],
    )?;
    tx.execute("DELETE FROM recent WHERE rowid NOT IN (SELECT rowid FROM recent ORDER BY at DESC LIMIT 30)", [])?;
    tx.commit()
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub source_id: i64,
    pub key: String,
    pub start: i64,
    pub stop: i64,
    pub title: String,
}

pub fn reminders(c: &Connection, now: i64) -> rusqlite::Result<Vec<Reminder>> {
    let mut st = c.prepare("SELECT source_id, ext_key, start, stop, title FROM reminders WHERE start > ? ORDER BY start")?;
    let v = st
        .query_map([now], |r| Ok(Reminder { source_id: r.get(0)?, key: r.get(1)?, start: r.get(2)?, stop: r.get(3)?, title: r.get(4)? }))?
        .collect();
    v
}

pub fn clear_reminders(c: &Connection, channel: Option<(i64, &str)>) -> rusqlite::Result<usize> {
    match channel {
        Some((sid, key)) => c.execute("DELETE FROM reminders WHERE source_id=? AND ext_key=?", params![sid, key]),
        None => c.execute("DELETE FROM reminders", []),
    }
}

pub fn toggle_reminder(c: &Connection, r: &Reminder) -> rusqlite::Result<bool> {
    let tx = c.unchecked_transaction()?;
    let n = tx.execute("DELETE FROM reminders WHERE source_id=? AND ext_key=? AND start=?", params![r.source_id, r.key, r.start])?;
    if n == 0 {
        tx.execute(
            "INSERT INTO reminders(source_id, ext_key, start, stop, title) VALUES(?,?,?,?,?)",
            params![r.source_id, r.key, r.start, r.stop, r.title],
        )?;
    }
    tx.commit()?;
    Ok(n == 0)
}
