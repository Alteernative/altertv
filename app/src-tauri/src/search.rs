use crate::catalog::{channel_from_row, now_title, Channel, Prog, CHANNEL_COLS};
use crate::names::search_norm;
use rusqlite::{params_from_iter, Connection};
use serde::Serialize;
use std::collections::HashMap;
use std::time::Instant;

const CHANNEL_SHOWN: usize = 8;
const GROUP_SHOWN: usize = 4;
const PROG_SHOWN: usize = 6;
const PROG_SCAN: i64 = 400;

#[derive(Serialize, Debug)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Hit {
    #[serde(rename_all = "camelCase")]
    Channel { channel: Channel, now: Option<Prog> },
    #[serde(rename_all = "camelCase")]
    Group { id: i64, dn: String, cc: String, count: i64 },
    #[serde(rename_all = "camelCase")]
    Programme { channel: Channel, prog: Prog, alts: u32 },
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub kind: &'static str,
    pub total: usize,
    pub fuzzy: bool,
    pub more: bool,
    pub items: Vec<Hit>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Results {
    pub sections: Vec<Section>,
    pub ms: f64,
}

pub struct Prefs<'a> {
    pub country: &'a str,
}

const FROM_CHANNELS: &str = "FROM channels c LEFT JOIN groups g ON g.id=c.group_id
     LEFT JOIN group_prefs gp ON gp.source_id=g.source_id AND gp.ext_id=g.ext_id";

fn shown_in(country: &str) -> String {
    format!(
        "coalesce(gp.hidden, 0)=0 AND {} AND ({country}='' OR c.cc={country} OR coalesce(g.cc, '')={country})",
        crate::catalog::NOT_HIDDEN
    )
}

fn preferred(country: &str) -> String {
    format!("(c.cc={country} OR coalesce(g.cc, '')={country} OR (c.cc='' AND coalesce(g.cc, '')=''))")
}

fn catchup_ok(start: &str, now: &str) -> String {
    format!("(c.archive_days>0 AND {start}>={now}-c.archive_days*86400)")
}

struct Found {
    channel: Channel,
    preferred: bool,
}

fn found_from_row(r: &rusqlite::Row) -> rusqlite::Result<Found> {
    Ok(Found { channel: channel_from_row(r)?, preferred: r.get("preferred")? })
}

fn fts_phrase(w: &str) -> String {
    format!("\"{}\"", w.replace('"', "\"\""))
}

fn quality_rank(q: &str) -> f64 {
    match q {
        "4K" => 0.0,
        "FHD" => 0.01,
        "HD" => 0.02,
        "" => 0.03,
        _ => 0.04,
    }
}

fn channel_score(f: &Found, q: &str) -> f64 {
    let c = &f.channel;
    let base = if c.nn == q {
        0.0
    } else if c.nn.starts_with(q) {
        1.0
    } else if c.nn.contains(&format!(" {q}")) {
        1.5
    } else {
        2.0
    };
    base - if c.fav { 0.5 } else { 0.0 } + if f.preferred { 0.0 } else { 0.2 } + quality_rank(&c.q)
}

fn rank(list: &mut [Found], q: Option<&str>) {
    list.sort_by(|a, b| {
        let (qa, qb) = (q.unwrap_or(&a.channel.nn), q.unwrap_or(&b.channel.nn));
        channel_score(a, qa).total_cmp(&channel_score(b, qb)).then(a.channel.num.cmp(&b.channel.num))
    });
}

fn find_channels(c: &Connection, q: &str, cc: &str, prefs: &Prefs) -> rusqlite::Result<Vec<Found>> {
    let words: Vec<&str> = q.split(' ').collect();
    let mut args: Vec<String> = vec![cc.into(), prefs.country.into()];
    let mut conds = vec![];
    if words.iter().all(|w| w.chars().count() >= 3) {
        conds.push("c.id IN (SELECT rowid FROM channels_fts WHERE channels_fts MATCH ?3)".to_string());
        args.push(words.iter().map(|w| fts_phrase(w)).collect::<Vec<_>>().join(" AND "));
    } else {
        for w in &words {
            let n = args.len() + 1;
            if w.chars().count() < 3 {
                conds.push(format!("(c.nn=?{n} OR c.nn LIKE ?{n}||' %' OR c.nn LIKE '% '||?{n}||' %' OR c.nn LIKE '% '||?{n})"));
            } else {
                conds.push(format!("c.nn LIKE '%'||?{n}||'%'"));
            }
            args.push(w.to_string());
        }
    }
    let sql = format!("SELECT {CHANNEL_COLS}, {} AS preferred {FROM_CHANNELS} WHERE {} AND {}", preferred("?2"), shown_in("?1"), conds.join(" AND "));
    let mut st = c.prepare(&sql)?;
    let mut v = st.query_map(params_from_iter(args.iter()), found_from_row)?.collect::<rusqlite::Result<Vec<_>>>()?;
    rank(&mut v, Some(q));
    Ok(v)
}

