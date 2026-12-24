use crate::guard::{self, Unreachable};
use std::time::Duration;
use ureq::http::Response;
use ureq::Body;

pub struct Opts<'a> {
    pub user_agent: &'a str,
    pub trusted: &'a [String],
    pub connect: Duration,
    pub response: Duration,
    pub body: Duration,
}

#[derive(Debug)]
pub enum GetError {
    Refused(String),
    Transport(String),
    Status(u16),
}

impl GetError {
    pub fn lasting(&self) -> bool {
        match self {
            GetError::Refused(_) => true,
            GetError::Transport(_) => false,
            GetError::Status(s) => (400..500).contains(s) && *s != 408 && *s != 429,
        }
    }
}

impl std::fmt::Display for GetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GetError::Refused(e) | GetError::Transport(e) => f.write_str(e),
            GetError::Status(s) => write!(f, "HTTP {s}"),
        }
    }
}

pub fn fetch(raw: &str, o: &Opts) -> Result<Response<Body>, GetError> {
    let mut url = guard::web_url(raw).map_err(GetError::Refused)?;
    for _ in 0..6 {
        guard::reachable(&url, o.trusted).map_err(|e| match e {
            Unreachable::Refused(e) => GetError::Refused(e),
            Unreachable::Unresolved(e) => GetError::Transport(e),
        })?;
        let resp = ureq::get(url.as_str())
            .header("User-Agent", o.user_agent)
            .config()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(o.connect))
            .timeout_recv_response(Some(o.response))
            .timeout_recv_body(Some(o.body))
            .build()
            .call()
            .map_err(|e| GetError::Transport(e.to_string()))?;
        let status = resp.status();
        if status.is_redirection() {
            let location = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| GetError::Refused("redirect without a location".into()))?;
            let next = url.join(location).map_err(|_| GetError::Refused("invalid redirect".into()))?;
            url = guard::web_url(next.as_str()).map_err(GetError::Refused)?;
            continue;
        }
        if !status.is_success() {
            return Err(GetError::Status(status.as_u16()));
        }
        return Ok(resp);
    }
    Err(GetError::Refused("too many redirects".into()))
}

pub fn trusted_hosts(urls: &[&str]) -> Vec<String> {
    urls.iter().filter_map(|u| guard::web_url(u).ok()).filter_map(|u| guard::host_key(&u)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lasting_failures_are_remembered() {
        assert!(GetError::Status(404).lasting());
        assert!(GetError::Refused("blocked".into()).lasting());
        assert!(!GetError::Status(503).lasting());
        assert!(!GetError::Status(429).lasting());
        assert!(!GetError::Status(408).lasting());
        assert!(!GetError::Transport("timed out".into()).lasting());
    }

    #[test]
    fn a_name_that_does_not_resolve_is_tried_again_but_a_private_address_is_not() {
        let t = Duration::from_secs(5);
        let o = Opts { user_agent: "t", trusted: &[], connect: t, response: t, body: t };
        assert!(!fetch("http://no-such-host.invalid/logo.png", &o).unwrap_err().lasting());
        assert!(fetch("http://192.168.1.5/logo.png", &o).unwrap_err().lasting());
    }
}
