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
    fn normalises_for_search() {
        assert_eq!(search_norm("FR ★ Ciné+ Frisson FHD"), "fr cine+ frisson");
        assert_eq!(search_norm("Météo à la Une"), "meteo a la une");
        assert_eq!(initials("CANAL+ SPORT"), "CS");
    }
}
