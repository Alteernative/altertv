use crate::guard;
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

pub fn get(raw: &str, o: &Opts) -> Result<Response<Body>, String> {
    let mut url = guard::web_url(raw)?;
    for _ in 0..6 {
        guard::reachable(&url, o.trusted)?;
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
            .map_err(|e| e.to_string())?;
        let status = resp.status();
        if status.is_redirection() {
            let location = resp.headers().get("location").and_then(|v| v.to_str().ok()).ok_or("redirect without a location")?;
            let next = url.join(location).map_err(|_| "invalid redirect".to_string())?;
            url = guard::web_url(next.as_str())?;
            continue;
        }
        if !status.is_success() {
            return Err(format!("HTTP {}", status.as_u16()));
        }
        return Ok(resp);
    }
    Err("too many redirects".into())
}

pub fn trusted_hosts(urls: &[&str]) -> Vec<String> {
    urls.iter().filter_map(|u| guard::web_url(u).ok()).filter_map(|u| guard::host_key(&u)).collect()
}