fn find_groups(c: &Connection, q: &str, cc: &str) -> rusqlite::Result<Vec<(i64, String, String, i64)>> {
    let words: Vec<&str> = q.split(' ').collect();
    let mut args: Vec<String> = vec![cc.into()];
    let renamed = |args: &mut Vec<String>| {
        let mut conds = vec![];
        for w in &words {
            args.push(w.to_string());
            conds.push(format!("p.nn LIKE '%'||?{}||'%'", args.len()));
        }
        conds.join(" AND ")
    };
    let cond = if words.iter().all(|w| w.chars().count() >= 3) {
        args.push(words.iter().map(|w| fts_phrase(w)).collect::<Vec<_>>().join(" AND "));
        let fts = format!("g.id IN (SELECT rowid FROM groups_fts WHERE groups_fts MATCH ?{})", args.len());
        format!("({fts} OR {})", renamed(&mut args))
    } else {
        let mut conds = vec![];
        for w in &words {
            args.push(w.to_string());
            conds.push(format!("g.nn LIKE '%'||?{}||'%'", args.len()));
        }
        format!("(({}) OR ({}))", conds.join(" AND "), renamed(&mut args))
    };
    let (join, order) = (crate::catalog::GROUP_JOIN, crate::catalog::GROUP_ORDER);
    let mut st = c.prepare(&format!(
        "SELECT g.id, coalesce(p.name, g.dn), g.cc, {} FROM groups g {join}
         WHERE coalesce(p.hidden, 0)=0 AND (?1='' OR g.cc=?1) AND {cond} ORDER BY {order}",
        crate::catalog::shown_count("g")
    ))?;
    let v = st.query_map(params_from_iter(args.iter()), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect();
    v
}

fn find_programmes(c: &Connection, q: &str, cc: &str, when: &str, now: i64, prefs: &Prefs) -> rusqlite::Result<(Vec<Hit>, usize, bool)> {
    let terms = q.split(' ').map(|w| format!("{}*", fts_phrase(w))).collect::<Vec<_>>().join(" ");
    let catchup = when == "catchup";
    let (cond, order) = match when {
        "now" => ("p.start<=?4 AND p.stop>?4", "p.start"),
        "upcoming" => ("p.start>?4", "p.start"),
        _ => ("p.stop<=?4", "p.start DESC"),
    };
    let archive = if catchup { format!(" AND {}", catchup_ok("p.start", "?4")) } else { String::new() };
    let sql = format!(
        "SELECT p.id, p.start, p.stop, p.title, p.source_id, p.epg_id FROM prog_fts f JOIN programmes p ON p.id=f.rowid
         JOIN sources s ON s.id=p.source_id AND s.epg_gen=p.gen
         WHERE prog_fts MATCH ?3 AND {cond}
           AND EXISTS(SELECT 1 {FROM_CHANNELS} WHERE c.source_id=p.source_id AND c.epg_id=p.epg_id AND {}{archive})
         ORDER BY {order} LIMIT {PROG_SCAN}",
        shown_in("?1")
    );
    let mut st = c.prepare(&sql)?;
    let rows: Vec<(Prog, i64, String)> = st
        .query_map(rusqlite::params![cc, prefs.country, format!("title : ({terms})"), now], |r| {
            Ok(((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?), r.get(4)?, r.get(5)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let capped = rows.len() as i64 >= PROG_SCAN;
    let archive = if catchup { format!(" AND {}", catchup_ok("?5", "?6")) } else { String::new() };
    let mut chq = c.prepare_cached(&format!(
        "SELECT {CHANNEL_COLS}, {} AS preferred {FROM_CHANNELS} WHERE c.source_id=?3 AND c.epg_id=?4 AND {}{archive}",
        preferred("?2"),
        shown_in("?1")
    ))?;
    let mut hits = vec![];
    let mut seen: HashMap<(i64, String, i64), usize> = HashMap::new();
    for (p, sid, epg) in rows {
        let dkey = (sid, epg.clone(), p.1);
        if let Some(&i) = seen.get(&dkey) {
            if let Hit::Programme { alts, .. } = &mut hits[i] {
                *alts += 1;
            }
            continue;
        }
        let mut list: Vec<Found> = if catchup {
            chq.query_map(rusqlite::params![cc, prefs.country, sid, epg, p.1, now], found_from_row)?.collect::<rusqlite::Result<_>>()?
        } else {
            chq.query_map(rusqlite::params![cc, prefs.country, sid, epg], found_from_row)?.collect::<rusqlite::Result<_>>()?
        };
        rank(&mut list, None);
        let alts = list.len().saturating_sub(1) as u32;
        let Some(best) = list.into_iter().next() else { continue };
        seen.insert(dkey, hits.len());
        hits.push(Hit::Programme { channel: best.channel, prog: p, alts });
    }
    let total = hits.len();
    hits.truncate(PROG_SHOWN);
    Ok((hits, total, capped))
}

fn lev(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + usize::from(ca != cb));
        }
        prev = cur;
    }
    prev[b.len()]
}

fn fuzzy_channels(c: &Connection, q: &str, cc: &str, prefs: &Prefs) -> rusqlite::Result<Vec<Found>> {
    let qc: Vec<char> = q.chars().collect();
    let mut st = c.prepare(&format!("SELECT {CHANNEL_COLS}, {} AS preferred {FROM_CHANNELS} WHERE {}", preferred("?2"), shown_in("?1")))?;
    let mut scored: Vec<(usize, Found)> = st
        .query_map(rusqlite::params![cc, prefs.country], found_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|f| {
            let pre: Vec<char> = f.channel.nn.chars().take(qc.len() + 1).collect();
            let d = lev(&qc, &pre).min(lev(&qc, &pre[..pre.len().min(qc.len())]));
            (d <= 2).then_some((d, f))
        })
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.channel.num.cmp(&b.1.channel.num)));
    Ok(scored.into_iter().map(|x| x.1).collect())
}

