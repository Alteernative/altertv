use crate::net::{Meter, Metered};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    Account,
    LiveCategories,
    LiveStreams,
    Xmltv,
    Playlist,
    VodCategories,
    SeriesCategories,
    VodStreams(i64),
    SeriesList(i64),
    VodStreamsAll,
    SeriesListAll,
    VodInfo(i64),
    SeriesInfo(i64),
}

pub const OFFLINE: &str = "offline:";
const ON_DEMAND_GAP: Duration = Duration::from_secs(1);

pub struct SourceAddr {
    pub url: String,
    pub username: String,
    pub password: String,
    pub epg_url: Option<String>,
}

#[derive(Debug)]
pub enum FetchError {
    Status(u16, String),
    Other(String),
}

impl From<String> for FetchError {
    fn from(e: String) -> Self {
        FetchError::Other(e)
    }
}

impl From<FetchError> for String {
    fn from(e: FetchError) -> Self {
        match e {
            FetchError::Status(_, e) | FetchError::Other(e) => e,
        }
    }
}

pub trait Fetch: Send + Sync {
    fn open(&self, src: &SourceAddr, what: Resource) -> Result<Box<dyn Read + Send>, FetchError>;

    fn open_metered(&self, src: &SourceAddr, what: Resource, _meter: Arc<dyn Meter>) -> Result<Box<dyn Read + Send>, FetchError> {
        self.open(src, what)
    }
}

pub struct FileFetch {
    pub dir: PathBuf,
}

impl FileFetch {
    fn file(&self, what: Resource) -> Result<(std::fs::File, u64), FetchError> {
        let name = match what {
            Resource::Account => "auth.json".to_string(),
            Resource::LiveCategories => "get_live_categories.json".into(),
            Resource::LiveStreams => "get_live_streams.json".into(),
            Resource::Xmltv => "xmltv.xml".into(),
            Resource::Playlist => "playlist.m3u".into(),
            Resource::VodCategories => "get_vod_categories.json".into(),
            Resource::SeriesCategories => "get_series_categories.json".into(),
            Resource::VodStreams(c) => format!("vod_streams_{c}.json"),
            Resource::SeriesList(c) => format!("series_{c}.json"),
            Resource::VodStreamsAll => "vod_streams_all.json".into(),
            Resource::SeriesListAll => "series_all.json".into(),
            Resource::VodInfo(i) => format!("vod_info_{i}.json"),
            Resource::SeriesInfo(i) => format!("series_info_{i}.json"),
        };
        let mut p = self.dir.join(&name);
        if !p.exists() {
            let legacy = match what {
                Resource::VodStreams(8175) => Some("vod_streams_cat.json"),
                Resource::SeriesList(8709) => Some("series_cat.json"),
                Resource::VodInfo(1386014) => Some("vod_info.json"),
                Resource::SeriesInfo(33150) => Some("series_info.json"),
                _ => None,
            };
            match legacy {
                Some(l) => p = self.dir.join(l),
                None if matches!(what, Resource::VodStreams(_) | Resource::SeriesList(_) | Resource::VodInfo(_) | Resource::SeriesInfo(_)) => {
                    return Err(format!("{OFFLINE}{name} is not in the offline data").into());
                }
                None => {}
            }
        }
        let f = std::fs::File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        Ok((f, len))
    }
}

impl Fetch for FileFetch {
    fn open(&self, _src: &SourceAddr, what: Resource) -> Result<Box<dyn Read + Send>, FetchError> {
        let (f, _) = self.file(what)?;
        Ok(Box::new(std::io::BufReader::with_capacity(1 << 20, f)))
    }

    fn open_metered(&self, _src: &SourceAddr, what: Resource, meter: Arc<dyn Meter>) -> Result<Box<dyn Read + Send>, FetchError> {
        let (f, len) = self.file(what)?;
        Ok(Box::new(std::io::BufReader::with_capacity(1 << 20, Metered::new(f, meter, Some(len)))))
    }
}

