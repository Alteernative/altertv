use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::import::Parts;
use crate::{now, AppState};

pub const SETTING: &str = "auto_refresh";
const GUIDE_EVERY: i64 = 12 * 3600;
const CHANNELS_EVERY: i64 = 24 * 3600;
const RAN_OUT_GAP: i64 = 3600;
const BACKOFF: [i64; 3] = [15 * 60, 3600, 3 * 3600];
const START_DELAY: Duration = Duration::from_secs(15);
const CHECK_EVERY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub now: i64,
    pub has_guide: bool,
    pub last_channels: Option<i64>,
    pub last_guide: Option<i64>,
    pub guide_until: Option<i64>,
    pub retry_at: Option<i64>,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub next_guide: Option<i64>,
    pub next_channels: Option<i64>,
    pub retry_at: Option<i64>,
    pub error: Option<String>,
}

pub fn plan(f: &Facts) -> (Option<i64>, Option<i64>) {
    let guide = f.has_guide.then(|| {
        let regular = f.last_guide.map_or(f.now, |t| t + GUIDE_EVERY);
        match (f.guide_until, f.last_guide) {
            (Some(until), Some(t)) if until <= f.now => regular.min(t + RAN_OUT_GAP),
            _ => regular,
        }
    });
    let channels = Some(f.last_channels.map_or(f.now, |t| t + CHANNELS_EVERY));
    let later = |t: Option<i64>| t.map(|t| f.retry_at.map_or(t, |r| t.max(r)));
    (later(guide), later(channels))
}

pub fn due(f: &Facts) -> Option<Parts> {
    let (guide, channels) = plan(f);
    let guide = guide.is_some_and(|t| t <= f.now);
    let channels = channels.is_some_and(|t| t <= f.now);
    (guide || channels).then_some(Parts { channels, guide, catalogue: false })
}

fn key(what: &str, id: i64) -> String {
    format!("refresh_{what}_{id}")
}

fn setting(c: &Connection, k: &str) -> rusqlite::Result<Option<String>> {
    c.query_row("SELECT v FROM settings WHERE k=?", [k], |r| r.get(0)).optional()
}

fn put(c: &Connection, k: &str, v: &str) -> rusqlite::Result<()> {
    c.execute("INSERT INTO settings(k,v) VALUES(?,?) ON CONFLICT(k) DO UPDATE SET v=excluded.v", params![k, v]).map(|_| ())
}

fn number(c: &Connection, k: &str) -> rusqlite::Result<Option<i64>> {
    Ok(setting(c, k)?.and_then(|v| v.parse().ok()))
}

pub fn enabled(c: &Connection) -> rusqlite::Result<bool> {
    Ok(setting(c, SETTING)?.as_deref() != Some("0"))
}

pub fn guide_until(c: &Connection, id: i64) -> rusqlite::Result<Option<i64>> {
    c.query_row("SELECT max(p.stop) FROM programmes p JOIN sources s ON s.id=p.source_id AND s.epg_gen=p.gen WHERE s.id=?", [id], |r| r.get(0))
}

pub fn facts(c: &Connection, id: i64, now: i64) -> rusqlite::Result<Facts> {
    let (kind, epg_url, last_channels, last_epg): (String, Option<String>, Option<i64>, Option<i64>) =
        c.query_row("SELECT kind, epg_url, last_refresh, last_epg FROM sources WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    let checked = number(c, &key("guide_ok", id))?;
    Ok(Facts {
        now,
        has_guide: kind == "xtream" || epg_url.is_some(),
        last_channels,
        last_guide: last_epg.max(checked),
        guide_until: guide_until(c, id)?,
        retry_at: number(c, &key("retry", id))?.filter(|t| *t > now),
    })
}

pub fn schedule(c: &Connection, id: i64, now: i64) -> rusqlite::Result<Schedule> {
    let error = setting(c, &key("error", id))?;
    if !enabled(c)? {
        return Ok(Schedule { error, ..Schedule::default() });
    }
    let f = facts(c, id, now)?;
    let (next_guide, next_channels) = plan(&f);
    Ok(Schedule { next_guide, next_channels, retry_at: f.retry_at, error })
}

pub fn succeeded(c: &Connection, id: i64, parts: Parts) -> rusqlite::Result<()> {
    if parts.guide {
        put(c, &key("guide_ok", id), &now().to_string())?;
    }
    for what in ["fails", "retry", "error"] {
        c.execute("DELETE FROM settings WHERE k=?", [key(what, id)])?;
    }
    Ok(())
}

pub fn failed(c: &Connection, id: i64, error: &str) -> rusqlite::Result<i64> {
    let fails = number(c, &key("fails", id))?.unwrap_or(0);
    let retry = now() + BACKOFF[(fails as usize).min(BACKOFF.len() - 1)];
    put(c, &key("fails", id), &(fails + 1).to_string())?;
    put(c, &key("retry", id), &retry.to_string())?;
    put(c, &key("error", id), error)?;
    Ok(retry)
}

pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(START_DELAY);
        loop {
            run_due(&app);
            std::thread::sleep(CHECK_EVERY);
        }
    });
}

