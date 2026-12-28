use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

const PACKET: usize = 188;
const SYNC: u8 = 0x47;
const PIDS: usize = 0x2000;
const CLOCK: u64 = 1 << 33;
const HZ: i64 = 90_000;
const MAX_STAMP_INTERVAL: i64 = HZ * 7 / 10;
const NO_PES_HEADER: [u8; 8] = [0xBC, 0xBE, 0xBF, 0xF0, 0xF1, 0xF2, 0xF8, 0xFF];

type Packet = [u8; PACKET];

fn fill(input: &mut impl Read, buf: &mut [u8]) -> std::io::Result<bool> {
    match input.read_exact(buf) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e),
    }
}

fn next_packet(input: &mut impl Read, p: &mut Packet) -> std::io::Result<bool> {
    if !fill(input, p)? {
        return Ok(false);
    }
    while p[0] != SYNC {
        let skip = p.iter().position(|&b| b == SYNC).unwrap_or(PACKET);
        p.copy_within(skip.., 0);
        if !fill(input, &mut p[PACKET - skip..])? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn pid(p: &Packet) -> usize {
    (p[1] as usize & 0x1F) << 8 | p[2] as usize
}

fn has_payload(p: &Packet) -> bool {
    p[3] & 0x10 != 0
}

fn pcr_at(p: &Packet) -> Option<usize> {
    (p[3] & 0x20 != 0 && p[4] >= 7 && p[5] & 0x10 != 0).then_some(6)
}

struct Stamps {
    pts: Option<usize>,
    dts: Option<usize>,
}

fn stamps_at(p: &Packet) -> Stamps {
    let none = Stamps { pts: None, dts: None };
    let body = if p[3] & 0x20 != 0 { 5 + p[4] as usize } else { 4 };
    let starts = p[1] & 0x40 != 0 && has_payload(p);
    let Some(pes) = p.get(body..).filter(|b| starts && b.len() >= 9 && b[..3] == [0, 0, 1] && !NO_PES_HEADER.contains(&b[3])) else {
        return none;
    };
    let field = |at: usize| (pes.len() >= at + 5).then_some(body + at);
    match pes[7] >> 6 {
        2 => Stamps { pts: field(9), dts: None },
        3 => Stamps { pts: field(9), dts: field(14) },
        _ => none,
    }
}

fn stamp(p: &Packet, at: usize) -> u64 {
    let b = |i: usize| p[at + i] as u64;
    (b(0) >> 1 & 7) << 30 | b(1) << 22 | (b(2) >> 1) << 15 | b(3) << 7 | b(4) >> 1
}

fn set_stamp(p: &mut Packet, at: usize, v: u64) {
    p[at] = p[at] & 0xF1 | ((v >> 30 & 7) << 1) as u8;
    p[at + 1] = (v >> 22) as u8;
    p[at + 2] = (v >> 14) as u8 | 1;
    p[at + 3] = (v >> 7) as u8;
    p[at + 4] = (v << 1) as u8 | 1;
}

fn shift_pcr(p: &mut Packet, at: usize, by: u64) {
    let b = |i: usize| p[at + i] as u64;
    let v = ((b(0) << 25 | b(1) << 17 | b(2) << 9 | b(3) << 1 | b(4) >> 7) + by) & (CLOCK - 1);
    p[at] = (v >> 25) as u8;
    p[at + 1] = (v >> 17) as u8;
    p[at + 2] = (v >> 9) as u8;
    p[at + 3] = (v >> 1) as u8;
    p[at + 4] = p[at + 4] & 0x7F | (v << 7) as u8;
}

fn since(from: u64, to: u64) -> i64 {
    let d = to.wrapping_sub(from) & (CLOCK - 1);
    if d >= CLOCK / 2 {
        d as i64 - CLOCK as i64
    } else {
        d as i64
    }
}

#[derive(Clone, Copy)]
struct Track {
    first: i64,
    last: i64,
    step: i64,
}

#[derive(Debug, PartialEq)]
struct Span {
    start: u64,
    length: u64,
}

fn open(path: &Path) -> Result<BufReader<File>, String> {
    File::open(path).map(|f| BufReader::with_capacity(1 << 20, f)).map_err(|e| format!("{}: {e}", path.display()))
}

fn span(path: &Path) -> Result<Option<Span>, String> {
    let mut input = open(path)?;
    let mut tracks: Vec<Option<Track>> = vec![None; PIDS];
    let mut origin = None;
    let mut p = [0; PACKET];
    while next_packet(&mut input, &mut p).map_err(|e| format!("{}: {e}", path.display()))? {
        let at = stamps_at(&p);
        let Some(value) = at.dts.or(at.pts).map(|at| stamp(&p, at)) else { continue };
        let origin = *origin.get_or_insert(value);
        let track = &mut tracks[pid(&p)];
        *track = Some(match *track {
            None => {
                let t = since(origin, value);
                Track { first: t, last: t, step: 0 }
            }
            Some(t) => {
                let last_value = (origin as i64 + t.last).rem_euclid(CLOCK as i64) as u64;
                let step = since(last_value, value);
                Track { first: t.first, last: t.last + step, step: step.clamp(0, MAX_STAMP_INTERVAL) }
            }
        });
    }
    let used = || tracks.iter().flatten();
    let (Some(origin), Some(start), Some(end)) = (origin, used().map(|t| t.first).min(), used().map(|t| t.last + t.step).max()) else {
        return Ok(None);
    };
    Ok(Some(Span { start: (origin as i64 + start).rem_euclid(CLOCK as i64) as u64, length: (end - start).max(0) as u64 }))
}

pub fn join(parts: &[PathBuf], to: &Path) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", to.display());
    let mut out = BufWriter::with_capacity(1 << 20, File::create(to).map_err(failed)?);
    let mut counters: Vec<Option<u8>> = vec![None; PIDS];
    let mut end = None;
    for path in parts {
        let part = span(path)?;
        let shift = match (&part, end) {
            (Some(part), Some(end)) => since(part.start, end).rem_euclid(CLOCK as i64) as u64,
            _ => 0,
        };
        if let Some(part) = part {
            end = Some((part.start + shift + part.length) % CLOCK);
        }
        let mut input = open(path)?;
        let mut counter_shift: Vec<Option<u8>> = vec![None; PIDS];
        let mut p = [0; PACKET];
        let mut unreadable = input.get_ref().metadata().map_err(|e| format!("{}: {e}", path.display()))?.len() > 0;
        while next_packet(&mut input, &mut p).map_err(|e| format!("{}: {e}", path.display()))? {
            unreadable = false;
            let Stamps { pts, dts } = stamps_at(&p);
            for at in [pts, dts].into_iter().flatten() {
                let v = (stamp(&p, at) + shift) % CLOCK;
                set_stamp(&mut p, at, v);
            }
            if let Some(at) = pcr_at(&p) {
                shift_pcr(&mut p, at, shift);
            }
            let (id, counter) = (pid(&p), p[3] & 0x0F);
            let by = *counter_shift[id].get_or_insert_with(|| match counters[id] {
                Some(last) => (last + has_payload(&p) as u8).wrapping_sub(counter) & 0x0F,
                None => 0,
            });
            let counter = (counter + by) & 0x0F;
            p[3] = p[3] & 0xF0 | counter;
            counters[id] = Some(counter);
            out.write_all(&p).map_err(failed)?;
        }
        if unreadable {
            return Err(format!("{} holds no readable video", path.display()));
        }
    }
    out.into_inner().map_err(|e| failed(e.into_error()))?.sync_all().map_err(failed)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    pub fn packets(bytes: &[u8]) -> Vec<Packet> {
        let (mut input, mut p, mut out) = (bytes, [0; PACKET], vec![]);
        while next_packet(&mut input, &mut p).unwrap() {
            out.push(p);
        }
        out
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("altertv-ts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn assert_continuous(file: &Path) {
        let (mut times, mut counters) = (vec![None; PIDS], vec![None; PIDS]);
        for p in packets(&std::fs::read(file).unwrap()) {
            let id = pid(&p);
            if has_payload(&p) {
                if let Some(last) = counters[id].replace(p[3] & 0x0F) {
                    assert_eq!(p[3] & 0x0F, (last + 1) & 0x0F, "counter of {id}");
                }
            }
            let at = stamps_at(&p);
            if let Some(v) = at.dts.or(at.pts).map(|at| stamp(&p, at)) {
                if let Some(last) = times[id].replace(v) {
                    let step = since(last, v);
                    assert!(step > 0 && step <= MAX_STAMP_INTERVAL, "track {id} moves by {step}");
                }
            }
        }
    }

    #[test]
    fn joined_parts_play_on_one_continuous_clock() {
        let dir = temp("join");
        let to = dir.join("joined.ts");
        let (a, b) = (fixture("a.ts"), fixture("b.ts"));
        join(&[a.clone(), b.clone(), a.clone()], &to).unwrap();
        assert_continuous(&to);
        let length = |p: &Path| span(p).unwrap().unwrap().length;
        assert_eq!(length(&to), length(&a) * 2 + length(&b));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_clock_carries_on_past_the_point_where_it_wraps() {
        let dir = temp("wrap");
        let (late, to) = (dir.join("late.ts"), dir.join("joined.ts"));
        let by = CLOCK - 3 * HZ as u64;
        let moved: Vec<u8> = packets(&std::fs::read(fixture("a.ts")).unwrap())
            .into_iter()
            .flat_map(|mut p| {
                let Stamps { pts, dts } = stamps_at(&p);
                for at in [pts, dts].into_iter().flatten() {
                    let v = (stamp(&p, at) + by) % CLOCK;
                    set_stamp(&mut p, at, v);
                }
                p
            })
            .collect();
        std::fs::write(&late, moved).unwrap();
        assert_eq!(span(&late).unwrap().unwrap().length, span(&fixture("a.ts")).unwrap().unwrap().length);
        join(&[late, fixture("b.ts")], &to).unwrap();
        assert_continuous(&to);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_part_cut_short_does_not_spoil_the_next_one() {
        let dir = temp("cut");
        let (cut, to) = (dir.join("cut.ts"), dir.join("joined.ts"));
        let mut bytes = std::fs::read(fixture("a.ts")).unwrap();
        bytes.truncate(bytes.len() - 100);
        bytes.extend([0; 4096]);
        std::fs::write(&cut, bytes).unwrap();
        join(&[cut, fixture("b.ts")], &to).unwrap();
        assert_eq!(std::fs::metadata(&to).unwrap().len() % PACKET as u64, 0);
        assert!(std::fs::read(&to).unwrap().chunks(PACKET).all(|p| p[0] == SYNC));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_part_without_any_video_stops_the_join() {
        let dir = temp("unreadable");
        let (bad, empty, to) = (dir.join("bad.ts"), dir.join("empty.ts"), dir.join("joined.ts"));
        std::fs::write(&bad, [0; 4096]).unwrap();
        std::fs::write(&empty, b"").unwrap();
        assert!(join(&[fixture("a.ts"), bad], &to).unwrap_err().contains("bad.ts holds no readable video"));
        join(&[fixture("a.ts"), empty, fixture("b.ts")], &to).unwrap();
        assert_continuous(&to);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stamps_and_clock_references_survive_being_written() {
        let mut p = [0xFF; PACKET];
        for v in [0, 1, HZ as u64, CLOCK / 2 + 12345, CLOCK - 1] {
            set_stamp(&mut p, 20, v);
            assert_eq!(stamp(&p, 20), v);
        }
        assert_eq!((since(CLOCK - 5, 5), since(5, CLOCK - 5)), (10, -10));
    }
}
