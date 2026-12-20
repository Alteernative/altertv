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
    db.with(|c| c.execute("INSERT INTO sources(kind,name,url,username,password) VALUES('xtream','t','http://h','u','p')", [])).unwrap();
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
    db.with(|c| c.execute("INSERT INTO sources(kind,name,url) VALUES('m3u','t','file')", [])).unwrap();
    let f = FileFetch { dir: research_dir() };
    let sum = import::refresh(&db.path, 1, false, &f, &|p| println!("  {:<8} {}", p.stage, p.message)).unwrap();
    println!("{sum:?}");
    assert!(sum.channels > 20_000);
}
