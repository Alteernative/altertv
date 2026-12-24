pub mod fetch;
pub mod m3u;
pub mod xmltv;

use crate::catchup::{self, Catchup};
use crate::names::{clean_channel, clean_group, initials, search_norm};
use fetch::{Fetch, FetchError, Resource, SourceAddr};
use rusqlite::{params, Connection, Transaction};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub source_id: i64,
    pub stage: &'static str,
    pub done: u64,
    pub message: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Summary {
    pub groups: u64,
    pub channels: u64,
    pub programmes: u64,
    pub skipped_programmes: u64,
    pub unsupported: u64,
    pub titles: u64,
    pub seconds: f64,
    pub warnings: Vec<String>,
}

pub struct SourceRow {
    pub id: i64,
    pub kind: String,
    pub addr: SourceAddr,
}

pub fn load_source(c: &Connection, id: i64) -> Result<SourceRow, String> {
    c.query_row(
        "SELECT id, kind, url, coalesce(username,''), coalesce(password,''), epg_url FROM sources WHERE id=?",
        [id],
        |r| {
            Ok(SourceRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                addr: SourceAddr { url: r.get(2)?, username: r.get(3)?, password: r.get(4)?, epg_url: r.get(5)? },
            })
        },
    )
    .map_err(|e| format!("source {id}: {e}"))
}

fn as_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn as_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

struct NewChannel {
    group_ext: String,
    ext_key: String,
    stream_id: Option<i64>,
    num: i64,
    name: String,
    logo: Option<String>,
    epg_id: Option<String>,
    archive_days: i64,
    url: Option<String>,
    catchup: Option<Catchup>,
}

const UNCATEGORISED: &str = "Uncategorised";
const UNCATEGORISED_EXT: &str = "";

