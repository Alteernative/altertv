pub mod fetch;
pub mod m3u;
pub mod xmltv;

use crate::catchup::{self, Catchup};
use crate::names::{clean_channel, clean_group, initials, search_norm};
use crate::transfer::Transfer;
use fetch::{Fetch, FetchError, Resource, SourceAddr};
use rusqlite::{params, Connection, Transaction};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::sync::Arc;
use std::time::Instant;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub source_id: i64,
    pub stage: &'static str,
    pub done: u64,
    pub message: String,
    pub total: Option<u64>,
    pub estimated: bool,
    pub download: bool,
}

impl Progress {
    pub fn step(source_id: i64, stage: &'static str, done: u64, message: String) -> Self {
        Progress { source_id, stage, done, message, total: None, estimated: false, download: false }
    }

    fn download(source_id: i64, stage: &'static str, message: &str, t: Option<&Arc<Transfer>>) -> Self {
        let size = t.and_then(|t| t.size());
        Progress { source_id, stage, done: t.map_or(0, |t| t.bytes()), message: message.into(), total: size.map(|s| s.0), estimated: size.is_some_and(|s| s.1), download: true }
    }
}

fn size_key(source_id: i64, what: Resource) -> String {
    format!("refresh_size_{source_id}_{what:?}")
}

fn last_size(c: &Connection, source_id: i64, what: Resource) -> Option<u64> {
    c.query_row("SELECT v FROM settings WHERE k=?", [size_key(source_id, what)], |r| r.get::<_, String>(0)).ok().and_then(|v| v.parse().ok())
}

