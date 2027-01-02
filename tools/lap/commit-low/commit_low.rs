// SPDX-License-Identifier: GPL-3.0-or-later
//! A PC on which Windows has little memory left to promise, for two minutes: as with 16 GB and a
//! browser. For what the engine does below 4 GiB, and once there are 6 again. No administrator,
//! no setting changed, nothing written to a disk.
//!
//!     rustc --edition 2024 -O tools/lap/commit-low/commit_low.rs -o commit_low.exe
//!     .\commit_low.exe --after <the engine's log>      then start the game
//!
//! It waits until the log says that the pipelines of earlier runs are being made, and then has
//! Windows promise it memory until 3.5 GiB are left. It asks again and again, and gives back at
//! once what the game or anybody else needs: it never holds on to the last 3 GiB. It uses none of
//! that memory, so nothing of anybody's is written to the page file for it.
//!
//! It ends by itself after `--seconds` (120, at most 600), at once if Windows begins to enlarge
//! the page file, and with Ctrl+C. Whichever way it ends, Windows has all of it back.
//!
//!     --seconds N    how long it is kept low
//!     --most N       GiB it takes at most (64)
//!     --after FILE   begins when this log has the line, and not at once. Waits ten minutes.
#![cfg(windows)]

use std::ffi::c_void;
use std::io::{Read, Seek, SeekFrom};
use std::ptr::null_mut;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

/// What is to be left, and between which marks nothing is done. The engine's is 4 GiB.
const LEAVE: u64 = 7 * GIB / 2;
const LEAST: u64 = 3 * GIB;
const MOST: u64 = 15 * GIB / 4;
/// With less left somebody took a lot at once: all goes back.
const ALARM: u64 = 2 * GIB;
/// It asks for so much at a time.
const PIECE: u64 = 64 * MIB;
/// The page file may be this much larger than at the start.
const GROWN: u64 = GIB;
const LOOK: Duration = Duration::from_millis(10);
/// What the engine says as it begins to make them.
const LINE: &[u8] = b"drawn in earlier runs are kept resident";

#[repr(C)]
struct Performance {
    size: u32,
    commit_total: usize,
    commit_limit: usize,
    rest: [usize; 7],
    page: usize,
    counts: [u32; 3],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn K32GetPerformanceInfo(info: *mut Performance, size: u32) -> i32;
    fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualFree(at: *mut c_void, size: usize, kind: u32) -> i32;
}

/// What Windows can promise still, and in all.
fn promise() -> Option<(u64, u64)> {
    let size = size_of::<Performance>() as u32;
    // SAFETY: integers alone, and their size is told.
    let mut info: Performance = unsafe { std::mem::zeroed() };
    info.size = size;
    if unsafe { K32GetPerformanceInfo(&mut info, size) } == 0 {
        return None;
    }
    let bytes = |pages: usize| pages as u64 * info.page as u64;
    Some((
        bytes(info.commit_limit.saturating_sub(info.commit_total)),
        bytes(info.commit_limit),
    ))
}

/// A piece that Windows promised us and that nobody touches.
struct Piece(*mut c_void);

impl Piece {
    fn new() -> Option<Self> {
        // SAFETY: new memory (MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).
        let at = unsafe { VirtualAlloc(null_mut(), PIECE as usize, 0x3000, 4) };
        (!at.is_null()).then_some(Self(at))
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        // SAFETY: ours, and nothing points into it (MEM_RELEASE).
        unsafe { VirtualFree(self.0, 0, 0x8000) };
    }
}

/// How many pieces to have with `left` to promise and `held` of them here.
fn pieces(left: u64, held: usize, most: u64) -> usize {
    let all = (most / PIECE) as usize;
    if left < ALARM {
        0
    } else if left < LEAST {
        held.saturating_sub((LEAVE - left).div_ceil(PIECE) as usize)
    } else if left > MOST {
        (held + ((left - LEAVE) / PIECE) as usize).min(all)
    } else {
        held
    }
}

fn said(text: &str) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let s = now.as_secs() % 86_400;
    println!(
        "{:02}:{:02}:{:02}.{:03}Z  {text}",
        s / 3600,
        s / 60 % 60,
        s % 60,
        now.subsec_millis()
    );
}

fn gib(bytes: u64) -> f64 {
    bytes as f64 / GIB as f64
}

/// Waits until `log` has [`LINE`] in what is written to it from now on.
fn wait_for(log: &str) -> Result<(), String> {
    let until = Instant::now() + Duration::from_secs(600);
    let mut read = std::fs::metadata(log).map_or(0, |m| m.len());
    let mut text = Vec::new();
    while Instant::now() < until {
        if let Ok(mut file) = std::fs::File::open(log) {
            // (A new run began it anew.)
            if file.metadata().is_ok_and(|m| m.len() < read) {
                (read, text) = (0, Vec::new());
            }
            let _ = file.seek(SeekFrom::Start(read));
            read += file.read_to_end(&mut text).unwrap_or(0) as u64;
            if text.windows(LINE.len()).any(|part| part == LINE) {
                return Ok(());
            }
            let old = text.len().saturating_sub(LINE.len());
            text.drain(..old);
        }
        std::thread::sleep(LOOK);
    }
    Err(format!("ten minutes without the line in {log}"))
}