pub fn search(c: &Connection, raw: &str, cc: &str, now: i64, prefs: &Prefs) -> rusqlite::Result<Results> {
    let t0 = Instant::now();
    let q = search_norm(raw);
    if q.is_empty() {
        return Ok(Results { sections: vec![], ms: 0.0 });
    }
    let mut chans = find_channels(c, &q, cc, prefs)?;
    let groups = find_groups(c, &q, cc)?;
    let (on_now, n_now, m_now) = find_programmes(c, &q, cc, "now", now, prefs)?;
    let (upcoming, n_up, m_up) = find_programmes(c, &q, cc, "upcoming", now, prefs)?;
    let (catchup, n_cu, m_cu) = find_programmes(c, &q, cc, "catchup", now, prefs)?;
    let mut fuzzy = false;
    if chans.is_empty() && groups.is_empty() && n_now + n_up + n_cu == 0 && q.chars().count() >= 4 {
        chans = fuzzy_channels(c, &q, cc, prefs)?;
        fuzzy = true;
    }
    let n_ch = chans.len();
    let mut ch_items = vec![];
    for f in chans.into_iter().take(CHANNEL_SHOWN) {
        let now_p = now_title(c, &f.channel, now)?;
        ch_items.push(Hit::Channel { channel: f.channel, now: now_p });
    }
    let n_gr = groups.len();
    let gr_items = groups.into_iter().take(GROUP_SHOWN).map(|(id, dn, cc, count)| Hit::Group { id, dn, cc, count }).collect();
    let sections = vec![
        Section { kind: "channels", total: n_ch, fuzzy, more: false, items: ch_items },
        Section { kind: "groups", total: n_gr, fuzzy: false, more: false, items: gr_items },
        Section { kind: "now", total: n_now, fuzzy: false, more: m_now, items: on_now },
        Section { kind: "upcoming", total: n_up, fuzzy: false, more: m_up, items: upcoming },
        Section { kind: "catchup", total: n_cu, fuzzy: false, more: m_cu, items: catchup },
    ]
    .into_iter()
    .filter(|s| !s.items.is_empty())
    .collect();
    Ok(Results { sections, ms: t0.elapsed().as_secs_f64() * 1000.0 })
}

