use crate::import::xmltv::Programme;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};

pub const BATCH: usize = 2000;

pub fn staging_gen(c: &Connection, source_id: i64) -> rusqlite::Result<i64> {
    c.query_row("SELECT epg_gen + 1 FROM sources WHERE id=?", [source_id], |r| r.get(0))
}

pub fn write(c: &Connection, source_id: i64, gen: i64, rows: &[Programme]) -> rusqlite::Result<()> {
    let _turn = crate::db::write_turn();
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate)?;
    {
        let mut prog = tx.prepare_cached("INSERT INTO programmes(source_id, gen, epg_id, start, stop, title, descr) VALUES(?,?,?,?,?,?,?)")?;
        let mut fts = tx.prepare_cached("INSERT INTO prog_fts(rowid, title, descr) VALUES(?,?,?)")?;
        for p in rows {
            prog.execute(params![source_id, gen, p.channel, p.start, p.stop, p.title, p.desc])?;
            fts.execute(params![tx.last_insert_rowid(), p.title, p.desc])?;
        }
    }
    tx.commit()
}

pub fn publish(c: &Connection, source_id: i64, gen: i64) -> rusqlite::Result<()> {
    let _turn = crate::db::write_turn();
    c.execute("UPDATE sources SET epg_gen=?, last_epg=unixepoch() WHERE id=?", [gen, source_id])?;
    Ok(())
}

pub fn purge(c: &Connection, source_id: i64) -> rusqlite::Result<u64> {
    let shown: Option<i64> = c.query_row("SELECT epg_gen FROM sources WHERE id=?", [source_id], |r| r.get(0)).optional()?;
    let mut removed = 0u64;
    loop {
        let _turn = crate::db::write_turn();
        let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate)?;
        let rows: Vec<(i64, String, String)> = {
            let mut st = tx.prepare_cached(
                "SELECT id, title, descr FROM programmes WHERE source_id=?1 AND (?2 IS NULL OR gen<?2 OR gen>?2) LIMIT ?3",
            )?;
            let v = st.query_map(params![source_id, shown, BATCH as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
            v
        };
        if rows.is_empty() {
            return Ok(removed);
        }
        {
            let mut fts = tx.prepare_cached("INSERT INTO prog_fts(prog_fts, rowid, title, descr) VALUES('delete', ?, ?, ?)")?;
            let mut del = tx.prepare_cached("DELETE FROM programmes WHERE id=?")?;
            for (id, title, descr) in &rows {
                fts.execute(params![id, title, descr])?;
                del.execute([id])?;
            }
        }
        tx.commit()?;
        removed += rows.len() as u64;
    }
}

pub fn sources_with_programmes(c: &Connection) -> rusqlite::Result<Vec<i64>> {
    let mut st = c.prepare("SELECT DISTINCT source_id FROM programmes")?;
    let v = st.query_map([], |r| r.get(0))?.collect();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prog(ch: &str, start: i64, title: &str) -> Programme {
        Programme { channel: ch.into(), start, stop: start + 60, title: title.into(), desc: String::new() }
    }

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        c.execute("INSERT INTO sources(id, kind, name, url) VALUES(1, 'm3u', 'a', 'x')", []).unwrap();
        c
    }

    fn found(c: &Connection, word: &str) -> Vec<String> {
        let mut st = c
            .prepare(
                "SELECT p.title FROM prog_fts f JOIN programmes p ON p.id=f.rowid JOIN sources s ON s.id=p.source_id AND s.epg_gen=p.gen
                 WHERE prog_fts MATCH ? ORDER BY p.title",
            )
            .unwrap();
        st.query_map([word], |r| r.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    #[test]
    fn a_new_guide_stays_hidden_until_published_and_the_old_one_is_purged() {
        let c = db();
        let g1 = staging_gen(&c, 1).unwrap();
        write(&c, 1, g1, &[prog("a", 0, "Old news")]).unwrap();
        publish(&c, 1, g1).unwrap();
        assert_eq!(found(&c, "news"), ["Old news"]);
        let g2 = staging_gen(&c, 1).unwrap();
        write(&c, 1, g2, &[prog("a", 0, "New news"), prog("a", 60, "Weather")]).unwrap();
        assert_eq!(found(&c, "news"), ["Old news"]);
        publish(&c, 1, g2).unwrap();
        assert_eq!(found(&c, "news"), ["New news"]);
        assert_eq!(purge(&c, 1).unwrap(), 1);
        let left: i64 = c.query_row("SELECT count(*) FROM programmes", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 2);
        c.execute("INSERT INTO prog_fts(prog_fts) VALUES('integrity-check')", []).unwrap();
    }

    #[test]
    fn purging_a_removed_source_deletes_all_its_programmes() {
        let c = db();
        let g = staging_gen(&c, 1).unwrap();
        write(&c, 1, g, &[prog("a", 0, "Show")]).unwrap();
        publish(&c, 1, g).unwrap();
        c.execute("DELETE FROM sources WHERE id=1", []).unwrap();
        assert_eq!(purge(&c, 1).unwrap(), 1);
        assert!(sources_with_programmes(&c).unwrap().is_empty());
        c.execute("INSERT INTO prog_fts(prog_fts) VALUES('integrity-check')", []).unwrap();
    }
}
