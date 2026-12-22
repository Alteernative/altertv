use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackPref {
    pub audio: Option<String>,
    pub sub: Option<String>,
    pub sub_hint: Option<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TrackKey {
    pub kind: String,
    pub ext_id: String,
}

pub const OFF: &str = "off";

fn kind_ok(kind: &str) -> Result<(), String> {
    if matches!(kind, "movie" | "series") { Ok(()) } else { Err(format!("unknown kind {kind}")) }
}

pub fn get(c: &Connection, source_id: i64, key: &TrackKey) -> Result<Option<TrackPref>, String> {
    kind_ok(&key.kind)?;
    c.query_row(
        "SELECT audio, sub, sub_hint FROM track_prefs WHERE source_id=? AND kind=? AND ext_id=?",
        params![source_id, key.kind, key.ext_id],
        |r| Ok(TrackPref { audio: r.get(0)?, sub: r.get(1)?, sub_hint: r.get(2)? }),
    )
    .optional()
    .map_err(|e| e.to_string())
}

pub fn save(c: &Connection, source_id: i64, key: &TrackKey, which: &str, lang: Option<&str>, hint: Option<&str>) -> Result<(), String> {
    kind_ok(&key.kind)?;
    let clean = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty() && s.len() <= 32).map(str::to_ascii_lowercase);
    let lang = clean(lang);
    let hint = clean(hint);
    let sql = match which {
        "audio" => {
            let Some(l) = lang else { return Ok(()) };
            c.execute(
                "INSERT INTO track_prefs(source_id, kind, ext_id, audio) VALUES(?,?,?,?)
                 ON CONFLICT(source_id, kind, ext_id) DO UPDATE SET audio=excluded.audio",
                params![source_id, key.kind, key.ext_id, l],
            )
        }
        "sub" => c.execute(
            "INSERT INTO track_prefs(source_id, kind, ext_id, sub, sub_hint) VALUES(?,?,?,?,?)
             ON CONFLICT(source_id, kind, ext_id) DO UPDATE SET sub=excluded.sub, sub_hint=excluded.sub_hint",
            params![source_id, key.kind, key.ext_id, lang.unwrap_or_else(|| OFF.into()), hint],
        ),
        w => return Err(format!("unknown track type {w}")),
    };
    sql.map(|_| ()).map_err(|e| e.to_string())
}

pub fn count(c: &Connection) -> rusqlite::Result<i64> {
    c.query_row("SELECT count(*) FROM track_prefs", [], |r| r.get(0))
}

pub fn reset(c: &Connection) -> rusqlite::Result<usize> {
    c.execute("DELETE FROM track_prefs", [])
}

const LANGS: &[&[&str]] = &[
    &["en", "eng", "english"],
    &["fr", "fre", "fra", "french", "francais", "français"],
    &["es", "spa", "spanish", "espanol", "español"],
    &["de", "ger", "deu", "german", "deutsch"],
    &["it", "ita", "italian", "italiano"],
    &["pt", "por", "portuguese", "portugues", "português"],
    &["nl", "dut", "nld", "dutch", "nederlands"],
    &["ar", "ara", "arabic"],
    &["tr", "tur", "turkish"],
    &["ru", "rus", "russian"],
    &["pl", "pol", "polish"],
    &["ja", "jpn", "japanese"],
    &["ko", "kor", "korean"],
    &["zh", "chi", "zho", "chinese"],
    &["hi", "hin", "hindi"],
    &["sv", "swe", "swedish"],
    &["da", "dan", "danish"],
    &["no", "nor", "nob", "norwegian"],
    &["fi", "fin", "finnish"],
    &["el", "gre", "ell", "greek"],
    &["ro", "rum", "ron", "romanian"],
    &["he", "heb", "hebrew"],
];

pub fn variants(code: &str) -> Vec<String> {
    let c = code.trim().to_lowercase();
    if c.is_empty() {
        return Vec::new();
    }
    LANGS
        .iter()
        .find(|g| g.contains(&c.as_str()))
        .map(|g| g.iter().map(|s| s.to_string()).collect())
        .unwrap_or_else(|| vec![c])
}

fn join_unique(parts: impl IntoIterator<Item = String>) -> String {
    let mut seen: Vec<String> = Vec::new();
    for p in parts {
        if !p.is_empty() && !seen.contains(&p) {
            seen.push(p);
        }
    }
    seen.join(",")
}

pub fn alang(pref: Option<&TrackPref>, order: &str) -> String {
    let first = pref.and_then(|p| p.audio.as_deref()).map(variants).unwrap_or_default();
    join_unique(first.into_iter().chain(order.split(',').map(str::to_string)))
}

pub fn slang(pref: Option<&TrackPref>) -> String {
    match pref.and_then(|p| p.sub.as_deref()) {
        Some(OFF) | None => String::new(),
        Some(l) => join_unique(variants(l)),
    }
}

pub fn subs_off(pref: Option<&TrackPref>) -> bool {
    pref.and_then(|p| p.sub.as_deref()) == Some(OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(crate::db::SCHEMA).unwrap();
        c
    }

    fn key(kind: &str, id: &str) -> TrackKey {
        TrackKey { kind: kind.into(), ext_id: id.into() }
    }

    #[test]
    fn saves_audio_and_subtitles_per_title() {
        let c = db();
        let s = key("series", "33150");
        assert_eq!(get(&c, 1, &s).unwrap(), None);
        save(&c, 1, &s, "audio", Some("ENG"), None).unwrap();
        save(&c, 1, &s, "sub", Some("eng"), Some("SDH")).unwrap();
        assert_eq!(get(&c, 1, &s).unwrap(), Some(TrackPref { audio: Some("eng".into()), sub: Some("eng".into()), sub_hint: Some("sdh".into()) }));
        save(&c, 1, &s, "sub", None, None).unwrap();
        let p = get(&c, 1, &s).unwrap().unwrap();
        assert_eq!((p.audio.as_deref(), p.sub.as_deref(), p.sub_hint), (Some("eng"), Some(OFF), None));
        assert_eq!(get(&c, 1, &key("movie", "33150")).unwrap(), None);
        assert!(save(&c, 1, &key("channel", "1"), "audio", Some("en"), None).is_err());
        assert!(save(&c, 1, &s, "video", Some("en"), None).is_err());
        assert_eq!(count(&c).unwrap(), 1);
        assert_eq!(reset(&c).unwrap(), 1);
    }

    #[test]
    fn builds_mpv_language_lists() {
        let p = TrackPref { audio: Some("en".into()), sub: Some("fre".into()), sub_hint: None };
        assert_eq!(alang(Some(&p), "fre,fra,fr,eng,en"), "en,eng,english,fre,fra,fr");
        assert_eq!(alang(None, "fre,fra,fr"), "fre,fra,fr");
        assert_eq!(slang(Some(&p)), "fr,fre,fra,french,francais,français");
        assert_eq!(slang(None), "");
        let off = TrackPref { sub: Some(OFF.into()), ..Default::default() };
        assert_eq!(slang(Some(&off)), "");
        assert!(subs_off(Some(&off)));
        assert_eq!(variants("Klingon"), vec!["klingon"]);
    }
}