#[cfg(test)]
mod country_tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        c.execute("INSERT INTO sources(id, kind, name, url) VALUES(1, 'xtream', 't', 'http://h')", []).unwrap();
        let groups = [("1", "AR ❖ NEWS", "AR"), ("2", "AL ❖ TV", "AL"), ("3", "FR ❖ INFO", "FR")];
        for (i, (ext, name, cc)) in groups.iter().enumerate() {
            c.execute("INSERT INTO groups(source_id,ext_id,name,dn,cc,nn,sort) VALUES(1,?,?,?,?,?,?)", rusqlite::params![ext, name, name, cc, search_norm(name), i as i64]).unwrap();
        }
        let chans = [(1, "AL JAZEERA NEWS", "", "aj"), (2, "ALB: NEWS 24", "ALB", "n24"), (3, "FR: FRANCE INFO NEWS", "FR", "fi")];
        for (i, (g, name, cc, epg)) in chans.iter().enumerate() {
            c.execute(
                "INSERT INTO channels(source_id,group_id,ext_key,num,name,dn,cc,quality,ini,epg_id,nn,sort) VALUES(1,?,?,?,?,?,?,'','',?,?,?)",
                rusqlite::params![g, epg, i as i64 + 1, name, name, cc, epg, search_norm(name), i as i64],
            )
            .unwrap();
            c.execute("INSERT INTO programmes(source_id,epg_id,start,stop,title,descr) VALUES(1,?,0,1000,'World news','')", [epg]).unwrap();
        }
        c.execute_batch("INSERT INTO channels_fts(channels_fts) VALUES('rebuild'); INSERT INTO groups_fts(groups_fts) VALUES('rebuild'); INSERT INTO prog_fts(prog_fts) VALUES('rebuild');").unwrap();
        c
    }

    fn names(r: &Results, kind: &str) -> Vec<String> {
        let Some(s) = r.sections.iter().find(|s| s.kind == kind) else { return vec![] };
        s.items
            .iter()
            .map(|h| match h {
                Hit::Channel { channel, .. } | Hit::Programme { channel, .. } => channel.name.clone(),
                Hit::Group { dn, .. } => dn.clone(),
            })
            .collect()
    }

    #[test]
    fn a_country_matches_through_the_group_too() {
        let c = db();
        let prefs = Prefs { country: "FR" };
        for (cc, want) in [("AR", "AL JAZEERA NEWS"), ("AL", "ALB: NEWS 24"), ("FR", "FR: FRANCE INFO NEWS")] {
            let r = search(&c, "news", cc, 500, &prefs).unwrap();
            assert_eq!(names(&r, "channels"), [want], "channels for {cc}");
            assert_eq!(names(&r, "now"), [want], "on now for {cc}");
        }
        let r = search(&c, "news", "", 500, &prefs).unwrap();
        assert_eq!(names(&r, "now").len(), 3);
        assert_eq!(names(&r, "channels")[0], "FR: FRANCE INFO NEWS", "the preferred country ranks first");
        let r = search(&c, "news", "", 500, &Prefs { country: "AR" }).unwrap();
        assert_eq!(names(&r, "channels")[0], "AL JAZEERA NEWS", "a channel without a prefix ranks by its group");
    }
}

#[cfg(test)]
mod visibility_tests {
    use super::*;

