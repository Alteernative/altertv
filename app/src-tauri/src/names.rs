use unicode_normalization::UnicodeNormalization;

const DECOR: &[char] = &['★', '✪', '◉', '❖', '|', '●', '•'];
const QUALITY: &[&str] = &["4K", "UHD", "FHD", "HEVC", "HD", "SD"];
const NOISE: &[&str] = &["fhd", "uhd", "hd", "sd", "4k", "hevc", "h265", "vip", "raw", "backup"];

#[derive(Debug, Clone, PartialEq)]
pub struct CleanName {
    pub cc: String,
    pub display: String,
    pub quality: String,
}

fn split_prefix(name: &str) -> (String, &str) {
    let t = name.trim_start();
    let letters: String = t.chars().take_while(|c| c.is_ascii_uppercase()).collect();
    if (2..=4).contains(&letters.len()) {
        let rest = t[letters.len()..].trim_start();
        if let Some(c) = rest.chars().next() {
            if DECOR.contains(&c) {
                return (letters, rest[c.len_utf8()..].trim_start());
            }
        }
    }
    (String::new(), t)
}

fn words(s: &str) -> Vec<&str> {
    s.split(|c: char| c.is_whitespace()).filter(|w| !w.is_empty()).collect()
}

pub fn clean_channel(name: &str) -> CleanName {
    let (cc, rest) = split_prefix(name);
    let rest: String = rest.chars().filter(|c| !DECOR.contains(c)).collect();
    let mut quality = String::new();
    let mut kept = Vec::new();
    for w in words(&rest) {
        let bare = w.trim_matches(|c: char| c == '[' || c == ']' || c == '(' || c == ')');
        if let Some(q) = QUALITY.iter().find(|q| q.eq_ignore_ascii_case(bare)) {
            if quality.is_empty() {
                quality = (*q).to_string();
            }
            continue;
        }
        kept.push(w);
    }
    let mut display = kept.join(" ");
    while display.ends_with([' ', ':', '|', '-']) {
        display.pop();
    }
    if display.is_empty() {
        display = rest.trim().to_string();
    }
    if quality == "UHD" {
        quality = "4K".into();
    }
    CleanName { cc, display, quality }
}

pub fn clean_group(name: &str) -> (String, String) {
    let (cc, rest) = split_prefix(name);
    let rest = rest.trim();
    (cc, if rest.is_empty() { name.trim().to_string() } else { rest.to_string() })
}

pub fn fold(s: &str) -> String {
    s.nfkd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .flat_map(|c| c.to_lowercase())
        .collect()
}

pub fn search_norm(s: &str) -> String {
    let f = fold(s);
    let spaced: String = f
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '+' || c == '_' { c } else { ' ' })
        .collect();
    spaced
        .split_whitespace()
        .filter(|w| !NOISE.contains(w))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn initials(display: &str) -> String {
    let s: String = display
        .split_whitespace()
        .filter_map(|w| w.chars().find(|c| c.is_ascii_alphanumeric() || *c == '+'))
        .take(2)
        .collect::<String>()
        .to_uppercase();
    if s.is_empty() { "TV".into() } else { s }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct VodName {
    pub cc: String,
    pub title: String,
    pub year: Option<i64>,
    pub quality: String,
}

fn take_quality(s: &str) -> (String, String) {
    let mut quality = String::new();
    let mut kept = Vec::new();
    for w in words(s) {
        let bare = w.trim_matches(|c: char| c == '[' || c == ']' || c == '(' || c == ')');
        if let Some(q) = QUALITY.iter().find(|q| q.eq_ignore_ascii_case(bare)) {
            if quality.is_empty() {
                quality = if *q == "UHD" { "4K".into() } else { (*q).to_string() };
            }
            continue;
        }
        kept.push(w);
    }
    (kept.join(" "), quality)
}

fn trailing_year(s: &str) -> (String, Option<i64>) {
    let t = s.trim_end();
    for sep in [" - ", " (", " "] {
        if let Some(i) = t.rfind(sep) {
            let tail = t[i + sep.len()..].trim_end_matches(')').trim();
            if tail.len() == 4 && tail.chars().all(|c| c.is_ascii_digit()) {
                let y: i64 = tail.parse().unwrap_or(0);
                if (1900..=2100).contains(&y) {
                    return (t[..i].trim_end().to_string(), Some(y));
                }
            }
        }
    }
    (t.to_string(), None)
}

pub fn clean_vod(name: &str) -> VodName {
    let (cc, rest) = split_prefix(name);
    let rest: String = rest.chars().filter(|c| !DECOR.contains(c)).collect();
    let (rest, quality) = take_quality(&rest);
    let (title, year) = trailing_year(&rest);
    let title = title.trim_end_matches([' ', '-', ':']).to_string();
    VodName { cc, title: if title.is_empty() { name.trim().to_string() } else { title }, year, quality }
}

pub fn episode_title(raw: &str) -> (Option<(i64, i64)>, String) {
    let v = clean_vod(raw);
    let t = v.title;
    let bytes = t.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'S' && i + 6 <= bytes.len() {
            let rest = &t[i..];
            let digits = |s: &str| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>();
            let s = digits(&rest[1..]);
            if s.is_empty() || !rest[1 + s.len()..].starts_with('E') {
                continue;
            }
            let e = digits(&rest[2 + s.len()..]);
            if e.is_empty() {
                continue;
            }
            let after = rest[2 + s.len() + e.len()..].trim_start_matches([' ', '-', ':', '.']).trim().to_string();
            return (Some((s.parse().unwrap_or(0), e.parse().unwrap_or(0))), after);
        }
    }
    (None, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_provider_names() {
        let c = clean_channel("FR ★ M6 FHD");
        assert_eq!((c.cc.as_str(), c.display.as_str(), c.quality.as_str()), ("FR", "M6", "FHD"));
        let c = clean_channel("VIP ★ UCL 01: ");
        assert_eq!((c.cc.as_str(), c.display.as_str()), ("VIP", "UCL 01"));
        let c = clean_channel("FR ◉ CANAL+ SPORT [UHD]");
        assert_eq!((c.display.as_str(), c.quality.as_str()), ("CANAL+ SPORT", "4K"));
        assert_eq!(clean_group("FR ❖ CINÉMA"), ("FR".into(), "CINÉMA".into()));
    }

    #[test]
    fn cleans_vod_names() {
        let v = clean_vod("FR ★ En eaux troubles - 2018 [4K]");
        assert_eq!((v.cc.as_str(), v.title.as_str(), v.year, v.quality.as_str()), ("FR", "En eaux troubles", Some(2018), "4K"));
        let v = clean_vod("FR ★ Sweet Tooth [4K]");
        assert_eq!((v.title.as_str(), v.year), ("Sweet Tooth", None));
        let v = clean_vod("Blade Runner 2049 (2017)");
        assert_eq!((v.title.as_str(), v.year), ("Blade Runner 2049", Some(2017)));
        assert_eq!(
            episode_title("FR ★ Sweet Tooth - S01E01 - Out of the Deep Woods [4K]"),
            (Some((1, 1)), "Out of the Deep Woods".to_string())
        );
        assert_eq!(episode_title("Episode 3"), (None, "Episode 3".to_string()));
    }

    #[test]
    fn normalises_for_search() {
        assert_eq!(search_norm("FR ★ Ciné+ Frisson FHD"), "fr cine+ frisson");
        assert_eq!(search_norm("Météo à la Une"), "meteo a la une");
        assert_eq!(initials("CANAL+ SPORT"), "CS");
    }
}