fn max_bytes(what: Resource) -> u64 {
    match what {
        Resource::Xmltv => 1 << 30,
        Resource::Playlist => 512 << 20,
        _ => 256 << 20,
    }
}

pub struct HttpFetch {
    pub user_agent: String,
    pub min_gap: Duration,
    last: Mutex<Option<Instant>>,
}

impl HttpFetch {
    pub fn new(user_agent: &str) -> Self {
        HttpFetch { user_agent: user_agent.into(), min_gap: Duration::from_secs(4), last: Mutex::new(None) }
    }

    fn gap_for(&self, what: Resource) -> Duration {
        match what {
            Resource::VodStreams(_) | Resource::SeriesList(_) | Resource::VodInfo(_) | Resource::SeriesInfo(_) => ON_DEMAND_GAP,
            _ => self.min_gap,
        }
    }

    fn pace(&self, gap: Duration) {
        if let Ok(mut g) = self.last.lock() {
            if let Some(t) = *g {
                let since = t.elapsed();
                if since < gap {
                    std::thread::sleep(gap - since);
                }
            }
            *g = Some(Instant::now());
        }
    }

    pub fn url_for(src: &SourceAddr, what: Resource) -> String {
        let base = src.url.trim_end_matches('/');
        let api = |action: &str| {
            let mut u = format!("{base}/player_api.php?username={}&password={}", crate::urls::component(&src.username), crate::urls::component(&src.password));
            if !action.is_empty() {
                u.push_str("&action=");
                u.push_str(action);
            }
            u
        };
        match what {
            Resource::Account => api(""),
            Resource::LiveCategories => api("get_live_categories"),
            Resource::LiveStreams => api("get_live_streams"),
            Resource::Xmltv => src
                .epg_url
                .clone()
                .unwrap_or_else(|| format!("{base}/xmltv.php?username={}&password={}", crate::urls::component(&src.username), crate::urls::component(&src.password))),
            Resource::Playlist => src.url.clone(),
            Resource::VodCategories => api("get_vod_categories"),
            Resource::SeriesCategories => api("get_series_categories"),
            Resource::VodStreams(c) => api(&format!("get_vod_streams&category_id={c}")),
            Resource::SeriesList(c) => api(&format!("get_series&category_id={c}")),
            Resource::VodStreamsAll => api("get_vod_streams"),
            Resource::SeriesListAll => api("get_series"),
            Resource::VodInfo(i) => api(&format!("get_vod_info&vod_id={i}")),
            Resource::SeriesInfo(i) => api(&format!("get_series_info&series_id={i}")),
        }
    }
}

impl HttpFetch {
    fn get(&self, src: &SourceAddr, what: Resource, meter: Option<Arc<dyn Meter>>) -> Result<Box<dyn Read + Send>, FetchError> {
        let quick = matches!(what, Resource::Account);
        if !quick {
            self.pace(self.gap_for(what));
        }
        let url = Self::url_for(src, what);
        let trusted = crate::net::trusted_hosts(&[&src.url]);
        let opts = crate::net::Opts {
            user_agent: &self.user_agent,
            trusted: &trusted,
            connect: Duration::from_secs(if quick { 5 } else { 15 }),
            response: Duration::from_secs(if quick { 8 } else { 120 }),
            body: Duration::from_secs(if quick { 8 } else { 30 * 60 }),
        };
        let resp = crate::net::fetch(&url, &opts).map_err(|e| {
            let text = crate::redact::redact(&format!("{what:?}: {e}"));
            match e {
                crate::net::GetError::Status(s) => FetchError::Status(s, text),
                _ => FetchError::Other(text),
            }
        })?;
        Ok(crate::net::body(resp, max_bytes(what), meter))
    }
}

impl Fetch for HttpFetch {
    fn open(&self, src: &SourceAddr, what: Resource) -> Result<Box<dyn Read + Send>, FetchError> {
        self.get(src, what, None)
    }

    fn open_metered(&self, src: &SourceAddr, what: Resource, meter: Arc<dyn Meter>) -> Result<Box<dyn Read + Send>, FetchError> {
        self.get(src, what, Some(meter))
    }
}
