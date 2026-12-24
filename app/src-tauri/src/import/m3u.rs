use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub url: String,
    pub attrs: HashMap<String, String>,
}

impl Entry {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(|s| s.as_str()).filter(|s| !s.is_empty())
    }

    pub fn is_vod(&self) -> bool {
        self.url.contains("/movie/") || self.url.contains("/series/")
    }
}

pub fn parse_attrs(s: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let ks = i;
        while i < b.len() && b[i] != b'=' && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        let key = &s[ks..i];
        if i >= b.len() || b[i] != b'=' {
            continue;
        }
        i += 1;
        let val = if i < b.len() && b[i] == b'"' {
            i += 1;
            let vs = i;
            while i < b.len() && b[i] != b'"' {
                i += 1;
            }
            let v = &s[vs..i.min(b.len())];
            i += 1;
            v
        } else {
            let vs = i;
            while i < b.len() && !b[i].is_ascii_whitespace() {
                i += 1;
            }
            &s[vs..i]
        };
        if !key.is_empty() {
            out.insert(key.to_ascii_lowercase(), val.to_string());
        }
    }
    out
}

fn split_extinf(rest: &str) -> (&str, &str) {
    let mut in_q = false;
    for (i, c) in rest.char_indices() {
        match c {
            '"' => in_q = !in_q,
            ',' if !in_q => return (&rest[..i], &rest[i + 1..]),
            _ => {}
        }
    }
    (rest, "")
}

pub struct Header {
    pub epg_url: Option<String>,
    pub unsupported: u64,
    pub is_m3u: bool,
}

fn playlist_attrs(s: &str) -> HashMap<String, String> {
    let mut attrs = parse_attrs(s);
    if let Some(mode) = attrs.remove("catchup-type") {
        attrs.entry("catchup".into()).or_insert(mode);
    }
    attrs
}

fn stream_address(line: &str) -> Option<String> {
    let u = line.split_once('|').map_or(line, |x| x.0).trim();
    let u = if u.contains(' ') { u.replace(' ', "%20") } else { u.to_string() };
    crate::guard::web_url(&u).ok().map(|_| u)
}