fn run_due(app: &AppHandle) {
    let Some(s) = app.try_state::<AppState>() else { return };
    if !s.auto_refresh_allowed() {
        return;
    }
    let recording = s.active_rec.lock().map(|g| g.is_some()).unwrap_or(true);
    if recording {
        return;
    }
    let plans: Vec<(i64, Parts)> = s
        .db
        .with(|c| {
            if !enabled(c)? {
                return Ok(vec![]);
            }
            let ids: Vec<i64> = c.prepare("SELECT id FROM sources WHERE last_refresh IS NOT NULL ORDER BY id")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            let mut v = vec![];
            for id in ids {
                if let Some(parts) = due(&facts(c, id, now())?) {
                    v.push((id, parts));
                }
            }
            Ok(v)
        })
        .unwrap_or_default();
    for (id, parts) in plans {
        if !s.claim(app, id) {
            continue;
        }
        crate::run_refresh(app, id, parts, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;
    const H: i64 = 3600;

    fn f() -> Facts {
        Facts { now: NOW, has_guide: true, last_channels: Some(NOW - H), last_guide: Some(NOW - H), guide_until: Some(NOW + 100 * H), retry_at: None }
    }

    #[test]
    fn nothing_is_due_right_after_an_update() {
        assert_eq!(due(&f()), None);
        assert_eq!(plan(&f()), (Some(NOW + 11 * H), Some(NOW + 23 * H)));
    }

    #[test]
    fn the_guide_is_due_after_12_hours_and_the_channels_after_a_day() {
        let g = Facts { last_guide: Some(NOW - 12 * H), ..f() };
        assert_eq!(due(&g), Some(Parts { channels: false, guide: true, catalogue: false }));
        let both = Facts { last_channels: Some(NOW - 24 * H), ..g };
        assert_eq!(due(&both), Some(Parts { channels: true, guide: true, catalogue: false }));
    }

    #[test]
    fn a_guide_that_ran_out_is_updated_now_but_not_more_than_once_an_hour() {
        let out = Facts { guide_until: Some(NOW - 5 * 24 * H), last_guide: Some(NOW - 10 * 24 * H), ..f() };
        assert!(due(&out).is_some_and(|p| p.guide));
        let just_tried = Facts { last_guide: Some(NOW - 10 * 60), ..out };
        assert_eq!(due(&just_tried), None);
        assert_eq!(plan(&just_tried).0, Some(NOW - 10 * 60 + H));
    }

    #[test]
    fn a_failure_waits_for_the_retry_time() {
        let late = Facts { last_guide: Some(NOW - 20 * H), retry_at: Some(NOW + 15 * 60), ..f() };
        assert_eq!(due(&late), None);
        assert_eq!(plan(&late).0, Some(NOW + 15 * 60));
    }

    #[test]
    fn a_playlist_without_a_guide_only_updates_its_channels() {
        let m3u = Facts { has_guide: false, last_guide: None, guide_until: None, last_channels: Some(NOW - 25 * H), ..f() };
        assert_eq!(due(&m3u), Some(Parts { channels: true, guide: false, catalogue: false }));
        assert_eq!(plan(&m3u).0, None);
    }

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&c).unwrap();
        c.execute("INSERT INTO sources(id, kind, name, url, last_refresh, last_epg) VALUES(1, 'xtream', 't', 'http://h', ?, ?)", [NOW - 30 * H, NOW - 30 * H]).unwrap();
        c
    }

    #[test]
    fn failures_back_off_15_min_then_1_h_then_3_h_and_a_success_clears_them() {
        let c = db();
        let mut gaps = vec![];
        for _ in 0..4 {
            let t = now();
            gaps.push(failed(&c, 1, "the provider did not answer").unwrap() - t);
        }
        assert!(gaps.iter().zip([15 * 60, H, 3 * H, 3 * H]).all(|(g, want)| (*g - want).abs() <= 1), "{gaps:?}");
        let s = schedule(&c, 1, now()).unwrap();
        assert_eq!(s.error.as_deref(), Some("the provider did not answer"));
        assert!(s.retry_at.is_some());
        succeeded(&c, 1, Parts { channels: false, guide: true, catalogue: false }).unwrap();
        let s = schedule(&c, 1, now()).unwrap();
        assert_eq!((s.error, s.retry_at), (None, None));
        assert!(s.next_guide.is_some_and(|t| t > now() + 11 * H));
    }

    #[test]
    fn turned_off_means_no_schedule() {
        let c = db();
        put(&c, SETTING, "0").unwrap();
        assert!(!enabled(&c).unwrap());
        assert_eq!(schedule(&c, 1, NOW).unwrap(), Schedule::default());
    }
}