fn run(seconds: u64, most: u64, after: Option<&str>) -> Result<(), String> {
    let (left, limit) = promise().ok_or("Windows does not say what it has promised")?;
    said(&format!("{:.1} GiB left of {:.1}", gib(left), gib(limit)));
    if let Some(log) = after {
        said("waiting for the engine");
        wait_for(log)?;
    }
    let limit = promise().map_or(limit, |(_, limit)| limit);
    let (began, mut held, mut low, mut told) = (Instant::now(), Vec::new(), None, 0);
    while began.elapsed() < Duration::from_secs(seconds) {
        let (left, now) = promise().ok_or("Windows does not say any more what it has promised")?;
        if now > limit + GROWN {
            return Err(format!(
                "the page file grows ({:.1} GiB in all now)",
                gib(now)
            ));
        }
        let wanted = pieces(left, held.len(), most * GIB);
        held.truncate(wanted);
        while held.len() < wanted {
            let Some(piece) = Piece::new() else { break };
            held.push(piece);
        }
        if left < 4 * GIB && low.is_none() {
            low = Some(began.elapsed());
            said(&format!(
                "low: {:.1} GiB left, {:.1} here",
                gib(left),
                gib(held.len() as u64 * PIECE)
            ));
        }
        if began.elapsed().as_secs() / 10 > told {
            told += 1;
            said(&format!(
                "{:.1} GiB left, {:.1} here",
                gib(left),
                gib(held.len() as u64 * PIECE)
            ));
        }
        std::thread::sleep(LOOK);
    }
    drop(held);
    let left = promise().map_or(0, |(left, _)| left);
    said(&format!("given back: {:.1} GiB left", gib(left)));
    low.map(drop)
        .ok_or_else(|| format!("it was never low: {most} GiB are too few here (--most)"))
}

fn main() {
    let (mut seconds, mut most, mut after) = (120, 64, None);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args.next();
        let number = || value.as_deref().and_then(|v| v.parse::<u64>().ok());
        match (arg.as_str(), number()) {
            ("--seconds", Some(n)) if (1..=600).contains(&n) => seconds = n,
            ("--most", Some(n)) if (1..=256).contains(&n) => most = n,
            ("--after", _) if value.is_some() => after = value,
            _ => {
                eprintln!("commit_low [--after LOG] [--seconds 1..600] [--most 1..256]");
                std::process::exit(2);
            }
        }
    }
    if let Err(why) = run(seconds, most, after.as_deref()) {
        said(&format!("ended, all given back: {why}"));
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PC of `free` GiB in which others take `others(ms)` MiB more: what was left, every 10 ms.
    fn pc(free: u64, most: u64, others: impl Fn(u64) -> u64) -> Vec<(u64, usize)> {
        let mut held = 0;
        (0..3000)
            .step_by(10)
            .map(|ms| {
                let left = (free * GIB).saturating_sub(held as u64 * PIECE + others(ms) * MIB);
                held = pieces(left, held, most * GIB);
                (left, held)
            })
            .collect()
    }

    #[test]
    fn it_stays_below_the_mark_and_leaves_the_game_what_it_needs() {
        let low = |left: &u64| (LEAST..4 * GIB).contains(left);
        assert!(pc(30, 64, |_| 0)[1..].iter().all(|(left, _)| low(left)));
        // The game takes 2 GiB a second, then gives 3 GiB back at once.
        let run = pc(30, 64, |ms| if ms < 2000 { 2 * ms } else { 1000 });
        assert!(
            run[1..].iter().all(|(left, _)| *left >= LEAST - 64 * MIB),
            "{run:?}"
        );
        assert!(low(&run[run.len() - 1].0));
        // Somebody takes 2 GiB at a stroke: all goes back, and it is low again a moment later.
        let run = pc(30, 64, |ms| if ms < 1000 { 0 } else { 2048 });
        assert!(run.iter().any(|(left, held)| *left < ALARM && *held == 0));
        assert!(low(&run[run.len() - 1].0));
    }

    #[test]
    fn it_takes_no_more_than_allowed_and_nothing_where_little_is_left() {
        assert_eq!(
            pc(100, 2, |_| 0).iter().map(|r| r.1).max(),
            Some((2 * GIB / PIECE) as usize)
        );
        assert!(pc(3, 64, |_| 0).iter().all(|r| r.1 == 0));
    }

    #[test]
    fn a_line_that_comes_in_pieces_is_found() {
        let log = std::env::temp_dir().join(format!("commit-low-{}.log", std::process::id()));
        // (One of an earlier run does not count.)
        std::fs::write(&log, [LINE, b"\n"].concat()).unwrap();
        let path = log.to_str().unwrap().to_owned();
        let found = std::thread::spawn(move || wait_for(&path));
        std::thread::sleep(Duration::from_millis(200));
        assert!(!found.is_finished());
        for part in [&LINE[..9], &LINE[9..]] {
            let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
            std::io::Write::write_all(&mut file, part).unwrap();
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(found.join().unwrap(), Ok(()));
        std::fs::remove_file(log).unwrap();
    }
}
