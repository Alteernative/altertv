use crate::net::Meter;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const GENTLE_BYTES_PER_SEC: u64 = 512 * 1024;
const WATCHED_BELOW_SECS: f64 = 4.0;
const SETTLE: Duration = Duration::from_secs(20);
const LOW_SHARE: f64 = 0.5;
const SAFE_SHARE: f64 = 0.75;
const LOOK_EVERY: Duration = Duration::from_millis(250);
const HOLD_WAIT: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Playback {
    pub playing: bool,
    pub stalled: bool,
    pub cache_secs: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Load {
    Free,
    Gentle,
    Hold,
}

struct Seen {
    at: Option<Instant>,
    load: Load,
    usual: Option<f64>,
}

pub struct Transfer {
    paused: Mutex<bool>,
    wake: Condvar,
    was_paused: AtomicBool,
    bytes: AtomicU64,
    total: AtomicU64,
    expected: AtomicU64,
    playback: Box<dyn Fn() -> Playback + Send + Sync>,
    seen: Mutex<Seen>,
    pace: Mutex<(Instant, u64)>,
    settle: Duration,
}

impl Transfer {
    pub fn new(playback: impl Fn() -> Playback + Send + Sync + 'static) -> Arc<Self> {
        Self::settling(playback, SETTLE)
    }

    fn settling(playback: impl Fn() -> Playback + Send + Sync + 'static, settle: Duration) -> Arc<Self> {
        Arc::new(Transfer {
            paused: Mutex::new(false),
            wake: Condvar::new(),
            was_paused: AtomicBool::new(false),
            bytes: AtomicU64::new(0),
            total: AtomicU64::new(0),
            expected: AtomicU64::new(0),
            playback: Box::new(playback),
            seen: Mutex::new(Seen { at: None, load: Load::Free, usual: None }),
            pace: Mutex::new((Instant::now(), 0)),
            settle,
        })
    }

    pub fn pause(&self) {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.was_paused.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.wake.notify_all();
    }

    pub fn paused(&self) -> bool {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn was_paused(&self) -> bool {
        self.was_paused.load(Ordering::SeqCst)
    }

    pub fn forget_pause(&self) {
        self.was_paused.store(false, Ordering::SeqCst);
    }

    pub fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::SeqCst)
    }

    pub fn total(&self) -> Option<u64> {
        Some(self.total.load(Ordering::SeqCst)).filter(|t| *t > 0)
    }

    pub fn expect(&self, bytes: Option<u64>) {
        self.expected.store(bytes.unwrap_or(0), Ordering::SeqCst);
    }

    pub fn size(&self) -> Option<(u64, bool)> {
        self.total().map(|t| (t, false)).or_else(|| Some(self.expected.load(Ordering::SeqCst)).filter(|e| *e > 0).map(|e| (e, true)))
    }

    fn load(&self) -> Load {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if seen.at.is_some_and(|t| t.elapsed() < LOOK_EVERY) {
            return seen.load;
        }
        let p = (self.playback)();
        let step = seen.at.map_or(0.0, |t| (t.elapsed().as_secs_f64() / self.settle.as_secs_f64()).min(1.0));
        let holding = seen.load == Load::Hold;
        seen.usual = match (p.playing, p.cache_secs, seen.usual) {
            (false, _, _) => None,
            (true, Some(c), Some(u)) => Some(u + (c - u) * step),
            (true, c, u) => c.or(u),
        };
        let share = if holding { SAFE_SHARE } else { LOW_SHARE };
        let low = matches!((p.cache_secs, seen.usual), (Some(c), Some(u)) if c < u.min(WATCHED_BELOW_SECS) * share);
        seen.load = if !p.playing {
            Load::Free
        } else if p.stalled || low {
            Load::Hold
        } else {
            Load::Gentle
        };
        seen.at = Some(Instant::now());
        seen.load
    }
}

impl Meter for Transfer {
    fn started(&self, total: Option<u64>) {
        self.bytes.store(0, Ordering::SeqCst);
        self.total.store(total.unwrap_or(0), Ordering::SeqCst);
        *self.pace.lock().unwrap_or_else(|e| e.into_inner()) = (Instant::now(), 0);
    }

    fn before_read(&self) {
        loop {
            {
                let mut p = self.paused.lock().unwrap_or_else(|e| e.into_inner());
                while *p {
                    p = self.wake.wait(p).unwrap_or_else(|e| e.into_inner());
                }
            }
            if self.load() != Load::Hold {
                return;
            }
            std::thread::sleep(HOLD_WAIT);
            *self.pace.lock().unwrap_or_else(|e| e.into_inner()) = (Instant::now(), 0);
        }
    }

