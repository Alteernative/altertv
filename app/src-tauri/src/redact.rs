const MASK: &str = "***";
const SECRET_PARAMS: [&str; 7] = ["username", "password", "user", "pass", "token", "auth", "key"];
const XTREAM_PATHS: [&str; 5] = ["live", "movie", "series", "timeshift", "hls"];

static KNOWN: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

pub fn remember<'a>(values: impl IntoIterator<Item = &'a str>) {
    let Ok(mut k) = KNOWN.write() else { return };
    for v in values {
        let v = v.trim();
        if v.chars().count() < 3 || v == MASK {
            continue;
        }
        for form in [v.to_string(), crate::urls::component(v)] {
            if !k.iter().any(|x| *x == form) {
                k.push(form);
            }
        }
    }
    k.sort_by_key(|x| std::cmp::Reverse(x.len()));
}

pub fn remember_url(url: &str) {
    let Ok(u) = url::Url::parse(url) else { return };
    let mut found: Vec<String> = u.query_pairs().filter(|(k, _)| SECRET_PARAMS.iter().any(|p| p.eq_ignore_ascii_case(k))).map(|(_, v)| v.into_owned()).collect();
    found.extend([u.username().to_string(), u.password().unwrap_or("").to_string()]);
    remember(found.iter().map(String::as_str));
}

fn mask_known(s: &str) -> String {
    let Ok(k) = KNOWN.read() else { return s.to_string() };
    let mut out = s.to_string();
    for v in k.iter() {
        if out.contains(v.as_str()) {
            out = out.replace(v.as_str(), MASK);
        }
    }
    out
}

pub fn redact(s: &str) -> String {
    let s = mask_known(s);
    let s = mask_userinfo(&s);
    let s = mask_params(&s);
    mask_paths(&s)
}

fn mask_userinfo(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("://") {
        out.push_str(&rest[..i + 3]);
        rest = &rest[i + 3..];
        let end = rest.find(|c: char| c == '/' || c == '?' || c == '#' || c.is_whitespace()).unwrap_or(rest.len());
        if let Some(at) = rest[..end].rfind('@') {
            out.push_str(MASK);
            rest = &rest[at..];
        }
    }
    out.push_str(rest);
    out
}

fn mask_params(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(rel) = s[i..].find(['?', '&', ';']) {
        let at = i + rel + 1;
        out.push_str(&s[i..at]);
        i = at;
        let tail = &s[at..];
        let Some(eq) = tail.find('=') else { continue };
        let name = &tail[..eq];
        let plausible = !name.is_empty() && name.len() <= 16 && name.bytes().all(|x| x.is_ascii_alphanumeric() || x == b'_');
        if plausible && SECRET_PARAMS.iter().any(|p| p.eq_ignore_ascii_case(name)) {
            let v = &tail[eq + 1..];
            let vend = v.find(|c: char| matches!(c, '&' | ';' | '#' | '"' | '\'') || c.is_whitespace()).unwrap_or(v.len());
            out.push_str(name);
            out.push('=');
            out.push_str(MASK);
            i = at + eq + 1 + vend;
        }
    }
    out.push_str(&s[i..]);
    out
}

fn mask_paths(s: &str) -> String {
    let mut out = s.to_string();
    for p in XTREAM_PATHS {
        let needle = format!("/{p}/");
        let mut from = 0;
        while let Some(rel) = out[from..].find(&needle) {
            let start = from + rel + needle.len();
            let segs: Vec<&str> = out[start..].splitn(3, '/').collect();
            if segs.len() == 3 && !segs[0].is_empty() && !segs[1].is_empty() && segs[0] != MASK && !segs[0].contains(char::is_whitespace) && !segs[1].contains(char::is_whitespace) {
                let end = start + segs[0].len() + 1 + segs[1].len();
                out.replace_range(start..end, &format!("{MASK}/{MASK}"));
                from = start + 2 * MASK.len() + 1;
            } else {
                from = start;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{redact, remember, remember_url};

    #[test]
    fn masks_logins() {
        assert_eq!(
            redact("[cplayer] Playing: http://h.example:8080/live/alice/s3cr%E9t/123.ts"),
            "[cplayer] Playing: http://h.example:8080/live/***/***/123.ts"
        );
        assert_eq!(
            redact("GET http://h.example/player_api.php?username=alice&password=p%26w&action=get_series"),
            "GET http://h.example/player_api.php?username=***&password=***&action=get_series"
        );
        assert_eq!(redact("http://alice:pw@h.example/x.m3u8?Token=abc"), "http://***@h.example/x.m3u8?Token=***");
        assert_eq!(redact("timeshift http://h/timeshift/u/p/60/2026-12-21:10-00/5.ts"), "timeshift http://h/timeshift/***/***/60/2026-12-21:10-00/5.ts");
        assert_eq!(redact("série « Été » sans URL"), "série « Été » sans URL");
        assert_eq!(redact("http://h/movie/42.mkv and /series/ text"), "http://h/movie/42.mkv and /series/ text");
    }

    #[test]
    fn masks_remembered_logins_anywhere() {
        remember(["alterdemo", "Pa55word!"]);
        remember_url("http://h.example/get.php?username=m3uuser&password=m3upass&type=m3u_plus");
        assert_eq!(redact("Opening http://cdn.example/alterdemo/Pa55word!/1234.ts"), "Opening http://cdn.example/***/***/1234.ts");
        assert_eq!(redact("[ffmpeg] http://x/m3uuser/m3upass/9 403 Forbidden"), "[ffmpeg] http://x/***/***/9 403 Forbidden");
        remember(["pa#ss/w0rd"]);
        assert_eq!(redact("[ffmpeg] cdn.example/pa%23ss%2Fw0rd/9 403"), "[ffmpeg] cdn.example/***/9 403");
        remember(["ab", "  "]);
        assert_eq!(redact("ab cd"), "ab cd");
    }
}
