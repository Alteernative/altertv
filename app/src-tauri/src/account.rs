use crate::import::fetch::Resource;
use crate::{AppState, Res};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FRESH_FOR: Duration = Duration::from_secs(20);
const PROVIDER_LAG: Duration = Duration::from_secs(90);

static CACHE: Mutex<Option<HashMap<i64, (Instant, Connections)>>> = Mutex::new(None);

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Connections {
    pub active: i64,
    pub max: i64,
    pub this_device: bool,
    pub recent_own: bool,
}

impl Connections {
    fn full(&self) -> bool {
        self.max > 0 && self.active >= self.max
    }

    pub fn full_elsewhere(&self) -> bool {
        self.full() && !self.this_device && !self.recent_own
    }

    pub fn full_maybe_ours(&self) -> bool {
        self.full() && !self.this_device && self.recent_own
    }

    pub fn describe(&self) -> String {
        format!("{} of {} connections in use, according to your provider", self.active, self.max)
    }
}

fn number(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn parse(account: &Value) -> Option<(i64, i64)> {
    let u = account.get("user_info")?;
    Some((number(u.get("active_cons"))?, number(u.get("max_connections"))?))
}

pub fn check(s: &AppState, source_id: i64, fresh: bool) -> Res<Option<Connections>> {
    let src = crate::source_addr(s, source_id)?;
    if src.kind != "xtream" {
        return Ok(None);
    }
    let [current, previous] = s.stream_source.lock().map(|g| *g).unwrap_or([None, None]);
    let player = s.player().ok();
    let this_device = current == Some(source_id) && player.is_some_and(|p| p.is_open());
    let recent_own = !this_device
        && (current == Some(source_id) || previous == Some(source_id))
        && player.is_some_and(|p| p.connected_stream_closed_within(PROVIDER_LAG));
    if !fresh {
        if let Some((at, c)) = CACHE.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&source_id).cloned())) {
            if at.elapsed() < FRESH_FOR {
                return Ok(Some(Connections { this_device, recent_own, ..c }));
            }
        }
    }
    let fetch = s.account_fetcher()?;
    let reader = fetch.open(&src.addr, Resource::Account)?;
    let mut account: Value = serde_json::from_reader(reader).map_err(|e| format!("account: {e}"))?;
    let Some((active, max)) = parse(&account) else { return Ok(None) };
    if s.offline_streams() {
        return Ok(Some(Connections { active: i64::from(this_device), max, this_device, recent_own: false }));
    }
    if let Some(u) = account.get_mut("user_info").and_then(Value::as_object_mut) {
        u.remove("username");
        u.remove("password");
        let info = Value::Object(u.clone()).to_string();
        if let Err(e) = s.db.write(|c| c.execute("UPDATE sources SET info=? WHERE id=?", rusqlite::params![info, source_id])) {
            eprintln!("[account] could not save the account details: {e}");
        }
    }
    let c = Connections { active, max, this_device, recent_own };
    if let Ok(mut g) = CACHE.lock() {
        g.get_or_insert_with(HashMap::new).insert(source_id, (Instant::now(), c.clone()));
    }
    Ok(Some(c))
}

pub fn explain_failure(s: &AppState, source_id: i64) -> Option<String> {
    let c = check(s, source_id, true).ok().flatten()?;
    if c.full_elsewhere() {
        return Some(format!("your account is already in use on another device ({})", c.describe()));
    }
    c.full_maybe_ours().then(|| {
        format!("every connection on your account is in use ({}); your previous stream may still be counted, so try again in a minute", c.describe())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_counts_as_numbers_or_strings() {
        assert_eq!(parse(&json!({"user_info": {"active_cons": "1", "max_connections": "1"}})), Some((1, 1)));
        assert_eq!(parse(&json!({"user_info": {"active_cons": 0, "max_connections": 2}})), Some((0, 2)));
        assert_eq!(parse(&json!({"user_info": {"active_cons": "x", "max_connections": "1"}})), None);
        assert_eq!(parse(&json!({"user_info": {}})), None);
        assert_eq!(parse(&json!([])), None);
    }

    #[test]
    fn only_blames_other_devices() {
        let full = Connections { active: 1, max: 1, this_device: false, recent_own: false };
        assert!(full.full_elsewhere());
        assert!(!Connections { this_device: true, ..full.clone() }.full_elsewhere());
        assert!(!Connections { active: 1, max: 2, ..full.clone() }.full_elsewhere());
        assert!(!Connections { active: 0, max: 0, ..full.clone() }.full_elsewhere());
        let lagging = Connections { recent_own: true, ..full.clone() };
        assert!(!lagging.full_elsewhere());
        assert!(lagging.full_maybe_ours());
        assert!(!full.full_maybe_ours());
        assert_eq!(full.describe(), "1 of 1 connections in use, according to your provider");
    }
}