pub fn parse<R: Read>(src: R, mut on_entry: impl FnMut(Entry) -> Result<(), String>) -> Result<(Header, u64), String> {
    let mut rd = BufReader::with_capacity(1 << 20, src);
    let mut line = String::new();
    let mut header = Header { epg_url: None, unsupported: 0, is_m3u: false };
    let mut pending: Option<Entry> = None;
    let mut extgrp: Option<String> = None;
    let mut catchup: Vec<(String, String)> = vec![];
    let mut count = 0u64;
    loop {
        line.clear();
        let n = rd.read_line(&mut line).map_err(|e| format!("m3u: {e}"))?;
        if n == 0 {
            break;
        }
        let l = line.trim_start_matches('\u{feff}').trim();
        if l.is_empty() {
            continue;
        }
        if let Some(rest) = l.strip_prefix("#EXTM3U") {
            header.is_m3u = true;
            let a = playlist_attrs(rest);
            header.epg_url = a.get("x-tvg-url").or_else(|| a.get("url-tvg")).cloned().filter(|s| !s.is_empty());
            catchup = a.into_iter().filter(|(k, _)| k.starts_with("catchup")).collect();
        } else if let Some(rest) = l.strip_prefix("#EXTINF:") {
            header.is_m3u = true;
            let (meta, name) = split_extinf(rest);
            let attrs = playlist_attrs(meta.split_once(' ').map(|x| x.1).unwrap_or(""));
            pending = Some(Entry { name: name.trim().to_string(), url: String::new(), attrs });
            extgrp = None;
        } else if let Some(g) = l.strip_prefix("#EXTGRP:") {
            extgrp = Some(g.trim().to_string());
        } else if l.starts_with('#') {
            continue;
        } else if let Some(mut e) = pending.take() {
            let Some(url) = stream_address(l) else {
                header.unsupported += 1;
                continue;
            };
            e.url = url;
            if let Some(g) = extgrp.take() {
                e.attrs.entry("group-title".into()).or_insert(g);
            }
            for (k, v) in &catchup {
                e.attrs.entry(k.clone()).or_insert_with(|| v.clone());
            }
            count += 1;
            on_entry(e)?;
        }
    }
    Ok((header, count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entries_and_header() {
        let src = "#EXTM3U x-tvg-url=\"http://e/epg.xml\"\n#EXTINF:-1 tvg-id=\"M6.fr\" tvg-name=\"FR ★ M6, FHD\" tvg-logo=\"http://l/m6.png\" group-title=\"FR ❖ GENERALE\",FR ★ M6 FHD\nhttp://h/u/p/2632\n#EXTINF:-1,No attrs\n#EXTGRP:Misc\nhttp://h/x\n#EXTINF:-1 group-title=\"Films\",Film\nhttp://h/movie/u/p/1.mkv\n";
        let mut v = vec![];
        let (h, n) = parse(src.as_bytes(), |e| {
            v.push(e);
            Ok(())
        })
        .unwrap();
        assert_eq!(n, 3);
        assert_eq!(h.epg_url.as_deref(), Some("http://e/epg.xml"));
        assert_eq!(v[0].attr("tvg-id"), Some("M6.fr"));
        assert_eq!(v[0].attr("tvg-name"), Some("FR ★ M6, FHD"));
        assert_eq!(v[0].name, "FR ★ M6 FHD");
        assert_eq!(v[1].attr("group-title"), Some("Misc"));
        assert!(v[2].is_vod());
    }

    #[test]
    fn catch_up_set_for_the_whole_playlist_applies_to_channels_without_their_own() {
        let src = "#EXTM3U catchup-type=\"shift\" catchup-days=\"7\"\n#EXTINF:-1,One\nhttp://h/1\n#EXTINF:-1 catchup-type=\"fs\" catchup-days=\"2\",Two\nhttp://h/2\n";
        let mut v = vec![];
        parse(src.as_bytes(), |e| {
            v.push((e.attr("catchup").map(String::from), e.attr("catchup-days").map(String::from)));
            Ok(())
        })
        .unwrap();
        let some = |s: &str| Some(s.to_string());
        assert_eq!(v, [(some("shift"), some("7")), (some("fs"), some("2"))]);
    }

    #[test]
    fn skips_entries_that_are_not_web_addresses() {
        let src = "#EXTM3U\n#EXTINF:-1,Local\nfile:///C:/Windows/win.ini\n#EXTINF:-1,Share\n\\\\attacker\\share\\x.ts\n#EXTINF:-1,Filter\nav://lavfi:sine\n#EXTINF:-1,Good\nhttp://h/live/1.ts\n";
        let mut v = vec![];
        let (h, n) = parse(src.as_bytes(), |e| {
            v.push(e);
            Ok(())
        })
        .unwrap();
        assert_eq!(n, 1);
        assert_eq!(h.unsupported, 3);
        assert_eq!(v[0].name, "Good");
    }

    #[test]
    fn keeps_addresses_with_spaces_or_options() {
        let src = "#EXTM3U
#EXTINF:-1,Spaced
http://h/series/u/p/Show Name S01.mkv
#EXTINF:-1,Opts
http://h/live/2.ts|User-Agent=Foo
#EXTINF:-1,Rtmp
rtmp://h/live/3
";
        let mut v = vec![];
        let (h, n) = parse(src.as_bytes(), |e| {
            v.push(e);
            Ok(())
        })
        .unwrap();
        assert_eq!(n, 2);
        assert_eq!(h.unsupported, 1);
        assert_eq!(v[0].url, "http://h/series/u/p/Show%20Name%20S01.mkv");
        assert_eq!(v[1].url, "http://h/live/2.ts");
    }
}