fn write_channels(tx: &Transaction, source_id: i64, groups: &[(String, String)], chans: &[NewChannel]) -> rusqlite::Result<(u64, u64)> {
    tx.execute("DELETE FROM channels WHERE source_id=?", [source_id])?;
    tx.execute("DELETE FROM groups WHERE source_id=?", [source_id])?;
    let mut gid = HashMap::new();
    {
        let mut ins = tx.prepare("INSERT INTO groups(source_id, ext_id, name, dn, cc, nn, sort) VALUES(?,?,?,?,?,?,?)")?;
        for (i, (ext, name)) in groups.iter().enumerate() {
            let (cc, dn) = clean_group(name);
            ins.execute(params![source_id, ext, name, dn, cc, search_norm(name), i as i64])?;
            gid.insert(ext.clone(), tx.last_insert_rowid());
        }
        if !gid.contains_key(UNCATEGORISED_EXT) && chans.iter().any(|ch| !gid.contains_key(&ch.group_ext)) {
            ins.execute(params![source_id, UNCATEGORISED_EXT, UNCATEGORISED, UNCATEGORISED, "", search_norm(UNCATEGORISED), groups.len() as i64])?;
            gid.insert(UNCATEGORISED_EXT.to_string(), tx.last_insert_rowid());
        }
    }
    let mut ins = tx.prepare(
        "INSERT INTO channels(source_id, group_id, ext_key, stream_id, num, name, dn, cc, quality, ini, logo, epg_id, archive_days, url, nn, sort, catchup_url, catchup_correction)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )?;
    for (i, ch) in chans.iter().enumerate() {
        let c = clean_channel(&ch.name);
        ins.execute(params![
            source_id,
            gid.get(&ch.group_ext).or_else(|| gid.get(UNCATEGORISED_EXT)),
            ch.ext_key,
            ch.stream_id,
            ch.num,
            ch.name,
            c.display,
            c.cc,
            c.quality,
            initials(&c.display),
            ch.logo,
            ch.epg_id,
            ch.archive_days,
            ch.url,
            search_norm(&c.display),
            i as i64,
            ch.catchup.as_ref().map(|c| &c.template),
            ch.catchup.as_ref().map_or(0, |c| c.correction)
        ])?;
    }
    tx.execute("INSERT INTO channels_fts(channels_fts) VALUES('rebuild')", [])?;
    tx.execute("INSERT INTO groups_fts(groups_fts) VALUES('rebuild')", [])?;
    Ok((groups.len() as u64, chans.len() as u64))
}

fn has_channels(c: &Connection, source_id: i64) -> Result<bool, String> {
    c.query_row("SELECT EXISTS(SELECT 1 FROM channels WHERE source_id=?)", [source_id], |r| r.get(0)).map_err(|e| e.to_string())
}

fn account_problem(user_info: &Value) -> Option<String> {
    if user_info.get("auth").and_then(as_i64) == Some(0) {
        return Some("the provider rejected the username or password".into());
    }
    let status = user_info.get("status").and_then(as_str)?;
    ["expired", "banned", "disabled"]
        .contains(&status.to_lowercase().as_str())
        .then(|| format!("the provider says this account is {}", status.to_lowercase()))
}

fn read_json(fetch: &dyn Fetch, src: &SourceAddr, what: Resource) -> Result<Value, String> {
    let r = fetch.open(src, what)?;
    serde_json::from_reader(r).map_err(|e| format!("{what:?}: {e}"))
}

fn read_account(fetch: &dyn Fetch, src: &SourceAddr) -> Result<Result<Value, String>, String> {
    let r = match fetch.open(src, Resource::Account) {
        Ok(r) => r,
        Err(FetchError::Status(401 | 403, _)) => return Err("the provider rejected the username or password".into()),
        Err(e) => return Ok(Err(e.into())),
    };
    let account: Result<Value, _> = serde_json::from_reader(r);
    Ok(match account {
        Ok(a) => a.get("user_info").cloned().ok_or_else(|| "the answer has no account in it".to_string()),
        Err(e) => Err(e.to_string()),
    })
}

fn saved_groups(c: &Connection, source_id: i64) -> Result<Vec<(String, String)>, String> {
    let mut st = c.prepare("SELECT ext_id, name FROM groups WHERE source_id=? AND ext_id<>? ORDER BY sort").map_err(|e| e.to_string())?;
    let v = st.query_map(params![source_id, UNCATEGORISED_EXT], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.collect::<rusqlite::Result<Vec<_>>>();
    v.map_err(|e| e.to_string())
}

fn import_xtream_live(c: &mut Connection, s: &SourceRow, fetch: &dyn Fetch, p: &dyn Fn(Progress)) -> Result<(u64, u64, Vec<String>), String> {
    let send = |stage, done, message: String| p(Progress { source_id: s.id, stage, done, message });
    let mut warnings = vec![];
    match read_account(fetch, &s.addr)? {
        Ok(mut info) => {
            if let Some(problem) = account_problem(&info) {
                return Err(problem);
            }
            if let Some(o) = info.as_object_mut() {
                o.remove("username");
                o.remove("password");
            }
            let _turn = crate::db::write_turn();
            c.execute("UPDATE sources SET info=? WHERE id=?", params![info.to_string(), s.id]).map_err(|e| e.to_string())?;
        }
        Err(e) => warnings.push(format!("account details unavailable: {e}")),
    }
    send("groups", 0, "Downloading categories".into());
    let cats = read_json(fetch, &s.addr, Resource::LiveCategories)?;
    let mut groups: Vec<(String, String)> = cats
        .as_array()
        .ok_or("categories: not a list")?
        .iter()
        .filter_map(|g| Some((as_str(g.get("category_id")?)?, as_str(g.get("category_name")?)?)))
        .collect();
    send("channels", 0, "Downloading channel list".into());
    let streams = read_json(fetch, &s.addr, Resource::LiveStreams)?;
    let chans: Vec<NewChannel> = streams
        .as_array()
        .ok_or("streams: not a list")?
        .iter()
        .filter_map(|x| {
            let sid = as_i64(x.get("stream_id")?)?;
            let archive = x.get("tv_archive").and_then(as_i64).unwrap_or(0) == 1;
            Some(NewChannel {
                group_ext: x.get("category_id").and_then(as_str).unwrap_or_default(),
                ext_key: sid.to_string(),
                stream_id: Some(sid),
                num: x.get("num").and_then(as_i64).unwrap_or(0),
                name: x.get("name").and_then(as_str).unwrap_or_else(|| format!("Channel {sid}")),
                logo: x.get("stream_icon").and_then(as_str),
                epg_id: x.get("epg_channel_id").and_then(as_str),
                archive_days: if archive { x.get("tv_archive_duration").and_then(as_i64).unwrap_or(0) } else { 0 },
                url: None,
                catchup: None,
            })
        })
        .collect();
    if chans.is_empty() && has_channels(c, s.id)? {
        return Err("the provider returned no live channels; the saved channels are kept".into());
    }
    if groups.is_empty() && chans.iter().any(|ch| !ch.group_ext.is_empty()) {
        let saved = saved_groups(c, s.id)?;
        if !saved.is_empty() {
            groups = saved;
            warnings.push("the provider returned no live categories; the saved ones are kept".to_string());
        }
    }
    send("channels", chans.len() as u64, format!("Saving {} channels", chans.len()));
    let _turn = crate::db::write_turn();
    let tx = c.transaction().map_err(|e| e.to_string())?;
    let (g, n) = write_channels(&tx, s.id, &groups, &chans).map_err(|e| e.to_string())?;
    tx.execute("UPDATE sources SET last_refresh=unixepoch() WHERE id=?", [s.id]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok((g, n, warnings))
}

fn import_m3u(c: &mut Connection, s: &SourceRow, fetch: &dyn Fetch, p: &dyn Fn(Progress)) -> Result<(u64, u64, u64), String> {
    let send = |stage, done, message: String| p(Progress { source_id: s.id, stage, done, message });
    send("channels", 0, "Reading playlist".into());
    let mut group_order: Vec<(String, String)> = vec![];
    let mut seen_groups = HashSet::new();
    let mut chans = vec![];
    let mut vod = 0u64;
    let (header, total) = m3u::parse(fetch.open(&s.addr, Resource::Playlist)?, |e| {
        if e.is_vod() {
            vod += 1;
            return Ok(());
        }
        let g = e.attr("group-title").map(str::trim).filter(|g| !g.is_empty()).unwrap_or(UNCATEGORISED).to_string();
        if seen_groups.insert(g.clone()) {
            group_order.push((g.clone(), g.clone()));
        }
        let num = e.attr("tvg-chno").and_then(|n| n.parse().ok()).unwrap_or(chans.len() as i64 + 1);
        let name = if e.name.is_empty() { e.attr("tvg-name").unwrap_or("Channel").to_string() } else { e.name.clone() };
        let ext_key = format!("{}|{}", e.attr("tvg-id").unwrap_or(""), name);
        let catchup = catchup::from_playlist(&e.attrs, &e.url);
        chans.push(NewChannel {
            group_ext: g,
            ext_key,
            stream_id: None,
            num,
            name,
            logo: e.attr("tvg-logo").map(String::from),
            epg_id: e.attr("tvg-id").map(String::from),
            archive_days: catchup.as_ref().map_or(0, |c| c.days),
            url: Some(e.url),
            catchup,
        });
        if chans.len() % 5000 == 0 {
            send("channels", chans.len() as u64, format!("{} channels", chans.len()));
        }
        Ok(())
    })?;
    if !header.is_m3u {
        return Err("the address did not return an M3U playlist; the saved channels are kept".into());
    }
    if chans.is_empty() && has_channels(c, s.id)? {
        return Err("the playlist has no channels; the saved channels are kept".into());
    }
    send("channels", chans.len() as u64, format!("Saving {} channels ({} of {} entries were movies/series, skipped)", chans.len(), vod, total));
    let _turn = crate::db::write_turn();
    let tx = c.transaction().map_err(|e| e.to_string())?;
    let r = write_channels(&tx, s.id, &group_order, &chans).map_err(|e| e.to_string())?;
    if s.addr.epg_url.is_none() {
        if let Some(u) = header.epg_url {
            tx.execute("UPDATE sources SET epg_url=? WHERE id=?", params![u, s.id]).map_err(|e| e.to_string())?;
        }
    }
    tx.execute("UPDATE sources SET last_refresh=unixepoch() WHERE id=?", [s.id]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok((r.0, r.1, header.unsupported))
}

fn clean_guide(c: &Connection, source_id: i64) {
    if let Err(e) = crate::guide::purge(c, source_id) {
        eprintln!("[guide] unused programmes of source {source_id} are left for the next start: {e}");
    }
}

fn import_epg(c: &mut Connection, s: &SourceRow, fetch: &dyn Fetch, p: &dyn Fn(Progress)) -> Result<(u64, u64, Option<String>), String> {
    let send = |stage, done, message: String| p(Progress { source_id: s.id, stage, done, message });
    let wanted: HashSet<String> = {
        let mut st = c
            .prepare("SELECT DISTINCT epg_id FROM channels WHERE source_id=? AND epg_id IS NOT NULL")
            .map_err(|e| e.to_string())?;
        let ids = st.query_map([s.id], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        ids.flatten().collect()
    };
    if wanted.is_empty() {
        send("epg", 0, "No channel has an EPG id; skipping guide".into());
        return Ok((0, 0, None));
    }
    let addr = SourceAddr {
        url: s.addr.url.clone(),
        username: s.addr.username.clone(),
        password: s.addr.password.clone(),
        epg_url: c
            .query_row("SELECT epg_url FROM sources WHERE id=?", [s.id], |r| r.get::<_, Option<String>>(0))
            .map_err(|e| e.to_string())?,
    };
    if s.kind == "m3u" && addr.epg_url.is_none() {
        send("epg", 0, "No EPG URL for this playlist; skipping guide".into());
        return Ok((0, 0, None));
    }
    send("epg", 0, "Downloading guide".into());
    let src = fetch.open(&addr, Resource::Xmltv)?;
    crate::guide::purge(c, s.id).map_err(|e| e.to_string())?;
    let gen = crate::guide::staging_gen(c, s.id).map_err(|e| e.to_string())?;
    let (mut kept, mut skipped) = (0u64, 0u64);
    let mut batch = Vec::with_capacity(crate::guide::BATCH);
    let staged = xmltv::parse(src, |pg| {
        if !wanted.contains(&pg.channel) {
            skipped += 1;
            return Ok(());
        }
        batch.push(pg);
        kept += 1;
        if batch.len() == crate::guide::BATCH {
            crate::guide::write(c, s.id, gen, &batch).map_err(|e| e.to_string())?;
            batch.clear();
        }
        if kept % 50_000 == 0 {
            send("epg", kept, format!("{kept} programmes"));
        }
        Ok(())
    })
    .and_then(|_| crate::guide::write(c, s.id, gen, &batch).map_err(|e| e.to_string()));
    if let Err(e) = staged {
        clean_guide(c, s.id);
        return Err(e);
    }
    if kept == 0 {
        clean_guide(c, s.id);
        let saved: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM programmes WHERE source_id=?)", [s.id], |r| r.get(0)).map_err(|e| e.to_string())?;
        let note = if saved { "; the saved guide is kept" } else { "" };
        return Ok((0, skipped, Some(format!("the guide had no programmes for these channels{note}"))));
    }
    crate::guide::publish(c, s.id, gen).map_err(|e| e.to_string())?;
    send("index", kept, "Removing the previous guide".into());
    clean_guide(c, s.id);
    Ok((kept, skipped, None))
}

pub fn refresh(db_path: &std::path::Path, source_id: i64, with_epg: bool, fetch: &dyn Fetch, p: &dyn Fn(Progress)) -> Result<Summary, String> {
    let t0 = Instant::now();
    let mut c = crate::db::open(db_path).map_err(|e| e.to_string())?;
    let s = load_source(&c, source_id)?;
    let mut warnings = vec![];
    let (groups, channels, unsupported) = match s.kind.as_str() {
        "xtream" => {
            let (g, n, notes) = import_xtream_live(&mut c, &s, fetch, p)?;
            warnings.extend(notes);
            (g, n, 0)
        }
        "m3u" => import_m3u(&mut c, &s, fetch, p)?,
        k => return Err(format!("unknown source kind {k}")),
    };
    if s.kind == "xtream" {
        for kind in [crate::vod::Kind::Movie, crate::vod::Kind::Series] {
            p(Progress { source_id, stage: "vod", done: 0, message: format!("Downloading {} categories", kind.as_str()) });
            match crate::vod::fetch_categories(fetch, &s.addr, kind) {
                Ok(cats) if cats.is_empty() && crate::vod::has_categories(&c, s.id, kind).map_err(|e| e.to_string())? => {
                    warnings.push(format!("the provider returned no {} categories; the saved ones are kept", kind.as_str()))
                }
                Ok(cats) => {
                    let _turn = crate::db::write_turn();
                    crate::vod::write_categories(&c, s.id, kind, &cats).map_err(|e| e.to_string())?
                }
                Err(e) => warnings.push(format!("{} categories unavailable: {e}", kind.as_str())),
            }
        }
    }
    let (programmes, skipped_programmes) = if with_epg {
        let (n, skipped, warning) = import_epg(&mut c, &s, fetch, p)?;
        warnings.extend(warning);
        (n, skipped)
    } else {
        (0, 0)
    };
    let mut titles = 0u64;
    if with_epg && s.kind == "xtream" {
        for kind in [crate::vod::Kind::Movie, crate::vod::Kind::Series] {
            p(Progress { source_id, stage: "vod", done: 0, message: crate::vod_sync::label(kind) });
            match crate::vod_sync::download(&mut c, fetch, &s, kind) {
                Ok(n) => titles += n as u64,
                Err(e) => warnings.push(format!("{} catalogue unavailable: {e}", kind.as_str())),
            }
        }
    }
    let turn = crate::db::write_turn();
    c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").map_err(|e| e.to_string())?;
    drop(turn);
    let sum = Summary { groups, channels, programmes, skipped_programmes, unsupported, titles, seconds: t0.elapsed().as_secs_f64(), warnings };
    p(Progress { source_id, stage: "done", done: channels, message: format!("{channels} channels, {programmes} programmes in {:.1} s", sum.seconds) });
    Ok(sum)
}

#[cfg(test)]
mod keep_tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    struct Canned(Mutex<HashMap<String, String>>);

    impl Canned {
        fn new(pairs: &[(&str, &str)]) -> Self {
            Canned(Mutex::new(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()))
        }
        fn set(&self, k: &str, v: &str) {
            self.0.lock().unwrap().insert(k.into(), v.into());
        }
    }

    impl Fetch for Canned {
        fn open(&self, _src: &SourceAddr, what: Resource) -> Result<Box<dyn std::io::Read + Send>, FetchError> {
            let body = self.0.lock().unwrap().get(&format!("{what:?}")).cloned().ok_or(format!("{what:?}: 404"))?;
            if let Ok(status) = body.parse::<u16>() {
                return Err(FetchError::Status(status, format!("{what:?}: HTTP {status}")));
            }
            Ok(Box::new(std::io::Cursor::new(body.into_bytes())))
        }
    }

    const XML: &str = r#"<tv><programme start="20261217183400 +0000" stop="20261217193200 +0000" channel="tf1.fr"><title>Journal</title></programme></tv>"#;

    fn db(name: &str, kind: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("altertv-keep-{name}-{}.db", std::process::id()));
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
        let c = crate::db::open(&p).unwrap();
        crate::db::migrate(&c).unwrap();
        c.execute("INSERT INTO sources(id, kind, name, url, username, password, epg_url) VALUES(1, ?, 't', 'http://h', 'u', 'p', 'http://h/epg')", [kind]).unwrap();
        p
    }

    fn count(p: &std::path::Path, sql: &str) -> i64 {
        crate::db::open(p).unwrap().query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn xtream() -> Canned {
        Canned::new(&[
            ("Account", r#"{"user_info":{"auth":1,"status":"Active"}}"#),
            ("LiveCategories", r#"[{"category_id":"1","category_name":"FR | NEWS"}]"#),
            ("LiveStreams", r#"[{"stream_id":10,"name":"TF1","category_id":"1","epg_channel_id":"tf1.fr"}]"#),
            ("VodCategories", r#"[{"category_id":"5","category_name":"Films"}]"#),
            ("SeriesCategories", r#"[{"category_id":"6","category_name":"Series"}]"#),
            ("Xmltv", XML),
        ])
    }

    #[test]
    fn an_empty_channel_list_keeps_the_saved_channels() {
        let p = db("live", "xtream");
        let f = xtream();
        refresh(&p, 1, false, &f, &|_| {}).unwrap();
        f.set("LiveStreams", "[]");
        let e = refresh(&p, 1, false, &f, &|_| {}).unwrap_err();
        assert!(e.contains("saved channels are kept"), "{e}");
        assert_eq!(count(&p, "SELECT count(*) FROM channels"), 1);
    }

    #[test]
    fn empty_live_categories_keep_the_saved_groups() {
        let p = db("livecats", "xtream");
        let f = xtream();
        refresh(&p, 1, false, &f, &|_| {}).unwrap();
        f.set("LiveCategories", "[]");
        f.set("LiveStreams", r#"[{"stream_id":10,"name":"TF1","category_id":"1"},{"stream_id":11,"name":"M6","category_id":"1"}]"#);
        let sum = refresh(&p, 1, false, &f, &|_| {}).unwrap();
        assert!(sum.warnings.iter().any(|w| w.contains("no live categories")), "{:?}", sum.warnings);
        assert_eq!(count(&p, "SELECT count(*) FROM channels c JOIN groups g ON g.id=c.group_id WHERE g.name='FR | NEWS'"), 2);
        assert_eq!(count(&p, "SELECT count(*) FROM groups WHERE ext_id=''"), 0);
    }

    #[test]
    fn a_rejected_or_expired_login_fails_the_refresh() {
        let p = db("auth", "xtream");
        let f = xtream();
        refresh(&p, 1, false, &f, &|_| {}).unwrap();
        f.set("Account", r#"{"user_info":{"auth":0}}"#);
        assert!(refresh(&p, 1, false, &f, &|_| {}).unwrap_err().contains("rejected"));
        f.set("Account", r#"{"user_info":{"auth":1,"status":"Expired"}}"#);
        assert!(refresh(&p, 1, false, &f, &|_| {}).unwrap_err().contains("expired"));
        for status in ["401", "403"] {
            f.set("Account", status);
            assert!(refresh(&p, 1, false, &f, &|_| {}).unwrap_err().contains("rejected"));
        }
        assert_eq!(count(&p, "SELECT count(*) FROM channels"), 1);
    }

    #[test]
    fn an_account_page_that_fails_is_a_warning_and_the_channels_still_refresh() {
        let p = db("acct", "xtream");
        let f = xtream();
        for answer in ["503", "<html>busy</html>"] {
            f.set("Account", answer);
            let sum = refresh(&p, 1, false, &f, &|_| {}).unwrap();
            assert!(sum.warnings.iter().any(|w| w.contains("account details unavailable")), "{:?}", sum.warnings);
            assert_eq!(sum.channels, 1);
        }
    }

    #[test]
    fn an_empty_first_guide_does_not_claim_to_keep_one() {
        let p = db("firstepg", "xtream");
        let f = xtream();
        f.set("Xmltv", "<tv></tv>");
        let sum = refresh(&p, 1, true, &f, &|_| {}).unwrap();
        assert!(sum.warnings.iter().any(|w| w.contains("no programmes")), "{:?}", sum.warnings);
        assert!(!sum.warnings.iter().any(|w| w.contains("is kept")), "{:?}", sum.warnings);
    }

    #[test]
    fn an_empty_guide_keeps_the_saved_guide() {
        let p = db("epg", "xtream");
        let f = xtream();
        refresh(&p, 1, true, &f, &|_| {}).unwrap();
        f.set("Xmltv", "<tv></tv>");
        let sum = refresh(&p, 1, true, &f, &|_| {}).unwrap();
        assert!(sum.warnings.iter().any(|w| w.contains("saved guide is kept")), "{:?}", sum.warnings);
        assert_eq!(count(&p, "SELECT count(*) FROM programmes p JOIN sources s ON s.id=p.source_id AND s.epg_gen=p.gen"), 1);
    }

    #[test]
    fn empty_movie_categories_keep_the_saved_ones_and_a_wrong_shape_is_an_error() {
        let p = db("cats", "xtream");
        let f = xtream();
        refresh(&p, 1, false, &f, &|_| {}).unwrap();
        f.set("VodCategories", "[]");
        f.set("SeriesCategories", r#"{"error":"nope"}"#);
        let sum = refresh(&p, 1, false, &f, &|_| {}).unwrap();
        assert!(sum.warnings.iter().any(|w| w.contains("no movie categories")), "{:?}", sum.warnings);
        assert!(sum.warnings.iter().any(|w| w.contains("not a list")), "{:?}", sum.warnings);
        assert_eq!(count(&p, "SELECT count(*) FROM vod_categories"), 2);
    }

    #[test]
    fn a_page_that_is_not_a_playlist_keeps_the_saved_channels() {
        let p = db("m3u", "m3u");
        let f = Canned::new(&[("Playlist", "#EXTM3U\n#EXTINF:-1 group-title=\"News\",TF1\nhttp://h/1.ts\n")]);
        refresh(&p, 1, false, &f, &|_| {}).unwrap();
        f.set("Playlist", "<html><body>Account suspended</body></html>");
        assert!(refresh(&p, 1, false, &f, &|_| {}).unwrap_err().contains("did not return an M3U playlist"));
        f.set("Playlist", "#EXTM3U\n");
        assert!(refresh(&p, 1, false, &f, &|_| {}).unwrap_err().contains("no channels"));
        assert_eq!(count(&p, "SELECT count(*) FROM channels"), 1);
    }

    #[test]
    fn channels_without_a_known_category_go_to_uncategorised() {
        let p = db("uncat", "xtream");
        let f = xtream();
        f.set("LiveStreams", r#"[{"stream_id":10,"name":"TF1","category_id":"1"},{"stream_id":11,"name":"A","category_id":null},{"stream_id":12,"name":"B","category_id":"99"}]"#);
        refresh(&p, 1, false, &f, &|_| {}).unwrap();
        assert_eq!(count(&p, "SELECT count(*) FROM channels WHERE group_id IS NULL"), 0);
        assert_eq!(count(&p, "SELECT count(*) FROM channels c JOIN groups g ON g.id=c.group_id WHERE g.name='Uncategorised'"), 2);
        refresh(&p, 1, false, &xtream(), &|_| {}).unwrap();
        assert_eq!(count(&p, "SELECT count(*) FROM groups WHERE name='Uncategorised'"), 0);
    }

    #[test]
    fn a_first_import_may_have_no_live_channels() {
        let p = db("first", "xtream");
        let f = xtream();
        f.set("LiveStreams", "[]");
        assert_eq!(refresh(&p, 1, false, &f, &|_| {}).unwrap().channels, 0);
    }
}
