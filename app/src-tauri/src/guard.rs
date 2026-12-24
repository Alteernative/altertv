use std::net::{IpAddr, ToSocketAddrs};
use url::{Host, Url};

pub fn player_command(args: &[String]) -> Result<Vec<&str>, String> {
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let number = |s: &str| s.parse::<f64>().is_ok_and(f64::is_finite);
    match a.as_slice() {
        ["cycle", "pause"] => Ok(a),
        ["seek", n] if number(n) => Ok(a),
        ["seek", n, "absolute" | "relative"] if number(n) => Ok(a),
        _ => Err("player command not allowed".into()),
    }
}

pub fn player_property(name: &str, value: &str) -> Result<(), String> {
    let ok = match name {
        "volume" => value.parse::<f64>().is_ok_and(|v| (0.0..=150.0).contains(&v)),
        "mute" => matches!(value, "yes" | "no"),
        "aid" | "sid" => value == "no" || value == "auto" || value.parse::<u32>().is_ok_and(|v| v > 0),
        _ => false,
    };
    if ok { Ok(()) } else { Err(format!("player property not allowed: {name}")) }
}

pub fn player_readable(name: &str) -> Result<(), String> {
    if matches!(name, "volume" | "mute") { Ok(()) } else { Err(format!("player property not readable: {name}")) }
}

pub fn app_page(u: &Url) -> bool {
    match u.scheme() {
        "tauri" => u.host_str() == Some("localhost"),
        "http" | "https" => match u.host_str() {
            Some("tauri.localhost") => true,
            Some("localhost") | Some("127.0.0.1") => cfg!(debug_assertions) && u.port() == Some(5173),
            _ => false,
        },
        _ => false,
    }
}

pub fn web_url(raw: &str) -> Result<Url, String> {
    if raw.chars().any(|c| c == '\\' || c.is_control() || c.is_whitespace()) {
        return Err("invalid address".into());
    }
    let u = Url::parse(raw).map_err(|_| "invalid address".to_string())?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none_or(str::is_empty) {
        return Err("only http and https addresses are allowed".into());
    }
    Ok(u)
}

pub fn stream_url(raw: &str) -> Result<(), String> {
    web_url(raw).map(|_| ()).map_err(|e| format!("this channel's address can't be played ({e})"))
}

pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || v.is_multicast()
                || v.is_documentation()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 198 && (18..20).contains(&o[1]))
                || o[0] >= 240)
        }
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() {
                return is_public(IpAddr::V4(m));
            }
            let s = v.segments();
            !(v.is_loopback() || v.is_unspecified() || v.is_multicast() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80)
        }
    }
}

pub fn host_key(u: &Url) -> Option<String> {
    u.host_str().map(|h| h.trim_matches(['[', ']']).to_ascii_lowercase())
}

#[derive(Debug, PartialEq)]
pub enum Unreachable {
    Refused(String),
    Unresolved(String),
}

pub fn reachable(u: &Url, trusted: &[String]) -> Result<(), Unreachable> {
    let host = host_key(u).ok_or_else(|| Unreachable::Refused("invalid address".into()))?;
    if trusted.iter().any(|t| t.eq_ignore_ascii_case(&host)) {
        return Ok(());
    }
    let ips: Vec<IpAddr> = match u.host() {
        Some(Host::Ipv4(v)) => vec![IpAddr::V4(v)],
        Some(Host::Ipv6(v)) => vec![IpAddr::V6(v)],
        Some(Host::Domain(d)) => (d, u.port_or_known_default().unwrap_or(80))
            .to_socket_addrs()
            .map_err(|e| Unreachable::Unresolved(format!("can't resolve {d}: {e}")))?
            .map(|a| a.ip())
            .collect(),
        None => vec![],
    };
    if ips.is_empty() {
        return Err(Unreachable::Unresolved(format!("can't resolve {host}: no address")));
    }
    if !ips.into_iter().all(is_public) {
        return Err(Unreachable::Refused(format!("{host} is on a private network and isn't one of your playlist's servers")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn player_commands_are_allowlisted() {
        assert!(player_command(&args(&["cycle", "pause"])).is_ok());
        assert!(player_command(&args(&["seek", "-10"])).is_ok());
        assert!(player_command(&args(&["seek", "1234", "absolute"])).is_ok());
        for bad in [&["run", "cmd.exe", "/c", "calc"][..], &["subprocess", "x"], &["loadfile", "file:///c:/x"], &["loadlist", "x"], &["seek", "nan"], &["seek", "1", "exact"], &["screenshot-to-file", "c:/x.png"], &["load-script", "x.lua"]] {
            assert!(player_command(&args(bad)).is_err(), "{bad:?}");
        }
        assert!(player_property("volume", "80").is_ok());
        assert!(player_property("aid", "2").is_ok());
        assert!(player_property("sid", "no").is_ok());
        for (k, v) in [("volume", "999"), ("stream-record", "c:/x.ts"), ("log-file", "x"), ("script-opts", "a=b"), ("aid", "-1"), ("mute", "maybe")] {
            assert!(player_property(k, v).is_err(), "{k}={v}");
        }
        assert!(player_readable("mute").is_ok());
        assert!(player_readable("path").is_err());
        assert!(player_readable("stream-open-filename").is_err());
    }

    #[test]
    fn the_window_only_shows_app_pages() {
        for ok in ["tauri://localhost/", "http://tauri.localhost/index.html", "https://tauri.localhost/"] {
            assert!(app_page(&Url::parse(ok).unwrap()), "{ok}");
        }
        for bad in ["https://evil.example/", "http://img.localhost/x", "file:///C:/x.html", "javascript:alert(1)", "data:text/html,x", "http://localhost:8080/"] {
            assert!(!app_page(&Url::parse(bad).unwrap()), "{bad}");
        }
    }

    #[test]
    fn only_web_addresses_play() {
        for ok in ["http://h.example/live/u/p/1.ts", "https://h.example:8080/x.m3u8?token=a", "http://192.168.1.5:9981/stream/channel/1"] {
            assert!(stream_url(ok).is_ok(), "{ok}");
        }
        for bad in ["file:///C:/Windows/win.ini", "C:\\x.ts", "\\\\attacker\\share\\x.ts", "edl://x", "av://lavfi:sine", "memory://abc", "smb://h/x", "http://h/a b", "ytdl://x", "http://h\\x"] {
            assert!(stream_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn private_addresses_need_trust() {
        for p in ["127.0.0.1", "10.0.0.1", "192.168.1.1", "172.16.0.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fe80::1", "fd00::1", "::ffff:127.0.0.1"] {
            assert!(!is_public(p.parse().unwrap()), "{p}");
        }
        for p in ["8.8.8.8", "1.1.1.1", "2606:4700::1111"] {
            assert!(is_public(p.parse().unwrap()), "{p}");
        }
        let lan = Url::parse("http://192.168.1.5/logo.png").unwrap();
        assert!(reachable(&lan, &[]).is_err());
        assert!(reachable(&lan, &["192.168.1.5".into()]).is_ok());
        assert!(reachable(&Url::parse("http://127.0.0.1:8765/x").unwrap(), &[]).is_err());
        assert!(reachable(&Url::parse("http://8.8.8.8/x.png").unwrap(), &[]).is_ok());
    }
}