    fn read(&self, n: usize) {
        self.bytes.fetch_add(n as u64, Ordering::SeqCst);
        let mut w = self.pace.lock().unwrap_or_else(|e| e.into_inner());
        if self.load() != Load::Gentle {
            *w = (Instant::now(), 0);
            return;
        }
        w.1 += n as u64;
        let due = Duration::from_secs_f64(w.1 as f64 / GENTLE_BYTES_PER_SEC as f64);
        let spent = w.0.elapsed();
        if due > spent {
            std::thread::sleep(due - spent);
        }
        if w.0.elapsed() > Duration::from_secs(2) {
            *w = (Instant::now(), 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn pull(t: &Arc<Transfer>, total: usize, chunk: usize) -> Duration {
        let data = vec![0u8; total];
        let mut r = crate::net::Metered::new(std::io::Cursor::new(data), t.clone(), Some(total as u64));
        let mut buf = vec![0u8; chunk];
        let t0 = Instant::now();
        while r.read(&mut buf).unwrap() > 0 {}
        t0.elapsed()
    }

    #[test]
    fn nothing_playing_means_full_speed() {
        let t = Transfer::new(Playback::default);
        assert!(pull(&t, 4 << 20, 64 << 10) < Duration::from_millis(500));
        assert_eq!(t.bytes(), 4 << 20);
        assert_eq!(t.size(), Some((4 << 20, false)));
    }

    #[test]
    fn without_a_length_the_last_size_is_an_estimate() {
        let t = Transfer::new(Playback::default);
        t.expect(Some(40 << 20));
        t.started(None);
        assert_eq!(t.size(), Some((40 << 20, true)));
        t.expect(None);
        assert_eq!(t.size(), None);
    }

    #[test]
    fn while_something_plays_the_download_is_gentle() {
        let t = Transfer::new(|| Playback { playing: true, stalled: false, cache_secs: Some(10.0) });
        let took = pull(&t, (GENTLE_BYTES_PER_SEC / 2) as usize, 32 << 10);
        assert!(took >= Duration::from_millis(400), "{took:?}");
        assert!(took < Duration::from_millis(1500), "{took:?}");
    }

    fn cache_over_time(steps: &'static [(f64, f64)]) -> impl Fn() -> Playback {
        let started = Instant::now();
        move || {
            let s = started.elapsed().as_secs_f64();
            let cache = steps.iter().find(|(until, _)| s < *until).map_or(steps[steps.len() - 1].1, |x| x.1);
            Playback { playing: true, stalled: false, cache_secs: Some(cache) }
        }
    }

    #[test]
    fn a_small_but_steady_live_buffer_does_not_hold_the_download() {
        let t = Transfer::new(cache_over_time(&[(99.0, 0.8)]));
        let took = pull(&t, 64 << 10, 16 << 10);
        assert!(took < Duration::from_millis(400), "{took:?}");
    }

    #[test]
    fn a_buffer_that_drops_holds_the_download_until_it_has_recovered() {
        let t = Transfer::new(cache_over_time(&[(0.3, 3.0), (1.0, 1.0), (1.7, 2.0), (99.0, 3.0)]));
        let took = pull(&t, 512 << 10, 16 << 10);
        assert!(took >= Duration::from_millis(1600), "held while the buffer was low and not yet back to 3/4 of normal: {took:?}");
    }

    #[test]
    fn a_new_stream_with_a_smaller_steady_buffer_is_not_held_for_ever() {
        let t = Transfer::settling(cache_over_time(&[(0.3, 4.0), (99.0, 1.0)]), Duration::from_secs(1));
        let took = pull(&t, 256 << 10, 16 << 10);
        assert!(took > Duration::from_millis(500), "held at first: {took:?}");
        assert!(took < Duration::from_secs(4), "then accepted as the new normal: {took:?}");
    }

    #[test]
    fn a_long_film_buffer_going_down_a_little_does_not_hold() {
        let t = Transfer::new(cache_over_time(&[(0.3, 300.0), (99.0, 120.0)]));
        let took = pull(&t, 64 << 10, 16 << 10);
        assert!(took < Duration::from_millis(600), "{took:?}");
    }

    #[test]
    fn a_stalled_player_holds_the_download() {
        let started = Instant::now();
        let t = Transfer::new(move || Playback { playing: true, stalled: started.elapsed() < Duration::from_millis(700), cache_secs: Some(30.0) });
        assert!(pull(&t, 1024, 1024) >= Duration::from_millis(600));
    }

    #[test]
    fn pause_stops_reading_until_resume() {
        let t = Transfer::new(Playback::default);
        t.pause();
        let t2 = t.clone();
        let h = std::thread::spawn(move || pull(&t2, 1 << 20, 64 << 10));
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(t.bytes(), 0);
        assert!(t.paused() && t.was_paused());
        t.resume();
        h.join().unwrap();
        assert_eq!(t.bytes(), 1 << 20);
        t.forget_pause();
        assert!(!t.was_paused());
    }
}