fn remember_size(c: &Connection, source_id: i64, what: Resource, t: Option<&Arc<Transfer>>) {
    let Some(bytes) = t.map(|t| t.bytes()).filter(|b| *b > 0) else { return };
    let _turn = crate::db::write_turn();
    let saved = c.execute("INSERT INTO settings(k,v) VALUES(?,?) ON CONFLICT(k) DO UPDATE SET v=excluded.v", params![size_key(source_id, what), bytes.to_string()]);
    if let Err(e) = saved {
        eprintln!("[import] could not remember the download size: {e}");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    pub channels: bool,
    pub guide: bool,
    pub catalogue: bool,
}

fn open_download(c: &Connection, id: i64, fetch: &dyn Fetch, src: &SourceAddr, what: Resource, t: Option<&Arc<Transfer>>, report: &dyn Fn()) -> Result<Box<dyn Read + Send>, FetchError> {
    let r = match t {
        Some(t) => {
            t.expect(last_size(c, id, what));
            fetch.open_metered(src, what, t.clone())?
        }
        None => fetch.open(src, what)?,
    };
    report();
    Ok(r)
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

fn saved_ids<K: std::hash::Hash + Eq>(rows: impl Iterator<Item = (K, i64)>) -> HashMap<K, VecDeque<i64>> {
    let mut m: HashMap<K, VecDeque<i64>> = HashMap::new();
    for (k, id) in rows {
        m.entry(k).or_default().push_back(id);
    }
    m
}

fn write_channels(tx: &Transaction, source_id: i64, groups: &[(String, String)], chans: &[NewChannel]) -> rusqlite::Result<(u64, u64)> {
    let old_groups: Vec<(String, i64)> = tx
        .prepare("SELECT ext_id, id FROM groups WHERE source_id=? ORDER BY sort, id")?
        .query_map([source_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut free_groups = saved_ids(old_groups.iter().cloned());
    let mut gid = HashMap::new();
    {
        let mut put = tx.prepare("INSERT OR REPLACE INTO groups(id, source_id, ext_id, name, dn, cc, nn, sort) VALUES(?,?,?,?,?,?,?,?)")?;
        let mut put_group = |ext: &str, name: &str, dn: &str, cc: &str, sort: usize| -> rusqlite::Result<()> {
            let id = free_groups.get_mut(ext).and_then(VecDeque::pop_front);
            put.execute(params![id, source_id, ext, name, dn, cc, search_norm(name), sort as i64])?;
            gid.insert(ext.to_string(), tx.last_insert_rowid());
            Ok(())
        };
        for (i, (ext, name)) in groups.iter().enumerate() {
            let (cc, dn) = clean_group(name);
            put_group(ext, name, &dn, &cc, i)?;
        }
        let known: HashSet<&str> = groups.iter().map(|(e, _)| e.as_str()).collect();
        if !known.contains(UNCATEGORISED_EXT) && chans.iter().any(|ch| !known.contains(ch.group_ext.as_str())) {
            put_group(UNCATEGORISED_EXT, UNCATEGORISED, UNCATEGORISED, "", groups.len())?;
        }
    }
    let group_of = |ch: &NewChannel| gid.get(&ch.group_ext).or_else(|| gid.get(UNCATEGORISED_EXT)).copied();
    let old: Vec<(i64, String, Option<i64>)> = tx
        .prepare("SELECT id, ext_key, group_id FROM channels WHERE source_id=? ORDER BY sort, id")?
        .query_map([source_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut same_group = saved_ids(old.iter().map(|(id, k, g)| ((k.as_str(), *g), *id)));
    let mut ids: Vec<Option<i64>> = chans.iter().map(|ch| same_group.get_mut(&(ch.ext_key.as_str(), group_of(ch))).and_then(VecDeque::pop_front)).collect();
    let claimed: HashSet<i64> = ids.iter().flatten().copied().collect();
    let mut any_group = saved_ids(old.iter().filter(|(id, _, _)| !claimed.contains(id)).map(|(id, k, _)| (k.as_str(), *id)));
    for (id, ch) in ids.iter_mut().zip(chans) {
        if id.is_none() {
            *id = any_group.get_mut(ch.ext_key.as_str()).and_then(VecDeque::pop_front);
        }
    }
    let mut put = tx.prepare(
        "INSERT OR REPLACE INTO channels(id, source_id, group_id, ext_key, stream_id, num, name, dn, cc, quality, ini, logo, epg_id, archive_days, url, nn, sort, catchup_url, catchup_correction)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
    )?;
    for (i, (ch, id)) in chans.iter().zip(&ids).enumerate() {
        let c = clean_channel(&ch.name);
        put.execute(params![
            id,
            source_id,
            group_of(ch),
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
    let kept: HashSet<i64> = ids.iter().flatten().copied().collect();
    let mut del = tx.prepare("DELETE FROM channels WHERE id=?")?;
    for (id, _, _) in old.iter().filter(|(id, _, _)| !kept.contains(id)) {
        del.execute([id])?;
    }
    let mut del = tx.prepare("DELETE FROM groups WHERE id=?")?;
    for id in free_groups.values().flatten() {
        del.execute([id])?;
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

fn import_xtream_live(c: &mut Connection, s: &SourceRow, fetch: &dyn Fetch, p: &dyn Fn(Progress), t: Option<&Arc<Transfer>>) -> Result<(u64, u64, Vec<String>), String> {
    let send = |stage, done, message: String| p(Progress::step(s.id, stage, done, message));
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
    let report = || p(Progress::download(s.id, "channels", "Downloading channel list", t));
    let list = open_download(c, s.id, fetch, &s.addr, Resource::LiveStreams, t, &report)?;
    let streams: Value = serde_json::from_reader(list).map_err(|e| format!("{:?}: {e}", Resource::LiveStreams))?;
    remember_size(c, s.id, Resource::LiveStreams, t);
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

fn import_m3u(c: &mut Connection, s: &SourceRow, fetch: &dyn Fetch, p: &dyn Fn(Progress), t: Option<&Arc<Transfer>>) -> Result<(u64, u64, u64), String> {
    let send = |stage, done, message: String| p(Progress::step(s.id, stage, done, message));
    let report = || p(Progress::download(s.id, "channels", "Downloading playlist", t));
    let mut group_order: Vec<(String, String)> = vec![];
    let mut seen_groups = HashSet::new();
    let mut chans = vec![];
    let mut vod = 0u64;
    let (header, total) = m3u::parse(open_download(c, s.id, fetch, &s.addr, Resource::Playlist, t, &report)?, |e| {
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
        Ok(())
    })?;
    if !header.is_m3u {
        return Err("the address did not return an M3U playlist; the saved channels are kept".into());
    }
    remember_size(c, s.id, Resource::Playlist, t);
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

fn import_epg(c: &mut Connection, s: &SourceRow, fetch: &dyn Fetch, p: &dyn Fn(Progress), t: Option<&Arc<Transfer>>) -> Result<(u64, u64, Option<String>), String> {
    let send = |stage, done, message: String| p(Progress::step(s.id, stage, done, message));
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
    let report = || p(Progress::download(s.id, "epg", "Downloading guide", t));
    let src = open_download(c, s.id, fetch, &addr, Resource::Xmltv, t, &report)?;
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
        if t.is_none() && kept % 50_000 == 0 {
            send("epg", kept, format!("{kept} programmes"));
        }
        Ok(())
    })
    .and_then(|_| crate::guide::write(c, s.id, gen, &batch).map_err(|e| e.to_string()));
    if let Err(e) = staged {
        clean_guide(c, s.id);
        return Err(e);
    }
    remember_size(c, s.id, Resource::Xmltv, t);
    if kept == 0 {
        clean_guide(c, s.id);
        let saved: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM programmes WHERE source_id=?)", [s.id], |r| r.get(0)).map_err(|e| e.to_string())?;
        let note = if saved { "; the saved guide is kept" } else { "" };
        return Ok((0, skipped, Some(format!("the guide had no programmes for these channels{note}"))));
    }
    send("index", kept, format!("Saving {kept} programmes"));
    crate::guide::publish(c, s.id, gen).map_err(|e| e.to_string())?;
    send("index", kept, "Removing the previous guide".into());
    clean_guide(c, s.id);
    Ok((kept, skipped, None))
}

#[cfg(test)]
pub fn refresh(db_path: &std::path::Path, source_id: i64, with_epg: bool, fetch: &dyn Fetch, p: &dyn Fn(Progress)) -> Result<Summary, String> {
    refresh_parts(db_path, source_id, Parts { channels: true, guide: with_epg, catalogue: with_epg }, fetch, p, None)
}

pub fn refresh_parts(db_path: &std::path::Path, source_id: i64, parts: Parts, fetch: &dyn Fetch, p: &dyn Fn(Progress), t: Option<&Arc<Transfer>>) -> Result<Summary, String> {
    let t0 = Instant::now();
    let mut c = crate::db::open(db_path).map_err(|e| e.to_string())?;
    let s = load_source(&c, source_id)?;
    let mut warnings = vec![];
    let (groups, channels, unsupported) = match (parts.channels, s.kind.as_str()) {
        (false, "xtream" | "m3u") => (0, 0, 0),
        (true, "xtream") => {
            let (g, n, notes) = import_xtream_live(&mut c, &s, fetch, p, t)?;
            warnings.extend(notes);
            (g, n, 0)
        }
        (true, "m3u") => import_m3u(&mut c, &s, fetch, p, t)?,
        (_, k) => return Err(format!("unknown source kind {k}")),
    };
    if parts.channels && s.kind == "xtream" {
        for kind in [crate::vod::Kind::Movie, crate::vod::Kind::Series] {
            p(Progress::step(source_id, "vod", 0, format!("Downloading {} categories", kind.as_str())));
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
    let (programmes, skipped_programmes) = if parts.guide {
        let (n, skipped, warning) = import_epg(&mut c, &s, fetch, p, t)?;
        warnings.extend(warning);
        (n, skipped)
    } else {
        (0, 0)
    };
    let mut titles = 0u64;
    if parts.catalogue && s.kind == "xtream" {
        for kind in [crate::vod::Kind::Movie, crate::vod::Kind::Series] {
            p(Progress::step(source_id, "vod", 0, crate::vod_sync::label(kind)));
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
    p(Progress::step(source_id, "done", channels, format!("{channels} channels, {programmes} programmes in {:.1} s", sum.seconds)));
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
    fn a_guide_only_update_leaves_the_channels_alone_and_reports_its_download() {
        let p = db("guideonly", "xtream");
        let f = xtream();
        refresh(&p, 1, true, &f, &|_| {}).unwrap();
        f.set("LiveStreams", "[]");
        f.set("Account", "503");
        let seen = Mutex::new(vec![]);
        let t = crate::transfer::Transfer::new(crate::transfer::Playback::default);
        let parts = Parts { channels: false, guide: true, catalogue: false };
        let sum = refresh_parts(&p, 1, parts, &f, &|pr| seen.lock().unwrap().push(pr), Some(&t)).unwrap();
        assert_eq!((sum.channels, sum.programmes), (0, 1));
        assert!(sum.warnings.is_empty(), "{:?}", sum.warnings);
        assert_eq!(count(&p, "SELECT count(*) FROM channels"), 1);
        let seen = seen.into_inner().unwrap();
        assert!(seen.iter().any(|x| x.stage == "epg" && x.download), "{seen:?}");
        assert!(!seen.iter().any(|x| x.stage == "channels"), "{seen:?}");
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

    fn streams(list: &[(i64, &str, &str)]) -> String {
        let v: Vec<_> = list
            .iter()
            .map(|(id, name, cat)| serde_json::json!({"stream_id": id, "name": name, "category_id": cat, "epg_channel_id": format!("{name}.fr"), "stream_icon": format!("http://h/{id}.png")}))
            .collect();
        serde_json::to_string(&v).unwrap()
    }

    const CATS: &str = r#"[{"category_id":"1","category_name":"FR | NEWS"},{"category_id":"2","category_name":"FR | SPORT"}]"#;

    fn ids(p: &std::path::Path) -> Vec<(String, i64)> {
        let c = crate::db::open(p).unwrap();
        let mut st = c.prepare("SELECT name, id FROM channels WHERE source_id=1 ORDER BY sort").unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    fn id_of(p: &std::path::Path, name: &str) -> i64 {
        ids(p).into_iter().find(|(n, _)| n == name).unwrap().1
    }

    fn rows(p: &std::path::Path) -> Vec<String> {
        let c = crate::db::open(p).unwrap();
        let mut st = c
            .prepare(
                "SELECT c.ext_key, c.stream_id, c.num, c.name, c.dn, c.cc, c.quality, c.ini, c.logo, c.epg_id, c.archive_days, c.url, c.nn, c.sort,
                        c.catchup_url, c.catchup_correction, g.ext_id, g.name, g.dn, g.cc, g.nn, g.sort
                 FROM channels c JOIN groups g ON g.id=c.group_id WHERE c.source_id=1 ORDER BY c.sort",
            )
            .unwrap();
        let n = st.column_count();
        st.query_map([], |r| Ok((0..n).map(|i| format!("{:?}", r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|"))).unwrap().collect::<rusqlite::Result<_>>().unwrap()
    }

    fn live(list: &[(i64, &str, &str)]) -> Canned {
        let f = xtream();
        f.set("LiveCategories", CATS);
        f.set("LiveStreams", &streams(list));
        f
    }

    #[test]
    fn a_refresh_keeps_the_ids_of_unchanged_channels_and_groups() {
        let p = db("same", "xtream");
        let list = [(10, "TF1", "1"), (11, "M6", "1"), (12, "BEIN", "2")];
        refresh(&p, 1, false, &live(&list), &|_| {}).unwrap();
        let (before, groups) = (ids(&p), count(&p, "SELECT sum(id * 1000 + sort) FROM groups"));
        refresh(&p, 1, false, &live(&list), &|_| {}).unwrap();
        assert_eq!(ids(&p), before);
        assert_eq!(count(&p, "SELECT sum(id * 1000 + sort) FROM groups"), groups);
    }

    #[test]
    fn a_changed_list_keeps_ids_and_matches_a_fresh_import() {
        let p = db("changed", "xtream");
        refresh(&p, 1, false, &live(&[(10, "TF1", "1"), (11, "M6", "1"), (12, "BEIN", "2"), (13, "ARTE", "1")]), &|_| {}).unwrap();
        let (tf1, m6, bein) = (id_of(&p, "TF1"), id_of(&p, "M6"), id_of(&p, "BEIN"));
        let next = [(20, "NEW", "2"), (10, "TF1", "1"), (11, "NOVELAS", "1"), (12, "BEIN", "1")];
        refresh(&p, 1, false, &live(&next), &|_| {}).unwrap();
        assert_eq!(id_of(&p, "TF1"), tf1);
        assert_eq!(id_of(&p, "NOVELAS"), m6);
        assert_eq!(id_of(&p, "BEIN"), bein);
        assert_eq!(count(&p, "SELECT count(*) FROM channels WHERE name='ARTE'"), 0);
        let fresh = db("fresh", "xtream");
        refresh(&fresh, 1, false, &live(&next), &|_| {}).unwrap();
        assert_eq!(rows(&p), rows(&fresh));
        let c = crate::db::open(&p).unwrap();
        let found = |q: &str| -> i64 { c.query_row("SELECT count(*) FROM channels_fts WHERE channels_fts MATCH ?", [q], |r| r.get(0)).unwrap() };
        assert_eq!(found("novelas"), 1);
        assert_eq!(found("arte"), 0);
        c.execute("INSERT INTO channels_fts(channels_fts) VALUES('integrity-check')", []).unwrap();
        c.execute("INSERT INTO groups_fts(groups_fts) VALUES('integrity-check')", []).unwrap();
    }

    #[test]
    fn the_same_key_in_two_groups_or_twice_in_one_keeps_each_id() {
        let p = db("dups", "xtream");
        let list = [(10, "TF1", "1"), (10, "TF1", "2"), (11, "M6", "1"), (11, "M6", "1")];
        refresh(&p, 1, false, &live(&list), &|_| {}).unwrap();
        let c = crate::db::open(&p).unwrap();
        let by_group = |c: &Connection| -> Vec<(String, String, i64)> {
            let mut st = c.prepare("SELECT c.name, g.ext_id, c.id FROM channels c JOIN groups g ON g.id=c.group_id ORDER BY c.sort").unwrap();
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap()
        };
        let before = by_group(&c);
        refresh(&p, 1, false, &live(&[(10, "TF1", "2"), (11, "M6", "1"), (10, "TF1", "1"), (11, "M6", "1")]), &|_| {}).unwrap();
        let after = by_group(&c);
        let id = |v: &[(String, String, i64)], n: &str, g: &str| v.iter().filter(|x| x.0 == n && x.1 == g).map(|x| x.2).collect::<Vec<_>>();
        assert_eq!(id(&after, "TF1", "1"), id(&before, "TF1", "1"));
        assert_eq!(id(&after, "TF1", "2"), id(&before, "TF1", "2"));
        assert_eq!(id(&after, "M6", "1"), id(&before, "M6", "1"));
    }

    #[test]
    fn a_removed_channel_id_is_not_given_to_a_new_channel() {
        let p = db("reuse", "xtream");
        refresh(&p, 1, false, &live(&[(10, "TF1", "1"), (11, "M6", "1")]), &|_| {}).unwrap();
        let m6 = id_of(&p, "M6");
        refresh(&p, 1, false, &live(&[(10, "TF1", "1"), (12, "ARTE", "1")]), &|_| {}).unwrap();
        assert_ne!(id_of(&p, "ARTE"), m6);
    }

    #[test]
    fn another_source_is_left_alone() {
        let p = db("two", "xtream");
        crate::db::open(&p).unwrap().execute("INSERT INTO sources(id, kind, name, url) VALUES(2, 'm3u', 'b', 'http://x')", []).unwrap();
        let other = Canned::new(&[("Playlist", "#EXTM3U\n#EXTINF:-1 group-title=\"News\",TF1\nhttp://h/1.ts\n")]);
        refresh(&p, 2, false, &other, &|_| {}).unwrap();
        let theirs = count(&p, "SELECT sum(id) * 1000 + count(*) FROM channels WHERE source_id=2");
        let groups = count(&p, "SELECT sum(id) * 1000 + count(*) FROM groups WHERE source_id=2");
        refresh(&p, 1, false, &live(&[(10, "TF1", "1")]), &|_| {}).unwrap();
        refresh(&p, 1, false, &live(&[(11, "M6", "2")]), &|_| {}).unwrap();
        assert_eq!(count(&p, "SELECT sum(id) * 1000 + count(*) FROM channels WHERE source_id=2"), theirs);
        assert_eq!(count(&p, "SELECT sum(id) * 1000 + count(*) FROM groups WHERE source_id=2"), groups);
    }
}
