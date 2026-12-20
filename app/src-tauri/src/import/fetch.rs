use std::io::Read;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    Account,
    LiveCategories,
    LiveStreams,
    Xmltv,
    Playlist,
}

pub struct SourceAddr {
    pub url: String,
    pub username: String,
    pub password: String,
    pub epg_url: Option<String>,
}

pub trait Fetch: Send + Sync {
    fn open(&self, src: &SourceAddr, what: Resource) -> Result<Box<dyn Read + Send>, String>;
}

pub struct FileFetch {
    pub dir: PathBuf,
}

impl Fetch for FileFetch {
    fn open(&self, _src: &SourceAddr, what: Resource) -> Result<Box<dyn Read + Send>, String> {
        let name = match what {
            Resource::Account => "auth.json",
            Resource::LiveCategories => "get_live_categories.json",
            Resource::LiveStreams => "get_live_streams.json",
            Resource::Xmltv => "xmltv.xml",
            Resource::Playlist => "playlist.m3u",
        };
        let p = self.dir.join(name);
        let f = std::fs::File::open(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        Ok(Box::new(std::io::BufReader::with_capacity(1 << 20, f)))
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

    fn pace(&self) {
        if let Ok(mut g) = self.last.lock() {
            if let Some(t) = *g {
                let since = t.elapsed();
                if since < self.min_gap {
                    std::thread::sleep(self.min_gap - since);
                }
            }
            *g = Some(Instant::now());
        }
    }

    pub fn url_for(src: &SourceAddr, what: Resource) -> String {
        let base = src.url.trim_end_matches('/');
        let api = |action: &str| {
            let mut u = format!("{base}/player_api.php?username={}&password={}", src.username, src.password);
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
                .unwrap_or_else(|| format!("{base}/xmltv.php?username={}&password={}", src.username, src.password)),
            Resource::Playlist => src.url.clone(),
        }
    }
}

impl Fetch for HttpFetch {
    fn open(&self, src: &SourceAddr, what: Resource) -> Result<Box<dyn Read + Send>, String> {
        self.pace();
        let url = Self::url_for(src, what);
        let resp = ureq::get(&url)
            .header("User-Agent", &self.user_agent)
            .call()
            .map_err(|e| format!("{what:?}: {e}"))?;
        Ok(Box::new(resp.into_body().into_reader()))
    }

}
