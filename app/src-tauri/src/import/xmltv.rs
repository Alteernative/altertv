use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::io::{BufRead, BufReader, Read};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Programme {
    pub channel: String,
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub desc: String,
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

const MAX_FIELD: usize = 16 * 1024;

fn push_capped(dst: &mut String, s: &str) {
    let room = MAX_FIELD.saturating_sub(dst.len());
    if room == 0 {
        return;
    }
    let mut end = s.len().min(room);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    dst.push_str(&s[..end]);
}

pub fn parse_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let digits = s.get(0..14)?;
    let n = |a: usize, b: usize| digits.get(a..b)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (n(0, 4)?, n(4, 6)?, n(6, 8)?, n(8, 10)?, n(10, 12)?, n(12, 14)?);
    let mut t = days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se;
    let tz = s[14..].trim();
    let part = |a: usize, b: usize| tz.get(a..b).and_then(|x| x.parse::<i64>().ok());
    if tz.len() == 5 && (tz.starts_with('+') || tz.starts_with('-')) {
        if let (Some(h), Some(m)) = (part(1, 3), part(3, 5)) {
            let off = h * 3600 + m * 60;
            t -= if tz.starts_with('-') { -off } else { off };
        }
    }
    Some(t)
}

fn attr(e: &BytesStart, name: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name)
        .and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok().map(|v| v.into_owned()))
}

fn entity(r: &BytesRef) -> String {
    match r.resolve_char_ref() {
        Ok(Some(c)) => c.to_string(),
        _ => match resolve_predefined_entity(r) {
            Some(s) => s.to_string(),
            None => format!("&{};", &**r),
        },
    }
}

#[derive(PartialEq)]
enum Field {
    None,
    Title,
    Desc,
}

pub fn parse<R: Read>(src: R, mut on_programme: impl FnMut(Programme) -> Result<(), String>) -> Result<u64, String> {
    let mut reader = Reader::from_reader(BufReader::with_capacity(1 << 20, src));
    parse_reader(&mut reader, &mut on_programme)
}

fn parse_reader<B: BufRead>(
    reader: &mut Reader<B>,
    on_programme: &mut impl FnMut(Programme) -> Result<(), String>,
) -> Result<u64, String> {
    let mut buf = Vec::with_capacity(4096);
    let mut cur: Option<Programme> = None;
    let mut field = Field::None;
    let mut count = 0u64;
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match e.name().as_ref() {
                "programme" => {
                    let start = attr(&e, "start").and_then(|s| parse_time(&s));
                    let stop = attr(&e, "stop").and_then(|s| parse_time(&s));
                    cur = match (attr(&e, "channel"), start, stop) {
                        (Some(ch), Some(start), Some(stop)) if stop > start => {
                            Some(Programme { channel: ch, start, stop, ..Default::default() })
                        }
                        _ => None,
                    };
                }
                "title" if cur.as_ref().is_some_and(|p| p.title.is_empty()) => field = Field::Title,
                "desc" if cur.as_ref().is_some_and(|p| p.desc.is_empty()) => field = Field::Desc,
                _ => {}
            },
            Ok(Event::Text(t)) if field != Field::None => {
                if let Some(p) = cur.as_mut() {
                    let s = t.xml10_content();
                    push_capped(if field == Field::Title { &mut p.title } else { &mut p.desc }, &s);
                }
            }
            Ok(Event::GeneralRef(r)) if field != Field::None => {
                if let Some(p) = cur.as_mut() {
                    let s = entity(&r);
                    push_capped(if field == Field::Title { &mut p.title } else { &mut p.desc }, &s);
                }
            }
            Ok(Event::CData(t)) if field != Field::None => {
                if let Some(p) = cur.as_mut() {
                    let s: &str = t.as_ref();
                    push_capped(if field == Field::Title { &mut p.title } else { &mut p.desc }, s);
                }
            }
            Ok(Event::End(e)) => match e.name().as_ref() {
                "title" | "desc" => field = Field::None,
                "programme" => {
                    field = Field::None;
                    if let Some(mut p) = cur.take() {
                        p.title = p.title.trim().to_string();
                        p.desc = p.desc.trim().to_string();
                        count += 1;
                        on_programme(p)?;
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("xmltv at byte {}: {e}", reader.buffer_position())),
            _ => {}
        }
        buf.clear();
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_times_with_offsets() {
        assert_eq!(parse_time("20261217170000 +0000"), Some(1797526800));
        assert_eq!(parse_time("20261217180000 +0100"), Some(1797526800));
        assert_eq!(parse_time("20261217120000 -0500"), Some(1797526800));
        assert_eq!(parse_time("20261217170000 +1é2"), Some(1797526800));
        assert_eq!(parse_time("20261217170000 -é00"), Some(1797526800));
    }

    #[test]
    fn caps_long_fields_on_a_char_boundary() {
        let mut s = String::new();
        push_capped(&mut s, &"é".repeat(MAX_FIELD));
        assert!(s.len() <= MAX_FIELD && s.len() >= MAX_FIELD - 1);
        assert!(s.chars().all(|c| c == 'é'));
        push_capped(&mut s, "more");
        assert!(s.len() <= MAX_FIELD);
    }

    #[test]
    fn parses_programmes_with_entities() {
        let xml = r#"<?xml version="1.0"?><tv><channel id="a"><display-name>A</display-name></channel>
<programme start="20261217170000 +0000" stop="20261217190000 +0000" channel="M6.fr"><title>NCIS : L&apos;enquête</title><desc>One &amp; two</desc></programme>
<programme start="bad" stop="20261217190000 +0000" channel="x"><title>skip</title></programme></tv>"#;
        let mut out = vec![];
        let n = parse(xml.as_bytes(), |p| {
            out.push(p);
            Ok(())
        })
        .unwrap();
        assert_eq!(n, 1);
        assert_eq!(out[0].title, "NCIS : L'enquête");
        assert_eq!(out[0].desc, "One & two");
        assert_eq!(out[0].stop - out[0].start, 7200);
    }
}
