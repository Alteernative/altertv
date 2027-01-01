use crate::guard::{self, Unreachable};
use std::io::{self, BufReader, Read};
use std::sync::Arc;
use std::time::Duration;
use ureq::http::Response;
use ureq::Body;

pub trait Meter: Send + Sync {
    fn started(&self, total: Option<u64>);
    fn before_read(&self);
    fn read(&self, n: usize);
}

#[derive(Debug)]
pub struct TooLarge;

impl std::fmt::Display for TooLarge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the answer is larger than allowed")
    }
}

impl std::error::Error for TooLarge {}

pub fn is_too_large(e: &io::Error) -> bool {
    e.get_ref().is_some_and(|x| x.is::<TooLarge>())
}

pub struct Metered<R> {
    inner: R,
    meter: Arc<dyn Meter>,
}

impl<R: Read> Metered<R> {
    pub fn new(inner: R, meter: Arc<dyn Meter>, total: Option<u64>) -> Self {
        meter.started(total);
        Metered { inner, meter }
    }
}

impl<R: Read> Read for Metered<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.meter.before_read();
        let n = self.inner.read(buf)?;
        self.meter.read(n);
        Ok(n)
    }
}

struct Capped<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Read for Capped<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n as u64 > self.left {
            return Err(io::Error::other(TooLarge));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

fn header<'a>(resp: &'a Response<Body>, name: &str) -> Option<&'a str> {
    resp.headers().get(name).and_then(|v| v.to_str().ok()).map(str::trim)
}

pub fn body(resp: Response<Body>, limit: u64, meter: Option<Arc<dyn Meter>>) -> Box<dyn Read + Send> {
    let gzip = header(&resp, "content-encoding").is_some_and(|v| v.eq_ignore_ascii_case("gzip"));
    let length = header(&resp, "content-length").and_then(|v| v.parse::<u64>().ok());
    let raw = resp.into_body().into_with_config().limit(u64::MAX).reader();
    let wire: Box<dyn Read + Send> = match meter {
        Some(m) => Box::new(Metered::new(raw, m, length)),
        None => Box::new(raw),
    };
    let plain: Box<dyn Read + Send> = if gzip { Box::new(flate2::read::MultiGzDecoder::new(BufReader::with_capacity(64 << 10, wire))) } else { wire };
    Box::new(Capped { inner: plain, left: limit })
}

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
            .header("Accept-Encoding", "gzip")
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

    fn gzip(data: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    fn answer(headers: &[(&str, &str)], data: Vec<u8>) -> Response<Body> {
        let mut b = Response::builder().status(200);
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        b.body(Body::builder().data(data)).unwrap()
    }

    #[derive(Default)]
    struct Count(std::sync::Mutex<(Option<u64>, u64, u32)>);

    impl Meter for Count {
        fn started(&self, total: Option<u64>) {
            self.0.lock().unwrap().0 = total;
        }
        fn before_read(&self) {
            self.0.lock().unwrap().2 += 1;
        }
        fn read(&self, n: usize) {
            self.0.lock().unwrap().1 += n as u64;
        }
    }

    #[test]
    fn a_gzip_answer_is_unpacked_and_the_packed_bytes_are_counted() {
        let text = "<tv>".to_string() + &"<programme/>".repeat(20_000) + "</tv>";
        let packed = gzip(text.as_bytes());
        let len = packed.len().to_string();
        let count = Arc::new(Count::default());
        let mut out = String::new();
        body(answer(&[("content-encoding", "gzip"), ("content-length", &len)], packed.clone()), 1 << 20, Some(count.clone())).read_to_string(&mut out).unwrap();
        assert_eq!(out, text);
        let (total, read, calls) = *count.0.lock().unwrap();
        assert_eq!(total, Some(packed.len() as u64));
        assert_eq!(read, packed.len() as u64);
        assert!(calls > 0);
    }

    #[test]
    fn a_plain_answer_passes_through_and_the_limit_applies_to_the_unpacked_size() {
        let mut out = Vec::new();
        body(answer(&[], b"hello".to_vec()), 5, None).read_to_end(&mut out).unwrap();
        assert_eq!(out, b"hello");
        let e = body(answer(&[], b"hello!".to_vec()), 5, None).read_to_end(&mut Vec::new()).unwrap_err();
        assert!(is_too_large(&e));
        let small = gzip(&vec![b'a'; 100_000]);
        let e = body(answer(&[("content-encoding", "gzip")], small), 50_000, None).read_to_end(&mut Vec::new()).unwrap_err();
        assert!(is_too_large(&e));
    }

    #[test]
    fn a_name_that_does_not_resolve_is_tried_again_but_a_private_address_is_not() {
        let t = Duration::from_secs(5);
        let o = Opts { user_agent: "t", trusted: &[], connect: t, response: t, body: t };
        assert!(!fetch("http://no-such-host.invalid/logo.png", &o).unwrap_err().lasting());
        assert!(fetch("http://192.168.1.5/logo.png", &o).unwrap_err().lasting());
    }
}
