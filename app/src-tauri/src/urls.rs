use crate::import::fetch::SourceAddr;

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn utc_stamp(t: i64) -> String {
    let (y, m, d) = civil_from_days(t.div_euclid(86400));
    let s = t.rem_euclid(86400);
    format!("{y:04}-{m:02}-{d:02}:{:02}-{:02}", s / 3600, s % 3600 / 60)
}

pub fn component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn base(a: &SourceAddr) -> &str {
    a.url.trim_end_matches('/')
}

pub fn xtream_live(a: &SourceAddr, stream_id: i64, format: &str) -> String {
    let ext = if format == "m3u8" { "m3u8" } else { "ts" };
    format!("{}/live/{}/{}/{stream_id}.{ext}", base(a), component(&a.username), component(&a.password))
}

pub fn xtream_catchup(a: &SourceAddr, stream_id: i64, start: i64, stop: i64) -> String {
    let minutes = ((stop - start) + 59) / 60;
    format!("{}/timeshift/{}/{}/{minutes}/{}/{stream_id}.ts", base(a), component(&a.username), component(&a.password), utc_stamp(start))
}

pub fn xtream_movie(a: &SourceAddr, id: i64, ext: &str) -> String {
    format!("{}/movie/{}/{}/{id}.{}", base(a), component(&a.username), component(&a.password), safe_ext(ext))
}

pub fn xtream_episode(a: &SourceAddr, id: i64, ext: &str) -> String {
    format!("{}/series/{}/{}/{id}.{}", base(a), component(&a.username), component(&a.password), safe_ext(ext))
}

fn safe_ext(ext: &str) -> &str {
    if !ext.is_empty() && ext.len() <= 5 && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        ext
    } else {
        "mp4"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_urls() {
        let a = SourceAddr { url: "http://h:80/".into(), username: "u".into(), password: "p".into(), epg_url: None };
        assert_eq!(xtream_live(&a, 2632, "ts"), "http://h:80/live/u/p/2632.ts");
        assert_eq!(utc_stamp(1797526800), "2026-12-17:17-00");
        assert_eq!(xtream_movie(&a, 1386014, "mkv"), "http://h:80/movie/u/p/1386014.mkv");
        assert_eq!(xtream_episode(&a, 1099536, "../x"), "http://h:80/series/u/p/1099536.mp4");
        assert_eq!(xtream_catchup(&a, 2632, 1797526800, 1797526800 + 3000), "http://h:80/timeshift/u/p/50/2026-12-17:17-00/2632.ts");
    }

    #[test]
    fn logins_with_reserved_characters_are_encoded() {
        let a = SourceAddr { url: "http://h".into(), username: "me@x.fr".into(), password: "pa#s&w/rd%?é".into(), epg_url: None };
        assert_eq!(xtream_live(&a, 1, "ts"), "http://h/live/me%40x.fr/pa%23s%26w%2Frd%25%3F%C3%A9/1.ts");
        let u = url::Url::parse(&xtream_movie(&a, 2, "mkv")).unwrap();
        let seg: Vec<String> = u.path_segments().unwrap().map(|s| percent_decode(s)).collect();
        assert_eq!(seg, ["movie", "me@x.fr", "pa#s&w/rd%?é", "2.mkv"]);
    }

    fn percent_decode(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = vec![];
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' {
                out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }
}
