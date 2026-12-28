use std::time::{Duration, Instant};

pub(super) const END_EOF: i32 = 0;
pub(super) const END_STOP: i32 = 2;
pub(super) const END_QUIT: i32 = 3;
pub(super) const END_ERROR: i32 = 4;
pub(super) const END_REDIRECT: i32 = 5;

pub(super) const RECONNECT_WAITS: [u64; 3] = [5, 10, 20];
const STABLE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Idle,
    Opening,
    Playing,
    Reconnecting,
    Finished,
    Failed,
    GaveUp,
    Stopped,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub gen: u64,
    pub outcome: Outcome,
    pub played: bool,
    pub position: Option<f64>,
    pub detail: Option<String>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Next {
    Ended { detail: Option<String> },
    GaveUp { detail: String },
    Retry { attempt: usize, wait: u64, url: String, detail: Option<String> },
}

pub(super) struct Stream {
    pub session: Session,
    pub request: Option<u64>,
    live_url: Option<String>,
    attempts: usize,
    connected_at: Option<Instant>,
}

impl Stream {
    pub fn idle() -> Self {
        Stream {
            session: Session { gen: 0, outcome: Outcome::Idle, played: false, position: None, detail: None },
            request: None,
            live_url: None,
            attempts: 0,
            connected_at: None,
        }
    }

    pub fn open(&mut self, gen: u64, request: Option<u64>, live_url: Option<String>) {
        *self = Stream {
            session: Session { gen, outcome: Outcome::Opening, played: false, position: None, detail: None },
            request,
            live_url,
            attempts: 0,
            connected_at: None,
        };
    }

    pub fn reopen(&mut self) {
        self.session.outcome = Outcome::Opening;
        self.connected_at = None;
    }

    pub fn loaded(&mut self, now: Instant) {
        self.session.outcome = Outcome::Playing;
        self.session.played = true;
        self.session.detail = None;
        self.connected_at = Some(now);
    }

    pub fn was_connected(&self) -> bool {
        self.connected_at.is_some()
    }

    pub fn fail(&mut self, detail: String) {
        self.session.outcome = Outcome::Failed;
        self.session.detail = Some(detail);
    }

    pub fn stop_waiting(&mut self) {
        if self.session.outcome == Outcome::Reconnecting {
            self.session.outcome = Outcome::Stopped;
        }
    }

    pub fn ended(&mut self, reason: i32, detail: Option<String>, superseded: bool, now: Instant) -> Next {
        if self.connected_at.take().is_some_and(|t| now.duration_since(t) >= STABLE) {
            self.attempts = 0;
        }
        let dropped = matches!(reason, END_EOF | END_ERROR) && self.session.played && !superseded;
        if let Some(url) = self.live_url.clone().filter(|_| dropped) {
            if let Some(&wait) = RECONNECT_WAITS.get(self.attempts) {
                self.attempts += 1;
                self.session.outcome = Outcome::Reconnecting;
                self.session.detail = detail.clone();
                return Next::Retry { attempt: self.attempts, wait, url, detail };
            }
            let detail = format!("gave up after {} attempts{}", RECONNECT_WAITS.len(), detail.map(|d| format!(" · {d}")).unwrap_or_default());
            self.session.outcome = Outcome::GaveUp;
            self.session.detail = Some(detail.clone());
            return Next::GaveUp { detail };
        }
        self.session.outcome = match reason {
            END_EOF => Outcome::Finished,
            END_STOP | END_QUIT => Outcome::Stopped,
            _ => Outcome::Failed,
        };
        if detail.is_some() {
            self.session.detail = detail.clone();
        }
        Next::Ended { detail }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(now: Instant) -> Stream {
        let mut s = Stream::idle();
        s.open(4, Some(9), Some("http://h/1.ts".into()));
        s.loaded(now);
        s
    }

    #[test]
    fn a_dropped_live_stream_is_retried_three_times_then_given_up() {
        let t = Instant::now();
        let mut s = live(t);
        for (attempt, wait) in [(1, 5), (2, 10), (3, 20)] {
            let next = s.ended(END_ERROR, Some("HTTP error 503".into()), false, t);
            assert_eq!(next, Next::Retry { attempt, wait, url: "http://h/1.ts".into(), detail: Some("HTTP error 503".into()) });
            assert_eq!(s.session.outcome, Outcome::Reconnecting);
            s.reopen();
            assert!(s.session.played);
        }
        let next = s.ended(END_ERROR, Some("HTTP error 503".into()), false, t);
        assert_eq!(next, Next::GaveUp { detail: "gave up after 3 attempts · HTTP error 503".into() });
        assert_eq!(s.session.outcome, Outcome::GaveUp);
    }

    #[test]
    fn a_connection_that_held_starts_the_attempts_again() {
        let t = Instant::now();
        let mut s = live(t);
        s.ended(END_EOF, None, false, t);
        s.reopen();
        s.loaded(t);
        assert!(matches!(s.ended(END_EOF, None, false, t + STABLE), Next::Retry { attempt: 1, .. }));
        s.reopen();
        s.loaded(t);
        assert!(matches!(s.ended(END_EOF, None, false, t), Next::Retry { attempt: 2, .. }));
    }

    #[test]
    fn a_live_stream_that_never_played_fails_without_retrying() {
        let mut s = Stream::idle();
        s.open(1, None, Some("http://h/1.ts".into()));
        assert_eq!(s.ended(END_ERROR, Some("HTTP error 404".into()), false, Instant::now()), Next::Ended { detail: Some("HTTP error 404".into()) });
        assert_eq!((s.session.outcome, s.session.played), (Outcome::Failed, false));
    }

    #[test]
    fn a_replaced_or_stopped_stream_is_not_retried() {
        let t = Instant::now();
        let mut s = live(t);
        assert_eq!(s.ended(END_EOF, None, true, t), Next::Ended { detail: None });
        let mut s = live(t);
        assert_eq!(s.ended(END_STOP, None, false, t), Next::Ended { detail: None });
        assert_eq!(s.session.outcome, Outcome::Stopped);
    }

    #[test]
    fn a_file_reaching_its_end_is_finished() {
        let t = Instant::now();
        let mut s = Stream::idle();
        s.open(1, None, None);
        s.loaded(t);
        assert_eq!(s.ended(END_EOF, None, false, t), Next::Ended { detail: None });
        assert_eq!(s.session.outcome, Outcome::Finished);
    }

    #[test]
    fn stopping_while_waiting_to_reconnect_counts_as_stopped() {
        let t = Instant::now();
        let mut s = live(t);
        s.ended(END_EOF, None, false, t);
        s.stop_waiting();
        assert_eq!(s.session.outcome, Outcome::Stopped);
    }
}
