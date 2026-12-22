pub mod fetch;
pub mod m3u;
pub mod xmltv;

use crate::names::{clean_channel, clean_group, initials, search_norm};
use fetch::{Fetch, Resource, SourceAddr};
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
}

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
    }
    let mut ins = tx.prepare(
        "INSERT INTO channels(source_id, group_id, ext_key, stream_id, num, name, dn, cc, quality, ini, logo, epg_id, archive_days, url, nn, sort)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )?;
    for (i, ch) in chans.iter().enumerate() {
        let c = clean_channel(&ch.name);
        ins.execute(params![
            source_id,
            gid.get(&ch.group_ext),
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
            i as i64
        ])?;
    }
    tx.execute("INSERT INTO channels_fts(channels_fts) VALUES('rebuild')", [])?;
    tx.execute("INSERT INTO groups_fts(groups_fts) VALUES('rebuild')", [])?;
    Ok((groups.len() as u64, chans.len() as u64))
}

fn read_json(fetch: &dyn Fetch, src: &SourceAddr, what: Resource) -> Result<Value, String> {
    let r = fetch.open(src, what)?;
    serde_json::from_reader(r).map_err(|e| format!("{what:?}: {e}"))
}

fn import_xtream_live(c: &mut Connection, s: &SourceRow, fetch: &dyn Fetch, p: &dyn Fn(Progress)) -> Result<(u64, u64), String> {
    let send = |stage, done, message: String| p(Progress { source_id: s.id, stage, done, message });
    if let Ok(acct) = read_json(fetch, &s.addr, Resource::Account) {
        let mut info = acct.get("user_info").cloned().unwrap_or(Value::Null);
        if let Some(o) = info.as_object_mut() {
            o.remove("username");
            o.remove("password");
        }
        c.execute("UPDATE sources SET info=? WHERE id=?", params![info.to_string(), s.id]).map_err(|e| e.to_string())?;
    }
    send("groups", 0, "Downloading categories".into());
    let cats = read_json(fetch, &s.addr, Resource::LiveCategories)?;
    let groups: Vec<(String, String)> = cats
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
            })
        })
        .collect();
    send("channels", chans.len() as u64, format!("Saving {} channels", chans.len()));
    let tx = c.transaction().map_err(|e| e.to_string())?;
    let r = write_channels(&tx, s.id, &groups, &chans).map_err(|e| e.to_string())?;
    tx.execute("UPDATE sources SET last_refresh=unixepoch() WHERE id=?", [s.id]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(r)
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
        let g = e.attr("group-title").unwrap_or("Uncategorised").to_string();
        if seen_groups.insert(g.clone()) {
            group_order.push((g.clone(), g.clone()));
        }
        let num = e.attr("tvg-chno").and_then(|n| n.parse().ok()).unwrap_or(chans.len() as i64 + 1);
        let days = e.attr("catchup-days").or(e.attr("timeshift")).and_then(|d| d.parse().ok()).unwrap_or(0);
        let name = if e.name.is_empty() { e.attr("tvg-name").unwrap_or("Channel").to_string() } else { e.name.clone() };
        let ext_key = format!("{}|{}", e.attr("tvg-id").unwrap_or(""), name);
        chans.push(NewChannel {
            group_ext: g,
            ext_key,
            stream_id: None,
            num,
            name,
            logo: e.attr("tvg-logo").map(String::from),
            epg_id: e.attr("tvg-id").map(String::from),
            archive_days: days,
            url: Some(e.url),
        });
        if chans.len() % 5000 == 0 {
            send("channels", chans.len() as u64, format!("{} channels", chans.len()));
        }
        Ok(())
    })?;
    send("channels", chans.len() as u64, format!("Saving {} channels ({} of {} entries were movies/series, skipped)", chans.len(), vod, total));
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

fn import_epg(c: &mut Connection, s: &SourceRow, fetch: &dyn Fetch, p: &dyn Fn(Progress)) -> Result<(u64, u64), String> {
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
        return Ok((0, 0));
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
        return Ok((0, 0));
    }
    send("epg", 0, "Downloading guide".into());
    let src = fetch.open(&addr, Resource::Xmltv)?;
    let tx = c.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM programmes WHERE source_id=?", [s.id]).map_err(|e| e.to_string())?;
    let (mut kept, mut skipped) = (0u64, 0u64);
    {
        let mut ins = tx
            .prepare("INSERT INTO programmes(source_id, epg_id, start, stop, title, descr) VALUES(?,?,?,?,?,?)")
            .map_err(|e| e.to_string())?;
        xmltv::parse(src, |pg| {
            if !wanted.contains(&pg.channel) {
                skipped += 1;
                return Ok(());
            }
            ins.execute(params![s.id, pg.channel, pg.start, pg.stop, pg.title, pg.desc]).map_err(|e| e.to_string())?;
            kept += 1;
            if kept % 50_000 == 0 {
                send("epg", kept, format!("{kept} programmes"));
            }
            Ok(())
        })?;
    }
    send("index", kept, "Indexing guide for search".into());
    tx.execute("INSERT INTO prog_fts(prog_fts) VALUES('rebuild')", []).map_err(|e| e.to_string())?;
    tx.execute("UPDATE sources SET last_epg=unixepoch() WHERE id=?", [s.id]).map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok((kept, skipped))
}

pub fn refresh(db_path: &std::path::Path, source_id: i64, with_epg: bool, fetch: &dyn Fetch, p: &dyn Fn(Progress)) -> Result<Summary, String> {
    let t0 = Instant::now();
    let mut c = crate::db::open(db_path).map_err(|e| e.to_string())?;
    let s = load_source(&c, source_id)?;
    let (groups, channels, unsupported) = match s.kind.as_str() {
        "xtream" => {
            let (g, n) = import_xtream_live(&mut c, &s, fetch, p)?;
            (g, n, 0)
        }
        "m3u" => import_m3u(&mut c, &s, fetch, p)?,
        k => return Err(format!("unknown source kind {k}")),
    };
    if s.kind == "xtream" {
        for kind in [crate::vod::Kind::Movie, crate::vod::Kind::Series] {
            p(Progress { source_id, stage: "vod", done: 0, message: format!("Downloading {} categories", kind.as_str()) });
            match crate::vod::fetch_categories(fetch, &s.addr, kind) {
                Ok(cats) => crate::vod::write_categories(&c, s.id, kind, &cats).map_err(|e| e.to_string())?,
                Err(e) => p(Progress { source_id, stage: "vod", done: 0, message: format!("{} categories unavailable: {e}", kind.as_str()) }),
            }
        }
    }
    let (programmes, skipped_programmes) = if with_epg { import_epg(&mut c, &s, fetch, p)? } else { (0, 0) };
    let mut titles = 0u64;
    if with_epg && s.kind == "xtream" {
        for kind in [crate::vod::Kind::Movie, crate::vod::Kind::Series] {
            p(Progress { source_id, stage: "vod", done: 0, message: crate::vod_sync::label(kind) });
            match crate::vod_sync::download(&mut c, fetch, &s, kind) {
                Ok(n) => titles += n as u64,
                Err(e) => p(Progress { source_id, stage: "vod", done: 0, message: format!("{} catalogue unavailable: {e}", kind.as_str()) }),
            }
        }
    }
    c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").map_err(|e| e.to_string())?;
    let sum = Summary { groups, channels, programmes, skipped_programmes, unsupported, titles, seconds: t0.elapsed().as_secs_f64() };
    p(Progress { source_id, stage: "done", done: channels, message: format!("{channels} channels, {programmes} programmes in {:.1} s", sum.seconds) });
    Ok(sum)
}
