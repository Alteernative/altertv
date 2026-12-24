use chrono::{DateTime, TimeZone};
use std::collections::HashMap;

const DEFAULT_DAYS: i64 = 5;

#[derive(Debug, Clone, PartialEq)]
pub struct Catchup {
    pub days: i64,
    pub template: String,
    pub correction: i64,
}

pub struct Show {
    pub start: i64,
    pub stop: i64,
    pub now: i64,
}

fn attr<'a>(attrs: &'a HashMap<String, String>, k: &str) -> Option<&'a str> {
    attrs.get(k).map(|v| v.trim()).filter(|v| !v.is_empty())
}

pub fn from_playlist(attrs: &HashMap<String, String>, stream: &str) -> Option<Catchup> {
    let days = |k: &str| attr(attrs, k).and_then(|v| v.parse::<i64>().ok());
    let recorded = [days("timeshift"), days("tvg-rec")].into_iter().flatten().find(|&d| d > 0);
    let source = attr(attrs, "catchup-source").map(|s| s.split_once('|').map_or(s, |x| x.0));
    let mode = attr(attrs, "catchup").map(str::to_ascii_lowercase);
    let template = match (mode.as_deref(), source) {
        (Some("default" | "append" | "vod"), Some(s)) | (None, Some(s)) => {
            if s.starts_with("http://") || s.starts_with("https://") {
                s.to_string()
            } else {
                format!("{stream}{s}")
            }
        }
        (Some("shift" | "timeshift"), _) => shift(stream),
        (Some("flussonic" | "flussonic-hls"), _) => flussonic(stream, false)?,
        (Some("flussonic-ts" | "fs"), _) => flussonic(stream, true)?,
        (Some("xc"), _) => xtream(stream)?,
        (None, None) if recorded.is_some() => shift(stream),
        _ => return None,
    };
    let days = match days("catchup-days") {
        Some(d) if d >= 0 => d,
        _ => recorded.unwrap_or(DEFAULT_DAYS),
    };
    let hours: f64 = attr(attrs, "catchup-correction").and_then(|v| v.parse().ok()).filter(|h: &f64| h.is_finite()).unwrap_or(0.0);
    let found = Catchup { days, template, correction: (hours * 3600.0) as i64 };
    let playable = address(&found.template, found.correction, &Show { start: 0, stop: 60, now: 120 }, &chrono::Utc).is_ok();
    (days > 0 && playable).then_some(found)
}

fn shift(stream: &str) -> String {
    let join = if stream.contains('?') { '&' } else { '?' };
    format!("{stream}{join}utc={{utc}}&lutc={{lutc}}")
}

fn split(stream: &str) -> Option<(&str, &str, &str)> {
    let (path, query) = stream.find('?').map_or((stream, ""), |i| stream.split_at(i));
    let (dir, last) = path.rsplit_once('/')?;
    let host = path.find("://")? + 3;
    (dir.len() > host && dir[host..].contains('/')).then_some((dir, last, query))
}

fn flussonic(stream: &str, ts: bool) -> Option<String> {
    let (dir, last, query) = split(stream)?;
    let file = if last.ends_with("mpegts") {
        "timeshift_abs-{utc}.ts".to_string()
    } else if let Some(name) = last.strip_suffix(".m3u8") {
        let name = if name == "index" { String::new() } else { format!("{name}-") };
        format!("{name}timeshift_rel-{{offset}}.m3u8")
    } else if ts {
        "timeshift_abs-{utc}.ts".to_string()
    } else {
        "timeshift_rel-{offset}.m3u8".to_string()
    };
    Some(format!("{dir}/{file}{query}"))
}

fn xtream(stream: &str) -> Option<String> {
    let (scheme, rest) = stream.split_once("://")?;
    let mut parts: Vec<&str> = rest.split('/').collect();
    if parts.len() == 5 && parts[1] == "live" {
        parts.remove(1);
    }
    let [host, user, password, file] = parts[..] else { return None };
    let (id, ext) = match file.split_once('.') {
        None | Some((_, "ts")) => (file.trim_end_matches(".ts"), "ts"),
        Some((id, "m3u8")) => (id, "m3u8"),
        _ => return None,
    };
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(format!("{scheme}://{host}/timeshift/{user}/{password}/{{duration:60}}/{{Y}}-{{m}}-{{d}}:{{H}}-{{M}}/{id}.{ext}"))
}

fn written<Tz: TimeZone>(t: i64, pattern: &str, zone: &Tz) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    let at = DateTime::from_timestamp(t, 0)?.with_timezone(zone);
    let mut out = String::new();
    for c in pattern.chars() {
        match c {
            'Y' | 'm' | 'd' | 'H' | 'M' | 'S' => out.push_str(&at.format(&format!("%{c}")).to_string()),
            _ => out.push(c),
        }
    }
    Some(out)
}

fn value<Tz: TimeZone>(field: &str, show: &Show, zone: &Tz) -> Option<String>
where
    Tz::Offset: std::fmt::Display,
{
    let (name, detail) = field.split_once(':').map_or((field, None), |(n, d)| (n, Some(d)));
    let moment = match name {
        "utc" | "start" => Some(show.start),
        "utcend" | "end" => Some(show.stop),
        "lutc" | "now" | "timestamp" => Some(show.now),
        _ => None,
    };
    if let Some(t) = moment {
        return detail.map_or_else(|| Some(t.to_string()), |pattern| written(t, pattern, zone));
    }
    let length = match name {
        "duration" => show.stop - show.start,
        "offset" => show.now - show.start,
        "Y" | "m" | "d" | "H" | "M" | "S" if detail.is_none() => return written(show.start, name, zone),
        _ => return None,
    };
    let unit = detail.map_or(Some(1), |d| d.parse::<i64>().ok()).filter(|&u| u > 0)?;
    Some(((length.max(0) + unit - 1) / unit).to_string())
}

