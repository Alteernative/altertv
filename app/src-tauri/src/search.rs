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

fn channel_score(c: &Channel, q: &str, prefs: &Prefs) -> f64 {
    let base = if c.nn == q {
        0.0
    } else if c.nn.starts_with(q) {
        1.0
    } else if c.nn.contains(&format!(" {q}")) {
        1.5
    } else {
        2.0
    };
    base - if c.fav { 0.5 } else { 0.0 } + if c.cc == prefs.country || c.cc.is_empty() { 0.0 } else { 0.2 } + quality_rank(&c.q)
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

fn find_programmes(c: &Connection, q: &str, cc: &str, when: &str, now: i64, prefs: &Prefs) -> rusqlite::Result<(Vec<Hit>, usize, bool)> {
    let terms = q.split(' ').map(|w| format!("{}*", fts_phrase(w))).collect::<Vec<_>>().join(" ");
    let (cond, order) = match when {
        "now" => ("p.start<=?2 AND p.stop>?2", "p.start"),
        "upcoming" => ("p.start>?2", "p.start"),
        _ => ("p.stop<=?2 AND p.start>=?2-7*86400", "p.start DESC"),
    };
    let sql = format!(
        "SELECT p.id, p.start, p.stop, p.title, p.source_id, p.epg_id FROM prog_fts f JOIN programmes p ON p.id=f.rowid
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
            list.retain(|ch| cc.is_empty() || ch.cc == cc);
            if when == "catchup" {
                list.retain(|ch| ch.archive_days > 0 && p.1 >= now - ch.archive_days * 86400);
            }
            list.sort_by(|a, b| channel_score(a, &a.nn, prefs).total_cmp(&channel_score(b, &b.nn, prefs)).then(a.num.cmp(&b.num)));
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

fn fuzzy_channels(c: &Connection, q: &str, cc: &str) -> rusqlite::Result<Vec<Channel>> {
    let qc: Vec<char> = q.chars().collect();
    let mut st = c.prepare(&format!("SELECT {CHANNEL_COLS} FROM channels c"))?;
    let mut scored: Vec<(usize, Channel)> = st
        .query_map([], channel_from_row)?
        .flatten()
        .filter(|ch| cc.is_empty() || ch.cc == cc)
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
    let mut chans = find_channels(c, &q, cc)?;
    chans.sort_by(|a, b| channel_score(a, &q, prefs).total_cmp(&channel_score(b, &q, prefs)).then(a.num.cmp(&b.num)));
    let groups = find_groups(c, &q, cc)?;
    let (on_now, n_now, m_now) = find_programmes(c, &q, cc, "now", now, prefs)?;
    let (upcoming, n_up, m_up) = find_programmes(c, &q, cc, "upcoming", now, prefs)?;
    let (catchup, n_cu, m_cu) = find_programmes(c, &q, cc, "catchup", now, prefs)?;
    let mut fuzzy = false;
    if chans.is_empty() && groups.is_empty() && n_now + n_up + n_cu == 0 && q.chars().count() >= 4 {
        chans = fuzzy_channels(c, &q, cc)?;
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