    const DAY: i64 = 86400;
    const NOW: i64 = 100 * DAY;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        c.execute("INSERT INTO sources(id, kind, name, url) VALUES(1, 'xtream', 't', 'http://h')", []).unwrap();
        for (i, (ext, name)) in [("1", "FR ❖ SPORT"), ("2", "FR ❖ CINEMA")].iter().enumerate() {
            c.execute("INSERT INTO groups(source_id,ext_id,name,dn,cc,nn,sort) VALUES(1,?,?,?,'FR',?,?)", rusqlite::params![ext, name, name, search_norm(name), i as i64]).unwrap();
        }
        let chans = [(1, "SPORT ONE", "s1", 1), (1, "SPORT TWO", "s2", 0), (2, "CINE ONE", "c1", 7), (2, "CINE ONE HD", "c1", 1)];
        for (i, (g, name, epg, days)) in chans.iter().enumerate() {
            c.execute(
                "INSERT INTO channels(source_id,group_id,ext_key,num,name,dn,cc,quality,ini,epg_id,archive_days,nn,sort) VALUES(1,?,?,?,?,?,'FR','','',?,?,?,?)",
                rusqlite::params![g, format!("k{i}"), i as i64 + 1, name, name, epg, days, search_norm(name), i as i64],
            )
            .unwrap();
        }
        let progs = [("s1", NOW - 12 * 3600, "Match replay"), ("s2", NOW - 3600, "Match live"), ("c1", NOW - 3 * DAY, "Film old"), ("c1", NOW - 3600, "Film recent")];
        for (epg, start, title) in progs {
            c.execute("INSERT INTO programmes(source_id,epg_id,start,stop,title,descr) VALUES(1,?,?,?,?,'')", rusqlite::params![epg, start, start + 1800, title]).unwrap();
        }
        c.execute_batch("INSERT INTO channels_fts(channels_fts) VALUES('rebuild'); INSERT INTO groups_fts(groups_fts) VALUES('rebuild'); INSERT INTO prog_fts(prog_fts) VALUES('rebuild');").unwrap();
        c
    }

    fn section<'a>(r: &'a Results, kind: &str) -> Vec<&'a Hit> {
        r.sections.iter().filter(|s| s.kind == kind).flat_map(|s| s.items.iter()).collect()
    }

    fn channel_names(r: &Results, kind: &str) -> Vec<String> {
        section(r, kind)
            .into_iter()
            .map(|h| match h {
                Hit::Channel { channel, .. } | Hit::Programme { channel, .. } => channel.name.clone(),
                Hit::Group { dn, .. } => dn.clone(),
            })
            .collect()
    }

    fn titles(r: &Results, kind: &str) -> Vec<String> {
        section(r, kind)
            .into_iter()
            .filter_map(|h| match h {
                Hit::Programme { prog, .. } => Some(prog.3.clone()),
                _ => None,
            })
            .collect()
    }

    fn prefs() -> Prefs<'static> {
        Prefs { country: "FR" }
    }

    #[test]
    fn catch_up_follows_each_channels_own_window() {
        let c = db();
        let r = search(&c, "film", "", NOW, &prefs()).unwrap();
        assert_eq!(titles(&r, "catchup"), ["Film recent", "Film old"]);
        assert!(section(&r, "catchup").iter().any(|h| matches!(h, Hit::Programme { prog, channel, .. } if prog.3 == "Film old" && channel.name == "CINE ONE")));
        let r = search(&c, "match", "", NOW, &prefs()).unwrap();
        assert_eq!(titles(&r, "catchup"), ["Match replay"]);
    }

    #[test]
    fn hidden_channels_and_groups_stay_out_of_search() {
        let c = db();
        c.execute("INSERT INTO channel_hidden(source_id, group_ext, ext_key) VALUES(1, '1', 'k0')", []).unwrap();
        let r = search(&c, "sport", "", NOW, &prefs()).unwrap();
        assert_eq!(channel_names(&r, "channels"), ["SPORT TWO"]);
        assert!(titles(&r, "catchup").is_empty());
        let count = section(&r, "groups").iter().find_map(|h| match h {
            Hit::Group { count, .. } => Some(*count),
            _ => None,
        });
        assert_eq!(count, Some(1));
        c.execute("INSERT INTO group_prefs(source_id, ext_id, hidden) VALUES(1, '2', 1)", []).unwrap();
        let r = search(&c, "cine", "", NOW, &prefs()).unwrap();
        assert!(section(&r, "channels").is_empty() && section(&r, "groups").is_empty());
    }

    #[test]
    fn a_renamed_group_is_found_by_its_new_name() {
        let c = db();
        crate::catalog::rename_group(&c, 1, "2", Some("Mes Films")).unwrap();
        let r = search(&c, "mes films", "", NOW, &prefs()).unwrap();
        assert_eq!(channel_names(&r, "groups"), ["Mes Films"]);
        let r = search(&c, "cinema", "", NOW, &prefs()).unwrap();
        assert_eq!(channel_names(&r, "groups"), ["Mes Films"]);
    }
}
