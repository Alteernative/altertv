use crate::db::Db;
use crate::import::{self, fetch::FileFetch};
use crate::search::{search, Prefs};
use rusqlite::params;
use std::time::Instant;

fn research_dir() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research")
}

fn fresh_db(name: &str) -> Db {
    let p = std::env::temp_dir().join(name);
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
    }
    Db::init(&p).unwrap()
}

#[test]
#[ignore]
fn imports_cached_xtream_and_searches() {
    let db = fresh_db("iptv-test-xtream.db");
    db.write(|c| c.execute("INSERT INTO sources(kind,name,url,username,password) VALUES('xtream','t','http://h','u','p')", [])).unwrap();
    let f = FileFetch { dir: research_dir() };
    let sum = import::refresh(&db.path, 1, true, &f, &|p| {
        if p.stage != "epg" {
            println!("  {:<8} {}", p.stage, p.message)
        }
    })
    .unwrap();
    println!("{sum:?}");
    assert!(sum.channels > 20_000 && sum.programmes > 100_000);
    let now = 1797792259;
    for q in ["m6", "tf1", "canal+", "france 2", "bein", "ncis", "meteo", "journal", "champions league", "simpson", "cinéma", "eurosprot", "zz"] {
        let t = Instant::now();
        let r = db.with(|c| search(c, q, "", now, &Prefs { country: "FR" })).unwrap();
        let summary: Vec<String> = r.sections.iter().map(|s| format!("{}:{}", s.kind, s.total)).collect();
        let first = r.sections.first().and_then(|s| s.items.first()).map(|h| format!("{h:?}").chars().take(110).collect::<String>()).unwrap_or_default();
        println!("  {q:<18} {:6.1} ms  {}  | {first}", t.elapsed().as_secs_f64() * 1000.0, summary.join(" "));
    }
    let fr: i64 = db.with(|c| c.query_row("SELECT count(*) FROM channels WHERE cc='FR'", [], |r| r.get(0))).unwrap();
    println!("FR channels {fr}");
    let m6: (String, String, String) = db
        .with(|c| c.query_row("SELECT dn, quality, cc FROM channels WHERE stream_id=?", params![2632], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))))
        .unwrap();
    println!("2632 = {m6:?}");
    let size = std::fs::metadata(&db.path).map(|m| m.len()).unwrap_or(0) + std::fs::metadata(format!("{}-wal", db.path.display())).map(|m| m.len()).unwrap_or(0);
    println!("db size {} MB", size / 1_000_000);
}

#[test]
#[ignore]
fn imports_cached_m3u() {
    let db = fresh_db("iptv-test-m3u.db");
    db.write(|c| c.execute("INSERT INTO sources(kind,name,url) VALUES('m3u','t','file')", [])).unwrap();
    let f = FileFetch { dir: research_dir() };
    let sum = import::refresh(&db.path, 1, false, &f, &|p| println!("  {:<8} {}", p.stage, p.message)).unwrap();
    println!("{sum:?}");
    assert!(sum.channels > 20_000);
}

#[test]
#[ignore]
fn a_guide_refresh_never_blocks_other_writes_for_long() {
    let db = fresh_db("iptv-test-guide-lock.db");
    db.write(|c| c.execute("INSERT INTO sources(kind,name,url,username,password) VALUES('xtream','t','http://h','u','p')", [])).unwrap();
    import::refresh(&db.path, 1, true, &FileFetch { dir: research_dir() }, &|_| {}).unwrap();
    let path = db.path.clone();
    let t = std::thread::spawn(move || {
        let t0 = Instant::now();
        import::refresh(&path, 1, true, &FileFetch { dir: research_dir() }, &|_| {}).map(|sum| (sum, t0.elapsed()))
    });
    let probe = crate::db::open(&db.path).unwrap();
    let mut worst = std::time::Duration::ZERO;
    let mut writes = 0u32;
    while !t.is_finished() {
        let t0 = Instant::now();
        probe.execute("INSERT INTO settings(k,v) VALUES('probe',?) ON CONFLICT(k) DO UPDATE SET v=excluded.v", [writes.to_string()]).unwrap();
        worst = worst.max(t0.elapsed());
        writes += 1;
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let (sum, took) = t.join().unwrap().unwrap();
    println!("second refresh {took:?}, {} programmes, {writes} writes, worst write {worst:?}", sum.programmes);
    let shown: i64 = db.with(|c| c.query_row("SELECT count(*) FROM programmes p JOIN sources s ON s.id=p.source_id AND s.epg_gen=p.gen", [], |r| r.get(0))).unwrap();
    let all: i64 = db.with(|c| c.query_row("SELECT count(*) FROM programmes", [], |r| r.get(0))).unwrap();
    assert_eq!(shown, all);
    assert_eq!(shown as u64, sum.programmes);
    db.write(|c| c.execute("INSERT INTO prog_fts(prog_fts) VALUES('integrity-check')", [])).unwrap();
    assert!(worst < std::time::Duration::from_secs(1), "a write waited {worst:?}");
}

#[test]
#[ignore]
fn migrates_a_copy_of_a_real_database() {
    let path = std::path::PathBuf::from(std::env::var("ALTERTV_DB_COPY").expect("set ALTERTV_DB_COPY to a copy of iptv.db"));
    let db = Db::init(&path).unwrap();
    db.write(|c| {
        let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let shown: i64 = c.query_row("SELECT count(*) FROM programmes p JOIN sources s ON s.id=p.source_id AND s.epg_gen=p.gen", [], |r| r.get(0))?;
        let all: i64 = c.query_row("SELECT count(*) FROM programmes", [], |r| r.get(0))?;
        let seq: i64 = c.query_row("SELECT seq FROM sqlite_sequence WHERE name='sources'", [], |r| r.get(0))?;
        println!("user_version {v}, programmes shown {shown} of {all}, sources seq {seq}");
        c.execute("INSERT INTO prog_fts(prog_fts) VALUES('integrity-check')", [])?;
        let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        assert_eq!(ok, "ok");
        assert_eq!(shown, all);
        Ok(())
    })
    .unwrap();
}