pub fn address<Tz: TimeZone>(template: &str, correction: i64, show: &Show, zone: &Tz) -> Result<String, String>
where
    Tz::Offset: std::fmt::Display,
{
    let show = Show { start: show.start - correction, stop: show.stop - correction, now: show.now - correction };
    let mut out = String::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let close = rest[open..].find('}').map(|i| open + i).ok_or("the playlist's catch-up address is incomplete")?;
        let field = &rest[open + 1..close];
        out.push_str(rest[..open].strip_suffix('$').unwrap_or(&rest[..open]));
        out.push_str(&value(field, &show, zone).ok_or_else(|| format!("the playlist's catch-up address uses {{{field}}}, which isn't supported"))?);
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    let out = out.replace(' ', "%20");
    crate::guard::stream_url(&out).map(|()| out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_797_526_800;
    const STREAM: &str = "http://h:80/ch/1.ts";

    fn found(stream: &str, attrs: &str) -> Option<Catchup> {
        from_playlist(&crate::import::m3u::parse_attrs(attrs), stream)
    }

    fn played(stream: &str, attrs: &str) -> String {
        let c = found(stream, attrs).unwrap();
        let zone = chrono::FixedOffset::east_opt(3600).unwrap();
        address(&c.template, c.correction, &Show { start: START, stop: START + 3000, now: START + 9000 }, &zone).unwrap()
    }

    #[test]
    fn each_catch_up_mode_builds_its_address() {
        assert_eq!(played(STREAM, r#"catchup="shift""#), "http://h:80/ch/1.ts?utc=1797526800&lutc=1797535800");
        assert_eq!(played("http://h/1?t=x", r#"catchup="shift""#), "http://h/1?t=x&utc=1797526800&lutc=1797535800");
        assert_eq!(played(STREAM, r#"catchup="append" catchup-source="?s=${start}&e=${end}""#), "http://h:80/ch/1.ts?s=1797526800&e=1797529800");
        assert_eq!(played(STREAM, r#"catchup="default" catchup-source="http://a/{utc}-{duration}.m3u8""#), "http://a/1797526800-3000.m3u8");
        assert_eq!(played("http://h/151/mpegts?token=t", r#"catchup="fs""#), "http://h/151/timeshift_abs-1797526800.ts?token=t");
        assert_eq!(played("http://h/325/index.m3u8?token=t", r#"catchup="flussonic""#), "http://h/325/timeshift_rel-9000.m3u8?token=t");
        assert_eq!(played("http://h/325/mono.m3u8", r#"catchup="flussonic""#), "http://h/325/mono-timeshift_rel-9000.m3u8");
        for (stream, ext) in [("http://h:80/live/u/p/7.ts", "ts"), ("http://h:80/u/p/7", "ts"), ("http://h:80/u/p/7.m3u8", "m3u8")] {
            assert_eq!(played(stream, r#"catchup="xc""#), format!("http://h:80/timeshift/u/p/50/2026-12-17:18-00/7.{ext}"));
        }
    }

    #[test]
    fn times_can_be_written_in_any_order_and_corrected() {
        assert_eq!(played(STREAM, r#"catchup-source="?at={Y}{m}{d}T{H}{M}{S}""#), "http://h:80/ch/1.ts?at=20261217T180000");
        assert_eq!(played(STREAM, r#"catchup-source="?at=${start:Y-m-d H:M}&min={duration:60}""#), "http://h:80/ch/1.ts?at=2026-12-17%2018:00&min=50");
        assert_eq!(played(STREAM, r#"catchup-source="?at={utc}&ago={offset}" catchup-correction="-2.5""#), "http://h:80/ch/1.ts?at=1797535800&ago=9000");
    }

    #[test]
    fn days_come_from_the_playlist_or_a_default() {
        let days = |attrs: &str| found(STREAM, attrs).map(|c| c.days);
        assert_eq!(days(r#"catchup="shift" catchup-days="3""#), Some(3));
        assert_eq!(days(r#"catchup="shift""#), Some(DEFAULT_DAYS));
        assert_eq!(days(r#"timeshift="4""#), Some(4));
        assert_eq!(days(r#"tvg-rec="2""#), Some(2));
        assert_eq!(days(r#"catchup="shift" catchup-days="0""#), None);
        assert_eq!(days(r#"tvg-rec="0""#), None);
        assert_eq!(days(""), None);
    }

    #[test]
    fn catch_up_that_cannot_play_is_not_offered() {
        for attrs in [
            r#"catchup="vod""#,
            r#"catchup="vod" catchup-source="http://a/{catchup-id}""#,
            r#"catchup="default""#,
            r#"catchup="mystery" catchup-source="?a={utc}""#,
            r#"catchup-source="?a={utc""#,
            r#"catchup-source="?a={duration:0}""#,
        ] {
            assert_eq!(found(STREAM, attrs), None, "{attrs}");
        }
        assert_eq!(found("http://h/only", r#"catchup="xc""#), None);
        assert_eq!(found("http://h", r#"catchup="fs""#), None);
    }
}
