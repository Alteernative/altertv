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

/// The countries a channel belongs to: its own name prefix ("FR: M6") and its group's ("FR ❖ GENERALE").
/// Many channels have no prefix, or another one (the AL group's channels say "ALB"). The Search country buttons
/// list group countries, so a channel matches a country through either.
struct Countries {
    by_group: HashMap<i64, String>,
}

impl Countries {
    fn load(c: &Connection) -> rusqlite::Result<Self> {
        let mut st = c.prepare("SELECT id, cc FROM groups WHERE cc<>''")?;
        let by_group = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(Self { by_group })
    }

    fn group_cc(&self, ch: &Channel) -> &str {
        ch.group.and_then(|g| self.by_group.get(&g)).map_or("", |s| s.as_str())
    }

    /// An empty `cc` means every country.
    fn has(&self, ch: &Channel, cc: &str) -> bool {
        cc.is_empty() || ch.cc == cc || self.group_cc(ch) == cc
    }

    fn known(&self, ch: &Channel) -> bool {
        !ch.cc.is_empty() || !self.group_cc(ch).is_empty()
    }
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

fn channel_score(c: &Channel, q: &str, prefs: &Prefs, cs: &Countries) -> f64 {
    let base = if c.nn == q {
        0.0
    } else if c.nn.starts_with(q) {
        1.0
    } else if c.nn.contains(&format!(" {q}")) {
        1.5
    } else {
        2.0
    };
    base - if c.fav { 0.5 } else { 0.0 } + if cs.has(c, prefs.country) || !cs.known(c) { 0.0 } else { 0.2 } + quality_rank(&c.q)
}

fn find_channels(c: &Connection, q: &str, cc: &str) -> rusqlite::Result<Vec<Channel>> {
    let words: Vec<&str> = q.split(' ').collect();
    let mut args: Vec<String> = vec![];
    let mut sql = if words.iter().all(|w| w.chars().count() >= 3) {
        args.push(words.iter().map(|w| fts_phrase(w)).collect::<Vec<_>>().join(" AND "));
        format!("SELECT {CHANNEL_COLS} FROM channels_fts f JOIN channels c ON c.id=f.rowid WHERE channels_fts MATCH ?")
    } else {
        let mut conds = vec![];
        for w in &words {
            if w.chars().count() < 3 {
                conds.push("(c.nn=?1 OR c.nn LIKE ?1||' %' OR c.nn LIKE '% '||?1||' %' OR c.nn LIKE '% '||?1)".replace("?1", "?"));
                args.extend(std::iter::repeat_n(w.to_string(), 4));
            } else {
                conds.push("c.nn LIKE '%'||?||'%'".to_string());
                args.push(w.to_string());
            }
        }
        format!("SELECT {CHANNEL_COLS} FROM channels c WHERE {}", conds.join(" AND "))
    };
    if !cc.is_empty() {
        sql.push_str(" AND (c.cc=? OR EXISTS(SELECT 1 FROM groups g WHERE g.id=c.group_id AND g.cc=?))");
        args.push(cc.into());
        args.push(cc.into());
    }
    sql.push_str(" LIMIT 2000");
    let mut st = c.prepare(&sql)?;
    let v = st.query_map(params_from_iter(args.iter()), channel_from_row)?.collect();
    v
}

fn find_groups(c: &Connection, q: &str, cc: &str) -> rusqlite::Result<Vec<(i64, String, String, i64)>> {
    let words: Vec<&str> = q.split(' ').collect();
    let (cond, args): (String, Vec<String>) = if words.iter().all(|w| w.chars().count() >= 3) {
        (
            "g.id IN (SELECT rowid FROM groups_fts WHERE groups_fts MATCH ?)".into(),
            vec![words.iter().map(|w| fts_phrase(w)).collect::<Vec<_>>().join(" AND ")],
        )
    } else {
        (words.iter().map(|_| "g.nn LIKE '%'||?||'%'").collect::<Vec<_>>().join(" AND "), words.iter().map(|w| w.to_string()).collect())
    };
    let mut args = args;
    let ccs = if cc.is_empty() {
        ""
    } else {
        args.push(cc.into());
        " AND g.cc=?"
    };
    let (join, order) = (crate::catalog::GROUP_JOIN, crate::catalog::GROUP_ORDER);
    let mut st = c.prepare(&format!(
        "SELECT g.id, coalesce(p.name, g.dn), g.cc, (SELECT count(*) FROM channels c WHERE c.group_id=g.id) FROM groups g {join} WHERE coalesce(p.hidden, 0)=0 AND {cond}{ccs} ORDER BY {order} LIMIT 200"
    ))?;
    let v = st.query_map(params_from_iter(args.iter()), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect();
    v
}

fn find_programmes(c: &Connection, q: &str, cc: &str, when: &str, now: i64, prefs: &Prefs, cs: &Countries) -> rusqlite::Result<(Vec<Hit>, usize, bool)> {
    let terms = q.split(' ').map(|w| format!("{}*", fts_phrase(w))).collect::<Vec<_>>().join(" ");
    let (cond, order) = match when {
        "now" => ("p.start<=?2 AND p.stop>?2", "p.start"),
        "upcoming" => ("p.start>?2", "p.start"),
        _ => ("p.stop<=?2 AND p.start>=?2-7*86400", "p.start DESC"),
    };
    let sql = format!(
        "SELECT p.id, p.start, p.stop, p.title, p.source_id, p.epg_id FROM prog_fts f JOIN programmes p ON p.id=f.rowid
         JOIN sources s ON s.id=p.source_id AND s.epg_gen=p.gen
         WHERE prog_fts MATCH ?1 AND {cond} ORDER BY {order} LIMIT {PROG_SCAN}"
    );
    let mut st = c.prepare(&sql)?;
    let rows: Vec<(Prog, i64, String)> = st
        .query_map(rusqlite::params![format!("title : ({terms})"), now], |r| {
            Ok(((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?), r.get(4)?, r.get(5)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let capped = rows.len() as i64 >= PROG_SCAN;
    let mut by_epg: HashMap<(i64, String), Vec<Channel>> = HashMap::new();
    let mut chq = c.prepare_cached(&format!("SELECT {CHANNEL_COLS} FROM channels c WHERE c.source_id=? AND c.epg_id=?"))?;
    let mut hits = vec![];
    let mut seen: HashMap<(i64, String, i64), usize> = HashMap::new();
    for (p, sid, epg) in rows {
        let key = (sid, epg.clone());
        if !by_epg.contains_key(&key) {
            let mut list: Vec<Channel> = chq.query_map(rusqlite::params![sid, epg], channel_from_row)?.collect::<rusqlite::Result<_>>()?;
            list.retain(|ch| cs.has(ch, cc));
            if when == "catchup" {
                list.retain(|ch| ch.archive_days > 0 && p.1 >= now - ch.archive_days * 86400);
            }
            list.sort_by(|a, b| channel_score(a, &a.nn, prefs, cs).total_cmp(&channel_score(b, &b.nn, prefs, cs)).then(a.num.cmp(&b.num)));
            by_epg.insert(key.clone(), list);
        }
        let list = &by_epg[&key];
        let Some(best) = list.first() else { continue };
        let dkey = (sid, epg, p.1);
        if let Some(&i) = seen.get(&dkey) {
            if let Hit::Programme { alts, .. } = &mut hits[i] {
                *alts += 1;
            }
            continue;
        }
        seen.insert(dkey, hits.len());
        hits.push(Hit::Programme { channel: best.clone(), prog: p, alts: list.len().saturating_sub(1) as u32 });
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

fn fuzzy_channels(c: &Connection, q: &str, cc: &str, cs: &Countries) -> rusqlite::Result<Vec<Channel>> {
    let qc: Vec<char> = q.chars().collect();
    let mut st = c.prepare(&format!("SELECT {CHANNEL_COLS} FROM channels c"))?;
    let mut scored: Vec<(usize, Channel)> = st
        .query_map([], channel_from_row)?
        .flatten()
        .filter(|ch| cs.has(ch, cc))
        .filter_map(|ch| {
            let pre: Vec<char> = ch.nn.chars().take(qc.len() + 1).collect();
            let d = lev(&qc, &pre).min(lev(&qc, &pre[..pre.len().min(qc.len())]));
            (d <= 2).then_some((d, ch))
        })
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.num.cmp(&b.1.num)));
    Ok(scored.into_iter().map(|x| x.1).collect())
}

pub fn search(c: &Connection, raw: &str, cc: &str, now: i64, prefs: &Prefs) -> rusqlite::Result<Results> {
    let t0 = Instant::now();
    let q = search_norm(raw);
    if q.is_empty() {
        return Ok(Results { sections: vec![], ms: 0.0 });
    }
    let cs = Countries::load(c)?;
    let mut chans = find_channels(c, &q, cc)?;
    chans.sort_by(|a, b| channel_score(a, &q, prefs, &cs).total_cmp(&channel_score(b, &q, prefs, &cs)).then(a.num.cmp(&b.num)));
    let groups = find_groups(c, &q, cc)?;
    let (on_now, n_now, m_now) = find_programmes(c, &q, cc, "now", now, prefs, &cs)?;
    let (upcoming, n_up, m_up) = find_programmes(c, &q, cc, "upcoming", now, prefs, &cs)?;
    let (catchup, n_cu, m_cu) = find_programmes(c, &q, cc, "catchup", now, prefs, &cs)?;
    let mut fuzzy = false;
    if chans.is_empty() && groups.is_empty() && n_now + n_up + n_cu == 0 && q.chars().count() >= 4 {
        chans = fuzzy_channels(c, &q, cc, &cs)?;
        fuzzy = true;
    }
    let n_ch = chans.len();
    let mut ch_items = vec![];
    for ch in chans.into_iter().take(CHANNEL_SHOWN) {
        let now_p = now_title(c, &ch, now)?;
        ch_items.push(Hit::Channel { channel: ch, now: now_p });
    }
    let n_gr = groups.len();
    let gr_items = groups.into_iter().take(GROUP_SHOWN).map(|(id, dn, cc, count)| Hit::Group { id, dn, cc, count }).collect();
    let sections = vec![
        Section { kind: "channels", total: n_ch, fuzzy, more: n_ch >= 2000, items: ch_items },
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

    /// Group "AR ❖ NEWS" (cc AR) holds channels without a prefix, a group "AL" holds channels named "ALB: …",
    /// and a group "FR" holds "FR: …" channels. All share programmes by epg id.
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
