use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use tauri::http::{header, Response, StatusCode, Uri};
use tauri::{AppHandle, Manager};

pub const SCHEME: &str = "img";
const MAX_BYTES: u64 = 8 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_PARALLEL: usize = 6;
const KEEP_FOR: Duration = Duration::from_secs(30 * 24 * 3600);
const MAX_CACHE_BYTES: u64 = 1 << 30;
const MAX_FAILED: usize = 5000;
const FAILED_FOR: Duration = Duration::from_secs(6 * 3600);
const RASTER: [&str; 9] = ["image/png", "image/jpeg", "image/jpg", "image/webp", "image/gif", "image/avif", "image/bmp", "image/x-icon", "image/vnd.microsoft.icon"];

static FAILED: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

enum Failure {
    Lasting,
    Passing,
}
static SLOTS: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());

pub fn serve(app: &AppHandle, uri: &Uri, user_agent: &str) -> Response<Vec<u8>> {
    let Some(url) = percent_decode(uri.path().trim_start_matches('/')) else {
        return status(StatusCode::BAD_REQUEST);
    };
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return status(StatusCode::BAD_REQUEST);
    }
    let failed = FAILED.get_or_init(Default::default);
    if failed.lock().map(|f| f.get(&url).is_some_and(|t| t.elapsed() < FAILED_FOR)).unwrap_or(false) {
        return status(StatusCode::NOT_FOUND);
    }
    let file = cache_dir(app).map(|d| d.join(cache_name(&url)));
    if let Some(f) = &file {
        if let Some(r) = from_cache(f) {
            return r;
        }
    }
    match fetch(&url, user_agent, &source_hosts(app)) {
        Ok((mime, bytes)) => {
            if let Some(f) = &file {
                store(f, &mime, &bytes);
            }
            image(&mime, bytes)
        }
        Err(Failure::Lasting) => {
            if let Ok(mut f) = failed.lock() {
                f.retain(|_, t| t.elapsed() < FAILED_FOR);
                if f.len() >= MAX_FAILED {
                    f.clear();
                }
                f.insert(url, Instant::now());
            }
            status(StatusCode::NOT_FOUND)
        }
        Err(Failure::Passing) => status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

pub fn prune(app: &AppHandle) {
    let Some(dir) = cache_dir(app) else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    let now = SystemTime::now();
    let mut kept = Vec::new();
    for e in entries.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let modified = m.modified().unwrap_or(now);
        if now.duration_since(modified).is_ok_and(|age| age > KEEP_FOR) {
            let _ = std::fs::remove_file(e.path());
        } else {
            kept.push((modified, m.len(), e.path()));
        }
    }
    let mut total: u64 = kept.iter().map(|k| k.1).sum();
    kept.sort_by_key(|k| k.0);
    for (_, len, path) in kept {
        if total <= MAX_CACHE_BYTES {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
}

fn source_hosts(app: &AppHandle) -> Vec<String> {
    let Some(s) = app.try_state::<crate::AppState>() else { return Vec::new() };
    let urls = s.db.with(source_urls).unwrap_or_default();
    crate::net::trusted_hosts(&urls.iter().map(String::as_str).collect::<Vec<_>>())
}

fn source_urls(c: &rusqlite::Connection) -> rusqlite::Result<Vec<String>> {
    let mut st = c.prepare("SELECT url FROM sources WHERE url <> ''")?;
    let rows = st.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

fn fetch(url: &str, user_agent: &str, trusted: &[String]) -> Result<(String, Vec<u8>), Failure> {
    let _slot = Slot::take();
    let opts = crate::net::Opts { user_agent, trusted, connect: TIMEOUT, response: TIMEOUT, body: TIMEOUT };
    let resp = crate::net::fetch(url, &opts).map_err(|e| if e.lasting() { Failure::Lasting } else { Failure::Passing })?;
    let mime = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
        .unwrap_or_default();
    if !RASTER.contains(&mime.as_str()) {
        return Err(Failure::Lasting);
    }
    let mut bytes = Vec::new();
    crate::net::body(resp, MAX_BYTES, None)
        .read_to_end(&mut bytes)
        .map_err(|e| if crate::net::is_too_large(&e) { Failure::Lasting } else { Failure::Passing })?;
    Ok((mime, bytes))
}

fn store(file: &Path, mime: &str, bytes: &[u8]) {
    let mut data = Vec::with_capacity(mime.len() + 1 + bytes.len());
    data.extend_from_slice(mime.as_bytes());
    data.push(b'\n');
    data.extend_from_slice(bytes);
    let tmp = file.with_extension("tmp");
    if std::fs::write(&tmp, &data).is_ok() {
        let _ = std::fs::rename(&tmp, file);
    }
}

fn from_cache(file: &Path) -> Option<Response<Vec<u8>>> {
    let data = std::fs::read(file).ok()?;
    let nl = data.iter().position(|&b| b == b'\n')?;
    let mime = std::str::from_utf8(&data[..nl]).ok()?.to_string();
    if !RASTER.contains(&mime.as_str()) {
        return None;
    }
    if let Ok(f) = std::fs::File::options().append(true).open(file) {
        let _ = f.set_modified(SystemTime::now());
    }
    Some(image(&mime, data[nl + 1..].to_vec()))
}

fn cache_dir(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_cache_dir().ok()?.join("images");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn cache_name(url: &str) -> String {
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    format!("{:016x}-{}", h.finish(), url.len())
}

fn image(mime: &str, bytes: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, "max-age=86400")
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", "default-src 'none'; sandbox")
        .body(bytes)
        .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR))
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    let mut r = Response::new(Vec::new());
    *r.status_mut() = code;
    r
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

struct Slot;

impl Slot {
    fn take() -> Slot {
        let (m, cv) = &SLOTS;
        let mut n = m.lock().unwrap_or_else(|e| e.into_inner());
        while *n >= MAX_PARALLEL {
            n = cv.wait(n).unwrap_or_else(|e| e.into_inner());
        }
        *n += 1;
        Slot
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let (m, cv) = &SLOTS;
        let mut n = m.lock().unwrap_or_else(|e| e.into_inner());
        *n -= 1;
        cv.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_encoded_urls() {
        assert_eq!(percent_decode("http%3A%2F%2Fh%3A80%2Flogo%20a.png").as_deref(), Some("http://h:80/logo a.png"));
        assert_eq!(percent_decode("bad%2"), None);
        assert_eq!(percent_decode("bad%zz"), None);
    }

    #[test]
    fn only_playlist_addresses_are_trusted() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE sources(url TEXT, epg_url TEXT); INSERT INTO sources VALUES('http://192.168.1.5:8080/get.php', 'http://10.0.0.9/epg.xml');").unwrap();
        let urls = source_urls(&c).unwrap();
        assert_eq!(urls, vec!["http://192.168.1.5:8080/get.php".to_string()]);
        let hosts = crate::net::trusted_hosts(&urls.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(hosts.iter().all(|h| !h.contains("10.0.0.9")));
    }

    #[test]
    fn cache_names_differ() {
        assert_ne!(cache_name("http://a/1.png"), cache_name("http://a/2.png"));
        assert_eq!(cache_name("http://a/1.png"), cache_name("http://a/1.png"));
    }
}
